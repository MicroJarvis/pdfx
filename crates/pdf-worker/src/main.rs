//! The entire native engine lifetime, including Drop, lives on this thread.
mod access;
mod extract;
mod geometry;
mod tiles;
use pdfium_render::prelude::*;
use pdfx_contracts::{ErrorCode, stream::Cursor};
use pdfx_pdf_worker::wire::*;
use std::{
    collections::HashSet,
    io::{self, Read, Write},
    path::PathBuf,
    rc::Rc,
};

fn library(dir: &std::path::Path) -> Result<(PathBuf, Option<&'static str>), &'static str> {
    let name = Pdfium::pdfium_platform_library_name();
    if !cfg!(target_os = "macos") {
        // Adjacent pdfium.dll or libpdfium.so. Other platforms require a
        // reviewed pin and native permission checks in access.rs before use.
        return Ok((dir.join(name), None));
    }
    if dir.ends_with("Contents/MacOS") {
        // Never fall back to a development cache from inside an app.
        return Ok((
            dir.parent().unwrap().join("Frameworks").join(name),
            Some("86d2e58d323657951114751b3c994860fad20c7e2fe5121516834b62c37eac64"),
        ));
    }
    Ok((
        PathBuf::from(std::env::var_os("HOME").ok_or("missing HOME")?)
            .join("Library/Caches/com.microjarvis.pdfx/pdfium-8179-mac-arm64/lib")
            .join(name),
        Some("fa68216ccec6dbdd3b9f46d7a8c921ebfdf942dd542c8f816738b87fcd0018b8"),
    ))
}

fn load() -> Result<Pdfium, &'static str> {
    let exe = std::env::current_exe().map_err(|_| "missing worker executable")?;
    let (path, expected) = library(exe.parent().ok_or("missing worker directory")?)?;
    let expected = expected.ok_or("no reviewed PDFium runtime for this platform")?;
    let bytes = std::fs::read(&path).map_err(|_| "PDFium missing")?;
    if pdfx_pdf_worker::sha256(&bytes) != expected {
        return Err("PDFium checksum mismatch");
    }
    Ok(Pdfium::new(
        Pdfium::bind_to_library(path).map_err(|_| "PDFium binding failed")?,
    ))
}

struct Open<'a> {
    tiles: tiles::Tiles,
    pdf: access::CheckedPdf<'a>,
    pages: Vec<Page>,
    epoch: u32,
}

fn open(engine: &Pdfium, bytes: Vec<u8>, epoch: u32) -> Result<Open<'_>, ErrorCode> {
    let bytes = Rc::new(bytes);
    let pdf = access::CheckedPdf::load(engine, bytes.clone())?;
    let document = pdf.document();
    let count = document.pages().len();
    if count <= 0 {
        return Err(ErrorCode::Corrupt);
    }
    if count as usize > PAGE_LIMIT {
        return Err(ErrorCode::Limit);
    }
    let pages = geometry::read(bytes)?;
    if pages.len() != count as usize {
        return Err(ErrorCode::GeometryUnsafe);
    }
    for page in &pages {
        // FPDF_GetPageSizeByIndexF checks native geometry without loading
        // page contents. Only render and text requests may call FPDF_LoadPage.
        let size = document
            .pages()
            .page_size(page.page_index as i32)
            .map_err(|_| ErrorCode::GeometryUnsafe)?;
        for (native, points) in [
            (size.width().value, page.width),
            (size.height().value, page.height),
        ] {
            let native = f64::from(native);
            if ![points, points / page.user_unit]
                .iter()
                .any(|v| (v - native).abs() <= 1e-5 * v.max(1.))
            {
                return Err(ErrorCode::GeometryUnsafe);
            }
        }
    }
    Ok(Open {
        pdf,
        pages,
        epoch,
        tiles: tiles::Tiles::default(),
    })
}

// Render into the actual pipe/encoder buffer. Four-channel rows are already
// 32-bit aligned. Explicit RGB byte order matches as_rgba_bytes() without
// keeping a second full-size PDFium bitmap alive during PNG compression.
fn raster(
    page: &PdfPage<'_>,
    config: PdfRenderConfig,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, ErrorCode> {
    let len = width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(4))
        .ok_or(ErrorCode::Limit)?;
    let mut rgba = vec![0; len as usize];
    let mut bitmap = PdfBitmap::from_bytes(
        width as i32,
        height as i32,
        PdfBitmapFormat::BGRA,
        &mut rgba,
    )
    .map_err(|_| ErrorCode::Limit)?;
    page.render_into_bitmap_with_config(&mut bitmap, &config.set_reverse_byte_order(true))
        .map_err(|_| ErrorCode::Corrupt)?;
    drop(bitmap);
    Ok(rgba)
}

fn render(doc: &mut Open<'_>, args: Render, pixels: &mut Vec<u8>) -> Reply {
    let info = args.bitmap(&doc.pages)?;
    if let Some(hit) = doc.tiles.take(&info) {
        *pixels = hit;
        return Ok(Response::Rendered(info));
    }
    let page = doc
        .pdf
        .document()
        .pages()
        .get(info.page_index as i32)
        .map_err(|_| ErrorCode::Corrupt)?;
    if page
        .rotation()
        .map_err(|_| ErrorCode::GeometryUnsafe)?
        .as_degrees() as u16
        != doc.pages[info.page_index as usize].pdf_rotate
    {
        return Err(ErrorCode::GeometryUnsafe);
    }
    let [w, h] = info.full_size;
    let [x, y] = info.tile_origin;
    // PDFium already accounts for CropBox and intrinsic rotation.
    let config = PdfRenderConfig::new()
        .set_target_size(w as i32, h as i32)
        .set_origin(-(x as i32), -(y as i32))
        .render_annotations(true);
    *pixels = raster(&page, config, info.width, info.height)?;
    Ok(Response::Rendered(info))
}

fn crop(doc: &Open<'_>, args: CropRequest, png_bytes: &mut Vec<u8>) -> Reply {
    let mut info = args.bitmap(&doc.pages)?;
    let page = doc
        .pdf
        .document()
        .pages()
        .get(info.page_index as i32)
        .map_err(|_| ErrorCode::Corrupt)?;
    if page
        .rotation()
        .map_err(|_| ErrorCode::GeometryUnsafe)?
        .as_degrees() as u16
        != doc.pages[info.page_index as usize].pdf_rotate
    {
        return Err(ErrorCode::GeometryUnsafe);
    }
    let [x0, y0, _, _] = info.pixel_rect;
    let config = PdfRenderConfig::new()
        .set_target_size(
            ((doc.pages[info.page_index as usize].width * f64::from(args.dpi) / 72.).round()
                as i32)
                .max(1),
            ((doc.pages[info.page_index as usize].height * f64::from(args.dpi) / 72.).round()
                as i32)
                .max(1),
        )
        .set_origin(-(x0 as i32), -(y0 as i32))
        .render_annotations(true);
    let rgba = raster(&page, config, info.width, info.height)?;
    let mut encoder = png::Encoder::new(&mut *png_bytes, info.width, info.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|_| ErrorCode::IoFailed)?;
    writer
        .write_image_data(&rgba)
        .map_err(|_| ErrorCode::IoFailed)?;
    drop(writer);
    info.byte_length = png_bytes.len();
    if info.byte_length > 5 * 1024 * 1024 {
        return Err(ErrorCode::Limit);
    }
    Ok(Response::Cropped(info))
}

fn main() -> Result<(), &'static str> {
    let engine = load()?;
    // Initialize PDFium's system font mapper during engine startup. This
    // empty in-memory document is discarded before accepting any snapshot.
    if let Ok(mut blank) = engine.create_new_pdf() {
        let _ = blank.fonts_mut().helvetica();
    }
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
                // Retire the old engine state before allocating the next snapshot.
                doc = None;
                let mut bytes = vec![0; size];
                input
                    .read_exact(&mut bytes)
                    .map_err(|_| "broken snapshot")?;
                open(&engine, bytes, epoch).map(|opened| {
                    let response = Response::Opened {
                        access: opened.pdf.access,
                        pages: opened.pages.clone(),
                    };
                    doc = Some(opened);
                    response
                })
            }
            Command::Extract { page_index } => match &doc {
                Some(d) if d.epoch == epoch => extract::extract(d, page_index, &mut pixels),
                _ => Err(ErrorCode::StaleHandle),
            },
            Command::Render(args) => match &mut doc {
                Some(d) if d.epoch == epoch => render(d, args, &mut pixels),
                _ => Err(ErrorCode::StaleHandle),
            },
            Command::Crop(args) => match &doc {
                Some(d) if d.epoch == epoch => crop(d, args, &mut pixels),
                _ => Err(ErrorCode::StaleHandle),
            },
        };
        envelope.seq = 1;
        let data = serde_json::to_vec(&Frame {
            envelope,
            body: &reply,
        })
        .map_err(|_| "bad reply")?;
        output
            .write_all(&(data.len() as u32).to_be_bytes())
            .and_then(|_| output.write_all(&data))
            .and_then(|_| output.write_all(&pixels))
            .and_then(|_| output.flush())
            .map_err(|_| "broken reply")?;
        if let (Some(doc), Ok(Response::Rendered(info))) = (&mut doc, reply) {
            doc.tiles.put(info, pixels);
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn bundled_path_never_uses_the_development_cache() {
    let root = PathBuf::from("/moved folder/PDFX.app/Contents");
    let (library, pin) = library(&root.join("MacOS")).unwrap();
    assert_eq!(library, root.join("Frameworks/libpdfium.dylib"));
    assert!(pin.is_some());
}
