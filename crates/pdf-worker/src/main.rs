//! The entire native engine lifetime, including Drop, lives on this thread.
mod page_units;
use pdfium_render::prelude::*;
use pdfx_contracts::{ErrorCode, PageIndex, stream::Cursor};
use pdfx_pdf_worker::wire::*;
use std::{
    collections::HashSet,
    io::{self, Read, Write},
    path::PathBuf,
};

fn load() -> Result<Pdfium, &'static str> {
    let path = PathBuf::from(std::env::var_os("HOME").ok_or("missing HOME")?)
        .join("Library/Caches/com.microjarvis.pdfx/pdfium-8179-mac-arm64/lib/libpdfium.dylib");
    let bytes = std::fs::read(&path).map_err(|_| "run scripts/install-pdfium.sh")?;
    if pdfx_pdf_worker::sha256(&bytes)
        != "fa68216ccec6dbdd3b9f46d7a8c921ebfdf942dd542c8f816738b87fcd0018b8"
    {
        return Err("PDFium checksum mismatch");
    }
    Ok(Pdfium::new(
        Pdfium::bind_to_library(path).map_err(|_| "PDFium binding failed")?,
    ))
}

struct Open<'a> {
    document: PdfDocument<'a>,
    pages: Vec<Page>,
    epoch: u32,
}

fn bounds(b: PdfPageBoundaryBox) -> [f64; 4] {
    let r = b.bounds;
    let [x, y, x2, y2] = [r.left(), r.bottom(), r.right(), r.top()].map(|p| f64::from(p.value));
    [x.min(x2), y.min(y2), x.max(x2), y.max(y2)]
}

fn open(engine: &Pdfium, bytes: Vec<u8>, epoch: u32) -> Result<Open<'_>, ErrorCode> {
    let document = engine
        .load_pdf_from_byte_vec(bytes, None)
        .map_err(|error| match error {
            PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => {
                ErrorCode::PdfLocked
            }
            _ => ErrorCode::Corrupt,
        })?;
    let count = document.pages().len();
    if count <= 0 {
        return Err(ErrorCode::Corrupt);
    }
    if count as usize > PAGE_LIMIT {
        return Err(ErrorCode::Limit);
    }
    let mut pages = Vec::with_capacity(count as usize);
    for i in 0..count {
        let index = PageIndex::new(i as u32, count as u32)?;
        let p = document.pages().get(i).map_err(|_| ErrorCode::Corrupt)?;
        let pdf_rotate = p
            .rotation()
            .map_err(|_| ErrorCode::GeometryUnsafe)?
            .as_degrees() as u16;
        // PDFium resolves inherited page entries on import. The scratch copy
        // is discarded after reading geometry and is never used for display.
        let mut scratch = engine
            .create_new_pdf()
            .map_err(|_| ErrorCode::GeometryUnsafe)?;
        scratch
            .pages_mut()
            .copy_page_from_document(&document, i, 0)
            .map_err(|_| ErrorCode::GeometryUnsafe)?;
        let user_unit = page_units::unit(&scratch, pdf_rotate)?;
        let resolved = scratch
            .pages()
            .get(0)
            .map_err(|_| ErrorCode::GeometryUnsafe)?;
        let media_box = bounds(
            resolved
                .boundaries()
                .media()
                .map_err(|_| ErrorCode::GeometryUnsafe)?,
        );
        let crop_box = resolved
            .boundaries()
            .crop()
            .map(bounds)
            .unwrap_or(media_box);
        let mut page = Page {
            page_index: index.get(),
            pdf_rotate,
            user_unit,
            media_box,
            crop_box,
            width: 0.,
            height: 0.,
        };
        [page.width, page.height] = page.visual_points();
        // Check the native extents against the effective boxes. Derive point
        // sizes from the boxes so a future unit-aware backend can't double U.
        for (native, points) in [
            (p.width().value, page.width),
            (p.height().value, page.height),
        ] {
            let native = f64::from(native);
            if ![points, points / user_unit]
                .iter()
                .any(|v| (v - native).abs() <= 1e-5 * v.max(1.))
            {
                return Err(ErrorCode::GeometryUnsafe);
            }
        }
        page.validate(index)?;
        pages.push(page);
    }
    Ok(Open {
        document,
        pages,
        epoch,
    })
}

fn render(doc: &Open<'_>, args: Render, pixels: &mut Vec<u8>) -> Reply {
    let info = args.bitmap(&doc.pages)?;
    let page = doc
        .document
        .pages()
        .get(info.page_index as i32)
        .map_err(|_| ErrorCode::Corrupt)?;
    let [w, h] = info.full_size;
    let [x, y] = info.tile_origin;
    // PDFium already accounts for CropBox and intrinsic rotation.
    let config = PdfRenderConfig::new()
        .set_target_size(w as i32, h as i32)
        .set_origin(-(x as i32), -(y as i32))
        .render_annotations(true);
    let mut tile = PdfBitmap::empty(info.width as i32, info.height as i32, PdfBitmapFormat::BGRA)
        .map_err(|_| ErrorCode::Limit)?;
    page.render_into_bitmap_with_config(&mut tile, &config)
        .map_err(|_| ErrorCode::Corrupt)?;
    *pixels = tile.as_rgba_bytes();
    Ok(Response::Rendered(info))
}

fn main() -> Result<(), &'static str> {
    let engine = load()?;
    let mut doc = None;
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    let mut seen = HashSet::new();
    let mut streams = HashSet::new();
    let mut epoch = 0;
    loop {
        let mut size = [0; 4];
        if input.read_exact(&mut size).is_err() {
            return Ok(());
        }
        let size = u32::from_be_bytes(size) as usize;
        if size > HEADER_LIMIT {
            return Err("oversize request");
        }
        let mut header = vec![0; size];
        input.read_exact(&mut header).map_err(|_| "broken pipe")?;
        let Frame { mut envelope, body }: Frame<Command> =
            serde_json::from_slice(&header).map_err(|_| "bad header")?;
        Cursor::new(&envelope).map_err(|_| "bad envelope")?;
        if envelope.epoch < epoch {
            return Err("old epoch");
        }
        if envelope.epoch > epoch {
            seen.clear();
            streams.clear();
            epoch = envelope.epoch;
        }
        if !seen.insert(envelope.request_id.clone()) || !streams.insert(envelope.stream_id.clone())
        {
            return Err("duplicate request");
        }
        let mut pixels = Vec::new();
        let reply = match body {
            Command::Health => Ok(Response::Ready),
            Command::Open { size } => {
                if size > FILE_LIMIT {
                    return Err("oversize snapshot");
                }
                let mut bytes = vec![0; size];
                input
                    .read_exact(&mut bytes)
                    .map_err(|_| "broken snapshot")?;
                doc = None;
                open(&engine, bytes, epoch).map(|opened| {
                    let response = Response::Opened(opened.pages.clone());
                    doc = Some(opened);
                    response
                })
            }
            Command::Render(args) => match &doc {
                Some(d) if d.epoch == epoch => render(d, args, &mut pixels),
                _ => Err(ErrorCode::StaleHandle),
            },
        };
        envelope.seq = 1;
        let data = serde_json::to_vec(&Frame {
            envelope,
            body: reply,
        })
        .map_err(|_| "bad reply")?;
        output
            .write_all(&(data.len() as u32).to_be_bytes())
            .and_then(|_| output.write_all(&data))
            .and_then(|_| output.write_all(&pixels))
            .and_then(|_| output.flush())
            .map_err(|_| "broken reply")?;
    }
}
