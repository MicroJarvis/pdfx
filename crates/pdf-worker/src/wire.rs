//! Each pipe frame is a u32 BE JSON length, JSON, then exactly the declared raw bytes.
use pdfx_contracts::{ErrorCode, PageIndex, stream::Envelope};
use serde::{Deserialize, Serialize};

pub const HEADER_LIMIT: usize = 4 * 1024 * 1024;
pub const FILE_LIMIT: usize = 256 * 1024 * 1024;
pub const PAGE_LIMIT: usize = 10_000;
pub const TILE: u32 = 1024;

pub const MAX_GRAPHICS: usize = 8192;

#[derive(Serialize, Deserialize)]
pub struct Extraction {
    pub glyphs: Vec<pdfx_paper::Glyph>,
    pub features: pdfx_paper::academic::Features,
}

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
    Crop(CropRequest),
}

#[derive(Serialize, Deserialize, Debug)]
pub enum Response {
    Ready,
    Opened { access: Access, pages: Vec<Page> },
    Extracted { page_index: u32, size: usize },
    Rendered(Bitmap),
    Cropped(Crop),
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CropRequest {
    pub page_index: u32,
    pub bbox: [f64; 4],
    pub dpi: u32,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Crop {
    pub page_index: u32,
    pub pixel_rect: [u32; 4],
    pub bbox: [f64; 4],
    pub width: u32,
    pub height: u32,
    pub byte_length: usize,
}

impl CropRequest {
    pub fn bitmap(&self, pages: &[Page]) -> Result<Crop, ErrorCode> {
        let index = PageIndex::new(self.page_index, pages.len() as u32)?;
        let page = &pages[index.get() as usize];
        page.validate(index)?;
        if !(72..=288).contains(&self.dpi)
            || !self
                .bbox
                .iter()
                .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
            || self.bbox[0] >= self.bbox[2]
            || self.bbox[1] >= self.bbox[3]
        {
            return Err(ErrorCode::BadInput);
        }
        let scale = f64::from(self.dpi) / 72.;
        let full = [page.width, page.height].map(|v| (v * scale).round().max(1.) as u32);
        let [fw, fh] = full;
        let [u0, v0, u1, v1] = self.bbox;
        let snap = |v: f64, extent: u32| {
            let px = v * f64::from(extent);
            let nearest = px.round();
            if (px - nearest).abs() <= 1e-8 {
                nearest
            } else {
                px
            }
        };
        let x0 = snap(u0, fw).floor().clamp(0., f64::from(fw)) as u32;
        let y0 = snap(v0, fh).floor().clamp(0., f64::from(fh)) as u32;
        let x1 = snap(u1, fw).ceil().clamp(0., f64::from(fw)) as u32;
        let y1 = snap(v1, fh).ceil().clamp(0., f64::from(fh)) as u32;
        let width = x1.saturating_sub(x0);
        let height = y1.saturating_sub(y0);
        if width == 0
            || height == 0
            || width > 4096
            || height > 4096
            || u64::from(width) * u64::from(height) > 8_000_000
        {
            return Err(ErrorCode::Limit);
        }
        Ok(Crop {
            page_index: index.get(),
            pixel_rect: [x0, y0, x1, y1],
            bbox: self.bbox,
            width,
            height,
            byte_length: 0,
        })
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use pdfx_contracts::GeometryVersion;

    fn page(rotate: u16) -> Page {
        Page {
            geometry_version: GeometryVersion::VisualNormalizedV1,
            page_index: 0,
            width: 800.,
            height: 600.,
            user_unit: 1.,
            pdf_rotate: rotate,
            media_box: if matches!(rotate, 90 | 270) {
                [0., 0., 600., 800.]
            } else {
                [0., 0., 800., 600.]
            },
            crop_box: if matches!(rotate, 90 | 270) {
                [0., 0., 600., 800.]
            } else {
                [0., 0., 800., 600.]
            },
        }
    }

    #[test]
    fn crop_rounds_outward_and_keeps_rotation_in_page_geometry() {
        let p = page(90);
        let crop = CropRequest {
            page_index: 0,
            bbox: [0.55, 0.2, 0.75, 0.4],
            dpi: 216,
        }
        .bitmap(&[p])
        .unwrap();
        assert_eq!(crop.pixel_rect, [1320, 360, 1800, 720]);
        assert_eq!((crop.width, crop.height), (480, 360));
    }

    #[test]
    fn crop_rejects_invalid_bounds_and_pixel_budget() {
        let p = page(0);
        for bbox in [[0., 0., 0., 1.], [0., 0., 1.1, 1.], [f64::NAN, 0., 1., 1.]] {
            assert_eq!(
                CropRequest {
                    page_index: 0,
                    bbox,
                    dpi: 288
                }
                .bitmap(std::slice::from_ref(&p)),
                Err(ErrorCode::BadInput)
            );
        }
        assert_eq!(
            CropRequest {
                page_index: 0,
                bbox: [0., 0., 1., 1.],
                dpi: 72
            }
            .bitmap(&[p])
            .unwrap()
            .width,
            800
        );
    }

    #[test]
    fn crop_rejects_single_side_before_render_allocation() {
        let p = Page {
            geometry_version: GeometryVersion::VisualNormalizedV1,
            page_index: 0,
            width: 100_000.,
            height: 1.,
            user_unit: 1.,
            pdf_rotate: 0,
            media_box: [0., 0., 100_000., 1.],
            crop_box: [0., 0., 100_000., 1.],
        };
        assert_eq!(
            CropRequest {
                page_index: 0,
                bbox: [0., 0., 1., 1.],
                dpi: 288,
            }
            .bitmap(&[p]),
            Err(ErrorCode::Limit)
        );
    }
}
