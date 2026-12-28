//! Reopen snapshots are keyed by immutable full-file SHA-256 document IDs.

use super::{PaperLibrary, StoreError};
impl PaperLibrary {
    pub fn save_reopen_snapshot(&self, doc_id: &str, value: &str) -> Result<(), StoreError> {
        self.save_reading_state(doc_id, value)
    }
    pub fn load_reopen_snapshot(&self, doc_id: &str) -> Result<Option<String>, StoreError> {
        self.reading_state(doc_id)
    }
}
