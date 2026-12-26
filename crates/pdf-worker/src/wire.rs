//! Each pipe frame is a u32 BE JSON length, JSON, then exactly the declared raw bytes.
use pdfx_contracts::{ErrorCode, PageIndex, stream::Envelope};
use serde::{Deserialize, Serialize};

pub const HEADER_LIMIT: usize = 4 * 1024 * 1024;
pub const FILE_LIMIT: usize = 256 * 1024 * 1024;
pub const PAGE_LIMIT: usize = 10_000;
pub const TILE: u32 = 1024;

#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Frame<T> {
    pub envelope: Envelope,
    pub body: T,
}

#[derive(Serialize, Deserialize, Debug)]
pub enum Command {
    Health,
    Open { size: usize },
    Extract { page_index: u32 },
    Render(Render),
}

#[derive(Serialize, Deserialize, Debug)]
pub enum Response {
    Ready,
    Opened { access: Access, pages: Vec<Page> },
    Extracted { page_index: u32, size: usize },
    Rendered(Bitmap),
}

pub type Reply = Result<Response, ErrorCode>;

/// All observations are mandatory on every open, including snapshot recovery.
/// Both PDFium permission APIs specify 0xffffffff for an unprotected document.
#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
#[serde(deny_unknown_fields)]
pub struct Access {
    pub encrypted: bool,
    pub allows_copying: bool,
    pub revision: i32,
    pub permissions: u32,
    pub user_permissions: u32,
}

impl Access {
    pub fn check(self) -> Result<(), ErrorCode> {
        if self.encrypted || self.revision != -1 {
            return Err(ErrorCode::PdfLocked);
        }
        if !self.allows_copying || self.permissions != u32::MAX || self.user_permissions != u32::MAX
        {
            return Err(ErrorCode::Denied);
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Page {
    pub geometry_version: pdfx_contracts::GeometryVersion,
    pub page_index: u32,
    pub width: f64,
    pub height: f64,
    pub user_unit: f64,
    pub pdf_rotate: u16,
    pub media_box: [f64; 4],
    pub crop_box: [f64; 4],
}

impl Page {
    pub fn visual_points(&self) -> [f64; 2] {
        let [ml, mb, mr, mt] = self.media_box;
        let [cl, cb, cr, ct] = self.crop_box;
        let width = (mr.min(cr) - ml.max(cl)) * self.user_unit;
        let height = (mt.min(ct) - mb.max(cb)) * self.user_unit;
        if matches!(self.pdf_rotate, 90 | 270) {
            [height, width]
        } else {
            [width, height]
        }
    }

    pub fn validate(&self, expected: PageIndex) -> Result<(), ErrorCode> {
        let valid =
            |[l, b, r, t]: [f64; 4]| [l, b, r, t].iter().all(|v| v.is_finite()) && l < r && b < t;
        let [ml, mb, mr, mt] = self.media_box;
        let [cl, cb, cr, ct] = self.crop_box;
        if self.page_index != expected.get()
            || !(self.user_unit > 0. && self.user_unit <= 75000.)
            || [self.width, self.height] != self.visual_points()
            || ml.max(cl) >= mr.min(cr)
            || mb.max(cb) >= mt.min(ct)
            || !matches!(self.pdf_rotate, 0 | 90 | 180 | 270)
            || !valid(self.media_box)
            || !valid(self.crop_box)
            || !(0.0 < self.width
                && self.width <= 100_000.
                && 0.0 < self.height
                && self.height <= 100_000.)
        {
            return Err(ErrorCode::GeometryUnsafe);
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Render {
    pub page_index: u32,
    pub view_rev: u32,
    pub zoom: f64,
    pub dpr: f64,
    pub tile_origin: [u32; 2],
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Bitmap {
    pub page_index: u32,
    pub view_rev: u32,
    pub full_size: [u32; 2],
    pub tile_origin: [u32; 2],
    pub width: u32,
    pub height: u32,
}

impl Render {
    pub fn bitmap(&self, pages: &[Page]) -> Result<Bitmap, ErrorCode> {
        let index = PageIndex::new(self.page_index, pages.len() as u32)?;
        let page = &pages[index.get() as usize];
        page.validate(index)?;
        if !(0.01..=8.).contains(&self.zoom) || !(0.5..=4.).contains(&self.dpr) {
            return Err(ErrorCode::BadInput);
        }
        let scale = self.zoom * (96. / 72.);
        let full_size =
            [page.width, page.height].map(|v| ((v * scale * self.dpr).round() as u32).max(1));
        let [w, h] = full_size;
        let [x, y] = self.tile_origin;
        if x >= w || y >= h || !x.is_multiple_of(TILE) || !y.is_multiple_of(TILE) {
            return Err(ErrorCode::BadInput);
        }
        Ok(Bitmap {
            page_index: index.get(),
            view_rev: self.view_rev,
            full_size,
            tile_origin: self.tile_origin,
            width: (w - x).min(TILE),
            height: (h - y).min(TILE),
        })
    }
}
