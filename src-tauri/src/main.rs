#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use pdfx_assistant::{
    GatewaySettings, discover_endpoint, load_gateway_settings, models as assistant_models,
    pdfx_settings_path, probe as assistant_probe, save_gateway_settings,
};
use pdfx_contracts::{
    ErrorCode, IpcError,
    stream::{Cursor, Envelope},
};
use pdfx_pdf_worker::{Action, Outcome, Output, Supervisor, wire::Render};
use serde_json::{Value, json};
use std::{sync::Mutex, time::Duration};
use tauri::{Manager, State, WebviewWindow, ipc::Response, webview::PageLoadEvent};

#[derive(Default)]
struct GatewayRuntime {
    cancelled: Mutex<std::collections::BTreeSet<String>>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MagpieProbeResult {
    origin: String,
    source: String,
    hello: pdfx_assistant::Hello,
}

#[tauri::command]
async fn magpie_probe(
    window: WebviewWindow,
    manual: Option<String>,
) -> Result<MagpieProbeResult, ErrorCode> {
    authorize(&window)?;
    let discovered = discover_endpoint(manual.as_deref()).map_err(ErrorCode::from)?;
    let endpoint = discovered.endpoint.clone();
    let hello = tauri::async_runtime::spawn_blocking(move || assistant_probe(&endpoint))
        .await
        .map_err(|_| ErrorCode::Offline)?
        .map_err(ErrorCode::from)?;
    Ok(MagpieProbeResult {
        origin: discovered.endpoint.origin().to_owned(),
        source: format!("{:?}", discovered.source),
        hello,
    })
}

#[tauri::command]
async fn magpie_models(
    window: WebviewWindow,
    manual: Option<String>,
) -> Result<pdfx_assistant::ModelCatalogue, ErrorCode> {
    authorize(&window)?;
    let discovered = discover_endpoint(manual.as_deref()).map_err(ErrorCode::from)?;
    tauri::async_runtime::spawn_blocking(move || assistant_models(&discovered.endpoint))
        .await
        .map_err(|_| ErrorCode::Offline)?
        .map_err(ErrorCode::from)
}

#[tauri::command]
fn magpie_load_settings(window: WebviewWindow) -> Result<GatewaySettings, ErrorCode> {
    authorize(&window)?;
    load_gateway_settings(&pdfx_settings_path()).map_err(ErrorCode::from)
}

#[tauri::command]
fn magpie_save_settings(window: WebviewWindow, settings: GatewaySettings) -> Result<(), ErrorCode> {
    authorize(&window)?;
    settings.validate_shape().map_err(ErrorCode::from)?;
    save_gateway_settings(&pdfx_settings_path(), &settings).map_err(ErrorCode::from)
}

#[tauri::command]
async fn magpie_probe_vision(
    window: WebviewWindow,
    manual: Option<String>,
    model_id: String,
    confirmed: bool,
) -> Result<serde_json::Value, ErrorCode> {
    authorize(&window)?;
    if model_id.is_empty() || model_id.len() > 512 {
        return Err(ErrorCode::BadInput);
    }
    if !confirmed {
        return Ok(
            serde_json::json!({"status":"requiresConfirmation","modelId":model_id,"localPreview":true,"bytes":pdfx_assistant::synthetic_probe_png()}),
        );
    }
    let discovered = discover_endpoint(manual.as_deref()).map_err(ErrorCode::from)?;
    let catalogue =
        tauri::async_runtime::spawn_blocking(move || assistant_models(&discovered.endpoint))
            .await
            .map_err(|_| ErrorCode::Offline)?
            .map_err(ErrorCode::from)?;
    let model = catalogue
        .data
        .iter()
        .find(|model| model.id == model_id)
        .ok_or(ErrorCode::NotFound)?;
    let capability = model.visual_capability();
    let status = match capability {
        pdfx_assistant::Capability::Supported => "supported",
        pdfx_assistant::Capability::Unsupported => "unsupported",
        pdfx_assistant::Capability::Unknown => "unknown",
    };
    Ok(
        serde_json::json!({"status":status,"modelId":model_id,"localPreview":true,"sent":false,"reason":"Only the fixed synthetic PNG is eligible for a confirmed vision probe."}),
    )
}

#[tauri::command]
fn magpie_cancel_stream(
    window: WebviewWindow,
    runtime: State<'_, GatewayRuntime>,
    stream_id: String,
) -> Result<bool, ErrorCode> {
    authorize(&window)?;
    if stream_id.is_empty() || stream_id.len() > 128 {
        return Err(ErrorCode::BadInput);
    }
    let mut cancelled = runtime.cancelled.lock().map_err(|_| ErrorCode::Busy)?;
    Ok(cancelled.insert(stream_id))
}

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
    println!("WebView smoke: {report}");
    if let Some(passed) = passed {
        app.exit(if passed { 0 } else { 1 });
    }
}

fn main() {
    let exe = std::env::current_exe()
        .expect("PDFX executable")
        .with_file_name("pdfx-pdf-worker");
    let app = tauri::Builder::default()
        .manage(Supervisor::new(exe))
        .manage(GatewayRuntime::default())
        .on_page_load(|webview, payload| {
            if payload.event() == PageLoadEvent::Started && webview.label() == "main" {
                webview.state::<Supervisor>().reset();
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
                webview
                    .eval(include_str!("../../tests/reader-smoke.js"))
                    .unwrap();
            }
        });
    #[cfg(all(debug_assertions, feature = "reader-smoke"))]
    let app = app.invoke_handler(tauri::generate_handler![
        document_epoch,
        magpie_probe,
        magpie_models,
        magpie_load_settings,
        magpie_save_settings,
        magpie_probe_vision,
        magpie_cancel_stream,
        open_document,
        render_page,
        cancel_stream,
        smoke_hide,
        smoke_exit
    ]);
    #[cfg(not(all(debug_assertions, feature = "reader-smoke")))]
    let app = app.invoke_handler(tauri::generate_handler![
        document_epoch,
        magpie_probe,
        magpie_models,
        magpie_load_settings,
        magpie_save_settings,
        magpie_probe_vision,
        magpie_cancel_stream,
        open_document,
        render_page,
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
