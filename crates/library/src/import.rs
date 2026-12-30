//! Deterministic, read-only local PDF directory importing.

use super::{LibraryChange, Metadata, PaperLibrary, StoreError, filename_title, now_millis};
use rusqlite::{OptionalExtension, params};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

pub const MAX_DEPTH: usize = 8;
pub const MAX_FILES: usize = 10_000;
pub const MAX_PDF_BYTES: u64 = 256 * 1024 * 1024;

static ARCHIVE_TEMP: AtomicU64 = AtomicU64::new(0);

pub fn sha256(bytes: &[u8]) -> String {
    let mut state = [
        0x6a09e667u32,
        0xbb67ae85,
        0x3c6ef372,
        0xa54ff53a,
        0x510e527f,
        0x9b05688c,
        0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut data = bytes.to_vec();
    let bit_len = (data.len() as u64) * 8;
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&bit_len.to_be_bytes());
    let constants = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    for block in data.as_chunks::<64>().0 {
        let mut words = [0u32; 64];
        for i in 0..16 {
            words[i] = u32::from_be_bytes(block[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let a = words[i - 15].rotate_right(7)
                ^ words[i - 15].rotate_right(18)
                ^ (words[i - 15] >> 3);
            let b = words[i - 2].rotate_right(17)
                ^ words[i - 2].rotate_right(19)
                ^ (words[i - 2] >> 10);
            words[i] = words[i - 16]
                .wrapping_add(a)
                .wrapping_add(words[i - 7])
                .wrapping_add(b);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h) = (
            state[0], state[1], state[2], state[3], state[4], state[5], state[6], state[7],
        );
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(constants[i])
                .wrapping_add(words[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }
    state.iter().map(|word| format!("{word:08x}")).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedPdf {
    pub doc_id: String,
    pub path: PathBuf,
    pub size: u64,
    pub modified: i64,
}

fn is_pdf(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

fn denied() -> io::Error {
    io::ErrorKind::PermissionDenied.into()
}

pub(super) fn root_identity(path: &Path) -> io::Result<String> {
    let meta = path.symlink_metadata()?;
    if !meta.is_dir() || path.canonicalize()? != path {
        return Err(denied());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(format!(
            "{}:{}:{:?}",
            meta.dev(),
            meta.ino(),
            meta.created().ok()
        ))
    }
    #[cfg(not(unix))]
    {
        Ok(format!("{:?}", meta.created()?))
    }
}

struct Root {
    path: PathBuf,
    identity: String,
}

impl Root {
    fn valid(&self) -> bool {
        root_identity(&self.path).is_ok_and(|actual| actual == self.identity)
    }

    fn contains(&self, path: &Path) -> bool {
        path.starts_with(&self.path)
            && self.valid()
            && path.canonicalize().is_ok_and(|actual| actual == path)
    }
}

fn roots(db: &rusqlite::Connection) -> Result<Vec<Root>, StoreError> {
    Ok(db.prepare("SELECT path,identity FROM watched_directories WHERE identity IS NOT NULL ORDER BY path")?
        .query_map([],|row| Ok(Root{ path:PathBuf::from(row.get::<_,String>(0)?),identity:row.get(1)? }))?
        .collect::<Result<_,_>>()?)
}

fn walk(root: &Root, current: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > MAX_DEPTH || !root.contains(current) {
        return;
    }
    let Ok(entries) = fs::read_dir(current) else {
        return;
    };
    let mut entries = entries.flatten().collect::<Vec<_>>();
    entries.sort_by_cached_key(|entry| entry.file_name());
    for entry in entries {
        if out.len() >= MAX_FILES {
            break;
        }
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if kind.is_dir() {
            walk(root, &path, depth + 1, out);
        } else if kind.is_file() && is_pdf(&path) && path.to_str().is_some() {
            out.push(path);
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified: i64,
}

fn stamp(meta: &fs::Metadata) -> io::Result<Stamp> {
    if !meta.is_file() || meta.len() > MAX_PDF_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let modified = meta
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .map(|t| t.as_nanos() as i64)
        .unwrap_or_else(|e| -(e.duration().as_nanos() as i64));
    Ok(Stamp {
        size: meta.len(),
        modified,
    })
}

#[derive(PartialEq, Eq)]
struct Snapshot {
    stamp: Stamp,
    id: Option<String>,
}

// Count actual PDF I/O, including rejected inputs, independently in each test.
#[cfg(test)]
thread_local! {
    static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static HASHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn inspect(
    path: &Path,
    expected: &Stamp,
    root: Option<&Root>,
) -> io::Result<Option<(String, Metadata, Vec<u8>)>> {
    let file = fs::File::open(path)?;
    if stamp(&file.metadata()?)? != *expected || root.is_some_and(|r| !r.contains(path)) {
        return Err(denied());
    }
    #[cfg(test)]
    READS.set(READS.get() + 1);
    let mut bytes = Vec::new();
    let mut reader = file.take(MAX_PDF_BYTES + 1);
    reader.by_ref().take(5).read_to_end(&mut bytes)?;
    if bytes != b"%PDF-" {
        return Ok(None);
    }
    reader.read_to_end(&mut bytes)?;
    if bytes.len() as u64 != expected.size || stamp(&path.symlink_metadata()?)? != *expected {
        return Err(io::ErrorKind::InvalidData.into());
    }
    #[cfg(test)]
    HASHES.set(HASHES.get() + 1);
    Ok(Some((
        format!("sha256:{}", sha256(&bytes)),
        Metadata::pdf(
            &bytes,
            path.file_name()
                .unwrap_or_default()
                .to_str()
                .unwrap_or_default(),
        ),
        bytes,
    )))
}

impl PaperLibrary {
    fn archive_root_canonical(&self) -> Result<Option<PathBuf>, StoreError> {
        let Some(root) = self.archive_root.as_deref() else {
            return Ok(None);
        };
        fs::create_dir_all(root)?;
        let metadata = fs::symlink_metadata(root)?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            return Err(denied().into());
        }
        Ok(Some(fs::canonicalize(root)?))
    }

    pub(super) fn archive_destination(&self, doc_id: &str) -> Result<Option<PathBuf>, StoreError> {
        let Some(root) = self.archive_root_canonical()? else {
            return Ok(None);
        };
        let digest = doc_id.strip_prefix("sha256:").ok_or_else(denied)?;
        if digest.len() != 64 || !digest.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(denied().into());
        }
        Ok(Some(root.join(format!("{digest}.pdf"))))
    }

    /// Atomically install a verified byte snapshot below the private archive
    /// root. A complete same-digest copy is reused, while a damaged copy is
    /// replaced through the same temporary-file and rename sequence.
    pub fn archive_bytes(&self, doc_id: &str, bytes: &[u8]) -> Result<Option<PathBuf>, StoreError> {
        let Some(destination) = self.archive_destination(doc_id)? else {
            return Ok(None);
        };
        let digest = doc_id.strip_prefix("sha256:").ok_or_else(denied)?;
        if sha256(bytes) != digest || !bytes.starts_with(b"%PDF-") {
            return Err(io::Error::from(io::ErrorKind::InvalidData).into());
        }
        if let Ok(metadata) = fs::symlink_metadata(&destination) {
            if metadata.file_type().is_symlink() || !metadata.is_file() {
                return Err(denied().into());
            }
            if metadata.len() == bytes.len() as u64
                && fs::read(&destination).is_ok_and(|existing| existing == bytes)
            {
                return Ok(Some(destination));
            }
        }

        let root = destination.parent().ok_or_else(denied)?;
        let counter = ARCHIVE_TEMP.fetch_add(1, Ordering::Relaxed);
        let temporary = root.join(format!(
            ".{}.tmp.{}.{}",
            digest,
            std::process::id(),
            counter
        ));
        let result = (|| -> io::Result<()> {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            fs::rename(&temporary, &destination)?;
            #[cfg(unix)]
            {
                fs::File::open(root)?.sync_all()?;
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result?;
        Ok(Some(destination))
    }

    /// Return the archive path only when the database row points at the exact
    /// deterministic file below the canonical archive root. External and
    /// legacy paths are deliberately left untouched.
    pub(super) fn remove_managed_copy(&self, doc_id: &str) -> Result<(), StoreError> {
        let Some(root) = self.archive_root_canonical()? else {
            return Ok(());
        };
        let db = self.connection()?;
        let record = db
            .query_row(
                "SELECT path,managed FROM papers WHERE doc_id=?1",
                [doc_id],
                |row| {
                    Ok((
                        PathBuf::from(row.get::<_, String>(0)?),
                        row.get::<_, bool>(1)?,
                    ))
                },
            )
            .optional()?;
        let Some((path, managed)) = record else {
            return Ok(());
        };
        if !managed {
            return Ok(());
        }
        let Some(expected) = self.archive_destination(doc_id)? else {
            return Ok(());
        };
        if path != expected
            || path.parent() != Some(root.as_path())
            || path.file_name().and_then(|name| name.to_str())
                != expected.file_name().and_then(|name| name.to_str())
        {
            return Ok(());
        }
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(denied().into());
        }
        if fs::canonicalize(&path).ok().as_deref() != Some(path.as_path()) {
            return Err(denied().into());
        }
        fs::remove_file(path)?;
        Ok(())
    }

    pub fn authorized_path(&self, doc_id: &str) -> Result<Option<PathBuf>, StoreError> {
        use rusqlite::OptionalExtension;
        let db = self.connection()?;
        let record = db
            .query_row(
                "SELECT path,managed FROM papers WHERE doc_id=?1 AND offline=0",
                [doc_id],
                |row| {
                    Ok((
                        PathBuf::from(row.get::<_, String>(0)?),
                        row.get::<_, bool>(1)?,
                    ))
                },
            )
            .optional()?;
        let Some((path, managed)) = record else {
            return Ok(None);
        };
        if managed {
            if self.archive_root.is_some() {
                let Some(root) = self.archive_root_canonical()? else {
                    return Ok(None);
                };
                if path.parent() != Some(root.as_path())
                    || self.archive_destination(doc_id)?.as_deref() != Some(path.as_path())
                {
                    return Ok(None);
                }
            } else if !roots(&db)?.iter().any(|root| root.contains(&path)) {
                return Ok(None);
            }
        }
        Ok((path.is_file()
            && path.is_absolute()
            && path.canonicalize().ok().as_ref() == Some(&path))
        .then_some(path))
    }

    pub fn import_pdf(&self, path: &Path) -> Result<ImportedPdf, StoreError> {
        let path = path.canonicalize()?;
        if !is_pdf(&path) {
            return Err(denied().into());
        }
        let info = stamp(&path.symlink_metadata()?)?;
        let (doc_id, data, bytes) = inspect(&path, &info, None)?.ok_or_else(denied)?;
        let stored_path = self
            .archive_bytes(&doc_id, &bytes)?
            .unwrap_or_else(|| path.clone());
        let db = self.connection()?;
        let tx = db.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO papers(doc_id,path,title,page_index,page_count,first_opened,last_opened,managed)
             VALUES(?1,?2,?3,0,1,?4,?4,?5) ON CONFLICT(doc_id) DO UPDATE SET path=excluded.path,offline=0,managed=excluded.managed",
            params![doc_id,stored_path.to_string_lossy(),data.title.clone().unwrap_or_else(||filename_title(&path)),now_millis(),self.archive_root.is_some()])?;
        data.apply(&tx, &doc_id, false)?;
        tx.commit()?;
        Ok(ImportedPdf {
            doc_id,
            path: stored_path,
            size: info.size,
            modified: info.modified,
        })
    }

    pub(super) fn scan_watched_once(&self) -> Result<LibraryChange, StoreError> {
        let db = self.connection()?;
        let old = db
            .prepare("SELECT path,size,mtime_ns,doc_id FROM watched_files")?
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    Snapshot {
                        stamp: Stamp {
                            size: row.get(1)?,
                            modified: row.get(2)?,
                        },
                        id: row.get(3)?,
                    },
                ))
            })?
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let mut seen = BTreeMap::new();
        let mut metadata = BTreeMap::new();
        let mut archive = BTreeMap::new();
        for root in roots(&db)? {
            let mut paths = Vec::new();
            walk(&root, &root.path, 0, &mut paths);
            for path in paths {
                let Some(name) = path.to_str() else { continue };
                if seen.contains_key(name) || !root.contains(&path) {
                    continue;
                }
                let Ok(info) = path.symlink_metadata().and_then(|m| stamp(&m)) else {
                    continue;
                };
                let id = if let Some(previous) = old.get(name).filter(|f| f.stamp == info) {
                    previous.id.clone()
                } else {
                    match inspect(&path, &info, Some(&root)) {
                        Ok(Some((id, data, bytes))) => {
                            if self.archive_root.is_some() {
                                if let Ok(Some(stored)) = self.archive_bytes(&id, &bytes) {
                                    archive.insert(id.clone(), stored);
                                } else {
                                    continue;
                                }
                            }
                            metadata.insert(id.clone(), data);
                            Some(id)
                        }
                        Ok(None) => None,
                        Err(_) => continue,
                    }
                };
                seen.insert(name.to_owned(), Snapshot { stamp: info, id });
            }
        }

        let mut found = BTreeMap::new();
        for (path, file) in &seen {
            if let Some(id) = &file.id {
                let stored = archive
                    .get(id)
                    .cloned()
                    .or_else(|| self.archive_destination(id).ok().flatten())
                    .unwrap_or_else(|| PathBuf::from(path));
                found.entry(id).or_insert(stored);
            }
        }
        let existing = db
            .prepare("SELECT doc_id,path FROM papers WHERE managed=1 AND offline=0")?
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    PathBuf::from(row.get::<_, String>(1)?),
                ))
            })?
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let mut change = LibraryChange {
            added: vec![],
            changed: vec![],
            removed: vec![],
        };
        if old == seen
            && found.len() == existing.len()
            && found
                .iter()
                .all(|(id, path)| existing.get(*id) == Some(path))
        {
            return Ok(change);
        }
        // Only hold a write transaction for the delta, never while reading PDFs.
        let tx = db.unchecked_transaction()?;
        for path in old.keys().filter(|path| !seen.contains_key(*path)) {
            tx.execute("DELETE FROM watched_files WHERE path=?1", [path])?;
        }
        for (path, file) in &seen {
            if old.get(path) != Some(file) {
                tx.execute("INSERT OR REPLACE INTO watched_files(path,size,mtime_ns,doc_id) VALUES(?1,?2,?3,?4)",
                    params![path,file.stamp.size,file.stamp.modified,file.id])?;
            }
        }
        for (id, path) in &found {
            match existing.get(*id) {
                Some(previous) if previous == path => continue,
                Some(_) => change.changed.push((*id).clone()),
                None => change.added.push((*id).clone()),
            }
            let data = metadata.get(*id);
            tx.execute("INSERT INTO papers(doc_id,path,title,page_index,page_count,first_opened,last_opened,managed)
                 VALUES(?1,?2,?3,0,1,?4,?4,1)
                 ON CONFLICT(doc_id) DO UPDATE SET path=excluded.path,managed=1,offline=0",
                params![id,path.to_string_lossy(),data.and_then(|d|d.title.clone()).unwrap_or_else(||filename_title(path)),now_millis()])?;
            if let Some(data) = data {
                data.apply(&tx, id, false)?;
            }
        }
        for id in existing.keys().filter(|id| !found.contains_key(*id)) {
            if self.archive_root.is_some()
                && self
                    .archive_destination(id)
                    .ok()
                    .flatten()
                    .is_some_and(|path| path.is_file())
            {
                continue;
            }
            tx.execute(
                "UPDATE papers SET offline=1 WHERE doc_id=?1 AND managed=1",
                [id],
            )?;
            change.removed.push(id.clone());
        }
        tx.commit()?;
        Ok(change)
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
use crate::extract_metadata_author;
