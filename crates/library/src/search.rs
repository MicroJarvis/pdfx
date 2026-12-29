//! The app-private PDFium cache is a source for a bounded, durable search copy.
//! Only a short window around a match crosses IPC.
use super::{PaperLibrary, PaperRecord, RECORDS, StoreError, record_from_row};
use rusqlite::{Connection, OpenFlags, params};
use std::path::Path;

const MAX_TEXT_BYTES: usize = 4 * 1024 * 1024;

fn append(text: &mut String, page: &str) {
    let room = MAX_TEXT_BYTES - text.len();
    text.push_str(&page[..page.floor_char_boundary(room.min(page.len()))]);
}

impl PaperLibrary {
    pub fn set_index_text(&self, doc_id: &str, text: &str) -> Result<(), StoreError> {
        let text = &text[..text.floor_char_boundary(text.len().min(MAX_TEXT_BYTES))];
        let excerpt = text.chars().take(512).collect::<String>();
        self.connection()?.execute(
            "UPDATE papers SET body_text=?2,body_excerpt=?3 WHERE doc_id=?1 AND body_text IS NOT ?2",
            params![doc_id,text,excerpt],
        )?;
        Ok(())
    }

    /// Called after the supervisor has published its complete authorized job.
    /// Match the worker cache revision exactly. Never mix snapshots or versions.
    pub fn backfill_text(
        &self,
        cache: &Path,
        doc_id: &str,
        count: usize,
    ) -> Result<(), StoreError> {
        let db = Connection::open_with_flags(
            cache,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        let key = format!("{doc_id}/{}/{count}", pdfx_paper::TEXT_CACHE_VERSION);
        let mut statement = db.prepare(
            "SELECT page_index,logical_text FROM text_page
            WHERE cache_key=?1 AND geometry_version='visual-normalized-v1' ORDER BY page_index",
        )?;
        let mut rows = statement.query([key])?;
        let mut text = String::new();
        for index in 0..count {
            let Some(row) = rows.next()? else {
                return Ok(());
            };
            if row.get::<_, usize>(0)? != index {
                return Ok(());
            }
            if index > 0 {
                append(&mut text, "\n");
            }
            append(
                &mut text,
                row.get_ref(1)?
                    .as_str()
                    .map_err(|_| rusqlite::Error::InvalidQuery)?,
            );
            // A page can end just short of the cap at a UTF-8 boundary.
            if text.len() + 4 >= MAX_TEXT_BYTES {
                break;
            }
        }
        self.set_index_text(doc_id, &text)
    }

    pub fn search(&self, query: &str) -> Result<Vec<PaperRecord>, StoreError> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return self.list();
        }
        let db = self.connection()?;
        let mut body = db.prepare("SELECT body_text FROM papers WHERE doc_id=?1")?;
        let mut result = Vec::new();
        let mut records = db.prepare(&format!("{RECORDS} ORDER BY last_opened DESC,doc_id ASC"))?;
        for record in records.query_map([], record_from_row)? {
            let mut record = record?;
            let year = record
                .published_year
                .map(|v| v.to_string())
                .unwrap_or_default();
            let fields = [
                ("title", &record.title),
                ("filename", &record.file_name),
                ("author", &record.author),
                ("venue", &record.venue),
                ("year", &year),
            ];
            let hit = fields
                .into_iter()
                .chain(record.identifiers.iter().map(|id| ("identifier", id)))
                .chain(record.tags.iter().map(|tag| ("tag", tag)))
                .find(|(_, value)| value.to_lowercase().contains(&needle));
            if let Some((source, value)) = hit {
                record.match_summary = Some(value.clone());
                record.match_source = Some(source.into());
            } else {
                let text: Option<String> = body.query_row([&record.doc_id], |row| row.get(0))?;
                let Some(summary) = text.and_then(|text| snippet(&text, &needle)) else {
                    continue;
                };
                record.match_summary = Some(summary);
                record.match_source = Some("body".into());
            }
            result.push(record);
        }
        Ok(result)
    }
}

fn snippet(text: &str, needle: &str) -> Option<String> {
    let folded = text.to_lowercase();
    let offset = folded.find(needle)?;
    // Redact before clipping. A path prefix may fall outside the excerpt.
    if !super::metadata::safe(text) {
        return Some("正文匹配（已隐藏路径）".into());
    }
    // Lowercasing can change byte lengths. Map the folded offset back to the
    // original characters before slicing, preserving the displayed spelling.
    let mut bytes = 0;
    let position = text
        .chars()
        .take_while(|c| {
            bytes += c.to_lowercase().map(char::len_utf8).sum::<usize>();
            bytes <= offset
        })
        .count();
    Some(
        text.chars()
            .skip(position.saturating_sub(48))
            .take(160)
            .collect(),
    )
}
