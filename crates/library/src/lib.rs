//! Local paper-library persistence and deterministic academic title extraction.

use pdfx_paper::{PageText, Role};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub mod import;
pub mod reopen;
mod search;
pub mod translation;
pub mod watch;

pub mod pages {
    use pdfx_contracts::{ErrorCode, PageIndex};

    pub fn import_page(page: u32, page_count: u32) -> Result<PageIndex, ErrorCode> {
        PageIndex::new(page.checked_sub(1).ok_or(ErrorCode::BadInput)?, page_count)
    }

    pub fn export_page(index: PageIndex) -> u32 {
        index.get() + 1
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperRecord {
    pub doc_id: String,
    #[serde(skip_serializing)]
    pub path: String,
    pub file_name: String,
    pub title: String,
    pub has_custom_title: bool,
    pub page_index: u32,
    pub page_count: u32,
    pub first_opened: i64,
    pub last_opened: i64,
    pub path_exists: bool,
    pub author: String,
    pub tags: Vec<String>,
    pub identifiers: Vec<String>,
    pub match_summary: Option<String>,
    pub match_source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchedDirectory {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryChange {
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
}

#[derive(Debug)]
pub enum StoreError {
    Sql(rusqlite::Error),
    Io(std::io::Error),
    Corrupt,
}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sql(error)
    }
}

impl From<std::io::Error> for StoreError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

#[derive(Clone)]
pub struct PaperLibrary {
    path: Arc<PathBuf>,
    scan_lock: Arc<Mutex<()>>,
    checked: Arc<Mutex<bool>>,
}

impl PaperLibrary {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path: Arc::new(path),
            scan_lock: Arc::default(),
            checked: Arc::default(),
        }
    }

    fn connection(&self) -> Result<Connection, StoreError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut checked = self.checked.lock().unwrap();
        match self.open_checked(&mut checked) {
            Ok(connection) => Ok(connection),
            Err(error) if is_corrupt_store(&error) => self.recover_corrupt(),
            Err(error) => Err(error),
        }
    }

    fn open_checked(&self, checked: &mut bool) -> Result<Connection, StoreError> {
        let connection = Connection::open(&*self.path)?;
        connection.busy_timeout(Duration::from_millis(2500))?;
        migrate(&connection)?;
        if !*checked {
            integrity_check(&connection)?;
            *checked = true;
        }
        Ok(connection)
    }

    fn recover_corrupt(&self) -> Result<Connection, StoreError> {
        let stamp = now_millis();
        let base = self.path.with_extension("corrupt");
        let backup = if base.exists() {
            self.path.with_extension(format!("corrupt-{stamp}"))
        } else {
            base
        };
        if self.path.exists() {
            fs::rename(&*self.path, &backup)?;
        }
        for suffix in ["-wal", "-shm"] {
            let sidecar = PathBuf::from(format!("{}{}", self.path.to_string_lossy(), suffix));
            if sidecar.exists() {
                let sidecar_backup =
                    PathBuf::from(format!("{}{}", backup.to_string_lossy(), suffix));
                fs::rename(sidecar, sidecar_backup)?;
            }
        }
        let connection = Connection::open(&*self.path)?;
        connection.busy_timeout(Duration::from_millis(2500))?;
        migrate(&connection)?;
        Ok(connection)
    }

    /// A Zotero grant expires with the process. Keep the basename for display
    /// only, and never supersede a local path (including a watched one).
    pub fn record_attachment(
        &self,
        doc_id: &str,
        name: &str,
        page_count: u32,
        title: &str,
    ) -> Result<PaperRecord, StoreError> {
        self.connection()?.execute(
            "INSERT INTO papers(doc_id,path,title,page_index,page_count,first_opened,last_opened,offline)
             VALUES(?1,?2,?3,0,?4,?5,?5,1)
             ON CONFLICT(doc_id) DO UPDATE SET page_count=excluded.page_count,last_opened=excluded.last_opened",
            params![doc_id,name,clean_title(title).unwrap_or_else(||filename_title(Path::new(name))),page_count,now_millis()])?;
        self.get(doc_id)?.ok_or(StoreError::Corrupt)
    }

    pub fn upsert_open(
        &self,
        doc_id: &str,
        path: &Path,
        page_count: u32,
        title: &str,
    ) -> Result<PaperRecord, StoreError> {
        let connection = self.connection()?;
        let transaction = connection.unchecked_transaction()?;
        let now = now_millis();
        let normalized_path = normalized_path(path);
        let title = clean_title(title).unwrap_or_else(|| filename_title(path));
        transaction.execute(
            "INSERT INTO papers(doc_id,path,title,user_title,page_index,page_count,first_opened,last_opened)
             VALUES(?1,?2,?3,NULL,0,?4,?5,?5)
             ON CONFLICT(doc_id) DO UPDATE SET
               managed=CASE WHEN papers.path=excluded.path THEN papers.managed ELSE 0 END,
               offline=0,path=excluded.path,
               page_count=excluded.page_count,
               last_opened=excluded.last_opened,
               title=CASE WHEN papers.user_title IS NULL THEN excluded.title ELSE papers.title END",
            params![doc_id, normalized_path, title, page_count, now],
        )?;
        transaction.commit()?;
        self.get(doc_id)?
            .ok_or_else(|| StoreError::Sql(rusqlite::Error::QueryReturnedNoRows))
    }

    pub fn set_auto_title(&self, doc_id: &str, title: &str) -> Result<(), StoreError> {
        let Some(title) = clean_title(title) else {
            return Ok(());
        };
        let connection = self.connection()?;
        connection.execute(
            "UPDATE papers SET title=?2 WHERE doc_id=?1 AND user_title IS NULL",
            params![doc_id, title],
        )?;
        Ok(())
    }

    pub fn set_title(&self, doc_id: &str, title: &str) -> Result<(), StoreError> {
        let title = clean_title(title).ok_or_else(|| {
            StoreError::Sql(rusqlite::Error::InvalidParameterName("title".into()))
        })?;
        let connection = self.connection()?;
        connection.execute(
            "UPDATE papers SET title=?2,user_title=?2,last_opened=?3 WHERE doc_id=?1",
            params![doc_id, title, now_millis()],
        )?;
        Ok(())
    }

    pub fn update_progress(&self, doc_id: &str, page_index: u32) -> Result<(), StoreError> {
        let connection = self.connection()?;
        connection.execute(
            "UPDATE papers SET page_index=MIN(?2,page_count-1),last_opened=?3 WHERE doc_id=?1",
            params![doc_id, page_index, now_millis()],
        )?;
        Ok(())
    }

    pub fn remove(&self, doc_id: &str) -> Result<(), StoreError> {
        let connection = self.connection()?;
        connection.execute("DELETE FROM papers WHERE doc_id=?1", params![doc_id])?;
        Ok(())
    }

    pub fn set_author(&self, doc_id: &str, author: &str) -> Result<(), StoreError> {
        let value = author.trim();
        if value.len() > 512 || value.chars().any(char::is_control) {
            return Err(StoreError::Sql(rusqlite::Error::InvalidParameterName(
                "author".into(),
            )));
        }
        let connection = self.connection()?;
        connection.execute(
            "UPDATE papers SET author=?2,author_custom=1 WHERE doc_id=?1",
            params![doc_id, value],
        )?;
        Ok(())
    }

    pub fn set_auto_author(&self, doc_id: &str, author: &str) -> Result<(), StoreError> {
        self.connection()?.execute(
            "UPDATE papers SET author=?2 WHERE doc_id=?1 AND author_custom=0 AND author<>?2",
            params![doc_id, author],
        )?;
        Ok(())
    }

    pub fn set_tags(&self, doc_id: &str, tags: &[String]) -> Result<(), StoreError> {
        let tags = tags.iter().map(|tag| tag.trim()).collect::<Vec<_>>();
        if tags.len() > 32
            || tags.iter().any(|tag| {
                tag.is_empty() || tag.chars().count() > 64 || tag.chars().any(char::is_control)
            })
        {
            return Err(StoreError::Sql(rusqlite::Error::InvalidParameterName(
                "tags".into(),
            )));
        }
        let connection = self.connection()?;
        let mut quote = connection.prepare("SELECT json_quote(?1)")?;
        let encoded = tags
            .iter()
            .map(|tag| quote.query_row([tag], |row| row.get::<_, String>(0)))
            .collect::<Result<Vec<_>, _>>()?;
        connection.execute(
            "UPDATE papers SET tags=?2 WHERE doc_id=?1",
            params![doc_id, format!("[{}]", encoded.join(","))],
        )?;
        Ok(())
    }

    pub fn watched_directories(&self) -> Result<Vec<WatchedDirectory>, StoreError> {
        let connection = self.connection()?;
        let mut statement =
            connection.prepare("SELECT id,path FROM watched_directories ORDER BY id")?;
        statement
            .query_map([], |row| {
                let path: String = row.get(1)?;
                Ok(WatchedDirectory {
                    id: row.get(0)?,
                    name: Path::new(&path)
                        .file_name()
                        .map(|value| value.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "文件夹".into()),
                })
            })?
            .collect::<Result<Vec<_>, _>>()
            .map_err(StoreError::from)
    }

    pub fn add_directory(&self, path: &Path) -> Result<WatchedDirectory, StoreError> {
        let _guard = self.scan_lock.lock().unwrap();
        if fs::symlink_metadata(path)?.file_type().is_symlink() {
            return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied).into());
        }
        let root = fs::canonicalize(path)?;
        let identity = import::root_identity(&root)?;
        let connection = self.connection()?;
        connection.execute(
            "INSERT INTO watched_directories(path,identity) VALUES(?1,?2)
             ON CONFLICT(path) DO UPDATE SET identity=excluded.identity",
            params![
                root.to_str()
                    .ok_or(std::io::Error::from(std::io::ErrorKind::InvalidInput))?,
                identity
            ],
        )?;
        connection
            .query_row(
                "SELECT id,path FROM watched_directories WHERE path=?1",
                [root.to_string_lossy().as_ref()],
                |row| {
                    let id: i64 = row.get(0)?;
                    let path: String = row.get(1)?;
                    Ok(WatchedDirectory {
                        id,
                        name: Path::new(&path)
                            .file_name()
                            .map(|v| v.to_string_lossy().into_owned())
                            .unwrap_or_else(|| "文件夹".into()),
                    })
                },
            )
            .map_err(StoreError::from)
    }

    pub fn remove_directory(&self, id: i64) -> Result<(), StoreError> {
        let _guard = self.scan_lock.lock().unwrap();
        let connection = self.connection()?;
        connection.execute("DELETE FROM watched_directories WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn save_reading_state(&self, doc_id: &str, state: &str) -> Result<(), StoreError> {
        let connection = self.connection()?;
        connection.execute(
            "UPDATE papers SET reading_state=?2 WHERE doc_id=?1",
            params![doc_id, state],
        )?;
        Ok(())
    }

    pub fn reading_state(&self, doc_id: &str) -> Result<Option<String>, StoreError> {
        let connection = self.connection()?;
        let raw: Option<String> = connection
            .query_row(
                "SELECT reading_state FROM papers WHERE doc_id=?1",
                [doc_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        Ok(raw)
    }

    pub fn scan_watched(&self) -> Result<LibraryChange, StoreError> {
        let _guard = self.scan_lock.lock().unwrap();
        self.scan_watched_once()
    }

    pub fn get(&self, doc_id: &str) -> Result<Option<PaperRecord>, StoreError> {
        let connection = self.connection()?;
        connection
            .query_row(
                &format!("{RECORDS} WHERE doc_id=?1"),
                params![doc_id],
                record_from_row,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list(&self) -> Result<Vec<PaperRecord>, StoreError> {
        self.list_once().or_else(|error| {
            if is_corrupt_store(&error) {
                self.recover_corrupt()?;
                self.list_once()
            } else {
                Err(error)
            }
        })
    }

    fn list_once(&self) -> Result<Vec<PaperRecord>, StoreError> {
        let connection = self.connection()?;
        let mut statement =
            connection.prepare(&format!("{RECORDS} ORDER BY last_opened DESC, doc_id ASC"))?;
        let records = statement
            .query_map([], record_from_row)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(records)
    }
}

// Tags cannot contain control characters, so the separator is unambiguous even
// for quotes, commas and backslashes decoded by SQLite's JSON parser.
const RECORDS: &str = "SELECT doc_id,path,title,user_title,page_index,page_count,first_opened,last_opened,author,
    (SELECT group_concat(value,char(31)) FROM json_each(CASE WHEN json_valid(tags) THEN tags ELSE '[]' END) WHERE type='text'),
    offline,body_excerpt FROM papers";

// Return identifier hints from the existing bounded first-page excerpt,
// never the full excerpt as library metadata.
fn identifiers(excerpt: &str) -> Vec<String> {
    let mut words = excerpt.split_whitespace().peekable();
    let mut result = vec![];
    while let Some(word) = words.next() {
        let word = word
            .trim_matches(['[', ']', ',', ';'])
            .trim_end_matches('.');
        let lower = word.to_ascii_lowercase();
        let hint = if matches!(lower.as_str(), "arxiv:" | "doi:") {
            let Some(next) = words.peek() else {
                continue;
            };
            if !next.starts_with(|c: char| c.is_ascii_digit()) {
                continue;
            }
            format!("{word}{}", next.trim_end_matches([',', ';', '.']))
        } else if (lower.starts_with("10.") && lower.contains('/'))
            || [
                "doi:10.",
                "arxiv:",
                "https://doi.org/",
                "http://doi.org/",
                "https://dx.doi.org/",
                "http://dx.doi.org/",
                "https://arxiv.org/",
                "http://arxiv.org/",
            ]
            .iter()
            .any(|prefix| lower.starts_with(prefix))
        {
            word.to_owned()
        } else {
            continue;
        };
        if hint.len() < 256 && !hint.contains("file:") && !hint.contains('\\') {
            result.push(hint);
        }
        if result.len() == 16 {
            break;
        }
    }
    result
}

fn record_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PaperRecord> {
    let path: String = row.get(1)?;
    let tags = row
        .get::<_, Option<String>>(9)?
        .into_iter()
        .flat_map(|raw| raw.split('\x1f').map(str::to_owned).collect::<Vec<_>>())
        .collect();
    Ok(PaperRecord {
        doc_id: row.get(0)?,
        file_name: Path::new(&path)
            .file_name()
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_else(|| "未命名.pdf".into()),
        title: row.get(2)?,
        has_custom_title: row.get::<_, Option<String>>(3)?.is_some(),
        page_index: row.get(4)?,
        page_count: row.get(5)?,
        first_opened: row.get(6)?,
        last_opened: row.get(7)?,
        path_exists: !row.get::<_, bool>(10)? && Path::new(&path).is_file(),
        path,
        author: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
        tags,
        identifiers: identifiers(&row.get::<_, Option<String>>(11)?.unwrap_or_default()),
        match_summary: None,
        match_source: None,
    })
}

fn migrate(connection: &Connection) -> rusqlite::Result<()> {
    connection.execute_batch("PRAGMA synchronous=NORMAL;")?;
    if connection.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))? >= 5 {
        return Ok(());
    }
    connection.execute_batch("PRAGMA journal_mode=WAL; BEGIN IMMEDIATE;
         CREATE TABLE IF NOT EXISTS papers(
           doc_id TEXT PRIMARY KEY,
           path TEXT NOT NULL,
           title TEXT NOT NULL,
           user_title TEXT,
           page_index INTEGER NOT NULL CHECK(page_index >= 0),
           page_count INTEGER NOT NULL CHECK(page_count > 0),
           first_opened INTEGER NOT NULL,
           last_opened INTEGER NOT NULL,
           author TEXT NOT NULL DEFAULT '',
           tags TEXT NOT NULL DEFAULT '[]',
           body_text TEXT,
           body_excerpt TEXT,
           reading_state TEXT
         );
         CREATE INDEX IF NOT EXISTS papers_recent ON papers(last_opened DESC, doc_id ASC);
         CREATE TABLE IF NOT EXISTS watched_directories(id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE);",
    )?;
    for (table, field, definition) in [
        ("papers", "author", "TEXT NOT NULL DEFAULT ''"),
        ("papers", "tags", "TEXT NOT NULL DEFAULT '[]'"),
        ("papers", "body_text", "TEXT"),
        ("papers", "body_excerpt", "TEXT"),
        ("papers", "reading_state", "TEXT"),
        ("papers", "managed", "INTEGER NOT NULL DEFAULT 0"),
        ("papers", "offline", "INTEGER NOT NULL DEFAULT 0"),
        ("papers", "author_custom", "INTEGER NOT NULL DEFAULT 0"),
        ("watched_directories", "identity", "TEXT"),
    ] {
        if !connection.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",
            [table, field],
            |row| row.get::<_, bool>(0),
        )? {
            connection.execute(
                &format!("ALTER TABLE {table} ADD COLUMN {field} {definition}"),
                [],
            )?;
            if field == "author_custom" {
                connection.execute("UPDATE papers SET author_custom=1 WHERE author<>''", [])?;
            }
        }
    }
    // Legacy registrations have no inode. Only bind an unchanged canonical
    // directory, never follow a redirected path during migration.
    let roots = connection
        .prepare("SELECT path FROM watched_directories WHERE identity IS NULL")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for root in roots {
        if let Ok(identity) = import::root_identity(Path::new(&root)) {
            connection.execute(
                "UPDATE watched_directories SET identity=?1 WHERE path=?2",
                params![identity, root],
            )?;
        }
    }
    connection.execute_batch(
        "CREATE TABLE IF NOT EXISTS watched_files(
        path TEXT PRIMARY KEY, size INTEGER NOT NULL, mtime_ns INTEGER NOT NULL, doc_id TEXT
    );
    UPDATE papers SET body_text=NULL,body_excerpt=NULL WHERE body_text IS NOT NULL OR body_excerpt IS NOT NULL;
    PRAGMA user_version=5; COMMIT;",
    )
}

fn integrity_check(connection: &Connection) -> Result<(), StoreError> {
    let result: String = connection.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    if result.eq_ignore_ascii_case("ok") {
        Ok(())
    } else {
        Err(StoreError::Corrupt)
    }
}

fn is_corrupt(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(code, _)
            if matches!(code.code, rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase)
    )
}

fn is_corrupt_store(error: &StoreError) -> bool {
    matches!(error, StoreError::Corrupt)
        || matches!(error, StoreError::Sql(error) if is_corrupt(error))
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

fn normalized_path(path: &Path) -> String {
    fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

pub fn filename_title(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "未命名论文".into());
    let without_extension = name
        .strip_suffix(".pdf")
        .or_else(|| name.strip_suffix(".PDF"))
        .unwrap_or(&name);
    clean_title(&without_extension.replace(['_', '-'], " ")).unwrap_or_else(|| "未命名论文".into())
}

// Binary image streams can dominate the file. Locate ASCII delimiters before
// decoding the selected field so an invalid byte in a scan never expands the
// entire snapshot into a lossy UTF-8 allocation.
fn after<'a, const N: usize>(bytes: &'a [u8], token: &[u8; N]) -> Option<&'a [u8]> {
    let at = bytes.windows(token.len()).position(|s| s == token)?;
    Some(&bytes[at + token.len()..])
}

fn metadata_value(bytes: &[u8]) -> Option<String> {
    let mut input = bytes;
    while let Some(&b) = input.first() {
        if b.is_ascii_whitespace() || b == 11 {
            input = &input[1..];
        } else if !b.is_ascii() {
            let s = String::from_utf8_lossy(&input[..input.len().min(4)]);
            let ch = s.chars().next()?;
            if !ch.is_whitespace() {
                return None;
            }
            input = &input[ch.len_utf8()..];
        } else {
            break;
        }
    }
    if let Some(hex) = input.strip_prefix(b"<") {
        let end = hex.iter().position(|&b| b == b'>')?;
        return parse_hex_string(&String::from_utf8_lossy(&hex[..=end]));
    }
    let literal = input.strip_prefix(b"(")?;
    let mut depth = 0;
    let mut escaped = false;
    for (i, &b) in literal.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match b {
            b'\\' => escaped = true,
            b'(' => depth += 1,
            b')' if depth == 0 => {
                return parse_literal_string(&String::from_utf8_lossy(&input[..i + 2]));
            }
            b')' => depth -= 1,
            _ => {}
        }
    }
    None
}

pub fn extract_metadata_title(bytes: &[u8]) -> Option<String> {
    let xmp = after(bytes, b"<dc:title").and_then(|title| {
        let body = after(after(title, b"<rdf:li")?, b">")?;
        let close = b"</rdf:li>";
        let end = body.windows(close.len()).position(|s| s == close)?;
        clean_title(&String::from_utf8_lossy(&body[..end]))
    });
    if xmp.is_some() {
        return xmp;
    }
    let mut rest = bytes;
    while let Some(tail) = after(rest, b"/Title") {
        if let Some(value) = metadata_value(tail).and_then(|v| clean_title(&v)) {
            return Some(value);
        }
        rest = tail;
    }
    None
}

pub fn extract_metadata_author(bytes: &[u8]) -> Option<String> {
    let key = b"/Author";
    let mut rest = after(bytes, key)?;
    let value = loop {
        let end = rest
            .windows(key.len())
            .position(|s| s == key)
            .unwrap_or(rest.len());
        if let Some(value) = metadata_value(&rest[..end]) {
            break value;
        }
        rest = rest.get(end + key.len()..)?;
    };
    let value = value
        .chars()
        .filter(|character| !character.is_control())
        .collect::<String>();
    let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
    (!value.is_empty() && value.len() <= 512).then_some(value)
}

fn parse_literal_string(input: &str) -> Option<String> {
    let mut output = String::new();
    let mut escaped = false;
    let mut depth = 0_u32;
    for character in input.chars() {
        if escaped {
            output.push(match character {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                other => other,
            });
            escaped = false;
            continue;
        }
        match character {
            '\\' => escaped = true,
            '(' => {
                depth += 1;
                if depth > 1 {
                    output.push(character);
                }
            }
            ')' if depth == 1 => return Some(output),
            ')' => {
                depth = depth.saturating_sub(1);
                output.push(character);
            }
            other if depth >= 1 => output.push(other),
            _ => {}
        }
    }
    None
}

fn parse_hex_string(input: &str) -> Option<String> {
    let end = input.find('>')?;
    let digits = input[..end]
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect::<String>();
    let mut bytes = Vec::with_capacity(digits.len().div_ceil(2));
    let mut chars = digits.chars();
    while let Some(high) = chars.next() {
        let low = chars.next().unwrap_or('0');
        let value = high.to_digit(16)? * 16 + low.to_digit(16)?;
        bytes.push(value as u8);
    }
    if bytes.starts_with(&[0xfe, 0xff]) && bytes.len() % 2 == 0 {
        let (pairs, _) = bytes[2..].as_chunks::<2>();
        let units = pairs
            .iter()
            .map(|pair| u16::from_be_bytes(*pair))
            .collect::<Vec<_>>();
        return String::from_utf16(&units).ok();
    }
    if bytes.starts_with(&[0xff, 0xfe]) && bytes.len() % 2 == 0 {
        let (pairs, _) = bytes[2..].as_chunks::<2>();
        let units = pairs
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect::<Vec<_>>();
        return String::from_utf16(&units).ok();
    }
    String::from_utf8(bytes).ok()
}

fn line_text(page: &PageText, range: &std::ops::Range<u32>) -> String {
    let offsets = page
        .source
        .iter()
        .enumerate()
        .filter_map(|(offset, glyph)| range.contains(glyph.as_ref()?).then_some(offset))
        .collect::<Vec<_>>();
    if let (Some(&first), Some(&last)) = (offsets.first(), offsets.last()) {
        return page
            .text
            .chars()
            .skip(first)
            .take(last - first + 1)
            .collect();
    }
    page.glyphs[range.start as usize..range.end as usize]
        .iter()
        .map(|glyph| glyph.ch)
        .collect()
}

pub fn extract_title(page: &PageText, metadata: Option<&str>, fallback: &str) -> String {
    let lines = page
        .lines
        .iter()
        .filter(|line| line.role == Role::Body)
        .filter_map(|line| {
            let glyphs = &page.glyphs[line.glyphs.start as usize..line.glyphs.end as usize];
            let text = line_text(page, &line.glyphs);
            let text = clean_title(&text)?;
            let em = glyphs.iter().map(|glyph| glyph.em).sum::<f64>() / glyphs.len() as f64;
            let top = glyphs.iter().map(|glyph| glyph.bbox[1]).fold(1.0, f64::min);
            let bottom = glyphs.iter().map(|glyph| glyph.bbox[3]).fold(0.0, f64::max);
            Some((text, em, top, bottom))
        })
        .collect::<Vec<_>>();
    let body_em = median(lines.iter().map(|line| line.1).collect());
    let mut best: Option<(f64, String)> = None;
    for start in 0..lines.len() {
        let first = &lines[start];
        if first.0.chars().count() < 8 || first.2 > 0.48 || is_noise(&first.0) {
            continue;
        }
        let mut end = start + 1;
        while end < lines.len() && end - start < 4 {
            let previous = &lines[end - 1];
            let next = &lines[end];
            let close = next.2 - previous.3 <= 0.08;
            let same_style =
                next.1 >= first.1 * 0.85 && next.1 <= first.1 * 1.35 && next.1 >= body_em * 0.8;
            if !close || !same_style || is_noise(&next.0) {
                break;
            }
            end += 1;
        }
        let group = lines[start..end]
            .iter()
            .map(|line| line.0.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        if !is_usable_title(&group) {
            continue;
        }
        let size = lines[start..end].iter().map(|line| line.1).sum::<f64>() / (end - start) as f64;
        let score = size / body_em.max(1.) * (1.4 - first.2).max(0.1) + (end - start) as f64 * 0.02;
        if best.as_ref().is_none_or(|current| score > current.0) {
            best = Some((score, group));
        }
    }
    best.map(|(_, title)| title)
        .or_else(|| metadata.and_then(clean_title))
        .filter(|title| is_usable_title(title))
        .unwrap_or_else(|| clean_title(fallback).unwrap_or_else(|| "未命名论文".into()))
}

fn median(mut values: Vec<f64>) -> f64 {
    if values.is_empty() {
        return 1.0;
    }
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

fn is_noise(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.contains("arxiv")
        || lower.contains("copyright")
        || lower.contains("proceedings")
        || lower.contains("submitted")
        || lower.contains("doi:")
        || lower.starts_with("abstract")
}

fn is_usable_title(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    !value.is_empty()
        && value.chars().count() >= 3
        && value.chars().count() <= 512
        && !lower.contains("untitled")
        && !lower.starts_with("microsoft word -")
        && !lower.ends_with(".tex")
        && !lower.ends_with(".pdf")
        && !value
            .chars()
            .all(|character| character.is_ascii_digit() || character.is_whitespace())
        && !is_noise(value)
}

fn clean_title(value: &str) -> Option<String> {
    let value = value
        .chars()
        .filter(|character| !character.is_control())
        .collect::<String>();
    let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
    is_usable_title(&value).then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdfx_paper::{Glyph, Line};
    use std::{fs, path::PathBuf};

    fn page(lines: &[(&str, f64, f64)]) -> PageText {
        let mut glyphs = Vec::new();
        let mut ranges = Vec::new();
        for (text, em, top) in lines {
            let start = glyphs.len() as u32;
            for (index, character) in text.chars().enumerate() {
                let x = index as f64 / 100.;
                glyphs.push(Glyph {
                    raw: glyphs.len() as u32,
                    ch: character,
                    bbox: [x, *top, x + 0.01, *top + *em / 100.],
                    turn: 0,
                    baseline: *top,
                    em: *em,
                });
            }
            ranges.push(Line {
                overlaps_graphic: false,
                role: Role::Body,
                glyphs: start..glyphs.len() as u32,
            });
        }
        PageText {
            diagnostic: Default::default(),
            page_index: 0,
            glyphs,
            lines: ranges,
            text: String::new(),
            source: Vec::new(),
        }
    }

    fn temp_db(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "pdfx-library-{name}-{}-{}.sqlite",
            std::process::id(),
            now_millis()
        ))
    }

    #[test]
    fn numeric_heading_after_review_label() {
        let title = "2025 Research on Model Accuracy";
        assert_eq!(review_title(title, None), title);
        for gap in [3.773, 17.035] {
            assert_eq!(review_title(title, Some((gap, 8., "026"))), title);
            // A number in the heading type or outside the sequence belongs to the title.
            for (em, suffix) in [(15., "026"), (8., "125")] {
                let actual = review_title(title, Some((gap, em, suffix)));
                assert_eq!(actual.strip_prefix(title).unwrap().trim(), suffix);
            }
        }
        // Optional cross-crate check against the actual cold and warm PDFium pages.
        if let Some(dir) = std::env::var_os("PDFX_GUTTER_DIR") {
            for name in ["tight0", "tight1", "wide0", "wide1"] {
                let data = fs::read(PathBuf::from(&dir).join(format!("{name}.bin"))).unwrap();
                let page: PageText = pdfx_paper::decode(&data).unwrap();
                let actual = extract_title(&page, None, "fallback");
                println!("{name} title={actual:?}");
                assert_eq!(actual, title);
            }
        }
    }

    fn review_title(title: &str, gutter: Option<(f64, f64, &str)>) -> String {
        let mut glyphs = Vec::new();
        for i in 1..=25 {
            let y = 32. + f64::from(i) * 14.;
            let mut draw = |x: f64, em: f64, text: &str| {
                let step = match gutter {
                    Some((gap, ..)) if text == title => {
                        (293. - gap - x - 0.5 * em) / (text.len() - 1) as f64
                    }
                    _ => em * 0.55,
                };
                for (j, ch) in text.chars().enumerate() {
                    let left = x + j as f64 * step;
                    glyphs.push(Glyph {
                        raw: glyphs.len() as u32,
                        ch,
                        turn: 0,
                        baseline: y,
                        em,
                        bbox: [
                            left / 612.,
                            (y - em) / 792.,
                            (left + 0.5 * em) / 612.,
                            y / 792.,
                        ],
                    });
                }
            };
            draw(50., 8., &format!("{i:03}"));
            if i == 1 {
                draw(78., 15., title);
            } else {
                draw(78., 11., "42 subjects completed the study.");
            }
            if let Some((_, em, suffix)) = gutter {
                if i == 1 {
                    draw(293., em, suffix);
                } else {
                    draw(293., 8., &format!("{:03}", i + 25));
                }
                // Leave room for the wider, title-sized suffix in the negative control.
                let body = if i == 1 && em == 15. { 345. } else { 322. };
                draw(body, 11., "We measured model performance.");
            }
        }
        let page = pdfx_paper::Layout::new(0, glyphs, [612., 792.])
            .finish(&pdfx_paper::Context::default());
        extract_title(&page, None, "fallback")
    }

    #[test]
    fn review_numbers_cannot_become_title_or_search_text() {
        let mut page = page(&[
            ("001", 28., 0.04),
            ("A readable title for testing", 18., 0.10),
            ("Body text.", 10., 0.60),
        ]);
        page.lines[0].role = Role::MarginArtifact;
        assert_eq!(
            extract_title(&page, None, "fallback"),
            "A readable title for testing"
        );
    }

    #[test]
    fn binary_metadata_keeps_xmp_precedence_and_nested_fields() {
        let mut bytes = vec![0xff; 1 << 20];
        bytes.extend_from_slice(b"/Title (Fallback) /Author 12 0 R /Author (A \\(B\\) C) <dc:title><rdf:li>Better Paper Title</rdf:li>");
        bytes.extend_from_slice(&[0xfe; 1024]);
        assert_eq!(
            extract_metadata_title(&bytes).as_deref(),
            Some("Better Paper Title")
        );
        assert_eq!(extract_metadata_author(&bytes).as_deref(), Some("A (B) C"));
        assert_eq!(extract_metadata_title(b"/Title (unfinished"), None);
        assert_eq!(
            extract_metadata_author("/Author　<4142>".as_bytes()).as_deref(),
            Some("AB")
        );
    }

    #[test]
    fn extracts_multiline_title_and_rejects_junk_metadata() {
        let title = extract_title(
            &page(&[
                ("A Deterministic", 20., 0.08),
                ("Paper Title", 20., 0.12),
                ("Authors", 10., 0.28),
            ]),
            Some("Untitled"),
            "fallback.pdf",
        );
        assert_eq!(title, "A Deterministic Paper Title");
        assert_eq!(
            extract_metadata_title(b"/Title (Microsoft Word - draft.tex)"),
            None
        );
        assert_eq!(
            extract_metadata_title(b"/Title (A Valid Paper Title)"),
            Some("A Valid Paper Title".into())
        );
        assert_eq!(
            extract_metadata_title(b"/Title (A \\(nested\\) title)"),
            Some("A (nested) title".into())
        );
        assert_eq!(
            extract_metadata_title(b"/Title (Outer (Inner) Title)"),
            Some("Outer (Inner) Title".into())
        );
        assert_eq!(
            extract_metadata_title(b"<dc:title><rdf:li>Useful Metadata</rdf:li>"),
            Some("Useful Metadata".into())
        );
        assert_eq!(
            extract_metadata_title(b"/Title <FEFF0055006E00690063006F00640065>"),
            Some("Unicode".into())
        );
    }

    #[test]
    fn preserves_layout_spaces_when_extracting_glyph_title() {
        let raw = "Atlas:AutoregressiveViewSynthesisfromReconstructiontoGeneration";
        let rendered = "Atlas: Autoregressive View Synthesis from Reconstruction to Generation";
        let mut title = page(&[(raw, 20., 0.08)]);
        title.text = rendered.into();
        let mut next = 0_u32;
        title.source = title
            .text
            .chars()
            .map(|character| {
                if character.is_whitespace() {
                    None
                } else {
                    let index = next;
                    next += 1;
                    Some(index)
                }
            })
            .collect();

        assert_eq!(extract_title(&title, None, "fallback.pdf"), rendered);
    }

    #[test]
    fn persists_progress_custom_title_and_moved_path_without_touching_pdf() {
        let db = temp_db("records");
        let pdf = db.with_extension("pdf");
        fs::write(&pdf, b"%PDF-test").unwrap();
        let before = fs::read(&pdf).unwrap();
        let library = PaperLibrary::new(db.clone());
        let doc_id = format!("sha256:{}", "a".repeat(64));
        let first = library.upsert_open(&doc_id, &pdf, 12, "Fallback").unwrap();
        assert_eq!(first.page_index, 0);
        library.update_progress(&doc_id, 4).unwrap();
        library.set_title(&doc_id, "Manual title").unwrap();
        let moved = pdf.with_file_name("moved-paper.pdf");
        fs::rename(&pdf, &moved).unwrap();
        let record = library
            .upsert_open(&doc_id, &moved, 12, "Auto title")
            .unwrap();
        assert_eq!(record.title, "Manual title");
        assert_eq!(record.page_index, 4);
        assert_eq!(record.path, normalized_path(&moved));
        assert_eq!(fs::read(&moved).unwrap(), before);
        library.remove(&doc_id).unwrap();
        assert!(moved.exists());
        assert!(library.list().unwrap().is_empty());
        let _ = fs::remove_file(moved);
        let _ = fs::remove_file(&db);
        let _ = fs::remove_file(db.with_extension("sqlite-wal"));
        let _ = fs::remove_file(db.with_extension("sqlite-shm"));
    }

    #[test]
    fn tab_progress_and_late_writes_are_isolated_by_digest() {
        let db = temp_db("tabs");
        let library = PaperLibrary::new(db.clone());
        let a = format!("sha256:{}", "a".repeat(64));
        let b = format!("sha256:{}", "b".repeat(64));
        for (id, suffix) in [(&a, "first.pdf"), (&b, "second.pdf")] {
            library
                .upsert_open(id, &db.with_extension(suffix), 12, "Paper")
                .unwrap();
        }
        library.update_progress(&a, 8).unwrap();
        library.update_progress(&b, 3).unwrap();
        library.set_title(&b, "Second paper").unwrap();
        assert_eq!(library.get(&a).unwrap().unwrap().page_index, 8);
        library.remove(&a).unwrap();
        library.update_progress(&a, 10).unwrap();
        library.set_auto_title(&a, "Delayed title").unwrap();
        assert!(library.get(&a).unwrap().is_none());
        let remaining = library.list().unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].doc_id, b);
        assert_eq!(remaining[0].title, "Second paper");
        assert_eq!(remaining[0].page_index, 3);
        let _ = fs::remove_file(db);
    }

    #[test]
    fn recovers_a_corrupt_catalog_without_deleting_the_pdf() {
        let db = temp_db("corrupt");
        fs::write(&db, b"not sqlite").unwrap();
        let library = PaperLibrary::new(db.clone());
        assert!(library.list().unwrap().is_empty());
        assert!(db.exists());
        let _ = fs::remove_file(&db);
        for entry in fs::read_dir(std::env::temp_dir()).unwrap().flatten() {
            if entry
                .file_name()
                .to_string_lossy()
                .starts_with("pdfx-library-corrupt-")
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    #[test]
    fn recovers_a_corrupt_data_page_during_list() {
        let db = temp_db("data-page-corrupt");
        let library = PaperLibrary::new(db.clone());
        let doc_id = format!("sha256:{}", "c".repeat(64));
        library
            .upsert_open(&doc_id, Path::new("/tmp/data-page.pdf"), 2, "Data page")
            .unwrap();

        {
            let connection = Connection::open(&db).unwrap();
            connection
                .execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode=DELETE;")
                .unwrap();
        }
        let mut bytes = fs::read(&db).unwrap();
        assert!(bytes.len() >= 8192);
        bytes[4096 + 8] = 0;
        bytes[4096 + 9] = 0;
        fs::write(&db, bytes).unwrap();

        assert!(library.list().unwrap().is_empty());
        assert!(db.with_extension("corrupt").exists());

        let _ = fs::remove_file(&db);
        let _ = fs::remove_file(db.with_extension("corrupt"));
        let _ = fs::remove_file(db.with_extension("sqlite-wal"));
        let _ = fs::remove_file(db.with_extension("sqlite-shm"));
    }

    #[test]
    fn imports_watched_pdfs_by_full_sha_and_syncs_move_delete_without_writing_source() {
        let root = std::env::temp_dir().join(format!("pdfx-library-watch-{}", now_millis()));
        fs::create_dir_all(root.join("nested")).unwrap();
        let pdf = root.join("nested/original.pdf");
        fs::write(&pdf, b"%PDF-1.7 immutable test").unwrap();
        let before = fs::read(&pdf).unwrap();
        let db = root.join("catalog.sqlite");
        let library = PaperLibrary::new(db);
        library.add_directory(&root).unwrap();
        let first = library.scan_watched().unwrap();
        assert_eq!(first.added.len(), 1);
        let id = library.list().unwrap()[0].doc_id.clone();
        assert_eq!(id, format!("sha256:{}", import::sha256(&before)));
        let moved = root.join("renamed.pdf");
        fs::rename(&pdf, &moved).unwrap();
        let second = library.scan_watched().unwrap();
        assert_eq!(second.changed, vec![id.clone()]);
        assert_eq!(library.get(&id).unwrap().unwrap().file_name, "renamed.pdf");
        fs::remove_file(&moved).unwrap();
        let third = library.scan_watched().unwrap();
        assert_eq!(third.removed, vec![id]);
        assert!(!moved.exists());
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape_from_watched_root() {
        let root = std::env::temp_dir().join(format!("pdfx-library-symlink-{}", now_millis()));
        let outside = root.with_file_name(format!("pdfx-library-outside-{}", now_millis()));
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let outside_pdf = outside.join("secret.pdf");
        fs::write(&outside_pdf, b"%PDF-1.7 secret").unwrap();
        std::os::unix::fs::symlink(&outside_pdf, root.join("escape.pdf")).unwrap();
        let library = PaperLibrary::new(root.join("catalog.sqlite"));
        library.add_directory(&root).unwrap();
        assert!(library.scan_watched().unwrap().added.is_empty());
        let _ = fs::remove_dir_all(root);
        let _ = fs::remove_dir_all(outside);
    }
}
