#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use pdfx_assistant::{
    GatewaySettings, Protocol, StreamControl, discover_endpoint, load_gateway_settings,
    models as assistant_models, pdfx_settings_path, probe as assistant_probe,
    probe_vision as assistant_probe_vision, save_gateway_settings,
};
use pdfx_contracts::{
    CropInput, ErrorCode, IpcError, TextSelectionInput,
    stream::{Cursor, Envelope},
};
use pdfx_pdf_worker::{Action, Outcome, Output, Supervisor, wire::Render};
use serde_json::{Value, json};
use std::{sync::Mutex, time::Duration};
use tauri::{Manager, State, WebviewWindow, ipc::Response, webview::PageLoadEvent};

#[cfg(all(reader_trace, debug_assertions))]
mod trace;

#[derive(Default)]
struct GatewayRuntime {
    cancelled: Mutex<std::collections::BTreeSet<String>>,
    controls: Mutex<std::collections::BTreeMap<String, StreamControl>>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MagpieProbeResult {
    origin: String,
    source: String,
    hello: pdfx_assistant::Hello,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct MagpieToolInput {
    name: String,
    description: String,
    parameters: Value,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct MagpieStreamInput {
    manual: Option<String>,
    protocol: Protocol,
    model_id: String,
    text: String,
    system: Option<String>,
    image_png: Option<Vec<u8>>,
    tools: Vec<MagpieToolInput>,
    request_id: String,
    stream_id: String,
    epoch: u32,
}

#[tauri::command]
async fn magpie_stream(
    window: WebviewWindow,
    runtime: State<'_, GatewayRuntime>,
    input: MagpieStreamInput,
) -> Result<Vec<Value>, ErrorCode> {
    authorize(&window)?;
    let discovered = discover_endpoint(input.manual.as_deref()).map_err(ErrorCode::from)?;
    let tools = input
        .tools
        .into_iter()
        .map(|tool| pdfx_assistant::ToolDefinition {
            name: tool.name,
            description: tool.description,
            parameters: tool.parameters,
        })
        .collect();
    let material = pdfx_assistant::PromptMaterial {
        system: input.system,
        text: input.text,
        image_png: input.image_png,
        tools,
    };
    let endpoint = discovered.endpoint;
    let control = StreamControl::new();
    runtime
        .controls
        .lock()
        .map_err(|_| ErrorCode::Busy)?
        .insert(input.stream_id.clone(), control.clone());
    if runtime
        .cancelled
        .lock()
        .map_err(|_| ErrorCode::Busy)?
        .contains(&input.stream_id)
    {
        control.cancel();
    }
    let stream_id_for_cleanup = input.stream_id.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        pdfx_assistant::stream_protocol(
            &endpoint,
            input.protocol,
            &input.model_id,
            &material,
            &input.request_id,
            &input.stream_id,
            input.epoch,
            &control,
        )
    })
    .await
    .map_err(|_| ErrorCode::Offline)?
    .map_err(ErrorCode::from)?;
    runtime
        .controls
        .lock()
        .map_err(|_| ErrorCode::Busy)?
        .remove(&stream_id_for_cleanup);
    result
        .into_iter()
        .map(|event| {
            let kind = match event.kind {
                pdfx_assistant::StreamEventKind::Text(text) => json!({"type":"text","text":text}),
                pdfx_assistant::StreamEventKind::Image(bytes) => {
                    json!({"type":"image","bytes":bytes})
                }
                pdfx_assistant::StreamEventKind::Tool(tool) => {
                    json!({"type":"tool","id":tool.id,"name":tool.name,"arguments":tool.arguments})
                }
                pdfx_assistant::StreamEventKind::Completed => json!({"type":"completed"}),
                pdfx_assistant::StreamEventKind::Cancelled => json!({"type":"cancelled"}),
                pdfx_assistant::StreamEventKind::Failed(error) => {
                    json!({"type":"failed","code":format!("{error:?}")})
                }
            };
            Ok(json!({
                "requestId": event.request_id,
                "streamId": event.stream_id,
                "epoch": event.epoch,
                "seq": event.seq,
                "kind": kind,
            }))
        })
        .collect()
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
    let endpoint = discovered.endpoint.clone();
    let catalogue = tauri::async_runtime::spawn_blocking(move || assistant_models(&endpoint))
        .await
        .map_err(|_| ErrorCode::Offline)?
        .map_err(ErrorCode::from)?;
    let model = catalogue
        .data
        .iter()
        .find(|model| model.id == model_id)
        .ok_or(ErrorCode::NotFound)?;
    let capability = model.visual_capability();
    let protocol = [
        Protocol::AnthropicMessages,
        Protocol::OpenAiResponses,
        Protocol::OpenAiChatCompletions,
    ]
    .into_iter()
    .find(|protocol| model.supports_protocol(*protocol) == pdfx_assistant::Capability::Supported)
    .unwrap_or(Protocol::AnthropicMessages);
    if capability == pdfx_assistant::Capability::Unknown {
        let endpoint = discovered.endpoint;
        let model_id_for_probe = model_id.clone();
        let result = tauri::async_runtime::spawn_blocking(move || {
            assistant_probe_vision(
                &endpoint,
                protocol,
                &model_id_for_probe,
                "vision-probe",
                "vision-probe",
                0,
                &StreamControl::new(),
            )
        })
        .await
        .map_err(|_| ErrorCode::Offline)?
        .map_err(ErrorCode::from)?;
        let status = match result.capability {
            pdfx_assistant::Capability::Supported => "supported",
            pdfx_assistant::Capability::Unsupported => "unsupported",
            pdfx_assistant::Capability::Unknown => "unknown",
        };
        return Ok(serde_json::json!({
            "status": status,
            "modelId": model_id,
            "localPreview": result.local_preview,
            "sent": true,
            "protocol": protocol,
        }));
    }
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
    if let Some(control) = runtime
        .controls
        .lock()
        .map_err(|_| ErrorCode::Busy)?
        .get(&stream_id)
    {
        control.cancel();
        return Ok(true);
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
        .manage(GatewayRuntime::default())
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
        magpie_probe,
        magpie_models,
        magpie_load_settings,
        magpie_save_settings,
        magpie_probe_vision,
        magpie_stream,
        magpie_cancel_stream,
        open_document,
        render_page,
        crop_region,
        select_text,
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
        magpie_stream,
        magpie_cancel_stream,
        index_viewport,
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
