fn main() {
    use std::{env, path::PathBuf, process::Command};
    println!("cargo:rustc-check-cfg=cfg(reader_trace)");
    if env::var_os("CARGO_FEATURE_READER_TRACE").is_some()
        && env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
        && env::var("PROFILE").as_deref() == Ok("debug")
    {
        let obj = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("reader-window.o");
        assert!(
            Command::new("clang")
                .args([
                    "-fobjc-arc",
                    "-fblocks",
                    "-Wall",
                    "-c",
                    "reader-window.m",
                    "-o"
                ])
                .arg(&obj)
                .status()
                .unwrap()
                .success()
        );
        println!("cargo:rerun-if-changed=reader-window.m");
        println!("cargo:rustc-link-arg={}", obj.display());
        println!("cargo:rustc-cfg=reader_trace");
    }
    tauri_build::build()
}
