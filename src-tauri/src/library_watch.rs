//! Keep polling, search and cache backfill off the webview and async executor.
use pdfx_contracts::ErrorCode;
use pdfx_library::{PaperLibrary, StoreError, extract_title};
use pdfx_pdf_worker::{Document, Supervisor};
use std::{path::PathBuf, time::Duration};
use tauri::{Emitter, Manager};

pub struct PageCache(pub PathBuf);

pub async fn background<T: Send + 'static>(
    library: &PaperLibrary,
    task: impl FnOnce(PaperLibrary) -> Result<T, StoreError> + Send + 'static,
) -> Result<T, ErrorCode> {
    let library = library.clone();
    tauri::async_runtime::spawn_blocking(move || task(library))
        .await
        .map_err(|_| ErrorCode::IoFailed)?
        .map_err(|_| ErrorCode::IoFailed)
}

pub fn start(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let library = app.state::<PaperLibrary>();
        loop {
            if let Ok(Some(change)) = background(&library, |store| store.scan_changed()).await {
                let _ = app.emit("paper-library-changed", change);
            }
            tokio::time::sleep(Duration::from_millis(750)).await;
        }
    });
}

pub fn index_opened(
    app: tauri::AppHandle,
    host: Supervisor,
    epoch: u32,
    document: &Document,
    title: Option<String>,
    fallback: String,
    author: Option<String>,
) {
    let handle = document.doc_handle.clone();
    let id = document.doc_id.as_str().to_owned();
    let count = document.page_count;
    let cache = app.state::<PageCache>().0.clone();
    tauri::async_runtime::spawn(async move {
        let library = app.state::<PaperLibrary>();
        if let Some(author) = author {
            let doc_id = id.clone();
            let _ = background(&library, move |store| {
                store.set_auto_author(&doc_id, &author)
            })
            .await;
        }
        let mut titled = false;
        loop {
            if !titled && let Ok(page) = host.text_page(epoch, &handle, 0) {
                let doc_id = id.clone();
                let refined = extract_title(&page, title.as_deref(), &fallback);
                let _ = background(&library, move |store| {
                    store.set_auto_title(&doc_id, &refined)
                })
                .await;
                titled = true;
            }
            // The visible page map only contains viewport neighbours. Tier 1
            // commits all pages, even for books over the academic parser limit.
            match host.academic_index(epoch, &handle) {
                Err(ErrorCode::Busy) => tokio::time::sleep(Duration::from_millis(200)).await,
                Ok(_) | Err(ErrorCode::Limit) => {
                    if host.current_document(epoch, &handle).is_ok()
                        && background(&library, move |store| {
                            store.backfill_text(&cache, &id, count)
                        })
                        .await
                        .is_ok()
                    {
                        let _ = app.emit("paper-library-changed", ());
                    }
                    return;
                }
                Err(_) => return,
            }
        }
    });
}
