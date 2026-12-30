//! Disposable, app-private page cache. A chunk becomes visible at one COMMIT.
//! Partial documents are rebuilt. No path or handle is stored in the database.
use super::Document;
use pdfx_contracts::ErrorCode;
use pdfx_paper::academic::{AcademicIndex, PARSER_VERSION};
use pdfx_paper::{Layout, MAX_BYTES, PageText, decode, encode};
use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Result, Transaction, TransactionBehavior, params,
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use pdfx_paper::TEXT_CACHE_VERSION as VERSION;
type CachedPage = (PageText, Vec<[f64; 4]>);
const GEOMETRY: &str = "visual-normalized-v1";

/// A single writer for the app, with no snapshot or authorization retained.
/// The connection is opened lazily. Only background tasks take this lock.
#[derive(Clone)]
pub struct Store {
    dir: PathBuf,
    connection: Arc<Mutex<Option<Connection>>>,
}

pub struct Cache<'a> {
    db: &'a mut Connection,
    key: String,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            connection: Arc::default(),
        }
    }
    pub fn exists(&self) -> bool {
        self.dir.join("cache.sqlite").exists()
    }

    pub fn with<T>(
        &self,
        doc: &Document,
        action: impl FnOnce(&mut Cache<'_>) -> std::result::Result<T, ErrorCode>,
    ) -> std::result::Result<T, ErrorCode> {
        let mut slot = self.connection.lock().map_err(|_| ErrorCode::IoFailed)?;
        let db = match slot.as_mut() {
            Some(db) => db,
            None => slot.insert(Self::connect(&self.dir).map_err(|_| ErrorCode::IoFailed)?),
        };
        action(&mut Cache {
            db,
            key: format!("{}/{}/{}", doc.doc_id.as_str(), VERSION, doc.page_count),
        })
    }

    fn connect(dir: &Path) -> Result<Connection> {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .recursive(true)
            .create(dir)
            .map_err(|_| rusqlite::Error::InvalidPath(dir.into()))?;
        // macOS exposes /tmp through /private/tmp. Canonicalize only after
        // creating the requested directory so symlinked ancestors work while
        // the final cache directory still receives the permission check.
        let canonical_dir =
            fs::canonicalize(dir).map_err(|_| rusqlite::Error::InvalidPath(dir.into()))?;
        let meta = canonical_dir
            .symlink_metadata()
            .map_err(|_| rusqlite::Error::InvalidPath(canonical_dir.clone()))?;
        if !meta.is_dir() {
            return Err(rusqlite::Error::InvalidPath(canonical_dir));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o077 != 0 {
                return Err(rusqlite::Error::InvalidPath(dir.into()));
            }
        }
        let path = canonical_dir.join("cache.sqlite");
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)
            {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(_) => return Err(rusqlite::Error::InvalidPath(path)),
            }
        }
        let db = Connection::open_with_flags(
            path,
            OpenFlags::default() | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.busy_timeout(Duration::from_millis(500))?;
        db.execute_batch(
            "PRAGMA trusted_schema=OFF;
            PRAGMA journal_mode=WAL;
            PRAGMA synchronous=FULL;
            PRAGMA max_page_count=262144;
            CREATE TABLE IF NOT EXISTS text_page(
                cache_key TEXT NOT NULL, page_index INTEGER NOT NULL CHECK(page_index>=0),
                geometry_version TEXT NOT NULL, logical_text TEXT NOT NULL, body BLOB NOT NULL,
                digest BLOB NOT NULL, updated INTEGER NOT NULL,
                PRIMARY KEY(cache_key,page_index)
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS index_summary(
                cache_key TEXT PRIMARY KEY, scanned INTEGER NOT NULL, academic INTEGER NOT NULL
            ) WITHOUT ROWID;
            CREATE TABLE IF NOT EXISTS academic_index(
                cache_key TEXT PRIMARY KEY,
                parser_version TEXT NOT NULL,
                body BLOB NOT NULL,
                digest BLOB NOT NULL,
                updated INTEGER NOT NULL
            ) WITHOUT ROWID;",
        )?;
        Ok(db)
    }
}

impl Cache<'_> {
    pub fn complete(&self, count: usize) -> Result<bool> {
        self.db.query_row(
            "SELECT count(*) FROM text_page WHERE cache_key=?1
             AND geometry_version=?2 AND page_index BETWEEN 0 AND ?3-1",
            params![self.key, GEOMETRY, count],
            |r| Ok(r.get::<_, usize>(0)? == count),
        )
    }

    pub fn summary(&self) -> Result<(usize, bool)> {
        self.db.query_row(
            "SELECT scanned,academic FROM index_summary WHERE cache_key=?1",
            [&self.key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    pub fn read(&self, id: u32) -> Result<CachedPage> {
        self.db.query_row(
            "SELECT body,digest,logical_text FROM text_page WHERE cache_key=?1
             AND page_index=?2 AND geometry_version=?3 AND length(body)<=?4",
            params![self.key, id, GEOMETRY, MAX_BYTES],
            |r| {
                let data = r.get_ref(0)?.as_blob()?;
                if data.len() < 4
                    || u32::from_le_bytes(data[..4].try_into().unwrap()) as usize > MAX_BYTES
                    || digest(&self.key, id, data) != r.get_ref(1)?.as_blob()?
                {
                    return Err(rusqlite::Error::InvalidQuery);
                }
                let raw = lz4_flex::decompress_size_prepended(data)
                    .map_err(|_| rusqlite::Error::InvalidQuery)?;
                let (page, graphics): CachedPage =
                    decode(&raw).map_err(|_| rusqlite::Error::InvalidQuery)?;
                page.validate(id)
                    .map_err(|_| rusqlite::Error::InvalidQuery)?;
                if page.text != r.get_ref(2)?.as_str()?
                    || graphics.len() > crate::wire::MAX_GRAPHICS * 2
                    || graphics
                        .iter()
                        .any(|&r| pdfx_contracts::Rect::try_from(r).is_err())
                {
                    return Err(rusqlite::Error::InvalidQuery);
                }
                Ok((page, graphics))
            },
        )
    }

    pub fn stage(
        &mut self,
        pages: &[std::sync::Arc<PageText>],
        layouts: &BTreeMap<u32, Layout>,
        academic: Option<&AcademicIndex>,
        scanned: usize,
    ) -> Result<Transaction<'_>> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Leave headroom for the next batch. Evict only other derived documents.
        let used: i64 = tx.query_row(
            "SELECT (page_count-freelist_count)*page_size
             FROM pragma_page_count,pragma_freelist_count,pragma_page_size",
            [],
            |r| r.get(0),
        )?;
        if used > 900 << 20 {
            tx.execute("DELETE FROM index_summary WHERE cache_key NOT IN (SELECT DISTINCT cache_key FROM text_page)",[])?;
            tx.execute("DELETE FROM academic_index WHERE cache_key NOT IN (SELECT DISTINCT cache_key FROM text_page)",[])?;
            tx.execute(
                "DELETE FROM text_page WHERE cache_key=(
                    SELECT cache_key FROM text_page WHERE cache_key<>?1 ORDER BY updated LIMIT 1)",
                [&self.key],
            )?;
        }
        let mut insert =
            tx.prepare("INSERT OR REPLACE INTO text_page VALUES (?1,?2,?3,?4,?5,?6,unixepoch())")?;
        for page in pages {
            let raw = encode(&(page.as_ref(), &layouts[&page.page_index].graphics))
                .map_err(|_| rusqlite::Error::InvalidQuery)?;
            let data = lz4_flex::compress_prepend_size(&raw);
            if data.len() > MAX_BYTES {
                return Err(rusqlite::Error::InvalidQuery);
            }
            insert.execute(params![
                self.key,
                page.page_index,
                GEOMETRY,
                page.text,
                data,
                digest(&self.key, page.page_index, &data)
            ])?;
        }
        drop(insert);
        tx.execute(
            "INSERT OR REPLACE INTO index_summary VALUES (?1,?2,?3)",
            params![self.key, scanned, academic.is_some()],
        )?;
        tx.execute("DELETE FROM academic_index WHERE cache_key=?1", [&self.key])?;
        if let Some(index) = academic {
            let body = serde_json::to_vec(index).map_err(|_| rusqlite::Error::InvalidQuery)?;
            if body.len() <= MAX_BYTES {
                tx.execute(
                    "INSERT OR REPLACE INTO academic_index VALUES (?1,?2,?3,?4,unixepoch())",
                    params![
                        self.key,
                        PARSER_VERSION,
                        body,
                        digest_bytes(&self.key, &body)
                    ],
                )?;
            }
        }
        Ok(tx)
    }

    pub fn read_academic(&self) -> Result<Option<AcademicIndex>> {
        self.db.query_row("SELECT body,digest FROM academic_index WHERE cache_key=?1 AND parser_version=?2 AND typeof(body)='blob' AND length(body)<=?3 AND typeof(digest)='blob' AND length(digest)=32",params![self.key,PARSER_VERSION,MAX_BYTES],|r|{
            let body=r.get_ref(0)?.as_blob()?;
            if digest_bytes(&self.key,body)!=r.get_ref(1)?.as_blob()? {return Ok(None)}
            Ok(serde_json::from_slice::<AcademicIndex>(body).ok().filter(|a|a.parser_version==PARSER_VERSION && a.geometry_version==GEOMETRY))
        }).optional().map(Option::flatten)
    }
}

fn digest(key: &str, id: u32, data: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    digest.update(key);
    digest.update(id.to_be_bytes());
    digest.update(data);
    digest.finalize().to_vec()
}

fn digest_bytes(key: &str, data: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    digest.update(key);
    digest.update(data);
    digest.finalize().to_vec()
}

#[cfg(test)]
mod tests {
    use super::Store;
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[cfg(unix)]
    #[test]
    fn connect_accepts_symlinked_tmp_ancestor_and_initializes_sqlite() {
        use std::os::unix::fs::symlink;
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("pdfx-cache-{id}"));
        let real = root.join("private");
        let alias = root.join("tmp");
        fs::create_dir_all(&real).unwrap();
        symlink(&real, &alias).unwrap();
        let dir = alias.join("nested");
        let db = Store::connect(&dir).unwrap();
        db.execute("CREATE TABLE IF NOT EXISTS probe(value TEXT)", [])
            .unwrap();
        assert!(real.join("nested/cache.sqlite").metadata().unwrap().len() > 0);
        drop(db);
        let _ = fs::remove_dir_all(root);
    }
}
