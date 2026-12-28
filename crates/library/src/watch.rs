//! Polling watcher support. Polling keeps the feature offline and dependency-free.

use super::{LibraryChange, PaperLibrary, StoreError};

impl PaperLibrary {
    pub fn scan_changed(&self) -> Result<Option<LibraryChange>, StoreError> {
        let change = self.scan_watched()?;
        if change.added.is_empty() && change.changed.is_empty() && change.removed.is_empty() {
            Ok(None)
        } else {
            Ok(Some(change))
        }
    }
}
