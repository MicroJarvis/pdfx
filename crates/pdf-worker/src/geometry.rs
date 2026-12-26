//! Read only the page tree and its geometry entries. The syntax reader
//! resolves xrefs, incremental revisions and object streams. No access to
//! page content streams or image data is needed to build the page table.
use hayro_syntax::{
    Pdf,
    object::{Array, Dict, Number, ObjRef},
};
use pdfx_contracts::{ErrorCode, ErrorCode::GeometryUnsafe, PageIndex};
use pdfx_pdf_worker::wire::{PAGE_LIMIT, Page};
use std::{collections::HashMap, rc::Rc};

#[derive(Default, Copy, Clone)]
struct Inherited {
    media: Option<[f64; 4]>,
    crop: Option<[f64; 4]>,
    rotation: u16,
}

fn bounds(dict: &Dict<'_>, key: &str) -> Result<[f64; 4], ErrorCode> {
    let array = dict.get::<Array>(key).ok_or(GeometryUnsafe)?;
    let mut coords = array.iter::<Number>().map(|n| n.as_f64());
    let [x, y, right, top] = [
        coords.next().ok_or(GeometryUnsafe)?,
        coords.next().ok_or(GeometryUnsafe)?,
        coords.next().ok_or(GeometryUnsafe)?,
        coords.next().ok_or(GeometryUnsafe)?,
    ];
    if array.raw_iter().count() != 4 || ![x, y, right, top].iter().all(|v| v.is_finite()) {
        return Err(GeometryUnsafe);
    }
    Ok([x.min(right), y.min(top), x.max(right), y.max(top)])
}

// Resolve each intermediate node once, even when thousands of leaves share
// a large /Kids array. A missing entry may inherit, a malformed one may not.
fn inherited(
    dict: &Dict<'_>,
    parents: &mut HashMap<ObjRef, Inherited>,
    depth: usize,
) -> Result<Inherited, ErrorCode> {
    if depth > 128 {
        return Err(GeometryUnsafe);
    }
    let mut fields = if let Some(id) = dict.get_ref("Parent") {
        if let Some(parent) = parents.get(&id) {
            *parent
        } else {
            let parent = dict.get::<Dict>("Parent").ok_or(GeometryUnsafe)?;
            let values = inherited(&parent, parents, depth + 1)?;
            parents.insert(id, values);
            values
        }
    } else {
        Inherited::default()
    };
    if dict.contains_key("MediaBox") {
        fields.media = Some(bounds(dict, "MediaBox")?);
    }
    if dict.contains_key("CropBox") {
        fields.crop = Some(bounds(dict, "CropBox")?);
    }
    if dict.contains_key("Rotate") {
        let degrees = dict.get::<Number>("Rotate").ok_or(GeometryUnsafe)?.as_f64();
        if degrees % 90. != 0. {
            return Err(GeometryUnsafe);
        }
        fields.rotation = degrees.rem_euclid(360.) as u16;
    }
    Ok(fields)
}

pub fn read(bytes: Rc<Vec<u8>>) -> Result<Vec<Page>, ErrorCode> {
    let pdf = Pdf::new(bytes).map_err(|error| match error {
        hayro_syntax::LoadPdfError::Decryption(_) => ErrorCode::PdfLocked,
        _ => GeometryUnsafe,
    })?;
    let count = pdf.pages().len();
    if count > PAGE_LIMIT {
        return Err(ErrorCode::Limit);
    }
    let mut parents = HashMap::new();
    let mut pages = Vec::with_capacity(count);
    for (i, leaf) in pdf.pages().iter().enumerate() {
        let index = PageIndex::new(i as u32, count as u32)?;
        let dict = leaf.raw();
        let attrs = inherited(dict, &mut parents, 0)?;
        let media_box = attrs.media.ok_or(GeometryUnsafe)?;
        // UserUnit belongs to the page itself and is not inheritable.
        let user_unit = if dict.contains_key("UserUnit") {
            dict.get::<Number>("UserUnit")
                .ok_or(GeometryUnsafe)?
                .as_f64()
        } else {
            1.
        };
        let mut page = Page {
            geometry_version: pdfx_contracts::GeometryVersion::VisualNormalizedV1,
            page_index: index.get(),
            pdf_rotate: attrs.rotation,
            user_unit,
            media_box,
            crop_box: attrs.crop.unwrap_or(media_box),
            width: 0.,
            height: 0.,
        };
        [page.width, page.height] = page.visual_points();
        page.validate(index)?;
        pages.push(page);
    }
    Ok(pages)
}
