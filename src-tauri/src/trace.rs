//! Optional diagnostics for the two fixed long-document smoke modes only.
use serde_json::{Value, json};
use std::{
    ffi::{CStr, c_char, c_void},
    io::Write,
    sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering::Relaxed},
        mpsc::{self, SyncSender},
    },
};
use tauri::WebviewWindow;

unsafe extern "C" {
    fn reader_clock() -> f64;
    fn reader_install(window: *mut c_void, sink: extern "C" fn(*const c_char));
    fn reader_control();
    fn reader_background(window: *mut c_void);
}

pub fn background() -> bool {
    std::env::var("PDFX_TRACE_BACKGROUND").as_deref() == Ok("1")
}

pub fn show_background(window: &WebviewWindow) {
    unsafe { reader_background(window.ns_window().unwrap()) };
}

pub fn mode(label: &str) -> Option<bool> {
    if label != "main"
        || !matches!(
            std::env::var("PDFX_SMOKE_FIXTURE").as_deref(),
            Ok("long-visible" | "long-hide")
        )
    {
        return None;
    }
    match std::env::var("PDFX_READER_TRACE").as_deref() {
        Ok("observe" | "offset") => Some(false),
        Ok("wheel") => Some(true),
        _ => None,
    }
}

pub fn script(smoke: &str, control: bool) -> String {
    let install = include_str!("../../tests/reader-trace.js");
    let offset = std::env::var("PDFX_READER_TRACE").as_deref() == Ok("offset");
    format!(
        "({install})({control}, {offset}).then(() => {{ {smoke} }}).catch(() =>
           window.__TAURI_INTERNALS__.invoke('smoke_exit',
             {{passed:false, report:'trace setup failed'}}))"
    )
}

enum Message {
    Row(String),
    End(mpsc::Sender<()>),
}
static TURN: AtomicU32 = AtomicU32::new(0);
static LOST: AtomicU32 = AtomicU32::new(0);
static SEQ: AtomicU32 = AtomicU32::new(0);
static OUTPUT: OnceLock<SyncSender<Message>> = OnceLock::new();

// The consumer records stdout incrementally. Never wait on file or pipe I/O
// from a native input callback. A gap is evidence loss, not absence of input.
fn record(source: &str, data: Value) {
    let tx = OUTPUT.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel(256);
        std::thread::spawn(move || {
            while let Ok(message) = rx.recv() {
                match message {
                    Message::Row(row) => {
                        let mut out = std::io::stdout().lock();
                        if writeln!(out, "TRACE {row}")
                            .and_then(|_| out.flush())
                            .is_err()
                        {
                            LOST.fetch_add(1, Relaxed);
                        }
                    }
                    Message::End(done) => {
                        println!(
                            "TRACE_END {}",
                            json!({"count":SEQ.load(Relaxed),"lost":LOST.load(Relaxed)})
                        );
                        let _ = done.send(());
                        break;
                    }
                }
            }
        });
        tx
    });
    let row = json!({"seq":SEQ.fetch_add(1,Relaxed), "turn":TURN.load(Relaxed),
        "lost":LOST.load(Relaxed), "source":source, "data":data});
    if tx.try_send(Message::Row(row.to_string())).is_err() {
        LOST.fetch_add(1, Relaxed);
    }
}

pub fn landing(report: &str) {
    if OUTPUT.get().is_some() && report.starts_with("landing ") {
        let ms = unsafe { reader_clock() };
        record("NS", json!({"ms":ms, "kind":"landing"}));
        TURN.store(0, Relaxed);
    }
}

extern "C" fn native(raw: *const c_char) {
    // reader-window.m supplies a NUL-terminated stack buffer during this call.
    let bytes = unsafe { CStr::from_ptr(raw) }.to_bytes();
    match serde_json::from_slice(bytes) {
        Ok(data) => record("NS", data),
        Err(_) => {
            LOST.fetch_add(1, Relaxed);
        }
    }
}

#[tauri::command]
pub fn reader_trace(window: WebviewWindow, action: String, data: Option<Value>) -> Result<f64, ()> {
    let control = mode(window.label()).ok_or(())?;
    match action.as_str() {
        "install" => {
            // Check the exact compile-time fixture, not a path supplied over IPC.
            let bytes = std::fs::read(super::smoke_path()).map_err(|_| ())?;
            if pdfx_pdf_worker::sha256(&bytes)
                != "0cd6bbda70a30226fdbb32e521b465c1ac91b8dda070701e29e22d0bdedd38c8"
            {
                return Err(());
            }
            let ptr = window.ns_window().map_err(|_| ())?;
            unsafe { reader_install(ptr, native) };
        }
        "clock" => {}
        "row" => {
            let data = data.ok_or(())?;
            if data["kind"] == "button" {
                TURN.store(data["turn"].as_u64().ok_or(())? as u32, Relaxed);
            }
            record("WK", data);
        }
        "wheel" if control && TURN.load(Relaxed) == 3 => unsafe { reader_control() },
        _ => return Err(()),
    }
    Ok(unsafe { reader_clock() })
}

// Drain only after the unmodified smoke harness has made its final decision.
pub fn finish() {
    if let Some(output) = OUTPUT.get() {
        let (tx, rx) = mpsc::channel();
        if output.try_send(Message::End(tx)).is_ok() {
            let _ = rx.recv_timeout(std::time::Duration::from_secs(1));
        }
    }
}
