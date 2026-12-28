//! Deterministic, read-only local PDF directory importing.

use super::{LibraryChange, PaperLibrary, StoreError, filename_title, normalized_path, now_millis};
use rusqlite::params;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

pub const MAX_DEPTH: usize = 8;
pub const MAX_FILES: usize = 10_000;
pub const MAX_PDF_BYTES: u64 = 256 * 1024 * 1024;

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

fn walk(
    root: &Path,
    current: &Path,
    depth: usize,
    out: &mut Vec<PathBuf>,
) -> Result<(), StoreError> {
    if depth > MAX_DEPTH {
        return Ok(());
    }
    let mut entries = fs::read_dir(current)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.file_type().is_symlink() {
            let target = fs::canonicalize(&path)?;
            if !target.starts_with(root) {
                continue;
            }
            if target.is_dir() {
                walk(root, &target, depth + 1, out)?;
            } else if target.is_file() && is_pdf(&target) {
                out.push(target);
            }
        } else if metadata.is_dir() {
            walk(root, &path, depth + 1, out)?;
        } else if metadata.is_file() && is_pdf(&path) {
            let canonical = fs::canonicalize(&path)?;
            if canonical.starts_with(root) {
                out.push(canonical);
            }
        }
        if out.len() > MAX_FILES {
            return Err(StoreError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "directory file limit",
            )));
        }
    }
    Ok(())
}

fn modified(metadata: &fs::Metadata) -> i64 {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|value| value.as_millis() as i64)
        .unwrap_or(0)
}

impl PaperLibrary {
    pub fn import_pdf(&self, path: &Path) -> Result<ImportedPdf, StoreError> {
        let path = fs::canonicalize(path)?;
        let metadata = fs::metadata(&path)?;
        if !metadata.is_file() || !is_pdf(&path) || metadata.len() > MAX_PDF_BYTES {
            return Err(StoreError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "PDF limit",
            )));
        }
        let bytes = fs::read(&path)?;
        if bytes.len() as u64 > MAX_PDF_BYTES {
            return Err(StoreError::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "PDF limit",
            )));
        }
        let doc_id = format!("sha256:{}", sha256(&bytes));
        let connection = self.connection()?;
        let tx = connection.unchecked_transaction()?;
        let title = filename_title(&path);
        tx.execute(
            "INSERT INTO papers(doc_id,path,title,user_title,page_index,page_count,first_opened,last_opened,author,tags) VALUES(?1,?2,?3,NULL,0,1,?4,?4,'','[]') ON CONFLICT(doc_id) DO UPDATE SET path=excluded.path",
            params![doc_id, normalized_path(&path), title, now_millis()],
        )?;
        tx.commit()?;
        Ok(ImportedPdf {
            doc_id,
            path,
            size: metadata.len(),
            modified: modified(&metadata),
        })
    }

    pub(super) fn scan_watched_once(&self) -> Result<LibraryChange, StoreError> {
        let connection = self.connection()?;
        let mut roots = connection
            .prepare("SELECT path FROM watched_directories ORDER BY id")?
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        roots.sort();
        let mut found = BTreeMap::<String, PathBuf>::new();
        for root in roots {
            let root = PathBuf::from(root);
            if !root.is_dir() {
                continue;
            }
            let canonical = fs::canonicalize(root)?;
            let mut paths = Vec::new();
            walk(&canonical, &canonical, 0, &mut paths)?;
            paths.sort();
            for path in paths {
                let bytes = fs::read(&path)?;
                if bytes.len() as u64 > MAX_PDF_BYTES {
                    continue;
                }
                let id = format!("sha256:{}", sha256(&bytes));
                found.entry(id).or_insert(path);
            }
        }
        let existing = connection
            .prepare("SELECT doc_id,path FROM papers WHERE managed=1")?
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let mut added = Vec::new();
        let mut changed = Vec::new();
        for (doc_id, path) in &found {
            let normalized = normalized_path(path);
            let title = filename_title(path);
            let now = now_millis();
            let count = connection.execute("INSERT INTO papers(doc_id,path,title,user_title,page_index,page_count,first_opened,last_opened,author,tags,managed) VALUES(?1,?2,?3,NULL,0,1,?4,?4,'','[]',1) ON CONFLICT(doc_id) DO UPDATE SET path=excluded.path,managed=1", params![doc_id, normalized, title, now])?;
            if !existing.contains_key(doc_id) {
                added.push(doc_id.clone());
            } else if existing.get(doc_id).is_some_and(|old| old != &normalized) {
                changed.push(doc_id.clone());
            }
            let _ = count;
        }
        let keep = found.keys().collect::<BTreeSet<_>>();
        let removed = existing
            .keys()
            .filter(|id| !keep.contains(id))
            .cloned()
            .collect::<Vec<_>>();
        for id in &removed {
            connection.execute("DELETE FROM papers WHERE doc_id=?1 AND managed=1", [id])?;
        }
        Ok(LibraryChange {
            added,
            changed,
            removed,
        })
    }
}
