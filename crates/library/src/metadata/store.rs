use super::{Metadata, safe, year};
use crate::{PaperLibrary, StoreError};
use rusqlite::{Connection, params};

/// Absence preserves the current source. An explicit empty value pins a blank.
#[derive(Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MetadataEdit {
    pub title: Option<String>,
    pub author: Option<String>,
    pub venue: Option<String>,
    pub published_year: Option<String>,
    pub tags: Option<Vec<String>>,
}

fn invalid() -> StoreError {
    StoreError::Sql(rusqlite::Error::InvalidParameterName("metadata".into()))
}

fn valid(value: &str, limit: usize) -> bool {
    value.chars().count() <= limit && !value.chars().any(char::is_control) && safe(value)
}

impl Metadata {
    pub(crate) fn apply(
        &self,
        db: &Connection,
        id: &str,
        complete: bool,
    ) -> Result<(), StoreError> {
        db.execute("UPDATE papers SET
         author=CASE WHEN NOT author_custom AND ?2 IS NOT NULL AND author_rank<=?3 THEN ?2 ELSE author END,
         author_rank=CASE WHEN ?2 IS NOT NULL THEN max(author_rank,?3) ELSE author_rank END,
         venue=CASE WHEN NOT venue_custom AND ?4 IS NOT NULL AND venue_rank<=?5 THEN ?4 ELSE venue END,
         venue_rank=CASE WHEN ?4 IS NOT NULL THEN max(venue_rank,?5) ELSE venue_rank END,
         published_year=CASE WHEN NOT year_custom AND ?6 IS NOT NULL AND year_rank<=?7 THEN ?6 ELSE published_year END,
         year_rank=CASE WHEN ?6 IS NOT NULL THEN max(year_rank,?7) ELSE year_rank END,
         metadata_done=max(metadata_done,?8)
         WHERE doc_id=?1",
         params![id,self.author,self.author_rank,self.venue,self.venue_rank,self.published_year,self.year_rank,complete])?;
        Ok(())
    }
}
impl PaperLibrary {
    pub fn apply_metadata(
        &self,
        id: &str,
        data: &Metadata,
        complete: bool,
    ) -> Result<(), StoreError> {
        data.apply(&self.connection()?, id, complete)
    }

    pub fn pending_metadata(&self) -> Result<Vec<String>, StoreError> {
        let db = self.connection()?;
        let mut stmt=db.prepare("SELECT doc_id FROM papers WHERE metadata_done=0 AND offline=0 ORDER BY last_opened DESC")?;
        Ok(stmt
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?)
    }

    pub fn edit_metadata(&self, id: &str, edit: MetadataEdit) -> Result<(), StoreError> {
        let title = edit.title.as_deref().map(str::trim);
        let author = edit.author.as_deref().map(str::trim);
        let venue = edit.venue.as_deref().map(str::trim);
        if [title, author, venue]
            .into_iter()
            .flatten()
            .any(|v| !valid(v, 512))
        {
            return Err(invalid());
        }
        let date = edit
            .published_year
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|s| year(s).ok_or_else(invalid))
            .transpose()?;
        let db = self.connection()?;
        let tags = if let Some(tags) = edit.tags {
            if tags.len() > 32 {
                return Err(invalid());
            }
            let mut quote = db.prepare("SELECT json_quote(?1)")?;
            let mut encoded = vec![];
            for tag in tags {
                let tag = tag.trim();
                if tag.is_empty() || !valid(tag, 64) {
                    return Err(invalid());
                }
                encoded.push(quote.query_row([tag], |r| r.get::<_, String>(0))?);
            }
            Some(format!("[{}]", encoded.join(",")))
        } else {
            None
        };
        let changed=db.execute("UPDATE papers SET title=coalesce(?2,title),user_title=coalesce(?2,user_title),
            author=coalesce(?3,author),author_custom=author_custom OR ?3 IS NOT NULL,
            venue=coalesce(?4,venue),venue_custom=venue_custom OR ?4 IS NOT NULL,
            published_year=CASE WHEN ?5 THEN ?6 ELSE published_year END,year_custom=year_custom OR ?5,
            tags=coalesce(?7,tags) WHERE doc_id=?1",
            params![id,title,author,venue,edit.published_year.is_some(),date,tags])?;
        if changed == 0 {
            return Err(invalid());
        }
        Ok(())
    }
}
