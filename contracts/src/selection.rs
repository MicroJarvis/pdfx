use crate::{ErrorCode, GeometryVersion, PageIndex, Point, Rect};
use serde::{Deserialize, Serialize};

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Quad(pub [[f64; 2]; 4]);

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextEvidence {
    pub ordinal: u32,
    pub anchor_id: String,
    pub page_index: PageIndex,
    pub geometry_version: GeometryVersion,
    pub bbox: Rect,
    pub quads: Vec<Quad>,
    pub text: String,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextSelection {
    pub group_id: String,
    pub evidence: Vec<TextEvidence>,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextSelectionInput {
    pub start_page: u32,
    pub start_uv: [f64; 2],
    pub end_page: u32,
    pub end_uv: [f64; 2],
}

impl TextSelectionInput {
    pub fn validate(
        self,
        page_count: u32,
    ) -> Result<(PageIndex, [f64; 2], PageIndex, [f64; 2]), ErrorCode> {
        let start = PageIndex::new(self.start_page, page_count)?;
        let end = PageIndex::new(self.end_page, page_count)?;
        let start_uv = Point::try_from(self.start_uv)
            .map_err(|_| ErrorCode::GeometryUnsafe)?
            .uv();
        let end_uv = Point::try_from(self.end_uv)
            .map_err(|_| ErrorCode::GeometryUnsafe)?
            .uv();
        Ok((start, start_uv, end, end_uv))
    }
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CropPreview {
    pub binary_id: String,
    pub mime: String,
    pub byte_length: usize,
    pub width: u32,
    pub height: u32,
    pub pixel_rect: [u32; 4],
    pub page_index: PageIndex,
    pub geometry_version: GeometryVersion,
    pub bbox: Rect,
}

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CropInput {
    pub page_index: u32,
    pub geometry_version: GeometryVersion,
    pub bbox: [f64; 4],
    pub dpi: u32,
}

impl CropInput {
    pub fn validate(self, page_count: u32) -> Result<(PageIndex, Rect), ErrorCode> {
        let page = PageIndex::new(self.page_index, page_count)?;
        let rect = Rect::try_from(self.bbox).map_err(|_| ErrorCode::GeometryUnsafe)?;
        if !(72..=288).contains(&self.dpi) {
            return Err(ErrorCode::BadInput);
        }
        Ok((page, rect))
    }
}
