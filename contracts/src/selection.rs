use crate::{ErrorCode, GeometryVersion, PageIndex, Rect};
use serde::{Deserialize, Serialize};

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Quad(pub [[f64; 2]; 4]);

#[cfg_attr(test, derive(ts_rs::TS))]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TextEvidence {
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
