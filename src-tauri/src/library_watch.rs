//! Keep polling, search and cache backfill off the webview and async executor.
use pdfx_contracts::ErrorCode;
use pdfx_library::{Metadata, PaperLibrary, StoreError, extract_title};
use pdfx_pdf_worker::{Action, Document, Output, Supervisor};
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

pub struct Backfill(pub tokio::sync::mpsc::Sender<()>);

pub fn start(app: tauri::AppHandle) {
    let (tx, mut rx) = tokio::sync::mpsc::channel(1);
    app.manage(Backfill(tx));
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let cache = handle
            .state::<PageCache>()
            .0
            .with_file_name("library-preview");
        let worker = Supervisor::new(exe.with_file_name("pdfx-pdf-worker")).with_cache(cache);
        let library = handle.state::<PaperLibrary>();
        // Coalesce repeated list refreshes. Failed snapshots are retried on
        // next launch or foreground open, never on the watcher's polling loop.
        let mut failed = std::collections::HashSet::new();
        while rx.recv().await.is_some() {
            tokio::time::sleep(Duration::from_millis(750)).await;
            let Ok(ids) = background(&library, |store| store.pending_metadata()).await else {
                continue;
            };
            let mut changed = 0;
            for id in ids {
                if failed.contains(&id) {
                    continue;
                }
                let result = backfill_one(&library, &worker, id.clone()).await;
                if result.is_ok() {
                    changed += 1;
                    if changed == 16 {
                        let _ = handle.emit("paper-library-changed", ());
                        changed = 0;
                    }
                } else {
                    worker.reset();
                    failed.insert(id);
                }
            }
            if changed > 0 {
                let _ = handle.emit("paper-library-changed", ());
            }
        }
    });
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
    metadata: Metadata,
    fallback: String,
) {
    let handle = document.doc_handle.clone();
    let id = document.doc_id.as_str().to_owned();
    let count = document.page_count;
    let cache = app.state::<PageCache>().0.clone();
    tauri::async_runtime::spawn(async move {
        let library = app.state::<PaperLibrary>();
        let mut pending = Some(metadata);
        loop {
            if pending.is_some()
                && let Ok(page) = host.text_page(epoch, &handle, 0)
                && let Some(data) = pending.take()
            {
                let doc_id = id.clone();
                let fallback = fallback.clone();
                let _ = background(&library, move |store| {
                    let refined = extract_title(&page, data.title.as_deref(), &fallback);
                    store.set_auto_title(&doc_id, &refined)?;
                    store.apply_metadata(&doc_id, &data.with_page(&page), true)
                })
                .await;
                let _ = app.emit("paper-library-changed", ());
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

// No WebView paths or document handles. Use a separate, cancellable
// supervisor for one authorized immutable snapshot at a time.
async fn backfill_one(
    library: &PaperLibrary,
    worker: &Supervisor,
    id: String,
) -> Result<(), ErrorCode> {
    use pdfx_contracts::stream::Envelope;
    let store = library.clone();
    let expected = id.clone();
    let (path, data, action) = tauri::async_runtime::spawn_blocking(move || {
        let path = store
            .authorized_path(&expected)
            .map_err(|_| ErrorCode::IoFailed)?
            .ok_or(ErrorCode::Denied)?;
        let bytes = super::metadata_bytes(&path)?;
        if format!("sha256:{}", pdfx_pdf_worker::sha256(&bytes)) != expected {
            return Err(ErrorCode::DocChanged);
        }
        let name = pdfx_library::display_filename(&path);
        Ok((
            path,
            Metadata::pdf(&bytes, &name),
            Action::OpenBytes(name, bytes),
        ))
    })
    .await
    .map_err(|_| ErrorCode::IoFailed)??;
    let epoch = worker.epoch() + 1;
    let key = Envelope {
        v: 1,
        request_id: format!("library-{epoch}"),
        stream_id: "metadata".into(),
        epoch,
        seq: 0,
    };
    let Output::Opened(doc) = worker
        .execute(key, action, Duration::from_secs(30))
        .await?
        .result?
    else {
        return Err(ErrorCode::IoFailed);
    };
    worker.check_document(epoch, &doc.doc_handle, &id)?;
    let page = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            match worker.text_page(epoch, &doc.doc_handle, 0) {
                Err(ErrorCode::Busy) => tokio::time::sleep(Duration::from_millis(25)).await,
                result => return result,
            }
        }
    })
    .await
    .map_err(|_| ErrorCode::Timeout)??;
    worker.close_document(epoch, &doc.doc_handle)?;
    background(library, move |store| {
        if store.authorized_path(&id)?.as_ref() == Some(&path) {
            store.apply_metadata(&id, &data.with_page(&page), true)?;
        }
        Ok(())
    })
    .await
}

/// Run with an explicit local manifest, a freshly built worker and an empty
/// output directory. Log bylines and venues, never the input paths.
#[test]
#[ignore = "requires local read-only PDFs and the matching PDFium worker"]
fn offline_metadata_backfill() {
    use std::fs;
    let root = PathBuf::from(std::env::var_os("PDFX_METADATA_RUN").unwrap());
    fs::create_dir(&root).unwrap();
    let worker = Supervisor::new(std::env::var_os("PDFX_METADATA_WORKER").unwrap().into())
        .with_cache(root.join("cache"));
    let manifest = fs::read_to_string(std::env::var_os("PDFX_METADATA_INPUT").unwrap()).unwrap();
    let store = PaperLibrary::new(root.join("papers.sqlite"));
    let mut records = vec![];
    tauri::async_runtime::block_on(async {
        for (i, input) in manifest.lines().enumerate() {
            let mut fields = input.split('\t');
            let path = PathBuf::from(fields.next().unwrap());
            let bytes = super::metadata_bytes(&path).unwrap();
            let id = format!("sha256:{}", pdfx_pdf_worker::sha256(&bytes));
            let stamp = fs::metadata(&path).unwrap().modified().unwrap();
            store.upsert_open(&id, &path, 1, "Legacy entry").unwrap();
            store
                .set_index_text(&id, "Indexed quasar with no byline")
                .unwrap();
            assert_eq!(store.pending_metadata().unwrap(), std::slice::from_ref(&id));
            backfill_one(&store, &worker, id.clone()).await.unwrap();
            assert!(store.pending_metadata().unwrap().is_empty());
            let row = store.get(&id).unwrap().unwrap();
            assert_eq!(stamp, fs::metadata(&path).unwrap().modified().unwrap());
            assert!(bytes == fs::read(&path).unwrap());
            println!(
                "sample {i} {} | {} | {:?}",
                row.author, row.venue, row.published_year
            );
            // Optional tab-separated expected author, venue and year.
            if let Some(name) = fields.next() {
                assert_eq!(row.author, name, "sample {i}");
                assert_eq!(row.venue, fields.next().unwrap(), "sample {i}");
                assert_eq!(
                    row.published_year,
                    fields.next().unwrap().parse().ok(),
                    "sample {i}"
                );
            }
            let json = serde_json::to_value(row).unwrap();
            assert!(json.get("path").is_none());
            records.push(json);
        }
    });
    assert_eq!(store.search("quasar").unwrap().len(), records.len());
    fs::write(
        root.join("rows.json"),
        serde_json::to_vec(&records).unwrap(),
    )
    .unwrap();
}
