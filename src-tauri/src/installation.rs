//! Opt-in local installation diagnostic. No new IPC, path argument, external
//! script or network input. Only the byte-exact, synthetic #23 fixture may open.
use super::*;
use std::path::PathBuf;

pub fn enabled() -> bool {
    cfg!(target_os = "macos") && std::env::args_os().skip(1).eq(["--check-installation"])
}

pub fn fixture() -> Result<PathBuf, ErrorCode> {
    let home = std::env::current_dir().map_err(|_| ErrorCode::Denied)?;
    if !home.starts_with("/private/tmp")
        || !home
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("pdfx-install-"))
        || std::env::var_os("CFFIXED_USER_HOME").as_deref() != Some(home.as_os_str())
        || std::env::var_os("HOME").as_deref() != Some(home.as_os_str())
    {
        return Err(ErrorCode::Denied);
    }
    Ok(home.join("01.pdf"))
}

pub fn verify(bytes: &[u8]) -> Result<(), ErrorCode> {
    if pdfx_pdf_worker::sha256(bytes)
        == "38399d15e081c4b91c5eae49ab8c9ce6759706f502b037141ab43876e608b858"
    {
        Ok(())
    } else {
        Err(ErrorCode::Denied)
    }
}

pub fn run(view: tauri::Webview) {
    view.eval(include_str!("installation.js")).unwrap();
    std::thread::spawn(move || {
        for _ in 0..200 {
            std::thread::sleep(Duration::from_millis(250));
            let app = view.app_handle().clone();
            view.eval_with_callback(
                "JSON.stringify(window.installResult || null)",
                move |value| {
                    let Ok(Value::String(report)) = serde_json::from_str(&value) else {
                        return;
                    };
                    if report != "null" {
                        println!("INSTALL {report}");
                        app.state::<Supervisor>().reset();
                        let success = serde_json::from_str::<Value>(&report).is_ok_and(|r| {
                            r["docId"].is_string()
                                && r["docId"] == r["reopened"]
                                && r.get("error").is_none()
                        });
                        app.exit(i32::from(!success));
                    }
                },
            )
            .unwrap();
        }
        view.app_handle().exit(1);
    });
}
