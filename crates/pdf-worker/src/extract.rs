//! Serial, worker-only PDFium text access. Copy, then drop text before page.
use super::Open;
use pdfium_render::prelude::*;
use pdfx_contracts::{ErrorCode, ErrorCode::GeometryUnsafe, PageIndex};
use pdfx_geometry::Visible;
use pdfx_paper::{Glyph, MAX_CHARS, encode};
use pdfx_pdf_worker::wire::{Extraction, MAX_GRAPHICS, Reply, Response};

pub fn extract(doc: &Open<'_>, index: u32, payload: &mut Vec<u8>) -> Reply {
    doc.pdf.access.check()?;
    let id = PageIndex::new(index, doc.pages.len() as u32)?;
    let info = &doc.pages[id.get() as usize];
    let visible = Visible::new(
        info.media_box,
        info.crop_box,
        info.user_unit,
        info.pdf_rotate,
    )?;
    let page = doc
        .pdf
        .document()
        .pages()
        .get(index as i32)
        .map_err(|_| ErrorCode::Corrupt)?;
    if page.rotation().map_err(|_| GeometryUnsafe)?.as_degrees() as u16 != info.pdf_rotate {
        return Err(GeometryUnsafe);
    }
    let text = page.text().map_err(|_| ErrorCode::Corrupt)?;
    let count = text.len();
    if count < 0 {
        return Err(ErrorCode::Corrupt);
    }
    if count as usize > MAX_CHARS {
        return Err(ErrorCode::Limit);
    }
    let mut glyphs = Vec::with_capacity(count as usize);
    let [ml, mb, mr, mt] = info.media_box;
    let [cl, cb, cr, ct] = info.crop_box;
    for c in text.chars().iter() {
        let ch = match c.unicode_char() {
            Some('\u{2}' | '\u{fffe}') if c.is_hyphen().unwrap_or(false) => '-',
            Some(ch) if !ch.is_control() && ch != '\u{fffd}' => ch,
            _ => continue,
        };
        // Pinned pdfium-render 0.9.8 returns Ok(true) for native status 0 (valid).
        if c.is_generated().unwrap_or(true) || !c.has_unicode_map_error().unwrap_or(false) {
            continue;
        }
        let m = c.matrix().map_err(|_| GeometryUnsafe)?;
        let angle = (-m.b()).atan2(m.a()).to_degrees() / 90.;
        if !angle.is_finite() || (angle - angle.round()).abs() > 0.001 {
            // A tight axis-aligned box is not a reliable quad for skew text.
            continue;
        }
        let orientation = (angle.round() as i32).rem_euclid(4);
        let em = f64::from(c.unscaled_font_size().value * m.c().hypot(m.d())) * info.user_unit;
        let (x, y) = c.origin().map_err(|_| GeometryUnsafe)?;
        let (x, y) = (f64::from(x.value), f64::from(y.value));
        let baseline = match orientation {
            0 => mt.min(ct) - y,
            1 => mr.min(cr) - x,
            2 => y - mb.max(cb),
            _ => x - ml.max(cl),
        } * info.user_unit;
        let bounds = |r: PdfRect| {
            [
                r.left().value,
                r.bottom().value,
                r.right().value,
                r.top().value,
            ]
            .map(f64::from)
        };
        let tight = c.tight_bounds().map_err(|_| GeometryUnsafe)?;
        let raw = if ch.is_whitespace() || tight.width().value <= 0. || tight.height().value <= 0. {
            let Ok(loose) = c.loose_bounds() else {
                continue;
            };
            if loose.width().value <= 0. || loose.height().value <= 0. {
                continue;
            }
            bounds(loose)
        } else {
            bounds(tight)
        };
        let Some(rect) = visible.glyph(raw)? else {
            continue;
        };
        let g = Glyph {
            raw: c.index() as u32,
            ch,
            bbox: rect.bounds(),
            turn: ((orientation as u16 + info.pdf_rotate / 90) % 4) as u8,
            baseline,
            em,
        };
        if !g.valid() {
            return Err(GeometryUnsafe);
        }
        glyphs.push(g);
    }
    // Use the same crop, unit and intrinsic rotation as glyph extraction. No
    // image decoding, rendering or pixels cross the text indexing pipe.
    let mut graphics = Vec::new();
    if !glyphs.is_empty() {
        for object in page.objects().iter() {
            if matches!(object, PdfPageObject::Text(_)) {
                continue;
            }
            let Ok(quad) = object.bounds() else {
                continue;
            };
            let r = quad.to_rect();
            // Include hairlines whose geometric width or height is zero.
            let pad = 0.5 / info.user_unit;
            let raw = [
                f64::from(r.left().value) - pad,
                f64::from(r.bottom().value) - pad,
                f64::from(r.right().value) + pad,
                f64::from(r.top().value) + pad,
            ];
            let Ok(Some(rect)) = visible.glyph(raw) else {
                continue;
            };
            let [l, t, right, b] = rect.bounds();
            // Page-sized backgrounds and form containers aren't local figure
            // evidence. The renderer still checks each run's actual backdrop.
            if right - l > 0.95
                && b - t > 0.95
                && matches!(
                    object,
                    PdfPageObject::Path(_) | PdfPageObject::XObjectForm(_)
                )
            {
                continue;
            }
            graphics.push(rect.bounds());
            if graphics.len() == MAX_GRAPHICS {
                break;
            }
        }
    }
    *payload = encode(&Extraction { glyphs, graphics })?;
    Ok(Response::Extracted {
        page_index: index,
        size: payload.len(),
    })
}
