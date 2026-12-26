//! Reserved for serial PDFium calls in a separate process. No input is accepted yet.
fn main() -> std::process::ExitCode {
    eprintln!("PDFium worker is not available in this build");
    std::process::ExitCode::FAILURE
}
