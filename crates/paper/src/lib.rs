//! Page-local reading order over copied PDFium primitives. No PDF handles here.
use pdfx_contracts::{ErrorCode, Rect};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

mod blocks;
pub use blocks::{InlineStyle, Paragraph};
mod excerpt;
mod quality;
pub use quality::{Diagnostic, OcrProvider, PageKind, suspicious};
mod layout;
pub use layout::Layout;

/// Keep the worker writer and library search reader in sync. Earlier indexes
/// can strand a short spanning tail in the left column.
pub const TEXT_CACHE_VERSION: &str = "pdfium-8179/visual-normalized-v1/paper-22/mask-10";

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
    /// Character-level style recovered from the PDFium text object.
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub italic: bool,
    /// Math fonts and symbols are protected from translation.
    #[serde(default)]
    pub math: bool,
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
    /// Stable page-local column assignment. 255 marks a spanning/ambiguous line.
    pub column_id: u8,
    /// Normalized visual interval occupied by this line within its column.
    pub column_interval: [f64; 2],
    /// Numbered section heads are isolated from following body text.
    pub heading: bool,
    /// Selectable and searchable, but unsafe to cover with a translation.
    pub overlaps_graphic: bool,
    pub role: Role,
    pub glyphs: std::ops::Range<u32>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PageText {
    pub diagnostic: Diagnostic,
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
        if !self.diagnostic.valid()
            || self.page_index != page
            || self.glyphs.len() > MAX_CHARS
            || self.source.len() != self.text.chars().count()
            || !self.glyphs.iter().all(|g| {
                g.valid()
                    && !suspicious(g.ch)
                    && !std::mem::replace(&mut seen[g.raw as usize], true)
            })
        {
            return Err(ErrorCode::ProtocolError);
        }
        let mut body = vec![false; self.glyphs.len()];
        for l in &self.lines {
            if l.glyphs.start != end
                || l.glyphs.is_empty()
                || l.glyphs.end as usize > body.len()
                || l.column_interval[0].is_nan()
                || l.column_interval[1].is_nan()
                || !(0. ..=1.).contains(&l.column_interval[0])
                || !(0. ..=1.).contains(&l.column_interval[1])
                || l.column_interval[0] >= l.column_interval[1]
            {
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

#[derive(Eq, Hash, PartialEq)]
enum Edge {
    Running(u8, String),
    Folio { bracketed: bool, offset: i64 },
}

#[derive(Clone, Copy)]
struct Occurrence {
    page: u32,
    position: [f64; 2],
}

/// Local evidence for running heads, folios and repeated marginal text.
pub const EDGE_RADIUS: u32 = 2;

#[derive(Default)]
pub struct Context {
    edges: HashMap<Edge, Vec<Occurrence>>,
    words: HashMap<String, u32>,
}

impl Context {
    pub fn observe_edges(&mut self, page: &Layout) {
        for line in &page.lines {
            if let Some((key, position)) = line.edge(page.page_index) {
                self.edges.entry(key).or_default().push(Occurrence {
                    page: page.page_index,
                    position,
                });
            }
        }
    }

    pub fn observe(&mut self, page: &Layout) {
        self.observe_edges(page);
        for line in &page.lines {
            for word in line
                .text
                .split(|c: char| !c.is_alphabetic() && !matches!(c, '-' | '‐' | '‑' | '−'))
            {
                if !word.is_empty() {
                    *self
                        .words
                        .entry(
                            word.to_lowercase()
                                .replace(['‐', '‑', '‐', '−'], "-")
                                .replace('\u{ad}', ""),
                        )
                        .or_default() += 1;
                }
            }
        }
    }
    // Window and batch callers supply the same two-page neighborhood.
    // Never infer a page-number series from the shape of a single token.
    fn repeated(&self, line: &layout::Segment, page: u32) -> bool {
        let Some((edge, [x, y])) = line.edge(page) else {
            return false;
        };
        let Some(hits) = self.edges.get(&edge) else {
            return false;
        };
        let mut before = [false; EDGE_RADIUS as usize];
        let mut after = [false; EDGE_RADIUS as usize];
        for hit in hits {
            let delta = hit.page.abs_diff(page);
            if delta == 0
                || delta > EDGE_RADIUS
                || (hit.position[0] - x).abs() > 0.015
                || (hit.position[1] - y).abs() > 0.005
            {
                continue;
            }
            match edge {
                Edge::Running(margin, _) => {
                    if delta == 1 || margin == 3 {
                        return true;
                    }
                }
                Edge::Folio { .. } => {
                    let side = if hit.page < page {
                        &mut before
                    } else {
                        &mut after
                    };
                    side[delta as usize - 1] = true;
                }
            }
        }
        (before[0] && before[1]) || (after[0] && after[1]) || (before[0] && after[0])
    }

    pub fn needs_edge_evidence(&self, page: &Layout) -> bool {
        page.lines.iter().any(|line| {
            line.edge(page.page_index).is_some() && !self.repeated(line, page.page_index)
        })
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
            (prefix.as_str(), suffix.as_str()),
            ("self", "supervised")
                | ("self", "contained")
                | ("self", "attention")
                | ("text-to", "world")
                | ("text-to", "text")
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
                    bold: false,
                    italic: false,
                    math: false,
                });
            }
        }
        Layout::new(0, glyphs, [600., 800.])
    }

    fn visual_glyph(raw: u32, ch: char, x: f64, baseline: f64, turn: u8, bold: bool) -> Glyph {
        let width = if turn.is_multiple_of(2) { 600. } else { 800. };
        let height = if turn.is_multiple_of(2) { 800. } else { 600. };
        let bbox = match turn {
            0 => [
                x / width,
                (baseline - 8.) / height,
                (x + 5.) / width,
                baseline / height,
            ],
            1 => [
                (baseline - 8.) / height,
                x / width,
                baseline / height,
                (x + 5.) / width,
            ],
            2 => [
                1. - (x + 5.) / width,
                (baseline - 8.) / height,
                1. - x / width,
                baseline / height,
            ],
            _ => [
                (baseline - 8.) / height,
                1. - (x + 5.) / width,
                baseline / height,
                1. - x / width,
            ],
        };
        Glyph {
            raw,
            ch,
            bbox,
            turn,
            baseline,
            em: 10.,
            bold,
            italic: false,
            math: false,
        }
    }

    fn push_visual_row(
        glyphs: &mut Vec<Glyph>,
        text: &str,
        x: f64,
        baseline: f64,
        turn: u8,
        bold: bool,
        trailing_space: bool,
    ) {
        let mut x = x;
        for ch in text.chars() {
            glyphs.push(visual_glyph(
                glyphs.len() as u32,
                ch,
                x,
                baseline,
                turn,
                bold,
            ));
            x += 6.;
        }
        if trailing_space {
            glyphs.push(visual_glyph(
                glyphs.len() as u32,
                ' ',
                x,
                baseline,
                turn,
                false,
            ));
        }
    }

    fn trailing_space_two_column_page(turn: u8) -> PageText {
        let width = if turn.is_multiple_of(2) { 600. } else { 800. };
        let left_x = width * 0.08;
        let right_x = width * 0.58;
        let mut glyphs = Vec::new();
        push_visual_row(
            &mut glyphs,
            "Morphology analysis",
            right_x,
            130.,
            turn,
            true,
            false,
        );
        for (index, baseline) in [170., 184., 198., 212., 226., 240.].into_iter().enumerate() {
            push_visual_row(
                &mut glyphs,
                &format!("Nature methods reveal stable form {index}"),
                left_x,
                baseline,
                turn,
                false,
                index != 5,
            );
            push_visual_row(
                &mut glyphs,
                &format!("analysis remains reproducible {index}"),
                right_x,
                baseline,
                turn,
                false,
                false,
            );
        }
        Layout::new(0, glyphs, [600., 800.]).finish(&Context::default())
    }

    fn justified_single_column_probe(turn: u8) -> PageText {
        let width = if turn.is_multiple_of(2) { 600. } else { 800. };
        let left_x = width * 0.08;
        let right_x = width * 0.60;
        let mut glyphs = Vec::new();
        for (index, baseline) in [170., 188., 206., 224., 242., 260.].into_iter().enumerate() {
            push_visual_row(
                &mut glyphs,
                &format!("Single column justified left {index}"),
                left_x,
                baseline,
                turn,
                false,
                true,
            );
            push_visual_row(
                &mut glyphs,
                &format!("wide spacing probe {index}"),
                right_x,
                baseline,
                turn,
                false,
                false,
            );
        }
        for baseline in [197., 233.] {
            push_visual_row(
                &mut glyphs,
                "This single column line crosses the middle with ordinary prose and continues",
                left_x,
                baseline,
                turn,
                false,
                false,
            );
        }
        Layout::new(0, glyphs, [600., 800.]).finish(&Context::default())
    }

    fn dentalgen_gutter_probe(turn: u8) -> PageText {
        let left_x = 60.;
        let right_x = 306.;
        let mut glyphs = Vec::new();
        push_visual_row(
            &mut glyphs,
            "Morphology analysis",
            right_x,
            130.,
            turn,
            true,
            false,
        );
        for (index, baseline) in [170., 184., 198., 212., 226., 240.].into_iter().enumerate() {
            let left = if index == 0 {
                "3D generations left body evidence row 0"
            } else if index == 1 {
                "DentalGEN is trained left body evidence"
            } else {
                "left column body evidence row 0 stable"
            };
            push_visual_row(&mut glyphs, left, left_x, baseline, turn, false, false);
            push_visual_row(
                &mut glyphs,
                &format!("right column body evidence row {index} stable"),
                right_x,
                baseline,
                turn,
                false,
                false,
            );
        }
        Layout::new(0, glyphs, [600., 800.]).finish(&Context::default())
    }

    #[test]
    fn explicit_trailing_spaces_recover_true_two_columns_across_rotations() {
        for turn in 0..4 {
            let page = trailing_space_two_column_page(turn);
            page.validate(0)
                .unwrap_or_else(|error| panic!("turn={turn} {error:?}"));
            let mut left = 0;
            let mut right = 0;
            let mut heading = false;
            for (text, line) in page.text.lines().zip(&page.lines) {
                if text.starts_with("Nature methods") {
                    assert_eq!(line.column_id, 0, "turn={turn} {text}");
                    assert_eq!(line.column_interval[0], 0., "turn={turn} {text}");
                    left += 1;
                }
                if text.starts_with("analysis remains") {
                    assert_eq!(line.column_id, 1, "turn={turn} {text}");
                    assert_eq!(line.column_interval[1], 1., "turn={turn} {text}");
                    right += 1;
                }
                if text == "Morphology analysis" {
                    assert_eq!(line.column_id, 1, "turn={turn}");
                    heading = true;
                }
                assert!(!(text.starts_with("Nature methods") && text.contains("analysis remains")));
            }
            assert_eq!(left, 6, "turn={turn}");
            assert_eq!(right, 6, "turn={turn}");
            assert!(heading, "turn={turn}");
            assert!(page.lines.iter().any(|line| line.column_id == 0));
            assert!(page.lines.iter().any(|line| line.column_id == 1));
        }
    }

    #[test]
    fn justified_single_column_wide_spaces_never_create_a_gutter_across_rotations() {
        for turn in 0..4 {
            let page = justified_single_column_probe(turn);
            page.validate(0).unwrap();
            assert!(
                page.lines
                    .iter()
                    .all(|line| { line.column_id == 0 && line.column_interval == [0., 1.] }),
                "turn={turn} {:?}",
                page.lines
            );
            assert!(page.text.lines().all(|text| {
                !text.starts_with("Single column justified left")
                    || text.contains("wide spacing probe")
            }));
        }
    }

    #[test]
    fn dentalgen_scale_gutter_recovers_two_columns_across_rotations() {
        for turn in 0..4 {
            let page = dentalgen_gutter_probe(turn);
            page.validate(0).unwrap();
            let columns = page
                .lines
                .iter()
                .filter(|line| line.role == Role::Body)
                .map(|line| line.column_id)
                .collect::<std::collections::BTreeSet<_>>();
            assert!(columns.contains(&0), "turn={turn} {columns:?}");
            assert!(columns.contains(&1), "turn={turn} {columns:?}");
            assert!(page.text.lines().all(|text| {
                !text.starts_with("3D generations") || !text.contains("right column body")
            }));
            let blocks = page.translation_blocks([600., 800.]);
            let left = blocks
                .iter()
                .find(|block| block.source.starts_with("3D generations"))
                .unwrap();
            let right = blocks
                .iter()
                .find(|block| block.source.starts_with("Morphology analysis"))
                .unwrap();
            assert_eq!(left.column_id, 0, "turn={turn} {left:?}");
            assert_eq!(right.column_id, 1, "turn={turn} {right:?}");
            assert!(!left.source.contains("right column body"), "turn={turn}");
            assert!(!right.source.contains("3D generations"), "turn={turn}");
        }
    }

    #[test]
    fn private_use_and_replacement_runs_do_not_swallow_clear_neighbors() {
        let page = layout(&[
            ("Good text\u{e010}More text", 60, 100),
            ("X\u{e212}\u{e023}\u{fffd}", 60, 150),
            ("中文 α + ∑", 60, 190),
        ])
        .diagnose(Diagnostic::default(), false)
        .with_graphics(&[])
        .finish(&Context::default());
        assert_eq!(page.diagnostic.kind, PageKind::Corrupted);
        assert_eq!(page.diagnostic.corrupted.len(), 2);
        assert_eq!(page.text, "Good text\nMore text\n中文 α + ∑");
        page.validate(0).unwrap();
    }

    #[test]
    fn paragraphs_stop_at_gutters_figures_formulas_and_table_cells() {
        let indexed = layout(&[
            ("A spanning scientific title", 220, 35),
            ("First column starts", 40, 80),
            ("Second column starts", 330, 80),
            ("with another line.", 40, 94),
            ("with its own text.", 330, 94),
            ("x = ∑ y + 1", 40, 108),
            ("Mean score", 330, 108),
            ("12.7", 440, 108),
            ("More scientific prose.", 40, 122),
            ("Model error", 330, 122),
            ("10.2", 440, 122),
            ("Figure 1. New results.", 40, 310),
        ])
        .finish(&Context::default());
        let blocks = indexed.translation_blocks([600., 800.]);
        assert_eq!(
            blocks.iter().map(|p| p.source.as_str()).collect::<Vec<_>>(),
            [
                "A spanning scientific title",
                "First column starts with another line.",
                "More scientific prose.",
                "Figure 1. New results.",
                "Second column starts with its own text."
            ]
        );
        assert_eq!(blocks[1].lines.len(), 2);
        for b in blocks.iter().skip(1) {
            assert!(b.bbox[2] < 0.5 || b.bbox[0] > 0.5);
            assert!(b.bbox[3] <= 122. / 800. || b.bbox[1] >= 302. / 800.);
            assert!(b.bbox[3] <= 94. / 800. || b.bbox[1] >= 114. / 800.);
        }
        assert!(
            layout(&[])
                .finish(&Context::default())
                .translation_blocks([600., 800.])
                .is_empty()
        );
    }

    #[test]
    fn translation_blocks_preserve_character_styles_for_inline_markup() {
        let mut page =
            layout(&[("Bold italic scientific prose", 60, 100)]).finish(&Context::default());
        page.glyphs[0].bold = true;
        page.glyphs[1].bold = true;
        page.glyphs[2].italic = true;
        page.glyphs[3].math = true;
        let blocks = page.translation_blocks([600., 800.]);
        assert_eq!(blocks.len(), 1);
        assert!(blocks[0].styles.iter().any(|s| s.bold));
        assert!(blocks[0].styles.iter().any(|s| s.italic));
        assert!(blocks[0].styles.iter().any(|s| s.math));
    }

    // A persistent gutter below the spanning paragraph. Its right-hand rows
    // move behind all the left-hand rows during reading-order sorting.
    fn with_columns(mut rows: Vec<(&str, u32, u32)>) -> Layout {
        for y in [300, 312, 324] {
            rows.push(("Left column contains separate body text", 40, y));
            rows.push(("Right column contains separate body text", 325, y));
        }
        layout(&rows)
    }

    const SPAN: &str =
        "Abstract. A full width summary covers the central gutter and introduces the result";

    #[test]
    fn spanning_abstract_inherits_one_or_two_short_tails_only() {
        for n in 1..=2 {
            let mut rows = vec![(SPAN, 40, 100), ("with supporting evidence from", 40, 112)];
            if n == 2 {
                rows.push(("two experiments.", 40, 124));
            }
            let page = with_columns(rows).finish(&Context::default());
            page.validate(0).unwrap();
            assert!(
                page.lines[..=n]
                    .iter()
                    .all(|l| l.column_id == 255
                        && l.column_interval == page.lines[0].column_interval)
            );
            let blocks = page.translation_blocks([600., 800.]);
            assert_eq!(blocks.len(), 3);
            assert_eq!(blocks[0].lines.len(), n + 1);
            assert!(!blocks[0].heading);
            assert_eq!(blocks[1].column_id, 0);
            assert_eq!(blocks[2].column_id, 1);
            assert!(blocks[1].bbox[2] < blocks[2].bbox[0]);
        }
    }

    #[test]
    fn a_promoted_tail_cannot_bridge_two_full_width_paragraphs() {
        let page = with_columns(vec![
            (
                "This paragraph crosses the gutter by several words",
                40,
                100,
            ),
            ("and ends before the following paragraph.", 40, 112),
            ("New topic. Another paragraph crosses the gutter.", 40, 128),
        ])
        .finish(&Context::default());
        let blocks = page.translation_blocks([600., 800.]);
        assert_eq!(blocks[0].lines.len(), 2);
        assert_eq!(blocks[1].lines.len(), 1);
        assert!(blocks[1].source.starts_with("New topic."));
        assert_eq!([blocks[0].column_id, blocks[1].column_id], [255, 255]);
    }

    #[test]
    fn internal_table_gutter_must_not_reorder_two_columns_around_a_tail() {
        let mut rows = vec![
            ("Right column paragraph appears later.", 325, 90),
            ("This first line belongs to the left side", 40, 180),
            ("and continues in the same paragraph", 40, 192),
            ("to its end.", 40, 204),
        ];
        for y in [110, 122, 134] {
            rows.push(("First table value", 40, y));
            rows.push(("Other tabulated data", 170, y));
        }
        let page = layout(&rows)
            .with_graphics(&[[0.05, 0.12, 0.49, 0.18]])
            .finish(&Context::default());
        let blocks = page.translation_blocks([600., 800.]);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].lines.len(), 3);
        assert_eq!(blocks[0].column_id, 255);
        assert!(blocks[0].source.ends_with("to its end."));
        assert!(blocks[1].source.starts_with("Right column"));
    }

    #[test]
    fn right_peer_even_on_a_nearby_baseline_blocks_tail_promotion() {
        for dy in [0, 4] {
            let page = with_columns(vec![
                (SPAN, 40, 100),
                ("Left column starts here", 40, 112),
                ("Right column starts here", 325, 112 + dy),
                ("Another line in the left column", 40, 124),
            ])
            .finish(&Context::default());
            let blocks = page.translation_blocks([600., 800.]);
            assert_eq!(blocks[0].lines.len(), 1);
            assert_eq!(blocks[1].column_id, 0);
            assert_eq!(blocks[1].lines.len(), 2);
            assert!(
                blocks
                    .iter()
                    .any(|b| b.column_id == 1 && b.source.starts_with("Right column starts"))
            );
            assert!(
                !blocks
                    .iter()
                    .any(|b| b.source.contains("Left") && b.source.contains("Right"))
            );
        }
    }

    #[test]
    fn right_peer_tolerance_is_in_pdf_points() {
        for sign in [-1., 1.] {
            for (offset, expected) in [(4.95, 0), (4.950012207, 0), (4.95002, 0), (4.9505, 255)] {
                let mut glyphs = with_columns(vec![
                    (SPAN, 40, 100),
                    ("Left tail.", 40, 114),
                    ("Right peer.", 325, 114),
                ])
                .finish(&Context::default())
                .glyphs;
                // Feed f64 coordinates directly, without PDFium's f32 conversion.
                for g in &mut glyphs {
                    g.em = 11.;
                    if g.baseline == 114. && g.bbox[0] > 0.5 {
                        g.baseline += sign * offset;
                        g.bbox[1] += sign * offset / 800.;
                        g.bbox[3] += sign * offset / 800.;
                    }
                }
                let page = Layout::new(0, glyphs, [600., 800.]).finish(&Context::default());
                let (i, _) = page.locate(page.text.find("Left tail.").unwrap()).unwrap();
                assert_eq!(page.lines[i].column_id, expected, "{}", sign * offset);
            }
        }
    }

    #[test]
    fn spanning_tail_respects_new_sections_captions_pitch_indent_and_protected_ink() {
        for next in [
            "3.1. Method",
            "1. Introduction",
            "Figure 6",
            "Fig. 6. Results",
            "Table 2",
            "图 6",
            "表 2",
        ] {
            let page =
                with_columns(vec![(SPAN, 40, 100), (next, 40, 112)]).finish(&Context::default());
            assert_eq!(page.lines[1].column_id, 0, "{next}");
            let blocks = page.translation_blocks([600., 800.]);
            assert_eq!(blocks[0].source, SPAN);
            assert_eq!(blocks[1].source, next);
            assert_eq!(blocks[1].heading, next.starts_with(['3', '1']));
        }
        let split = |layout: Layout| {
            let page = layout.finish(&Context::default());
            assert_eq!(page.lines[1].column_id, 0);
            assert_eq!(page.translation_blocks([600., 800.])[0].lines.len(), 1);
        };
        for (left, y) in [(48, 112), (40, 117), (40, 107), (45, 112)] {
            split(with_columns(vec![
                (
                    "A complete spanning paragraph ends with a period across the page.",
                    40,
                    100,
                ),
                ("A separate paragraph.", left, y),
            ]));
        }
        let rows = || with_columns(vec![(SPAN, 40, 100), ("independent generation.", 40, 114)]);
        split(rows().with_graphics(&[[0.07, 102. / 800., 0.85, 103. / 800.]]));
        split(rows().with_graphics(&[[0.07, 108. / 800., 0.3, 109. / 800.]]));
        let mut glyphs = rows().finish(&Context::default()).glyphs;
        for em in [7., 13., 14.] {
            for g in glyphs.iter_mut().filter(|g| g.baseline == 114.) {
                g.em = em;
            }
            split(Layout::new(0, glyphs.clone(), [600., 800.]));
        }
        let mut display = layout(&[("$x=y$", 80, 104)])
            .finish(&Context::default())
            .glyphs;
        for g in &mut display {
            g.bbox[1] = 102. / 800.;
            g.raw += glyphs.len() as u32;
        }
        for g in glyphs.iter_mut().filter(|g| g.baseline == 114.) {
            g.em = 10.;
        }
        glyphs.extend(display);
        let page = Layout::new(0, glyphs, [600., 800.]).diagnose(Diagnostic::default(), false);
        assert_eq!(page.diagnostic.corrupted.len(), 1);
        split(page);
    }

    #[test]
    fn a_new_caption_breaks_in_the_same_column_but_a_wrapped_reference_does_not() {
        let page = layout(&[
            ("This comparison uses the methods of", 40, 100),
            ("Fig. 7; bands show the range of results.", 40, 112),
            ("Figure 6. A new comparison starts here.", 40, 124),
            ("Table 2. Summaries for all methods.", 40, 136),
        ])
        .finish(&Context::default());
        let blocks = page.translation_blocks([600., 800.]);
        assert_eq!(blocks.len(), 3);
        assert_eq!(blocks[0].lines.len(), 2);
        assert!(blocks[1].source.starts_with("Figure 6."));
        assert!(blocks[2].source.starts_with("Table 2."));
    }

    #[test]
    fn a_dense_figure_keeps_six_caption_lines_and_only_local_bold_labels() {
        let caption = [
            "Figure 5. A comparison of the generated views under different conditions in our study",
            "Top: Input observations and generated images are shown for each sample in this study",
            "Middle: We use the same conditions and compare the resulting images for all samples",
            "Bottom: The results are shown in order for the complete sequence of generated views",
            "The final setting uses the same camera positions but processes each view through",
            "independent generation.",
        ];
        let mut rows: Vec<_> = caption
            .iter()
            .enumerate()
            .map(|(i, &s)| (s, 40, 180 + 11 * i as u32))
            .collect();
        rows.push(("A Genuine Large Heading", 40, 270));
        for y in (48..156).step_by(9) {
            rows.push((
                "These small diagram labels outnumber the ordinary text glyphs on the page by far",
                40,
                y,
            ));
        }
        let mut glyphs = with_columns(rows).finish(&Context::default()).glyphs;
        let labels = ["Figure 5", "Top:", "Middle:", "Bottom:"];
        for g in &mut glyphs {
            let y = g.baseline as u32;
            if y < 160 {
                g.em = 5. + (y % 2) as f64;
            } else if y == 270 {
                g.em = 13.;
            } else if y < 270 {
                g.em = 9.;
                let i = ((y - 180) / 11) as usize;
                g.bold = labels
                    .get(i)
                    .is_some_and(|s| g.bbox[0] * 600. < 40. + 6. * s.len() as f64 - 1.);
            }
        }
        let page = Layout::new(0, glyphs, [600., 800.])
            .with_graphics(&[[0., 0., 1., 160. / 800.]])
            .finish(&Context::default());
        page.validate(0).unwrap();
        assert!(page.glyphs.iter().filter(|g| g.em <= 6.).count() > page.glyphs.len() / 2);
        let blocks = page.translation_blocks([600., 800.]);
        assert_eq!(blocks.len(), 4);
        let figure = &blocks[0];
        assert_eq!(figure.column_id, 255);
        assert_eq!(figure.lines.len(), 6);
        assert!(figure.lines[..5].iter().all(|b| b[0] < 0.5 && b[2] > 0.5));
        assert!(figure.lines[5][2] < 0.5);
        assert_eq!(figure.source, caption.join(" "));
        assert!(!figure.heading);
        assert_eq!(
            figure
                .styles
                .iter()
                .filter(|s| s.bold)
                .map(|s| &figure.source[s.start..s.end])
                .collect::<Vec<_>>(),
            labels
        );
        assert!(blocks[1].heading);
        assert_eq!(blocks[1].source, "A Genuine Large Heading");
        assert_eq!([blocks[2].column_id, blocks[3].column_id], [0, 1]);
    }

    #[test]
    fn size_alone_does_not_turn_captions_or_long_prose_into_headings() {
        for label in [
            "Figure 5. Results",
            "Fig. 5. Results",
            "Table 2. Results",
            "图 5. Results",
            "表 2. Results",
        ] {
            let mut page = with_columns(vec![
                (label, 40, 100),
                ("A genuine large title", 40, 135),
                ("continued on two rows", 40, 149),
                ("A longer passage starts here", 40, 190),
                ("and continues on a second row", 40, 204),
                ("and then on a third row.", 40, 218),
            ])
            .finish(&Context::default());
            for g in page.glyphs.iter_mut().filter(|g| g.baseline < 250.) {
                g.em = 13.;
            }
            let blocks = page.translation_blocks([600., 800.]);
            assert!(!blocks[0].heading, "{label}");
            assert!(blocks[1].heading && blocks[1].lines.len() == 2);
            assert!(!blocks[2].heading && blocks[2].lines.len() == 3);
        }
    }

    #[test]
    fn figure_caption_math_continuation_stays_in_one_paragraph() {
        let page = layout(&[
            (
                "Figure 3. Inference is improved by matching each block.",
                40,
                100,
            ),
            (
                "and a noisy copy \\tilde{b} of each block to match inference better.",
                40,
                114,
            ),
        ])
        .finish(&Context::default());
        let blocks = page.translation_blocks([600., 800.]);
        assert_eq!(blocks.len(), 1);
        assert!(blocks[0].source.contains("\\tilde{b}"));
    }

    #[test]
    fn local_side_by_side_figure_captions_keep_four_and_five_rows_separate() {
        let rows = vec![
            (
                "The full width introduction remains one paragraph above.",
                40,
                70,
            ),
            ("Figure 2. Left caption line one", 40, 150),
            ("Figure 3. Right caption line one", 320, 150),
            ("Left caption line two", 40, 162),
            ("Right caption line two", 320, 162),
            ("Left caption line three", 40, 174),
            ("Right caption line three", 320, 174),
            ("Left caption line four", 40, 186),
            ("Right caption line four", 320, 186),
            ("Right caption line five.", 320, 198),
            (
                "The full width conclusion remains one paragraph below.",
                40,
                240,
            ),
        ];
        let page = layout(&rows).finish(&Context::default());
        page.validate(0).unwrap();
        let blocks = page.translation_blocks([600., 800.]);
        let left = blocks
            .iter()
            .find(|block| block.source.starts_with("Figure 2."))
            .unwrap();
        let right = blocks
            .iter()
            .find(|block| block.source.starts_with("Figure 3."))
            .unwrap();
        assert_eq!(left.lines.len(), 4, "{left:?}");
        assert_eq!(right.lines.len(), 5, "{right:?}");
        assert_eq!(left.column_id, 0);
        assert_eq!(right.column_id, 1);
        assert!(left.column_interval[0] == 0. && left.column_interval[1] > 0.2);
        assert!(right.column_interval[0] < 0.8 && right.column_interval[1] == 1.);
        assert!(!left.source.contains("Figure 3."));
        assert!(!right.source.contains("Figure 2."));
        for block in blocks
            .iter()
            .filter(|block| block.source.starts_with("The full width"))
        {
            assert_eq!(block.column_id, 0);
            assert_eq!(block.column_interval, [0., 1.]);
        }
    }

    #[test]
    fn figure_caption_math_sentence_is_not_quarantined_as_display_formula() {
        let text = "(0, 1)^⊤ and approaches the free-space pole (0, -1)^⊤";
        let mut glyphs = layout(&[(text, 40, 120)])
            .finish(&Context::default())
            .glyphs;
        for glyph in &mut glyphs {
            glyph.italic = true;
            glyph.math = matches!(glyph.ch, '^' | '⊤' | '-');
        }
        let page = Layout::new(0, glyphs, [600., 800.]).diagnose(Diagnostic::default(), false);
        assert!(page.diagnostic.corrupted.is_empty());
        assert!(
            page.finish(&Context::default())
                .text
                .contains("free-space pole")
        );
    }

    #[test]
    fn detached_accent_belongs_to_its_letter_only() {
        let sample = |x: f64, mark: char, gap: f64| {
            let mut glyphs = layout(&[
                ("The experiment compares estimates", 320, 100),
                ("with a value near zero.", 320, 112),
            ])
            .finish(&Context::default())
            .glyphs;
            let mut accent = glyphs.last().unwrap().clone();
            accent.raw += 1;
            accent.ch = mark;
            accent.baseline = 109.36;
            accent.bbox = [
                x / 600.,
                (103. - gap) / 800.,
                (x + 3.) / 600.,
                (104. - gap) / 800.,
            ];
            glyphs.push(accent);
            let page = Layout::new(0, glyphs, [600., 800.])
                .diagnose(Diagnostic::default(), false)
                .with_graphics(&[])
                .finish(&Context::default());
            page.validate(0).unwrap();
            page.translation_blocks([600., 800.])
        };
        let blocks = sample(363., '˜', 1.4);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].lines.len(), 2);
        assert!(blocks[0].source.contains("v\u{303}alue"));
        // Off-center, detached vertically, or a standalone math operator.
        for (x, mark, gap) in [(365., '˜', 1.4), (363., '˜', 2.8), (363., '=', 1.4)] {
            assert_eq!(sample(x, mark, gap).len(), 2, "{x} {mark} {gap}");
        }
    }

    #[test]
    fn decimal_numbered_heading_stays_separate_from_same_column_body() {
        let page = layout(&[
            ("3.1. Autoregressive diffusion", 40, 100),
            ("Atlas is an autoregressive diffusion model.", 40, 114),
        ])
        .finish(&Context::default());
        let blocks = page.translation_blocks([600., 800.]);
        assert_eq!(blocks.len(), 2);
        assert!(blocks[0].heading);
        assert!(blocks[0].source.starts_with("3.1."));
        assert!(!blocks[1].heading);
    }

    #[test]
    fn display_formula_is_quarantined_before_translation_blocks() {
        let mut glyphs = Vec::new();
        for (index, ch) in r"\frac{a}{b} \prod_{i=1}^{n}".chars().enumerate() {
            let x = 180. + index as f64 * 2.;
            glyphs.push(Glyph {
                raw: index as u32,
                ch,
                bbox: [x / 600., 0.4, (x + 1.) / 600., 0.42],
                turn: 0,
                baseline: 336.,
                em: 10.,
                bold: false,
                italic: true,
                math: true,
            });
        }
        let page = Layout::new(0, glyphs, [600., 800.]).diagnose(Diagnostic::default(), false);
        assert_eq!(page.diagnostic.kind, PageKind::Corrupted);
        assert_eq!(page.diagnostic.corrupted.len(), 1);
        assert!(
            page.finish(&Context::default())
                .translation_blocks([600., 800.])
                .is_empty()
        );
    }

    #[test]
    fn structured_formula_with_scripts_and_right_label_is_quarantined() {
        let text = "G_Ω^out = G_θ(Ω, C_sem, C_spat, C_geom). (1)";
        let page = layout(&[(text, 90, 336)]).finish(&Context::default());
        let diagnosed =
            Layout::new(0, page.glyphs, [600., 800.]).diagnose(Diagnostic::default(), false);
        assert_eq!(diagnosed.diagnostic.kind, PageKind::Corrupted);
        assert!(
            diagnosed
                .finish(&Context::default())
                .translation_blocks([600., 800.])
                .is_empty()
        );
    }

    #[test]
    fn ordinary_math_sentence_with_scripts_remains_translatable() {
        let text =
            "The model maps each input through G_theta(x) and minimizes L_theta(x) over all views.";
        let page = layout(&[(text, 40, 360)]).finish(&Context::default());
        let diagnosed =
            Layout::new(0, page.glyphs, [600., 800.]).diagnose(Diagnostic::default(), false);
        assert!(diagnosed.diagnostic.corrupted.is_empty());
        assert!(
            diagnosed
                .finish(&Context::default())
                .translation_blocks([600., 800.])
                .iter()
                .any(|block| block.source.contains("minimizes"))
        );
    }

    #[test]
    fn same_baseline_bold_head_and_body_keep_one_natural_paragraph() {
        let mut glyphs = Vec::new();
        let mut push = |text: &str, left: f64, bold: bool| {
            for (offset, ch) in text.chars().enumerate() {
                let x = left + offset as f64 * 6.;
                glyphs.push(Glyph {
                    raw: glyphs.len() as u32,
                    ch,
                    bbox: [x / 600., 92. / 800., (x + 5.) / 600., 102. / 800.],
                    turn: 0,
                    baseline: 102.,
                    em: 10.,
                    bold,
                    italic: false,
                    math: false,
                });
            }
        };
        push("2 Related Work", 60., true);
        push("We introduce RICE", 60. + 13. * 6. + 16., false);
        let right_start = "2 Related Work".chars().count();
        glyphs[right_start + 3].italic = true;
        glyphs[right_start + 13].math = true;
        let page = Layout::new(0, glyphs, [600., 800.]).finish(&Context::default());
        page.validate(0).unwrap();
        let body_start = "2 Related Work".chars().count() + 1;
        for (offset, source) in page.source.iter().enumerate().skip(body_start) {
            assert_eq!(source, &Some((right_start + offset - body_start) as u32));
        }
        let blocks = page.translation_blocks([600., 800.]);
        assert_eq!(blocks.len(), 1);
        assert!(
            blocks[0]
                .source
                .contains("2 Related Work We introduce RICE")
        );
        assert_eq!(
            blocks[0]
                .styles
                .iter()
                .filter(|style| style.bold)
                .map(|style| (style.start, style.end))
                .collect::<Vec<_>>(),
            vec![(0, body_start)]
        );
        assert!(
            blocks[0].styles.iter().any(|style| style.italic
                && (style.start, style.end) == (body_start + 3, body_start + 4))
        );
        assert!(
            blocks[0].styles.iter().any(|style| style.math
                && (style.start, style.end) == (body_start + 13, body_start + 14))
        );
    }

    #[test]
    fn justified_single_column_line_keeps_stretched_word_gaps() {
        let mut glyphs = Vec::new();
        for (offset, ch) in "We introduce RICE".chars().enumerate() {
            let extra = if offset >= 10 {
                36.
            } else if offset >= 3 {
                18.
            } else {
                0.
            };
            let x = 60. + offset as f64 * 6. + extra;
            glyphs.push(Glyph {
                raw: glyphs.len() as u32,
                ch,
                bbox: [x / 600., 92. / 800., (x + 5.) / 600., 102. / 800.],
                turn: 0,
                baseline: 102.,
                em: 10.,
                bold: false,
                italic: false,
                math: false,
            });
        }
        let page = Layout::new(0, glyphs, [600., 800.]).finish(&Context::default());
        let blocks = page.translation_blocks([600., 800.]);
        assert_eq!(blocks.len(), 1);
        assert!(blocks[0].source.contains("RICE"));
    }

    #[test]
    fn small_caps_and_parenthesized_abbreviation_keep_a_hyphenated_paragraph() {
        let mut page = layout(&[
            ("We intro-", 40, 100),
            (
                "duce RICE (Rigid Invariant Camera Encoding), a camera",
                40,
                112,
            ),
            ("model for reconstruction.", 40, 124),
        ])
        .finish(&Context::default());
        let first_end = page.lines[0].glyphs.end as usize;
        for glyph in &mut page.glyphs[..first_end] {
            glyph.em = 8.;
        }
        let blocks = page.translation_blocks([600., 800.]);
        assert_eq!(blocks.len(), 1);
        assert_eq!(
            blocks[0].source,
            "We introduce RICE (Rigid Invariant Camera Encoding), a camera model for reconstruction."
        );
    }

    #[test]
    fn bottom_column_prose_without_terminal_punctuation_remains_translatable() {
        let page = layout(&[
            (
                "3D reconstruction. Early approaches fit statistical or learned",
                40,
                740,
            ),
            (
                "any order, so one model covers one input view to hundreds",
                430,
                740,
            ),
        ])
        .finish(&Context::default());
        let blocks = page.translation_blocks([600., 800.]);
        assert!(blocks.iter().any(|block| {
            block
                .source
                .contains("3D reconstruction. Early approaches fit statistical or learned")
        }));
        assert!(blocks.iter().any(|block| {
            block
                .source
                .contains("any order, so one model covers one input view to hundreds")
        }));
        assert!(page.lines.iter().all(|line| line.role == Role::Body));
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
    fn isolated_or_interrupted_numbers_are_not_a_column() {
        for input in [
            layout(&[("410", 12, 100), ("411", 12, 200), ("412", 12, 300)]),
            layout(&[
                ("410", 12, 100),
                ("Prose", 60, 110),
                ("411", 12, 120),
                ("More", 60, 130),
                ("412", 12, 140),
            ]),
            layout(&[("410", 12, 100), ("411", 12, 110), ("412", 12, 133)]),
        ] {
            let p = input.finish(&Context::default());
            assert!(p.lines.iter().all(|l| l.role == Role::Body));
            for value in ["410", "411", "412"] {
                assert!(p.text.contains(value));
            }
        }
    }

    #[test]
    fn synthetic_two_column_page_assigns_columns_and_keeps_blocks_isolated() {
        let raw = layout(&[
            ("3.1. Autoregressive diffusion", 40, 80),
            ("Diffusion. block x... z_t and details here", 40, 110),
            ("a noisy copy of the input image is sampled.", 320, 110),
            ("Atlas is an autoregressive diffusion model", 40, 124),
            ("a noisy copy of the input image is sampled.", 320, 124),
            ("model output is decoded step by step today", 40, 138),
            ("a noisy copy of the input image is sampled.", 320, 138),
        ]);
        let page = raw.finish(&Context::default());
        page.validate(0).unwrap();

        let rows = page.text.lines().zip(page.lines.iter());
        let mut columns = std::collections::BTreeSet::new();
        for (text, line) in rows {
            if text.starts_with("3.1.") {
                assert!(line.heading);
            }
            if text.contains("Diffusion.") || text.contains("Atlas is") {
                assert_eq!(line.column_id, 0, "{text}");
                assert!(line.column_interval[1] <= 0.52, "{text}: {line:?}");
                columns.insert(line.column_id);
            }
            if text.starts_with("a noisy") {
                assert_eq!(line.column_id, 1, "{text}");
                assert!(line.column_interval[0] >= 0.48, "{text}: {line:?}");
                columns.insert(line.column_id);
            }
        }
        assert_eq!(columns.into_iter().collect::<Vec<_>>(), vec![0, 1]);

        let blocks = page.translation_blocks([600., 800.]);
        assert!(
            blocks
                .iter()
                .any(|block| block.heading && block.source.starts_with("3.1."))
        );
        assert!(
            blocks
                .iter()
                .any(|block| block.source.contains("Diffusion."))
        );
        assert!(
            blocks
                .iter()
                .any(|block| block.source.contains("a noisy copy"))
        );
        for block in &blocks {
            assert!(block.bbox[2] <= 0.52 || block.bbox[0] >= 0.48, "{block:?}");
            assert!(!block.source.contains("Diffusion.") || !block.source.contains("a noisy"));
        }
    }

    #[test]
    fn protect_moving_headers_and_ambiguous_references() {
        for samples in [
            [("Moving", 50, 35), ("Moving", 180, 35), ("Moving", 350, 35)],
            [
                ("Unique 1", 50, 35),
                ("Unique 2", 50, 35),
                ("Unique 3", 50, 35),
            ],
            [("[8]", 280, 760), ("[9]", 280, 760), ("[7]", 280, 760)],
            [("[8]", 280, 760), ("9", 280, 760), ("[10]", 280, 760)],
            [("[8]", 80, 760), ("[9]", 80, 760), ("[10]", 80, 760)],
            [("[8]", 280, 760), ("[9]", 280, 748), ("[10]", 280, 765)],
        ] {
            let mut ctx = Context::default();
            let mut pages = Vec::new();
            for (i, sample) in samples.iter().enumerate() {
                let mut p = layout(&[*sample, ("Text", 100, 200)]);
                p.page_index = i as u32;
                ctx.observe(&p);
                pages.push(p);
            }
            for page in pages {
                let p = page.finish(&ctx);
                assert!(p.lines.iter().all(|l| l.role == Role::Body), "{samples:?}");
            }
        }
    }

    #[test]
    fn require_three_isolated_folios() {
        for (count, peer) in [(2, false), (3, true), (3, false)] {
            let mut ctx = Context::default();
            let mut pages = Vec::new();
            for (i, number) in ["[8]", "[9]", "[10]"].iter().take(count).enumerate() {
                let mut rows = vec![(*number, 280, 760), ("Text", 100, 200)];
                if peer {
                    rows.push(("Note", 70 + 40 * i as u32, 760));
                }
                let mut p = layout(&rows);
                p.page_index = i as u32;
                ctx.observe(&p);
                pages.push(p);
            }
            for page in pages {
                let p = page.finish(&ctx);
                assert_eq!(p.text.contains('['), peer || count < 3);
            }
        }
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

    #[test]
    fn joins_cross_line_hyphenation_without_dropping_real_compounds() {
        let input = layout(&[
            ("re-", 40, 100),
            ("construction", 40, 120),
            ("pre-", 40, 140),
            ("dict", 40, 160),
            ("co-", 40, 180),
            ("herent", 40, 200),
            ("auto-", 40, 220),
            ("regressive", 40, 240),
            ("to-", 40, 260),
            ("gether", 40, 280),
            ("real-", 40, 300),
            ("istic", 40, 320),
            ("state-", 40, 340),
            ("ment", 40, 360),
            ("self-", 40, 380),
            ("supervised", 40, 400),
            ("text-to-", 40, 420),
            ("world", 40, 440),
            ("high‑", 40, 460),
            ("quality", 40, 480),
            ("well−", 40, 500),
            ("known", 40, 520),
            ("soft\u{ad}", 40, 540),
            ("ware", 40, 560),
        ]);
        let page = input.finish(&Context::default());
        assert!(page.text.contains("reconstruction"));
        assert!(page.text.contains("predict"));
        assert!(page.text.contains("coherent"));
        assert!(page.text.contains("autoregressive"));
        assert!(page.text.contains("together"));
        assert!(page.text.contains("realistic"));
        assert!(page.text.contains("statement"));
        assert!(page.text.contains("self-supervised"));
        assert!(page.text.contains("text-to-world"));
        assert!(page.text.contains("highquality"));
        assert!(page.text.contains("wellknown"));
        assert!(page.text.contains("software"));
        assert_eq!(page.source.len(), page.text.chars().count());
    }

    #[test]
    fn attaches_local_superscript_markers_to_their_body_line() {
        let mut glyphs = vec![];
        for (i, ch) in "Author".chars().enumerate() {
            let x = 40. + i as f64 * 6.;
            glyphs.push(Glyph {
                raw: glyphs.len() as u32,
                ch,
                bbox: [x / 600., 92. / 800., (x + 5.) / 600., 100. / 800.],
                turn: 0,
                baseline: 100.,
                em: 10.,
                bold: false,
                italic: false,
                math: false,
            });
        }
        glyphs.push(Glyph {
            raw: glyphs.len() as u32,
            ch: '†',
            bbox: [77. / 600., 92. / 800., 81. / 600., 96. / 800.],
            turn: 0,
            baseline: 96.,
            em: 5.,
            bold: false,
            italic: false,
            math: false,
        });
        let page = Layout::new(0, glyphs, [600., 800.]).finish(&Context::default());
        assert_eq!(page.text, "Author†");
        assert_eq!(page.lines.len(), 1);
        page.validate(0).unwrap();
    }

    #[test]
    fn local_scripts_keep_raw_coordinates_and_do_not_bridge_columns() {
        for (ch, dy) in [
            ('†', -3.6),
            ('∗', -4.),
            ('*', -4.8),
            ('§', -4.5),
            ('°', -4.),
            ('‡', -4.2),
            ('1', -4.),
            ('2', 4.),
        ] {
            let mut glyphs = layout(&[
                ("First Author", 40, 100),
                ("Second Author", 330, 100),
                ("Another line", 40, 112),
            ])
            .finish(&Context::default())
            .glyphs;
            let raw = glyphs.len() as u32;
            for (id, x) in [(raw, 113.), (raw + 1, 227.)] {
                glyphs.push(Glyph {
                    raw: id,
                    ch,
                    bbox: [
                        x / 600.,
                        (96. + dy) / 800.,
                        (x + 4.) / 600.,
                        (100. + dy) / 800.,
                    ],
                    turn: 0,
                    baseline: 100. + dy,
                    em: 7.,
                    bold: false,
                    italic: false,
                    math: false,
                });
            }
            let page = Layout::new(0, glyphs, [600., 800.]).finish(&Context::default());
            page.validate(0).unwrap();
            let (index, g) = page.locate(page.offsets(raw).next().unwrap()).unwrap();
            assert_eq!(g.baseline, 100. + dy);
            assert_eq!(page.lines[index].glyphs.len(), 13);
            let (alone, _) = page.locate(page.offsets(raw + 1).next().unwrap()).unwrap();
            assert_eq!(page.lines[alone].glyphs.len(), 1);
            let blocks = page.translation_blocks([600., 800.]);
            let author = blocks
                .iter()
                .find(|p| p.source.starts_with("First Author"))
                .unwrap();
            assert!(author.source.contains(ch));
            assert_eq!(author.lines[0][2], 117. / 600.);
            assert!(author.limits[0][2] <= 227. / 600.);
        }
    }

    #[test]
    fn numbered_headings_and_overlapping_justified_lines_survive_near_rules() {
        let mut glyphs = layout(&[
            ("1", 40, 60),
            ("Introduction", 58, 60),
            ("Some words", 40, 100),
            ("are justified", 111, 100),
            ("Another line", 40, 108),
        ])
        .finish(&Context::default())
        .glyphs;
        glyphs.iter_mut().find(|g| g.baseline == 100.).unwrap().bbox[3] = 101. / 800.;
        let rule = [0.04, 110. / 800., 0.50, 111. / 800.];
        let page = Layout::new(0, glyphs, [600., 800.])
            .with_graphics(&[rule])
            .finish(&Context::default());
        let blocks = page.translation_blocks_with_graphics([600., 800.], &[rule]);
        assert_eq!(blocks.len(), 2);
        assert!(blocks[0].source.ends_with("Introduction"));
        assert_eq!(blocks[1].lines.len(), 2);
        assert!(blocks[1].source.contains("justified"));
        assert_eq!(blocks[1].limits[1][3], rule[1]);
    }

    #[test]
    fn partial_rules_do_not_split_a_table_or_extend_it_into_the_next_column() {
        let rules = [
            [0.05, 0.11, 0.46, 0.112],
            [0.22, 0.13, 0.46, 0.132],
            [0.54, 0.15, 0.95, 0.152],
            [0.051, 0.16, 0.46, 0.162],
            [0.05, 0.28, 0.46, 0.282],
        ];
        let page = layout(&[
            ("Above the table", 60, 75),
            ("Column title", 60, 103),
            ("Base LM", 60, 160),
            ("Adjacent prose", 340, 160),
            ("Below the table", 60, 245),
        ])
        .with_graphics(&rules)
        .finish(&Context::default());
        assert!(page.text.contains("Base LM"));
        let blocks = page.translation_blocks([600., 800.]);
        let sources: Vec<_> = blocks.iter().map(|b| b.source.as_str()).collect();
        assert_eq!(sources.len(), 3);
        for prose in ["Above the table", "Adjacent prose", "Below the table"] {
            assert!(sources.contains(&prose), "{sources:?}");
        }
    }

    #[test]
    fn tall_tables_need_a_divided_header_and_repeated_cell_rows() {
        for bottom in [0.62, 0.82] {
            let rules = [
                [0.05, 0.12, 0.49, 0.122],
                [0.23, 0.15, 0.49, 0.152],
                [0.05, 0.18, 0.49, 0.182],
                [0.05, bottom, 0.49, bottom + 0.002],
            ];
            let last = (bottom * 800.) as u32 - 20;
            let rows = [
                ("Model family", 45, 113),
                ("Base LM", 45, 170),
                ("Text scores", 175, 170),
                ("Large LM", 45, 300),
                ("More scores", 175, 300),
                ("Fine tuning", 45, last),
                ("Final score", 175, last),
                ("Adjacent prose", 330, 170),
                ("Following prose", 45, last + 50),
            ];
            let page = layout(&rows)
                .with_graphics(&rules)
                .finish(&Context::default());
            let blocks = page.translation_blocks([600., 800.]);
            assert_eq!(blocks.len(), 2);
            for text in ["Adjacent prose", "Following prose"] {
                assert!(blocks.iter().any(|b| b.source == text));
            }

            let mut no_header = rules;
            no_header[1] = [0.23, 0.25, 0.49, 0.252];
            assert_eq!(layout(&rows).with_graphics(&no_header).graphics, no_header);
            let prose = layout(&[
                ("The results are shown in the figure.", 45, 170),
                ("More results appear in the appendix.", 45, last),
                ("Adjacent prose", 330, 170),
                ("Adjacent prose", 330, last),
            ]);
            assert_eq!(prose.with_graphics(&rules).graphics, rules);
        }
    }

    #[test]
    fn sparse_rows_need_matching_columns_and_no_intervening_prose() {
        let rules = [
            [0.05, 0.12, 0.95, 0.122],
            [0.45, 0.15, 0.95, 0.152],
            [0.05, 0.18, 0.95, 0.182],
            [0.05, 0.78, 0.95, 0.782],
        ];
        let mut rows = vec![
            ("Results", 330, 110),
            ("Small model", 50, 170),
            ("First run", 330, 170),
            ("Large model", 50, 190),
            ("Next run", 430, 190),
        ];
        assert_eq!(layout(&rows).with_graphics(&rules).graphics, rules);
        rows[4].1 = 336;
        assert_eq!(
            layout(&rows).with_graphics(&rules).graphics.len(),
            rules.len() + 1
        );
        rows.push(("We compare the models on another dataset.", 50, 470));
        assert_eq!(layout(&rows).with_graphics(&rules).graphics, rules);
    }

    #[test]
    fn isolated_header_or_footer_rule_leaves_short_aligned_prose_alone() {
        let rows = [
            ("We ran trials.", 65, 100),
            ("Both groups improved.", 320, 100),
            ("We measured accuracy.", 65, 400),
            ("Scores rose.", 320, 400),
            ("This was consistent.", 65, 710),
            ("Results held.", 320, 710),
        ];
        for y in [0.06, 0.94] {
            let rules = [[0.05, y, 0.95, y + 0.002]];
            let page = layout(&rows)
                .with_graphics(&rules)
                .finish(&Context::default());
            assert_eq!(page.translation_blocks([600., 800.]).len(), rows.len());
        }
    }

    #[test]
    fn continued_without_rules_stops_before_prose() {
        let p = layout(&[
            ("Table 8 (continued)", 60, 35),
            ("Training set", 60, 61),
            ("Task group", 320, 61),
            ("Evaluation set", 60, 91),
            ("Word prediction", 320, 91),
            ("Both groups improved.", 60, 130),
        ])
        .with_graphics(&[])
        .finish(&Context::default());
        let blocks = p.translation_blocks([600., 800.]);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].source, "Both groups improved.");
        assert!(p.text.contains("Word prediction"));
    }

    #[test]
    fn ruled_table_keeps_cell_labels_selectable_but_unmasked() {
        let rules = [0.11, 0.14, 0.19].map(|y| [0.05, y, 0.7, y + 0.002]);
        let page = layout(&[
            ("Column title", 60, 105),
            ("Experimental results", 60, 133),
            ("Outside the table", 60, 170),
        ])
        .with_graphics(&rules)
        .finish(&Context::default());
        assert!(page.text.contains("Experimental results"));
        let blocks = page.translation_blocks([600., 800.]);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].source, "Outside the table");
    }
}
pub mod academic;
