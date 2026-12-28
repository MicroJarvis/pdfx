use serde::{Deserialize, Serialize};

/// Extension point only. No provider is installed or invoked by the index.
/// Implementations receive a local, explicitly selected crop, never a path.
pub trait OcrProvider {
    fn recognize(&self, crop_png: &[u8]) -> Result<String, pdfx_contracts::ErrorCode>;
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum PageKind {
    #[default]
    Blank,
    Graphic,
    Scan,
    Text,
    Mixed,
    Corrupted,
    Limited,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostic {
    pub kind: PageKind,
    pub image_percent: u8,
    pub hidden: u32,
    pub undecodable: u32,
    /// No unreliable text is persisted, only its visual exclusion boxes.
    pub corrupted: Vec<[f64; 4]>,
}

impl Diagnostic {
    pub fn valid(&self) -> bool {
        self.image_percent <= 100
            && self.corrupted.len() <= super::MAX_CHARS
            && self
                .corrupted
                .iter()
                .all(|&r| pdfx_contracts::Rect::try_from(r).is_ok())
    }
    pub fn intersects(&self, [l, t, r, b]: [f64; 4]) -> bool {
        self.corrupted
            .iter()
            .any(|&[x, y, u, v]| x < r && u > l && y < b && v > t)
    }
    pub fn hint(&self) -> &'static str {
        match self.kind {
            PageKind::Scan => "扫描页，缺少可检索文字。请手动框选原图，确认后发送。",
            PageKind::Corrupted => {
                "corrupted · 文字层损坏，已隔离异常块。划词、引用和翻译仅用可读文字，请手动框选原图。"
            }
            PageKind::Limited => "文字密度超过索引上限，请手动框选原图。",
            _ if self.hidden > 0 => "已排除疑似隐藏文字。",
            _ => "",
        }
    }
}

pub fn suspicious(c: char) -> bool {
    matches!(c, '\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{ffffd}' | '\u{100000}'..='\u{10fffd}' | '\u{fffd}'..='\u{ffff}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        || c.is_control()
}
