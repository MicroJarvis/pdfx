use super::{PageText, Role, excerpt::sentences};
use std::ops::Range;

type Box4 = [f64; 4];

#[derive(Debug)]
pub struct Paragraph {
    pub source: String,
    pub context: String,
    pub bbox: Box4,
    // Paint only individual ink runs, never the paragraph's bounding hull.
    pub lines: Vec<Box4>,
    pub turn: u8,
    pub heading: bool,
}

pub(super) fn union(a: Box4, b: Box4) -> Box4 {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

fn local(mut bbox: Box4, turn: u8) -> Box4 {
    for _ in 0..turn {
        let [l, t, r, b] = bbox;
        bbox = [t, 1. - r, b, 1. - l];
    }
    bbox
}

struct Run {
    bytes: Range<usize>,
    ink: Box4,
    turn: u8,
    baseline: f64,
    em: f64,
    left: f64,
    width: f64,
    heading: bool,
}

fn prose(s: &str, heading: bool) -> bool {
    let words = s
        .split_whitespace()
        .filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 2)
        .count();
    // Delimited inline notation is restored by the streaming shield. Exclude
    // standalone displays, including equation numbers and function names.
    if (s.starts_with('$') && s.ends_with('$')) || s.starts_with(r"\[") {
        return false;
    }
    let math = s
        .chars()
        .filter(|c| "=∑∫√≤≥±×≈∂∏∞∇^_→".contains(*c))
        .count();
    let letters = s.chars().filter(|c| c.is_alphabetic()).count();
    if letters < 4 || math > 0 && (words < 3 || math * 5 > letters) {
        return false;
    }
    // Keep numeric cells, plot ticks and display equations in the original.
    words >= 2 && letters >= 8
        || words == 1
            && (heading
                || s.ends_with(['.', '!', '?'])
                || matches!(
                    s.trim_start_matches(|c: char| c.is_ascii_digit()
                        || c == '.'
                        || c.is_whitespace())
                        .to_ascii_lowercase()
                        .as_str(),
                    "abstract"
                        | "introduction"
                        | "methods"
                        | "results"
                        | "discussion"
                        | "conclusion"
                        | "references"
                ))
}

impl PageText {
    /// The index already resolved bands, columns, ligatures and hyphenation.
    /// Map logical byte intervals back to those lines, keeping holes (including
    /// rejected equations) as hard paragraph boundaries.
    pub fn translation_blocks(&self, size: [f64; 2]) -> Vec<Paragraph> {
        if self.glyphs.is_empty() || self.lines.len() > 2048 {
            return vec![];
        }
        let mut sizes: Vec<_> = self.glyphs.iter().map(|g| g.em).collect();
        let mid = sizes.len() / 2;
        let body = *sizes.select_nth_unstable_by(mid, f64::total_cmp).1;
        let mut offsets = vec![0..0; self.lines.len()];
        for ((byte, c), index) in self.text.char_indices().zip(&self.source) {
            if let Some(i) = index {
                let line = self.lines.partition_point(|l| l.glyphs.end <= *i);
                let bytes = &mut offsets[line];
                if bytes.end == 0 {
                    bytes.start = byte;
                }
                bytes.end = byte + c.len_utf8();
            }
        }
        // Short labels aligned with numeric cells are typically table or
        // chart content. The index has already split the cells by their gaps.
        let mut numeric = Vec::new();
        for (line, range) in self.lines.iter().zip(&offsets) {
            if range.is_empty() {
                continue;
            }
            let value = &self.text[range.clone()];
            if value.len() <= 24
                && value.contains(|c: char| c.is_ascii_digit())
                && !value.contains(char::is_alphabetic)
            {
                let first = &self.glyphs[line.glyphs.start as usize];
                numeric.push((first.turn, first.baseline, local(first.bbox, first.turn)[0]));
            }
        }
        let runs: Vec<_> = self
            .lines
            .iter()
            .zip(offsets)
            .map(|(line, bytes)| {
                if line.overlaps_graphic
                    || line.role != Role::Body
                    || bytes.is_empty()
                    || bytes.len() > 4096
                {
                    return None;
                }
                let glyphs = &self.glyphs[line.glyphs.start as usize..line.glyphs.end as usize];
                let first = &glyphs[0];
                let turn = first.turn;
                let scale = size[turn as usize % 2];
                let em = first.em;
                let heading = em > 1.15 * body;
                let s = &self.text[bytes.clone()];
                if !prose(s, heading) {
                    return None;
                }
                let mut ink = first.bbox;
                let mut end = local(ink, turn)[2];
                for g in glyphs.iter().filter(|g| !g.ch.is_whitespace()) {
                    let b = local(g.bbox, turn);
                    // A synthetic space can otherwise bridge cells or a gutter.
                    // Match layout.rs' connected-run threshold. A justified
                    // line can legitimately contain a gap larger than one em.
                    if (b[0] - end) * scale > 1.5 * em || g.turn != turn {
                        return None;
                    }
                    end = end.max(b[2]);
                    ink = union(ink, g.bbox);
                }
                let [l, _, r, _] = local(ink, turn);
                if s.len() < 36
                    && numeric.iter().any(|&(orientation, baseline, x)| {
                        orientation == turn
                            && (baseline - first.baseline).abs() < em * 0.35
                            && (x - r).max(l - x) * scale < 12. * em
                    })
                {
                    return None;
                }
                Some(Run {
                    bytes,
                    ink,
                    turn,
                    baseline: first.baseline,
                    em,
                    left: l * scale,
                    width: (r - l) * scale,
                    heading,
                })
            })
            .collect();
        let mut blocks = Vec::new();
        let mut i = 0;
        let mut carried = 0;
        while i < runs.len() {
            let Some(first) = &runs[i] else {
                i += 1;
                continue;
            };
            let mut prev = first;
            let mut bbox = first.ink;
            let mut lines = vec![bbox];
            i += 1;
            let scale = size[first.turn as usize % 2];
            let overlap_tolerance = 0.18 * first.em / scale;
            while let Some(Some(next)) = runs.get(i) {
                let dy = (next.baseline - prev.baseline) / first.em;
                let indent = (next.left - prev.left) / first.em;
                let ended = self.text[prev.bytes.clone()].ends_with(['.', '!', '?', ':', '。']);
                if next.turn != first.turn
                    || next.heading != first.heading
                    || !(0.88..=1.12).contains(&(next.em / first.em))
                    || !(0.72..=1.65).contains(&dy)
                    || !(-1.8..=0.7).contains(&indent)
                    || (ended && (indent > 0.4 || prev.width < next.width * 0.78))
                    || next.bytes.end - first.bytes.start > 4096
                    || lines.len() >= 24
                    || local(prev.ink, first.turn)[3]
                        > local(next.ink, first.turn)[1] + overlap_tolerance
                {
                    break;
                }
                bbox = union(bbox, next.ink);
                lines.push(next.ink);
                prev = next;
                i += 1;
            }
            let start = first.bytes.start.max(carried);
            let mut end = prev.bytes.end;
            // An index-dehyphenated word may cross a column break. Give the
            // complete word to the preceding paragraph without merging boxes.
            if let Some(Some(next)) = runs.get(i)
                && next.bytes.start == end
                && let Some(space) = self.text[next.bytes.clone()].find(char::is_whitespace)
                && end + space - start <= 4096
            {
                end += space;
                carried = end;
            }
            let range = start..end;
            let source = self.text[range.clone()].trim().replace('\n', " ");
            let context = if first.heading {
                ""
            } else {
                sentences(&self.text, range.start, range.end)
            };
            let context = if context.len() > 4096 || context == &self.text[range] {
                String::new()
            } else {
                context.to_owned()
            };
            if blocks.len() == 256 {
                return vec![];
            }
            blocks.push(Paragraph {
                source,
                context,
                bbox,
                lines,
                turn: first.turn,
                heading: first.heading,
            });
        }
        // Don't cover ambiguous intersecting regions. Bound pathological pages.
        let mut safe = Vec::new();
        for block in blocks {
            let [l, t, r, b] = block.bbox;
            if !safe.iter().any(|other: &Paragraph| {
                let [x, y, u, v] = other.bbox;
                l < u && x < r && t < v && y < b
            }) {
                safe.push(block);
            }
        }
        safe
    }
}
