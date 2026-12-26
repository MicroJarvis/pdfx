//! 8179 has no public UserUnit getter. Let PDFium resolve the source page
//! (including object streams, escaped keys and incremental updates) first.
//! Only inspect PDFium's canonical one-page export, never scan the source
//! for text that could occur in content, metadata or a superseded revision.
use pdfium_render::prelude::*;
use pdfx_contracts::ErrorCode;
use std::io::{self, Write};

#[derive(Default)]
struct Export(Vec<u8>);

impl Write for Export {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.0.len() + buf.len() > pdfx_pdf_worker::wire::FILE_LIMIT {
            return Err(io::Error::other("page export exceeds snapshot budget"));
        }
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub fn unit(page: &PdfDocument<'_>, rotation: u16) -> Result<f64, ErrorCode> {
    let mut export = Export::default();
    page.save_to_writer(&mut export)
        .map_err(|_| ErrorCode::GeometryUnsafe)?;
    read(&export.0, rotation).ok_or(ErrorCode::GeometryUnsafe)
}

fn integer(bytes: &[u8]) -> Option<usize> {
    std::str::from_utf8(bytes.trim_ascii()).ok()?.parse().ok()
}

// A new one-page document written by the pinned engine has one classic
// xref subsection starting at 0. Fail closed if that layout changes.
fn read(bytes: &[u8], rotation: u16) -> Option<f64> {
    let xref = integer(bytes.trim_ascii().rsplit(|c| *c == b'\n').nth(1)?)?;
    let mut lines = bytes.get(xref..)?.split(|c| *c == b'\n');
    lines.next()?.trim_ascii().strip_prefix(b"xref")?;
    let count = integer(lines.next()?.strip_prefix(b"0 ")?)?;
    let object = |id: usize| {
        if id >= count {
            return None;
        }
        let offset = integer(lines.clone().nth(id)?.get(..10)?)?;
        bytes
            .get(offset..)?
            .strip_prefix(format!("{id} 0 obj\r\n").as_bytes())
    };
    let tree = object(2)?.strip_prefix(b"<</Count 1/Kids[ ")?;
    let page_id = integer(tree.split(|c| *c == b' ').next()?)?;
    let mut dict = object(page_id)?.strip_prefix(b"<<")?;
    let mut unit = 1.;
    let mut rotate = 0.;
    loop {
        dict = dict.trim_ascii_start();
        if dict.starts_with(b">>") {
            break;
        }
        let key = token(&mut dict, 0)?;
        if !key.starts_with(b"/") {
            return None;
        }
        let mut value = token(&mut dict, 0)?;
        if matches!(key, b"/UserUnit" | b"/Rotate") {
            if let Some(id) = value.strip_suffix(b" 0 R") {
                let mut target = object(integer(id)?)?;
                value = token(&mut target, 0)?;
            }
            let n = std::str::from_utf8(value).ok()?.parse::<f64>().ok()?;
            if key == b"/UserUnit" {
                unit = n;
            } else {
                rotate = n;
            }
        }
    }
    (unit.is_finite()
        && unit > 0.
        && unit <= 75000.
        && rotate.rem_euclid(360.) == f64::from(rotation))
    .then_some(unit)
}

// Skip one canonical PDFium value, including nested resource dictionaries,
// arrays and escaped literal strings. Only direct page entries are used.
fn token<'a>(cursor: &mut &'a [u8], depth: u8) -> Option<&'a [u8]> {
    if depth > 64 {
        return None;
    }
    let input = cursor.trim_ascii_start();
    let len = match input.first()? {
        b'[' | b'<' if input.starts_with(b"<<") || input.starts_with(b"[") => {
            let (open, close) = if input[0] == b'[' {
                (1, b"]".as_slice())
            } else {
                (2, b">>".as_slice())
            };
            let mut tail = &input[open..];
            while !tail.trim_ascii_start().starts_with(close) {
                token(&mut tail, depth + 1)?;
            }
            input.len() - tail.trim_ascii_start().len() + close.len()
        }
        b'<' => input.iter().position(|c| *c == b'>')? + 1,
        b'(' => {
            let mut n = 1;
            let mut i = 1;
            while n > 0 {
                match input.get(i)? {
                    b'\\' => i += 1,
                    b'(' => n += 1,
                    b')' => n -= 1,
                    _ => {}
                }
                i += 1;
            }
            i
        }
        _ => {
            let start = usize::from(input[0] == b'/');
            let end = start
                + input[start..]
                    .iter()
                    .position(|c| c.is_ascii_whitespace() || b"/[]<>()".contains(c))?;
            if end == 0 {
                return None;
            }
            if input[end..].starts_with(b" 0 R") {
                end + 4
            } else {
                end
            }
        }
    };
    *cursor = input.get(len..)?;
    input.get(..len)
}
