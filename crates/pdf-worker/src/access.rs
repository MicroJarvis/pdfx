//! Check the immutable snapshot in the worker before reading any page.
//! Never ask for credentials, unlock, or export protected content.
use pdfium_render::prelude::*;
use pdfx_contracts::ErrorCode;
use pdfx_pdf_worker::wire::Access;
use std::rc::Rc;

#[cfg(target_os = "macos")]
fn protection(bytes: &[u8]) -> Result<(bool, bool), ErrorCode> {
    use objc2_core_graphics::{CGDataProvider, CGPDFDocument};

    // SAFETY: the provider and document are local, dropped before the
    // immutable slice expires. No release callback owns the borrowed bytes.
    let provider = unsafe {
        CGDataProvider::with_data(
            std::ptr::null_mut(),
            bytes.as_ptr().cast(),
            bytes.len(),
            None,
        )
    }
    .ok_or(ErrorCode::Denied)?;
    let pdf = CGPDFDocument::with_provider(Some(&provider)).ok_or(ErrorCode::Corrupt)?;
    // Query the effective encryption state, not a string search for /Encrypt.
    let encrypted = CGPDFDocument::is_encrypted(Some(&pdf));
    let copy = CGPDFDocument::is_unlocked(Some(&pdf)) && CGPDFDocument::allows_copying(Some(&pdf));
    Ok((encrypted, copy))
}

#[cfg(not(target_os = "macos"))]
fn protection(_: &[u8]) -> Result<(bool, bool), ErrorCode> {
    // The current distribution only ships a macOS runtime.
    Err(ErrorCode::Denied)
}

pub struct CheckedPdf<'a> {
    // Field order matters: close the native handle before releasing its buffer.
    document: PdfDocument<'a>,
    _bytes: Rc<Vec<u8>>,
    pub access: Access,
}

impl<'a> CheckedPdf<'a> {
    pub fn load(engine: &'a Pdfium, bytes: Rc<Vec<u8>>) -> Result<Self, ErrorCode> {
        let protection = protection(&bytes);
        let api = engine.bindings();
        // SAFETY: same initialized engine, single worker thread, no mutations.
        // Query a successfully opened handle before transferring sole ownership
        // to PdfDocument. The private Rc outlives it on every return path.
        let (document, access) = unsafe {
            let handle = api.FPDF_LoadMemDocument64(&bytes, None);
            if handle.is_null() {
                return Err(match engine.load_pdf_from_handle(handle).err() {
                    Some(PdfiumError::PdfiumLibraryInternalError(
                        PdfiumInternalError::PasswordError | PdfiumInternalError::SecurityError,
                    )) => ErrorCode::PdfLocked,
                    _ if matches!(protection, Ok((true, _))) => ErrorCode::PdfLocked,
                    _ => ErrorCode::Corrupt,
                });
            }
            // No native page or form access before the policy passes. If the
            // independent reader could not verify the snapshot, deny it.
            let (encrypted, allows_copying) = protection.unwrap_or((false, false));
            let access = Access {
                encrypted,
                allows_copying,
                revision: api.FPDF_GetSecurityHandlerRevision(handle),
                permissions: api.FPDF_GetDocPermissions(handle) as u32,
                user_permissions: api.FPDF_GetDocUserPermissions(handle) as u32,
            };
            if let Err(code) = access.check() {
                api.FPDF_CloseDocument(handle);
                return Err(code);
            }
            let document = engine
                .load_pdf_from_handle(handle)
                .map_err(|_| ErrorCode::Corrupt)?;
            (document, access)
        };
        Ok(Self {
            document,
            _bytes: bytes,
            access,
        })
    }

    pub fn document(&self) -> &PdfDocument<'a> {
        &self.document
    }
}
