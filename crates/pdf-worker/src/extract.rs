//! Serial, worker-only PDFium text access. Copy, then drop text before page.
use super::Open;
use pdfium_render::prelude::*;
use pdfx_contracts::{ErrorCode, ErrorCode::GeometryUnsafe, PageIndex};
use pdfx_geometry::Visible;
use pdfx_paper::{Glyph, MAX_CHARS, PageKind, encode, suspicious};
use pdfx_pdf_worker::wire::{Extraction, MAX_GRAPHICS, Reply, Response};

use pdfx_paper::academic::{Bookmark, Features, Link, Target};

fn target(doc: &Open<'_>, dest: PdfDestination<'_>) -> Option<Target> {
    use PdfDestinationViewSettings::*;
    let page = dest.page_index().ok()? as u32;
    let p = doc.pages.get(page as usize)?;
    let visible = Visible::new(p.media_box, p.crop_box, p.user_unit, p.pdf_rotate).ok()?;
    let (x, y) = match dest.view_settings().ok()? {
        SpecificCoordinatesAndZoom(x, y, _) => (x, y),
        FitPageHorizontallyToWindow(y) | FitBoundsHorizontallyToWindow(y) => (None, y),
        FitPageToRectangle(r) => (Some(r.left()), Some(r.top())),
        _ => (None, None),
    };
    let point = y
        .and_then(|y| {
            visible
                .point([
                    x.map_or(p.media_box[0].max(p.crop_box[0]), |x| f64::from(x.value)),
                    f64::from(y.value),
                ])
                .ok()
        })
        .map(|p| p.uv());
    Some(Target {
        page,
        point,
        has_x: x.is_some(),
    })
}

fn destination(
    doc: &Open<'_>,
    direct: Option<PdfDestination<'_>>,
    action: Option<PdfAction<'_>>,
) -> Option<Target> {
    match action {
        Some(PdfAction::LocalDestination(a)) => target(doc, a.destination().ok()?),
        None => target(doc, direct?),
        _ => None,
    }
}

fn bookmarks(doc: &Open<'_>) -> Vec<Bookmark> {
    let mut path = Vec::new();
    let mut result = Vec::new();
    for item in doc.pdf.document().bookmarks().iter().take(512) {
        let parent = item.parent();
        while !path.is_empty() && path.last() != parent.as_ref() {
            path.pop();
        }
        if let Some(title) = item
            .title()
            .filter(|s| !s.trim().is_empty() && s.len() <= 512 && !s.chars().any(suspicious))
            && let Some(target) = destination(doc, item.destination(), item.action())
        {
            result.push(Bookmark {
                title,
                level: (path.len() + 1).min(12) as u8,
                target,
            });
        }
        path.push(item);
    }
    result
}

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
    let mut features = Features {
        size: info.visual_points(),
        ..Default::default()
    };
    if count as usize > MAX_CHARS {
        // A page-local limit must not abort the rest of the document.
        features.diagnostic.kind = PageKind::Limited;
        *payload = encode(&Extraction {
            glyphs: vec![],
            features,
        })?;
        return Ok(Response::Extracted {
            page_index: index,
            size: payload.len(),
        });
    }
    if index == 0 {
        features.bookmarks = bookmarks(doc);
    }
    for link in page.links().iter().take(512) {
        if let Ok(r) = link.rect()
            && let Some(target) = destination(doc, link.destination(), link.action())
            && let Ok(Some(rect)) = visible.glyph(
                [
                    r.left().value,
                    r.bottom().value,
                    r.right().value,
                    r.top().value,
                ]
                .map(f64::from),
            )
        {
            features.links.push(Link {
                bbox: rect.bounds(),
                target,
            });
        }
    }
    let mut glyphs = Vec::with_capacity(count as usize);
    let [ml, mb, mr, mt] = info.media_box;
    let [cl, cb, cr, ct] = info.crop_box;
    for c in text.chars().iter() {
        if c.is_generated().unwrap_or(true) {
            continue;
        }
        // Pinned pdfium-render 0.9.8 returns Ok(true) for native status 0 (valid).
        let ch = match c.unicode_char() {
            Some('\u{2}' | '\u{fffe}') if c.is_hyphen().unwrap_or(false) => '-',
            Some(ch) if c.has_unicode_map_error().unwrap_or(false) && !suspicious(ch) => ch,
            _ => char::REPLACEMENT_CHARACTER,
        };
        let m = c.matrix().map_err(|_| GeometryUnsafe)?;
        let angle = (-m.b()).atan2(m.a()).to_degrees() / 90.;
        if !angle.is_finite() || (angle - angle.round()).abs() > 0.001 {
            // A tight axis-aligned box is not a reliable quad for skew text.
            continue;
        }
        let orientation = (angle.round() as i32).rem_euclid(4);
        let em = f64::from(c.unscaled_font_size().value * m.c().hypot(m.d())) * info.user_unit;
        use PdfPageTextRenderMode::*;
        let invisible_ink = |color: PdfColor| {
            color.alpha() < 12 || color.red().min(color.green()).min(color.blue()) >= 250
        };
        let hidden = match c.render_mode() {
            Ok(Invisible | InvisibleClipping | Unknown) | Err(_) => true,
            Ok(StrokedUnfilled | StrokedUnfilledClipping) => {
                c.stroke_color().is_ok_and(invisible_ink)
            }
            Ok(FilledThenStroked | FilledThenStrokedClipping) => {
                c.fill_color().is_ok_and(invisible_ink) && c.stroke_color().is_ok_and(invisible_ink)
            }
            _ => c.fill_color().is_ok_and(invisible_ink),
        };
        if hidden || em < 2.0 {
            features.diagnostic.hidden += 1;
            continue;
        }
        if suspicious(ch) {
            features.diagnostic.undecodable += 1;
        }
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
            features.diagnostic.hidden += 1;
            continue;
        };
        let name = c.font_name().to_ascii_lowercase();
        let bold = name.contains("bold")
            || name.contains("cmbx")
            || name.contains("semibold")
            || name.contains("medium")
            || matches!(
                c.font_weight(),
                Some(
                    PdfFontWeight::Weight500
                        | PdfFontWeight::Weight600
                        | PdfFontWeight::Weight700Bold
                        | PdfFontWeight::Weight800
                        | PdfFontWeight::Weight900
                )
            );
        let italic = name.contains("italic")
            || name.contains("oblique")
            || name.contains("cmmi")
            || name.contains("mathit");
        let math = [
            "math",
            "cmmi",
            "cmsy",
            "cmex",
            "mtmi",
            "stix",
            "symbol",
            "cambria",
            "latinmodern",
        ]
        .iter()
        .any(|font| name.contains(font))
            || matches!(ch, 'α'..='ω' | 'Α'..='Ω' | '∑' | '∫' | '∞' | '≤' | '≥' | '±' | '×' | '÷');
        let g = Glyph {
            raw: c.index() as u32,
            ch,
            bbox: rect.bounds(),
            turn: ((orientation as u16 + info.pdf_rotate / 90) % 4) as u8,
            baseline,
            em,
            bold,
            italic,
            math,
        };
        if !g.valid() {
            return Err(GeometryUnsafe);
        }
        if bold {
            features.bold.push(g.raw);
        }
        if italic {
            features.italic.push(g.raw);
        }
        if math {
            features.math.push(g.raw);
        }
        glyphs.push(g);
    }
    // Use the same crop, unit and intrinsic rotation as glyph extraction. No
    // image decoding, rendering or pixels cross the text indexing pipe.
    let mut graphics = Vec::new();
    // Discrete union, so repeated or tiled images do not inflate coverage.
    let mut coverage = [0_u64; 64];
    {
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
            if matches!(object, PdfPageObject::Image(_)) {
                let cell = |value: f64| (value * 64.).round() as usize;
                let mask = u64::MAX.checked_shl(cell(l) as u32).unwrap_or(0)
                    & u64::MAX.checked_shr((64 - cell(right)) as u32).unwrap_or(0);
                for row in &mut coverage[cell(t)..cell(b)] {
                    *row |= mask;
                }
            }
            graphics.push(rect.bounds());
            if graphics.len() == MAX_GRAPHICS {
                break;
            }
        }
    }
    features.diagnostic.image_percent =
        (coverage.iter().map(|x| x.count_ones()).sum::<u32>() * 100 / 4096) as u8;
    features.graphics = graphics;
    *payload = encode(&Extraction { glyphs, features })?;
    Ok(Response::Extracted {
        page_index: index,
        size: payload.len(),
    })
}
