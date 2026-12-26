//! Page-local reading order over copied PDFium primitives. No PDF handles here.
use pdfx_contracts::{ErrorCode, Rect};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

mod layout;
pub use layout::Layout;

pub const MAX_CHARS: usize = 64_000;
pub const MAX_BYTES: usize = 16 << 20;

pub fn encode(value: &impl Serialize) -> Result<Vec<u8>, ErrorCode> {
    let bytes = bincode::serde::encode_to_vec(value, bincode::config::standard())
        .map_err(|_| ErrorCode::ProtocolError)?;
    if bytes.len() > MAX_BYTES {
        return Err(ErrorCode::Limit);
    }
    Ok(bytes)
}

pub fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, ErrorCode> {
    let (data, n) = bincode::serde::decode_from_slice(
        bytes,
        bincode::config::standard().with_limit::<MAX_BYTES>(),
    )
    .map_err(|_| ErrorCode::ProtocolError)?;
    if n != bytes.len() {
        return Err(ErrorCode::ProtocolError);
    }
    Ok(data)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Glyph {
    pub raw: u32,
    pub ch: char,
    pub bbox: [f64; 4],
    /// Clockwise quarter turns of the baseline in the visual page.
    pub turn: u8,
    pub baseline: f64,
    pub em: f64,
}

impl Glyph {
    pub fn valid(&self) -> bool {
        Rect::try_from(self.bbox).is_ok()
            && self.raw < MAX_CHARS as u32
            && self.turn < 4
            && self.baseline.is_finite()
            && self.em > 0.
            && self.em.is_finite()
            && !self.ch.is_control()
    }
    /// Top left, top right, bottom right, bottom left in local reading direction.
    pub fn quad(&self) -> [[f64; 2]; 4] {
        let [l, t, r, b] = self.bbox;
        let mut q = [[l, t], [r, t], [r, b], [l, b]];
        q.rotate_left(self.turn as usize);
        q
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Body,
    MarginArtifact,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Line {
    pub role: Role,
    pub glyphs: std::ops::Range<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PageText {
    pub page_index: u32,
    pub glyphs: Vec<Glyph>,
    pub lines: Vec<Line>,
    pub text: String,
    /// Unicode scalar offset -> index in glyphs. Generated breaks have no ink.
    pub source: Vec<Option<u32>>,
}

impl PageText {
    pub fn validate(&self, page: u32) -> Result<(), ErrorCode> {
        let mut end = 0;
        let mut seen = vec![false; MAX_CHARS];
        if self.page_index != page
            || self.glyphs.len() > MAX_CHARS
            || self.source.len() != self.text.chars().count()
            || !self
                .glyphs
                .iter()
                .all(|g| g.valid() && !std::mem::replace(&mut seen[g.raw as usize], true))
        {
            return Err(ErrorCode::ProtocolError);
        }
        let mut body = vec![false; self.glyphs.len()];
        for l in &self.lines {
            if l.glyphs.start != end || l.glyphs.is_empty() || l.glyphs.end as usize > body.len() {
                return Err(ErrorCode::ProtocolError);
            }
            end = l.glyphs.end;
            if l.role == Role::Body {
                body[l.glyphs.start as usize..end as usize].fill(true);
            }
        }
        if end as usize != body.len()
            || self
                .source
                .iter()
                .flatten()
                .any(|&i| body.get(i as usize) != Some(&true))
        {
            return Err(ErrorCode::ProtocolError);
        }
        Ok(())
    }

    pub fn locate(&self, offset: usize) -> Option<(usize, &Glyph)> {
        let i = (*self.source.get(offset)?)?;
        let line = self.lines.partition_point(|line| line.glyphs.end <= i);
        Some((line, &self.glyphs[i as usize]))
    }

    pub fn offsets(&self, raw: u32) -> impl Iterator<Item = usize> + '_ {
        self.source.iter().enumerate().filter_map(move |(i, g)| {
            (self.glyphs[g.as_ref().copied()? as usize].raw == raw).then_some(i)
        })
    }
}

/// Cross-page evidence, computed before publishing the definitive logical stream.
#[derive(Default)]
pub struct Context {
    edges: HashMap<(u8, String), Vec<u32>>,
    words: HashMap<String, u32>,
}

impl Context {
    pub fn observe(&mut self, page: &Layout) {
        for line in &page.lines {
            if let Some(edge) = line.edge() {
                self.edges.entry(edge).or_default().push(page.page_index);
            }
            for word in line
                .text
                .split(|c: char| !c.is_alphabetic() && !matches!(c, '-' | '‐'))
            {
                if !word.is_empty() {
                    *self
                        .words
                        .entry(word.to_lowercase().replace('‐', "-"))
                        .or_default() += 1;
                }
            }
        }
    }
    fn repeated(&self, key: (u8, String), page: u32) -> bool {
        self.edges
            .get(&key)
            .is_some_and(|pages| pages.iter().any(|&other| other.abs_diff(page) == 1))
    }
    fn keep_hyphen(&self, left: &str, right: &str) -> bool {
        let prefix = left
            .rsplit(|c: char| !c.is_alphabetic())
            .next()
            .unwrap_or("")
            .to_lowercase();
        let suffix = right
            .split(|c: char| !c.is_alphabetic())
            .next()
            .unwrap_or("")
            .to_lowercase();
        let joined = self
            .words
            .get(&format!("{prefix}{suffix}"))
            .copied()
            .unwrap_or(0);
        let compound = self
            .words
            .get(&format!("{prefix}-{suffix}"))
            .copied()
            .unwrap_or(0);
        if joined != compound {
            return compound > joined;
        }
        matches!(
            prefix.as_str(),
            "self"
                | "end"
                | "to"
                | "non"
                | "semi"
                | "cross"
                | "well"
                | "state"
                | "real"
                | "high"
                | "low"
                | "multi"
                | "pre"
                | "post"
                | "co"
                | "re"
        ) || left.ends_with("-to")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn layout(rows: &[(&str, u32, u32)]) -> Layout {
        let mut glyphs = vec![];
        for &(text, left, y) in rows {
            for (i, ch) in text.chars().enumerate() {
                let x = (left as usize + i * 6) as f64;
                let b = y as f64;
                glyphs.push(Glyph {
                    raw: glyphs.len() as u32,
                    ch,
                    bbox: [x / 600., (b - 8.) / 800., (x + 5.) / 600., b / 800.],
                    turn: 0,
                    baseline: b,
                    em: 10.,
                });
            }
        }
        Layout::new(0, glyphs, [600., 800.])
    }

    #[test]
    fn multiple_columns_and_unique_edge_content() {
        let input = layout(&[
            ("An original title", 180, 35),
            ("A", 40, 130),
            ("B", 40, 148),
            ("D", 200, 150),
            ("C", 200, 132),
            ("E", 430, 130),
            ("F", 430, 149),
        ]);
        let mut ctx = Context::default();
        ctx.observe(&input);
        let p = input.finish(&ctx);
        assert_eq!(p.text, "An original title\nA\nB\nC\nD\nE\nF");
    }

    #[test]
    fn separate_right_labels_but_preserve_numeric_content() {
        let rows = [
            ("1. Sample 2024", 15, 100),
            ("005", 573, 100),
            ("2. Sample 2025", 15, 120),
            ("010", 573, 120),
            ("3. Sample 2026", 15, 140),
            ("015", 573, 140),
            ("999 Unrelated", 10, 160),
        ];
        let page = layout(&rows).finish(&Context::default());
        assert_eq!(
            page.text,
            "1. Sample 2024\n2. Sample 2025\n3. Sample 2026\n999 Unrelated"
        );
        assert_eq!(
            page.lines
                .iter()
                .filter(|l| l.role == Role::MarginArtifact)
                .count(),
            3
        );
        page.validate(0).unwrap();
    }

    #[test]
    fn ligatures_hyphens_and_original_ranges() {
        let input = layout(&[
            ("oﬃce ﬁle ﬂow", 40, 100),
            ("con\u{ad}", 40, 120),
            ("trol", 40, 140),
            ("data‐", 40, 160),
            ("driven", 40, 180),
            ("end-to-", 40, 200),
            ("end", 40, 220),
        ]);
        let mut other = layout(&[("data-driven", 40, 100)]);
        other.page_index = 1;
        let mut ctx = Context::default();
        ctx.observe(&input);
        ctx.observe(&other);
        let page = input.finish(&ctx);
        assert_eq!(
            page.text,
            "office file flow\ncontrol\ndata‐driven\nend-to-end"
        );
        assert_eq!(page.offsets(1).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(page.locate(3).unwrap().1.ch, 'ﬃ');
        page.validate(0).unwrap();
        let mut data = encode(&page).unwrap();
        data.push(0);
        assert!(decode::<PageText>(&data).is_err());
    }
}
