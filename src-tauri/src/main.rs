#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use pdfx_contracts::{
    CropInput, ErrorCode, IpcError, TextSelectionInput,
    stream::{Cursor, Envelope},
};
use pdfx_pdf_worker::{Action, Outcome, Output, Supervisor, wire::Render};
use serde_json::{Value, json};
use std::time::Duration;
use tauri::{Manager, State, WebviewWindow, ipc::Response, webview::PageLoadEvent};

#[cfg(all(reader_trace, debug_assertions))]
mod trace;

fn authorize(window: &WebviewWindow) -> Result<(), ErrorCode> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err(ErrorCode::Denied)
    }
}

#[tauri::command]
fn document_epoch(window: WebviewWindow, host: State<'_, Supervisor>) -> Result<u32, ErrorCode> {
    authorize(&window)?;
    Ok(host.epoch())
}

#[cfg(all(debug_assertions, feature = "reader-smoke"))]
fn access_fixture() -> Option<String> {
    let mode = std::env::var("PDFX_SMOKE_FIXTURE").ok()?;
    let (generator, variant) = mode.split_once('-')?;
    (matches!(generator, "quartz" | "reportlab")
        && matches!(
            variant,
            "empty-allow" | "empty-deny" | "user-allow" | "user-deny"
        ))
    .then_some(mode)
}

#[cfg(all(debug_assertions, feature = "reader-smoke"))]
fn smoke_path() -> std::path::PathBuf {
    use std::sync::atomic::{AtomicBool, Ordering};
    static FIRST: AtomicBool = AtomicBool::new(true);
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    if let Some(mode) = access_fixture() {
        let (generator, _) = mode.split_once('-').unwrap();
        let name = if FIRST.swap(false, Ordering::Relaxed) {
            mode
        } else {
            format!("{generator}-plain")
        };
        return base.join(format!("tests/access/{name}.pdf"));
    }
    base.join(match std::env::var("PDFX_SMOKE_FIXTURE").as_deref() {
        Ok("index") => "tests/paper.pdf",
        Ok("a1") => "target/reader-a1.pdf",
        Ok("a2") => "target/reader-a2.pdf",
        Ok("long" | "long-visible" | "long-hide" | "long-reopen") => "target/reader-long.pdf",
        Ok("units") => "tests/units.pdf",
        _ => "tests/rotations.pdf",
    })
}

#[tauri::command]
async fn open_document(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    key: Envelope,
) -> Result<Response, ErrorCode> {
    authorize(&window)?;
    Cursor::new(&key)?;
    if host.epoch().checked_add(1) != Some(key.epoch) {
        return Err(ErrorCode::StaleHandle);
    }
    #[cfg(all(debug_assertions, feature = "reader-smoke"))]
    let grant = Some(smoke_path());
    #[cfg(not(all(debug_assertions, feature = "reader-smoke")))]
    let grant = None;
    let path = match grant {
        Some(path) => path,
        None => rfd::AsyncFileDialog::new()
            .add_filter("PDF", &["pdf"])
            .pick_file()
            .await
            .ok_or(ErrorCode::Cancelled)?
            .path()
            .to_owned(),
    };
    let outcome = host
        .execute(key, Action::Open(path), Duration::from_secs(30))
        .await?;
    packet(outcome, "open_document")
}

#[tauri::command]
async fn render_page(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    key: Envelope,
    doc_handle: String,
    args: Render,
) -> Result<Response, ErrorCode> {
    authorize(&window)?;
    let outcome = host
        .execute(
            key,
            Action::Render { doc_handle, args },
            Duration::from_secs(10),
        )
        .await?;
    packet(outcome, "render_page")
}

#[tauri::command]
async fn crop_region(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    key: Envelope,
    doc_handle: String,
    input: CropInput,
) -> Result<Response, ErrorCode> {
    authorize(&window)?;
    let outcome = host
        .execute(
            key,
            Action::Crop { doc_handle, input },
            Duration::from_secs(30),
        )
        .await?;
    packet(outcome, "crop_region")
}

#[tauri::command]
async fn select_text(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    key: Envelope,
    doc_handle: String,
    input: TextSelectionInput,
) -> Result<Response, ErrorCode> {
    authorize(&window)?;
    let outcome = host
        .execute(
            key,
            Action::SelectText { doc_handle, input },
            Duration::from_secs(5),
        )
        .await?;
    packet(outcome, "select_text")
}

#[tauri::command]
async fn index_viewport(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    epoch: u32,
    doc_handle: String,
    revision: u32,
    first: u32,
    last: u32,
) -> Result<pdfx_pdf_worker::IndexStatus, ErrorCode> {
    authorize(&window)?;
    let status = host.viewport(epoch, &doc_handle, revision, first, last)?;
    #[cfg(all(debug_assertions, feature = "reader-smoke"))]
    if std::env::var("PDFX_SMOKE_FIXTURE").as_deref() == Ok("index")
        && (status.ready || status.error.is_some())
    {
        println!(
            "Index viewport {}",
            json!({"epoch":epoch,"revision":revision,"first":first,"last":last,"status":status})
        );
    }
    Ok(status)
}

#[tauri::command]
fn cancel_stream(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    key: Envelope,
) -> Result<bool, ErrorCode> {
    authorize(&window)?;
    Ok(host.cancel(&key))
}

// One binary response binds the terminal and the optional RGBA tile atomically.
// No global events or separate, re-usable binary identifiers.
fn packet(outcome: Outcome, phase: &str) -> Result<Response, ErrorCode> {
    let (data, pixels, error) = match outcome.result {
        Ok(Output::Opened(doc)) => {
            doc.check_access()?;
            (json!(doc), Vec::new(), None)
        }
        Ok(Output::Rendered(tile, rgba)) => (json!(tile), rgba, None),
        Ok(Output::Cropped(crop, png)) => (
            json!({
                "binaryId": format!("crop_{}", outcome.envelope.request_id),
                "mime": "image/png",
                "byteLength": png.len(),
                "width": crop.width,
                "height": crop.height,
                "pixelRect": crop.pixel_rect,
                "bbox": crop.bbox,
                "pageIndex": crop.page_index,
                "geometryVersion": "visual-normalized-v1",
            }),
            png,
            None,
        ),
        Ok(Output::Selected(selection)) => (json!(selection), Vec::new(), None),
        Ok(Output::Ready(_)) => return Err(ErrorCode::ProtocolError),
        Err(code) => (
            Value::Null,
            Vec::new(),
            Some(IpcError {
                code,
                phase: phase.into(),
                retryable: matches!(
                    code,
                    ErrorCode::StreamBroken | ErrorCode::Timeout | ErrorCode::IoFailed
                ),
                retry_after_ms: None,
            }),
        ),
    };
    let header = serde_json::to_vec(&json!({
        "envelope": outcome.envelope,
        "terminal": outcome.terminal,
        "ok": error.is_none(),
        "data": data,
        "error": error
    }))
    .map_err(|_| ErrorCode::ProtocolError)?;
    #[cfg(all(debug_assertions, feature = "reader-smoke"))]
    if phase == "open_document" && access_fixture().is_some() && error.is_some() {
        assert!(data.is_null() && pixels.is_empty());
        println!("Rejected IPC {}", String::from_utf8_lossy(&header));
    }
    let mut bytes = Vec::with_capacity(4 + header.len() + pixels.len());
    bytes.extend_from_slice(&(header.len() as u32).to_be_bytes());
    bytes.extend(header);
    bytes.extend(pixels);
    Ok(Response::new(bytes))
}

#[cfg(all(debug_assertions, feature = "reader-smoke"))]
#[tauri::command]
fn smoke_hide(window: WebviewWindow) {
    if std::env::var("PDFX_SMOKE_FIXTURE").as_deref() != Ok("long-hide") {
        return;
    }
    // Allow for IPC and window server latency. Measure real visibility in WK.
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(25));
        window.hide().unwrap();
        std::thread::sleep(Duration::from_millis(650));
        window.show().unwrap();
    });
}

#[cfg(all(debug_assertions, feature = "reader-smoke"))]
#[tauri::command]
fn smoke_exit(app: tauri::AppHandle, passed: Option<bool>, report: String) {
    #[cfg(all(reader_trace, debug_assertions))]
    trace::landing(&report);
    println!("WebView smoke: {report}");
    if let Some(passed) = passed {
        #[cfg(all(reader_trace, debug_assertions))]
        trace::finish();
        app.exit(if passed { 0 } else { 1 });
    }
}

fn main() {
    let exe = std::env::current_exe()
        .expect("PDFX executable")
        .with_file_name("pdfx-pdf-worker");
    // Start only the isolated engine while Tauri initializes. The first
    // navigation has no session to revoke. Subsequent loads reset as usual.
    let engine = Supervisor::new(exe);
    engine.reset();
    let first_load = std::sync::atomic::AtomicBool::new(true);
    let warm = engine.clone();
    tauri::async_runtime::spawn(async move {
        let _ = warm.prepare().await;
    });
    let app = tauri::Builder::default()
        .setup(move |app| {
            #[cfg(all(debug_assertions, feature = "reader-smoke"))]
            let cache = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../target/reader-cache")
                .join(std::process::id().to_string());
            #[cfg(not(all(debug_assertions, feature = "reader-smoke")))]
            let cache = app.path().app_cache_dir()?.join("text");
            app.manage(engine.with_cache(cache));
            Ok(())
        })
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) && window.label() == "main" {
                window.state::<Supervisor>().reset();
            }
        })
        .on_page_load(move |webview, payload| {
            if payload.event() == PageLoadEvent::Started
                && webview.label() == "main"
                && !first_load.swap(false, std::sync::atomic::Ordering::Relaxed)
            {
                webview.state::<Supervisor>().reset();
                let app = webview.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    let _ = app.state::<Supervisor>().prepare().await;
                });
            }
            #[cfg(all(debug_assertions, feature = "reader-smoke"))]
            if payload.event() == PageLoadEvent::Finished {
                if let Some(mode) = access_fixture() {
                    webview
                        .eval(format!("window.pdfxAccessFixture = '{}'", mode))
                        .unwrap();
                }
                match std::env::var("PDFX_SMOKE_FIXTURE").as_deref() {
                    Ok("long-visible") => webview.eval("window.pdfxLongMode = 'visible'").unwrap(),
                    Ok("long-hide") => webview.eval("window.pdfxLongMode = 'hide'").unwrap(),
                    Ok("long-reopen") => webview.eval("window.pdfxLongMode = 'reopen'").unwrap(),
                    _ => {}
                }
                let smoke = include_str!("../../tests/reader-smoke.js");
                #[cfg(all(reader_trace, debug_assertions))]
                if let Some(control) = trace::mode(webview.label()) {
                    webview.eval(trace::script(smoke, control)).unwrap();
                    return;
                }
                webview.eval(smoke).unwrap();
            }
        });
    #[cfg(all(debug_assertions, feature = "reader-smoke"))]
    let app = app.invoke_handler(tauri::generate_handler![
        index_viewport,
        document_epoch,
        open_document,
        render_page,
        crop_region,
        select_text,
        cancel_stream,
        #[cfg(all(reader_trace, debug_assertions))]
        trace::reader_trace,
        smoke_hide,
        smoke_exit
    ]);
    #[cfg(not(all(debug_assertions, feature = "reader-smoke")))]
    let app = app.invoke_handler(tauri::generate_handler![
        index_viewport,
        document_epoch,
        open_document,
        render_page,
        crop_region,
        select_text,
        cancel_stream
    ]);
    let context = tauri::generate_context!();
    #[cfg(all(debug_assertions, feature = "reader-smoke"))]
    let context = {
        let mut context = context;
        // Keep the entire 1120 × 760 fixture viewport available on macOS.
        context.config_mut().app.windows[0].decorations = false;
        // A shown but occluded WK window can remain hidden to the page.
        // Only the visibility tests require controlled foreground exposure.
        if matches!(
            std::env::var("PDFX_SMOKE_FIXTURE").as_deref(),
            Ok("long-visible" | "long-hide")
        ) {
            context.config_mut().app.windows[0].always_on_top = true;
        }
        context.config_mut().app.windows[0].background_throttling =
            Some(tauri::utils::config::BackgroundThrottlingPolicy::Disabled);
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(120));
            eprintln!("WebView smoke timed out");
            std::process::exit(1);
        });
        context
    };
    app.run(context).expect("failed to start PDFX");
}
