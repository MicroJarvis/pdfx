//! Only the executable loads PDFium. The host links the supervisor and pipe protocol.
mod supervisor;
pub mod wire;

pub fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;
    let mut out = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        write!(out, "{byte:02x}").unwrap();
    }
    out
}

mod process;
pub use pdfx_paper::academic::AcademicIndex;
pub use pdfx_paper::{InlineStyle, Paragraph};
pub use supervisor::{Action, Document, IndexStatus, Outcome, Output, Supervisor, read_snapshot};
