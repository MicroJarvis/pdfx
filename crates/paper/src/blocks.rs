use super::{Glyph, PageText, Role, excerpt::sentences};
use std::ops::Range;

type Box4 = [f64; 4];
const PROSE_WORD_GAP: f64 = 2.25;

#[derive(Debug)]
pub struct Paragraph {
    pub source: String,
    pub context: String,
    pub bbox: Box4,
    // Paint only individual ink runs, never the paragraph's bounding hull.
    pub lines: Vec<Box4>,
    pub limits: Vec<Box4>,
    pub turn: u8,
    pub column_id: u8,
    pub column_interval: [f64; 2],
    pub heading: bool,
    pub styles: Vec<InlineStyle>,
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct InlineStyle {
    pub start: usize,
    pub end: usize,
    pub bold: bool,
    pub italic: bool,
    pub math: bool,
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
    local_em: f64,
    left: f64,
    width: f64,
    heading: bool,
    numbered: bool,
    spanning_tail: bool,
    column_id: u8,
    column_interval: [f64; 2],
}

fn has_layout_command(s: &str) -> bool {
    [
        "\\vspace",
        "\\hspace",
        "\\label",
        "\\newpage",
        "\\pagebreak",
        "\\linebreak",
        "\\newline",
        "\\rule",
        "\\includegraphics",
    ]
    .iter()
    .any(|command| s.contains(command))
}

pub(super) fn body_em<'a>(glyphs: impl Iterator<Item = &'a Glyph>) -> Option<f64> {
    let mut sizes: Vec<_> = glyphs
        .filter(|g| !g.ch.is_whitespace() && !g.math && g.em.is_finite() && g.em > 0.)
        .map(|g| g.em)
        .collect();
    let mid = sizes.len() / 2;
    (!sizes.is_empty()).then(|| *sizes.select_nth_unstable_by(mid, f64::total_cmp).1)
}

// Return the text following the number. A bare label is a valid caption.
pub(super) fn caption(text: &str) -> Option<&str> {
    let text = text.trim_start();
    let prefix = ["Figure", "Fig.", "Table", "图", "表"]
        .into_iter()
        .find(|prefix| {
            text.get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        })?;
    let label = text[prefix.len()..].trim_start();
    let rest = label.trim_start_matches(|c: char| c.is_ascii_digit());
    (rest.len() < label.len()).then_some(rest)
}

fn starts_caption(text: &str) -> bool {
    // Don't split a wrapped in-text reference such as “Fig. 7; bands ...”.
    caption(text).is_some_and(|rest| {
        rest.is_empty()
            || rest.starts_with(['.', ':', '：', '、'])
            || rest
                .trim_start()
                .starts_with(|c: char| c.is_uppercase() || !c.is_ascii())
    })
}

pub(super) fn continues(
    dy: f64,
    ratio: f64,
    indent: f64,
    width: f64,
    next_width: f64,
    previous: &str,
) -> bool {
    let ended = previous.trim_end().ends_with(['.', '!', '?', ':', '。']);
    (0.72..=1.65).contains(&dy)
        && (0.72..=1.35).contains(&ratio)
        && (-1.8..=0.7).contains(&indent)
        && !(ended && (indent > 0.4 || width < next_width * 0.78))
}

pub(super) fn separated<'a>(
    prev: Box4,
    next: Box4,
    turn: u8,
    span_right: Option<f64>,
    mut guards: impl Iterator<Item = &'a Box4>,
) -> bool {
    let [left, _, right, _] = local(union(prev, next), turn);
    let bottom = local(prev, turn)[3];
    let [_, top, end, base] = local(next, turn);
    guards.any(|&rect| {
        let [l, t, r, b] = local(rect, turn);
        // A flow rectangle also covers the blank area beside a short tail.
        // Keep the original span for a second tail after a short first one.
        l < right && r > left && t >= bottom && b <= top
            || span_right.is_some_and(|edge| l < edge && r > end && t < base && b > top)
    })
}

fn prose(s: &str, heading: bool) -> bool {
    let words = s
        .split_whitespace()
        .filter(|w| w.chars().filter(|c| c.is_alphabetic()).count() >= 2)
        .count();
    // Delimited inline notation is restored by the streaming shield. Exclude
    // standalone displays, including equation numbers and function names.
    if (s.starts_with('$') && s.ends_with('$')) || s.starts_with(r"\[") || has_layout_command(s) {
        return false;
    }
    let math = s
        .chars()
        .filter(|c| "=∑∫√≤≥±×≈∂∏∞∇^_→".contains(*c))
        .count();
    let letters = s.chars().filter(|c| c.is_alphabetic()).count();
    if math == 0 && caption(s).is_some() {
        return true;
    }
    if letters < 4 || math > 0 && (words < 3 || math * 5 > letters) {
        return false;
    }
    // Keep numeric cells, plot ticks and display equations in the original.
    words >= 2 && letters >= 5
        || words == 1
            && (heading
                || s.ends_with(['.', '!', '?'])
                || s.starts_with("I.")
                || s.split_whitespace().next().is_some_and(|n| {
                    n.contains('.') && n.starts_with(|c: char| c.is_ascii_digit())
                })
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
        self.translation_blocks_with_graphics(size, &[])
    }

    pub fn translation_blocks_with_graphics(
        &self,
        size: [f64; 2],
        graphics: &[Box4],
    ) -> Vec<Paragraph> {
        if self.glyphs.is_empty() || self.lines.len() > 2048 {
            return vec![];
        }
        let body = body_em(
            self.lines
                .iter()
                .filter(|line| line.role == Role::Body && !line.overlaps_graphic)
                .flat_map(|line| {
                    &self.glyphs[line.glyphs.start as usize..line.glyphs.end as usize]
                }),
        )
        .unwrap_or_else(|| super::layout::main_glyph(&self.glyphs).em);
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
                let first = super::layout::main_glyph(glyphs);
                let turn = first.turn;
                let scale = size[turn as usize % 2];
                // A PDFium line can use small-cap glyphs or a mixed italic
                // run whose median glyph is smaller than the body. Keep the
                // page body as the lower bound so one styled line cannot
                // become a false heading or fail the paragraph join checks.
                let s = &self.text[bytes.clone()];
                let em = glyphs.iter().map(|glyph| glyph.em).fold(body, f64::max);
                let numbered = line.heading || super::layout::numbered_heading(s);
                let heading = em > 1.15 * body || numbered;
                // A broken URL in a justified footnote can strand a conjunction.
                let continuation = matches!(s, "and" | "or")
                    && self.text[..bytes.start]
                        .trim_end()
                        .lines()
                        .next_back()
                        .is_some_and(|line| line.contains("://"));
                if !prose(s, heading) && !continuation {
                    return None;
                }
                let mut ink = glyphs[0].bbox;
                let mut end = local(ink, turn)[2];
                for g in glyphs.iter().filter(|g| !g.ch.is_whitespace()) {
                    let b = local(g.bbox, turn);
                    // A synthetic space can otherwise bridge cells or a gutter.
                    // Match layout.rs' connected-run threshold. A justified
                    // line can legitimately contain a gap larger than one em.
                    if (b[0] - end) * scale > PROSE_WORD_GAP * em.max(g.em) || g.turn != turn {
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
                    local_em: first.em,
                    left: l * scale,
                    width: (r - l) * scale,
                    heading,
                    numbered,
                    // A geometric span owns its ink interval. Only a short
                    // tail inherits a right edge beyond its own ink.
                    spanning_tail: line.column_id == 255 && r + 1e-6 < line.column_interval[1],
                    column_id: line.column_id,
                    column_interval: line.column_interval,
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
            let scale = size[1 - first.turn as usize % 2];
            while let Some(Some(next)) = runs.get(i) {
                // Use the same adjacent main glyphs as Layout::spanning_tail.
                // Keep the small-cap floor for ordinary column paragraphs.
                let (em, next_em) = if first.column_id == 255 {
                    (prev.local_em, next.local_em)
                } else {
                    (first.em, next.em)
                };
                let overlap_tolerance = 0.18 * em / scale;
                let dy = (next.baseline - prev.baseline) / em;
                let indent = (next.left - prev.left) / em;
                let previous_text = &self.text[prev.bytes.clone()];
                let next_text = &self.text[next.bytes.clone()];
                let new_section = next.numbered
                    && next_text
                        .split_whitespace()
                        .nth(1)
                        .is_some_and(|word| word.starts_with(char::is_uppercase));
                let span_right = next
                    .spanning_tail
                    .then(|| next.column_interval[1].max(local(bbox, first.turn)[2]));
                if next.turn != first.turn
                    || next.column_id != first.column_id
                    || next.column_interval[0] < first.column_interval[0] - 0.02
                    || next.column_interval[1] > first.column_interval[1] + 0.02
                    // A second verified tail may follow a first, but a new
                    // full-width row begins a fresh paragraph.
                    || prev.spanning_tail && !next.spanning_tail
                    || next.heading != first.heading
                    || new_section
                    || starts_caption(next_text)
                    || !continues(
                        dy, next_em / em, indent, prev.width, next.width, previous_text,
                    )
                    || next.bytes.end - first.bytes.start > 4096
                    || lines.len() >= 24
                    || local(prev.ink, first.turn)[3]
                        > local(next.ink, first.turn)[1] + overlap_tolerance
                    // A quarantined display may no longer have a Line (and
                    // thus no None run). Never flow through its ink either.
                    || separated(
                        prev.ink, next.ink, first.turn,
                        span_right,
                        self.diagnostic.corrupted.iter().chain(graphics),
                    )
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
                && next.column_id == first.column_id
                && next.turn == first.turn
                && next.bytes.start == end
                && let Some(space) = self.text[next.bytes.clone()].find(char::is_whitespace)
                && end + space - start <= 4096
            {
                end += space;
                carried = end;
            }
            let range = start..end;
            let source = self.text[range.clone()].trim().replace('\n', " ");
            // Size alone is weak evidence on pages dominated by small labels.
            // Decide after grouping so every row of a caption stays together.
            let heading =
                first.heading && caption(&source).is_none() && (lines.len() <= 2 || first.numbered);
            let context = if heading {
                ""
            } else {
                sentences(&self.text, range.start, range.end)
            };
            let context = if context.len() > 4096 || context == &self.text[range.clone()] {
                String::new()
            } else {
                context.to_owned()
            };
            if blocks.len() == 256 {
                return vec![];
            }
            let raw = &self.text[range.clone()];
            let leading = raw.len() - raw.trim_start().len();
            let output = source.len();
            let source_char_start = self.text[..range.start].chars().count();
            let mut styles = Vec::new();
            let mut active: Option<(usize, bool, bool, bool)> = None;
            for (offset, ch) in raw.char_indices() {
                let source_char = source_char_start + raw[..offset].chars().count();
                let Some(glyph) = self
                    .source
                    .get(source_char)
                    .and_then(|i| *i)
                    .and_then(|i| self.glyphs.get(i as usize))
                else {
                    continue;
                };
                let start = offset.saturating_sub(leading);
                let end = start + ch.len_utf8();
                if start >= output || end > output {
                    continue;
                }
                let style = (glyph.bold, glyph.italic, glyph.math);
                if let Some((begin, bold, italic, math)) = active
                    && (bold, italic, math) != style
                {
                    styles.push(InlineStyle {
                        start: begin,
                        end: start,
                        bold,
                        italic,
                        math,
                    });
                    active = None;
                }
                if style != (false, false, false) && active.is_none() {
                    active = Some((start, style.0, style.1, style.2));
                }
            }
            if let Some((start, bold, italic, math)) = active {
                styles.push(InlineStyle {
                    start,
                    end: output,
                    bold,
                    italic,
                    math,
                });
            }
            // Merge adjacent runs with identical attributes. Synthetic spaces
            // stay unstyled so word boundaries remain ordinary prose.
            styles = styles.into_iter().fold(Vec::new(), |mut acc, style| {
                if let Some(last) = acc.last_mut()
                    && last.end == style.start
                    && (last.bold, last.italic, last.math) == (style.bold, style.italic, style.math)
                {
                    last.end = style.end;
                } else {
                    acc.push(style);
                }
                acc
            });
            // A spanning interval describes ink rather than a gutter. Its
            // first line can be a little narrower than the following lines.
            let column_interval = if first.column_id == 255 {
                let [left, _, right, _] = local(bbox, first.turn);
                [
                    first.column_interval[0].min(left),
                    first.column_interval[1].max(right),
                ]
            } else {
                first.column_interval
            };
            blocks.push(Paragraph {
                source,
                context,
                bbox,
                limits: vec![],
                lines,
                turn: first.turn,
                column_id: first.column_id,
                column_interval,
                heading,
                styles,
            });
        }
        // Don't cover ambiguous intersecting regions. Bound pathological pages.
        let mut safe = Vec::new();
        for block in blocks {
            let [l, t, r, b] = block.bbox;
            if !safe.iter().any(|other: &Paragraph| {
                let [x, y, u, v] = other.bbox;
                l < u
                    && x < r
                    && t < v
                    && y < b
                    && block.lines.iter().any(|&a| {
                        other.lines.iter().any(|&b| {
                            let [l, t, r, d] = local(a, block.turn);
                            let [x, y, u, v] = local(b, block.turn);
                            l < u
                                && x < r
                                && d.min(v) - t.max(y)
                                    > if block.turn == other.turn {
                                        0.18 * (d - t).min(v - y)
                                    } else {
                                        0.
                                    }
                        })
                    })
            }) {
                safe.push(block);
            }
        }
        // Keep the original glyph and paragraph boxes unchanged. Allow the
        // painter to expand into whitespace, never into a graphic, another
        // column or a line that stays in the original language.
        let painted: Vec<_> = safe
            .iter()
            .enumerate()
            .flat_map(|(id, b)| b.lines.iter().map(move |&line| (id, line)))
            .collect();
        // Large image and form edges can be resampled across an extra pixel.
        // Thin rules already carry their stroke allowance from extraction.
        let mut guards: Vec<_> = graphics
            .iter()
            .map(|&[l, t, r, b]| {
                if (r - l) * size[0] > 10. && (b - t) * size[1] > 10. {
                    [
                        l - 0.5 / size[0],
                        t - 0.5 / size[1],
                        r + 0.5 / size[0],
                        b + 0.5 / size[1],
                    ]
                } else {
                    [l, t, r, b]
                }
            })
            .collect();
        for line in &self.lines {
            let glyphs = &self.glyphs[line.glyphs.start as usize..line.glyphs.end as usize];
            if let Some(ink) = glyphs
                .iter()
                .filter(|g| !g.ch.is_whitespace())
                .map(|g| g.bbox)
                .reduce(union)
                && !painted.iter().any(|&(_, line)| line == ink)
            {
                guards.push(ink);
            }
        }
        for (id, block) in safe.iter_mut().enumerate() {
            block.limits = block
                .lines
                .iter()
                .map(|&ink| {
                    let mut limit = [0., 0., 1., 1.];
                    for &rect in &guards {
                        constrain(&mut limit, ink, rect);
                    }
                    // A neighbouring column may still be streaming or have
                    // failed. Stop at the gutter midpoint regardless of state.
                    for &(owner, other) in &painted {
                        let axis = block.turn as usize % 2;
                        let cross = 1 - axis;
                        // A long row can run above a pending column even when
                        // its short continuation does not. Bound each row, not
                        // the paragraph hull. Overlapping descenders have no
                        // safe cut across the full width, so the painter splits
                        // just that part of the mask around the adjacent ink.
                        if owner != id && other[axis] < ink[axis + 2] && other[axis + 2] > ink[axis]
                        {
                            if other[cross] >= ink[cross + 2] {
                                let edge = (ink[cross + 2] + other[cross]) / 2.;
                                limit[cross + 2] = limit[cross + 2].min(edge);
                            } else if other[cross + 2] <= ink[cross] {
                                let edge = (ink[cross] + other[cross + 2]) / 2.;
                                limit[cross] = limit[cross].max(edge);
                            }
                        }
                        if other[cross] < ink[cross + 2] && other[cross + 2] > ink[cross] {
                            if other[axis + 2] <= ink[axis] {
                                limit[axis] = limit[axis].max((other[axis + 2] + ink[axis]) / 2.);
                            } else if other[axis] >= ink[axis + 2] {
                                limit[axis + 2] =
                                    limit[axis + 2].min((other[axis] + ink[axis + 2]) / 2.);
                            }
                        }
                    }
                    limit
                })
                .collect();
        }
        safe
    }
}

// Clip only on an axis whose orthogonal projections genuinely overlap. A
// diagonal neighbour therefore cannot truncate the long edge of a line.
fn constrain(limit: &mut Box4, [l, t, r, b]: Box4, [x, y, u, v]: Box4) {
    if t < v && b > y {
        if u <= l {
            limit[0] = limit[0].max(u);
        } else if x >= r {
            limit[2] = limit[2].min(x);
        }
    }
    if l < u && r > x {
        if v <= t {
            limit[1] = limit[1].max(v);
        } else if y >= b {
            limit[3] = limit[3].min(y);
        }
    }
}

#[cfg(test)]
mod constrain_tests {
    use super::constrain;

    #[test]
    fn diagonal_obstacle_does_not_clip_either_axis() {
        let mut limit = [0., 0., 1., 1.];
        constrain(&mut limit, [0.1, 0.1, 0.3, 0.2], [0.4, 0.3, 0.6, 0.5]);
        assert_eq!(limit, [0., 0., 1., 1.]);
    }

    #[test]
    fn horizontal_clip_requires_vertical_overlap() {
        let mut limit = [0., 0., 1., 1.];
        constrain(&mut limit, [0.4, 0.4, 0.6, 0.6], [0.1, 0.45, 0.3, 0.55]);
        assert_eq!(limit, [0.3, 0., 1., 1.]);
        let mut disjoint = [0., 0., 1., 1.];
        constrain(&mut disjoint, [0.4, 0.4, 0.6, 0.6], [0.1, 0.7, 0.3, 0.8]);
        assert_eq!(disjoint, [0., 0., 1., 1.]);
    }

    #[test]
    fn vertical_clip_requires_horizontal_overlap() {
        let mut limit = [0., 0., 1., 1.];
        constrain(&mut limit, [0.4, 0.4, 0.6, 0.6], [0.45, 0.1, 0.55, 0.3]);
        assert_eq!(limit, [0., 0.3, 1., 1.]);
        let mut disjoint = [0., 0., 1., 1.];
        constrain(&mut disjoint, [0.4, 0.4, 0.6, 0.6], [0.7, 0.1, 0.8, 0.3]);
        assert_eq!(disjoint, [0., 0., 1., 1.]);
    }
}
