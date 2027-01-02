use super::{Context, Edge, Glyph, Line, PageText, Role};
use std::cmp::Ordering;

mod rast;

pub struct Layout {
    pub diagnostic: super::Diagnostic,
    pub(super) page_index: u32,
    pub(super) lines: Vec<Segment>,
    em: f64,
    size: [f64; 2],
    pub graphics: Vec<[f64; 4]>,
}

pub(super) struct Segment {
    glyphs: Vec<Glyph>,
    pub(super) text: String,
    source: Vec<Option<u32>>,
    left: f64,
    right: f64,
    y: f64,
    margin: u8,
    position: [f64; 2],
    solo: bool,
    row: usize,
    artifact: bool,
    overlaps_graphic: bool,
    column_id: u8,
    column_interval: [f64; 2],
    heading: bool,
}

impl Segment {
    fn bounds(&self) -> [f64; 4] {
        self.glyphs
            .iter()
            .map(|g| g.bbox)
            .reduce(super::blocks::union)
            .unwrap()
    }

    pub(super) fn edge(&self, page: u32) -> Option<(Edge, [f64; 2])> {
        if self.margin == 0 || self.artifact {
            return None;
        }
        let text = self.text.trim();
        let bracketed = text.strip_prefix('[').and_then(|s| s.strip_suffix(']'));
        let digits = bracketed.unwrap_or(text);
        if digits.bytes().all(|b| b.is_ascii_digit()) {
            // Require a lone page number in the bottom center. Its offset
            // from the physical page must be constant across the sequence.
            if self.margin != 4
                || !self.solo
                || digits.len() > 6
                || (self.position[0] - 0.5).abs() > 0.1
            {
                return None;
            }
            let offset = digits.parse::<i64>().ok()? - i64::from(page);
            return Some((
                Edge::Folio {
                    bracketed: bracketed.is_some(),
                    offset,
                },
                self.position,
            ));
        }
        Some((Edge::Running(self.margin, text.to_owned()), self.position))
    }
    fn order(&self, other: &Self) -> Ordering {
        self.y
            .total_cmp(&other.y)
            .then(self.left.total_cmp(&other.left))
    }
}

fn frame(g: &Glyph, [w, h]: [f64; 2]) -> [f64; 4] {
    let [l, t, r, b] = g.bbox;
    match g.turn {
        0 => [l * w, r * w, w, h],
        1 => [t * h, b * h, h, w],
        2 => [(1. - r) * w, (1. - l) * w, w, h],
        _ => [(1. - b) * h, (1. - t) * h, h, w],
    }
}

fn segment(glyphs: &[Glyph], size: [f64; 2], em: f64, row: usize) -> Segment {
    let [left, _, width, height] = frame(&glyphs[0], size);
    let y = main_glyph(glyphs).baseline;
    let mut right = left;
    let mut text = String::new();
    let mut source = Vec::new();
    for (i, g) in glyphs.iter().enumerate() {
        let [x, r, ..] = frame(g, size);
        if !g.ch.is_whitespace()
            && !text.ends_with(' ')
            && i > 0
            && (glyphs[i - 1].raw.abs_diff(g.raw) > 1 || glyphs[i - 1].bold != g.bold)
            && x - right > 0.24 * em
        {
            text.push(' ');
            source.push(None);
        }
        right = right.max(r);
        let expansion = match g.ch {
            'ﬀ' => "ff",
            'ﬁ' => "fi",
            'ﬂ' => "fl",
            'ﬃ' => "ffi",
            'ﬄ' => "ffl",
            c if c.is_whitespace() => " ",
            _ => "",
        };
        if expansion.is_empty() {
            text.push(g.ch);
            source.push(Some(i as u32));
        } else if expansion != " " || !text.ends_with(' ') {
            text.push_str(expansion);
            source.extend(std::iter::repeat_n(Some(i as u32), expansion.len()));
        }
    }
    let center = (left + right) / 2.;
    let margin = if center < 0.06 * width {
        1
    } else if center > 0.94 * width {
        2
    } else if y < 0.08 * height {
        3
    } else if y > 0.92 * height {
        4
    } else {
        0
    };
    let heading = numbered_heading(&text);
    Segment {
        glyphs: glyphs.to_vec(),
        text,
        source,
        left,
        right,
        y,
        margin,
        position: [center / width, y / height],
        solo: false,
        row,
        artifact: false,
        overlaps_graphic: false,
        column_id: 0,
        column_interval: [0., 1.],
        heading,
    }
}

pub(super) fn numbered_heading(text: &str) -> bool {
    let mut parts = text.trim_start().splitn(2, char::is_whitespace);
    let prefix = parts.next().unwrap_or("");
    let rest = parts.next().unwrap_or("").trim();
    let levels = prefix.trim_end_matches('.').split('.').collect::<Vec<_>>();
    (levels.len() >= 2 || prefix.ends_with('.') && rest.starts_with(char::is_uppercase))
        && levels
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|ch| ch.is_ascii_digit()))
        && !rest.is_empty()
        && text.chars().count() <= 160
}

// A leading footnote sign must not determine the baseline or line height.
pub(super) fn main_glyph(glyphs: &[Glyph]) -> &Glyph {
    let mut sorted: Vec<_> = glyphs.iter().collect();
    let mid = sorted.len() / 2;
    sorted
        .select_nth_unstable_by(mid, |a, b| a.em.total_cmp(&b.em))
        .1
}

pub(super) const WORD_GAP: f64 = 1.5;

fn merge_inline_bold_heads(lines: &mut Vec<Segment>, em: f64) {
    let mut i = 0;
    while i + 1 < lines.len() {
        let (left, right) = (&lines[i], &lines[i + 1]);
        let gap = right.left - left.right;
        // A same-baseline gap can be the page gutter.  Keep the column
        // assignment as a hard boundary even when both runs happen to have
        // compatible styles.
        let same_column = left.column_id == right.column_id
            && left.column_interval[0] == right.column_interval[0]
            && left.column_interval[1] == right.column_interval[1];
        let same_row = left.row == right.row
            && left
                .glyphs
                .first()
                .zip(right.glyphs.first())
                .is_some_and(|(a, b)| a.turn == b.turn);
        let bold_head = left.glyphs.iter().any(|g| g.bold)
            && right.glyphs.iter().all(|g| !g.bold)
            && left.text.chars().count() <= 96
            && !left.heading
            && !right.heading;
        if !same_row
            || !same_column
            || left.artifact
            || right.artifact
            || !bold_head
            || !(0.35 * em..=4.5 * em).contains(&gap)
        {
            i += 1;
            continue;
        }
        let mut merged = lines.remove(i);
        let next = lines.remove(i);
        if !merged.text.ends_with(char::is_whitespace)
            && !next.text.starts_with(char::is_whitespace)
        {
            merged.text.push(' ');
            merged.source.push(None);
        }
        let glyph_offset = merged.glyphs.len() as u32;
        merged.text.push_str(&next.text);
        merged.source.extend(
            next.source
                .into_iter()
                .map(|index| index.map(|index| index + glyph_offset)),
        );
        merged.glyphs.extend(next.glyphs);
        merged.right = merged.right.max(next.right);
        merged.solo = false;
        merged.overlaps_graphic |= next.overlaps_graphic;
        debug_assert_eq!(merged.text.chars().count(), merged.source.len());
        debug_assert!(
            merged
                .source
                .iter()
                .flatten()
                .all(|&index| (index as usize) < merged.glyphs.len())
        );
        lines.insert(i, merged);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn segment_with_styles(
        text: &str,
        left: f64,
        bold: bool,
        italic_at: Option<usize>,
        math_at: Option<usize>,
    ) -> Segment {
        let glyphs: Vec<_> = text
            .chars()
            .enumerate()
            .map(|(index, ch)| Glyph {
                raw: index as u32,
                ch,
                bbox: [
                    left + index as f64 * 6.,
                    92.,
                    left + index as f64 * 6. + 5.,
                    102.,
                ],
                turn: 0,
                baseline: 102.,
                em: 10.,
                bold,
                italic: italic_at == Some(index),
                math: math_at == Some(index),
            })
            .collect();
        Segment {
            source: (0..text.chars().count())
                .map(|index| Some(index as u32))
                .collect(),
            text: text.to_owned(),
            left,
            right: left + text.chars().count() as f64 * 6. - 1.,
            y: 102.,
            margin: 0,
            position: [left, 102.],
            solo: true,
            row: 0,
            artifact: false,
            overlaps_graphic: false,
            column_id: 0,
            column_interval: [0., 1.],
            heading: false,
            glyphs,
        }
    }

    #[test]
    fn merge_bold_head_offsets_right_source_for_all_supported_spacing() {
        for gap in [15., 20., 22.] {
            let left_text = "2 Related Work";
            let right_text = "We introduce RICE";
            let left = segment_with_styles(left_text, 60., true, None, None);
            let right_left = left.right + gap;
            let right = segment_with_styles(right_text, right_left, false, Some(3), Some(13));
            let left_glyph_count = left.glyphs.len();
            let right_glyph_count = right.glyphs.len();
            let mut lines = vec![left, right];

            merge_inline_bold_heads(&mut lines, 10.);

            assert_eq!(lines.len(), 1, "gap={gap}");
            let merged = &lines[0];
            assert_eq!(merged.text, "2 Related Work We introduce RICE", "gap={gap}");
            assert_eq!(
                merged.text.chars().count(),
                merged.source.len(),
                "gap={gap}"
            );
            assert_eq!(
                merged.glyphs.len(),
                left_glyph_count + right_glyph_count,
                "gap={gap}"
            );
            let body_start = left_text.chars().count() + 1;
            for (text_offset, source) in merged.source.iter().enumerate().skip(body_start) {
                assert_eq!(
                    source,
                    &Some((left_glyph_count + text_offset - body_start) as u32),
                    "gap={gap} offset={text_offset}"
                );
            }
            assert!(
                merged.source[left_text.chars().count()].is_none(),
                "gap={gap}"
            );
            assert!(
                merged.glyphs[left_glyph_count..]
                    .iter()
                    .all(|glyph| !glyph.bold),
                "gap={gap}"
            );
            assert!(merged.glyphs[left_glyph_count + 3].italic, "gap={gap}");
            assert!(merged.glyphs[left_glyph_count + 13].math, "gap={gap}");
        }
    }

    #[test]
    fn merge_bold_head_rejects_same_baseline_across_columns() {
        let mut left = segment_with_styles("Diffusion.", 40., true, None, None);
        let mut right = segment_with_styles("a noisy copy", 320., false, None, None);
        left.column_id = 0;
        left.column_interval = [0., 0.5];
        right.column_id = 1;
        right.column_interval = [0.5, 1.];
        let mut lines = vec![left, right];

        merge_inline_bold_heads(&mut lines, 10.);

        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "Diffusion.");
        assert_eq!(lines[1].text, "a noisy copy");
    }
}

// Some math fonts paint a spacing tilde on a separate baseline. Only
// associate it with a letter directly underneath, never a nearby operator.
fn over_letter(mark: &Glyph, base: &Glyph, size: [f64; 2]) -> bool {
    let [l, r, ..] = frame(mark, size);
    let [x, u, ..] = frame(base, size);
    let [a, b, c, d] = mark.bbox;
    let [left, top, right, bottom] = base.bbox;
    let (height, gap) = match mark.turn {
        0 => (d - b, top - d),
        1 => (c - a, a - right),
        2 => (d - b, b - bottom),
        _ => (c - a, left - c),
    };
    let scale = size[1 - mark.turn as usize % 2];
    base.ch.is_alphabetic()
        && l > x
        && r <= u
        && (0.85..=1.15).contains(&(mark.em / base.em))
        && (0.20..=0.5).contains(&((base.baseline - mark.baseline) / base.em))
        && height * scale <= 0.18 * base.em
        && (0. ..=0.22 * base.em).contains(&(gap * scale))
}

fn attach_scripts(rows: &mut [Vec<Glyph>], size: [f64; 2]) {
    // Decide against the original rows. Never chain through another script
    // or rewrite the PDFium coordinates used by selection and provenance.
    let mut moves = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let mut start = 0;
        while start < row.len() {
            let first = &row[start];
            let mut end = start + 1;
            while end < row.len()
                && frame(&row[end], size)[0] - frame(&row[end - 1], size)[1] < first.em * 0.65
            {
                end += 1;
            }
            let run = &row[start..end];
            let from = start;
            start = end;
            let accent = run.len() == 1 && matches!(first.ch, '˜' | '\u{303}');
            if run.len() > 6
                || !accent
                    && !run
                        .iter()
                        .all(|g| g.ch.is_alphanumeric() || "∗†*§°‡⁺⁻,;:()[]".contains(g.ch))
            {
                continue;
            }
            let l = frame(first, size)[0];
            let r = frame(run.last().unwrap(), size)[1];
            let mut best = None;
            let mut score = f64::INFINITY;
            let lower = rows.partition_point(|other| {
                (other[0].turn, other[0].baseline) < (first.turn, first.baseline - 1.5 * first.em)
            });
            for (j, base) in rows.iter().enumerate().skip(lower) {
                if base[0].turn != first.turn || base[0].baseline > first.baseline + 1.5 * first.em
                {
                    break;
                }
                if i == j || base.len() < 2 {
                    continue;
                }
                let at = base.partition_point(|g| frame(g, size)[0] < l);
                // Require neighbouring prose. Repeated isolated variables
                // in diagrams can share a baseline across the entire page.
                if accent
                    && [
                        &base[at.saturating_sub(6)..at.saturating_sub(1)],
                        &base[at..(at + 5).min(base.len())],
                    ]
                    .iter()
                    .any(|side| {
                        side.iter()
                            .filter(|g| {
                                g.ch.is_alphabetic()
                                    && (frame(g, size)[0] - l).abs() < 3. * first.em
                            })
                            .count()
                            < 2
                    })
                {
                    continue;
                }
                for g in &base[at.saturating_sub(2)..(at + 2).min(base.len())] {
                    let dy = (g.baseline - first.baseline).abs() / g.em;
                    let [x, u, ..] = frame(g, size);
                    let gap = (x - r).max(l - u).max(0.) / g.em;
                    if accent {
                        if over_letter(first, g, size) && dy < score {
                            score = dy;
                            best = Some((j, Some((g.bold, g.italic, g.math))));
                        }
                    } else if !g.ch.is_whitespace()
                        && gap <= 0.65
                        && (0.12..=0.56).contains(&dy)
                        && run.iter().all(|m| m.em <= 0.87 * g.em)
                        && gap + dy < score
                    {
                        score = gap + dy;
                        best = Some((j, None));
                    }
                }
            }
            if let Some(j) = best {
                moves.push((i, from, end, j));
            }
        }
    }
    for (i, start, end, (j, accent)) in moves.into_iter().rev() {
        let mut moved: Vec<_> = rows[i].drain(start..end).collect();
        if let Some(style) = accent {
            let mark = &mut moved[0];
            mark.ch = '\u{303}';
            (mark.bold, mark.italic, mark.math) = style;
        }
        rows[j].extend(moved);
    }
}

#[derive(Debug, Clone)]
struct GutterBin {
    turn: u8,
    bin: i32,
    center: f64,
    total: usize,
    body_pairs: usize,
    score: f64,
}

fn body_side(glyphs: &[Glyph]) -> bool {
    let non_space = glyphs.iter().filter(|g| !g.ch.is_whitespace()).count();
    let letters = glyphs.iter().filter(|g| g.ch.is_alphabetic()).count();
    let operators = glyphs
        .iter()
        .filter(|g| g.math || "=∑∫√≤≥±×≈∂∏∞∇^_→\\".contains(g.ch))
        .count();
    non_space >= 4
        && letters >= 3
        && operators * 100 < non_space * 60
        && !glyphs.iter().all(|g| g.bold)
}

fn detached_numeric_label(row: &[Glyph], split: usize, size: [f64; 2], em: f64) -> bool {
    if split >= row.len()
        || !row[split].ch.is_ascii_digit()
        || split > 0 && row[split - 1].ch.is_ascii_digit()
    {
        return false;
    }
    let mut end = split;
    while end < row.len() && row[end].ch.is_ascii_digit() {
        end += 1;
    }
    let count = end.saturating_sub(split);
    if count != 3 {
        return false;
    }
    let value = row[split..end].iter().fold(0u32, |value, glyph| {
        value * 10 + u32::from(glyph.ch as u8 - b'0')
    });
    value <= 50
        && row[split].em <= 1.15 * em
        && end < row.len()
        && row[end].ch.is_alphabetic()
        && frame(&row[end], size)[0] - frame(&row[end - 1], size)[1] > 1.25 * em
}

fn numeric_label_boundary(row: &[Glyph], end: usize, size: [f64; 2], em: f64) -> bool {
    if end == 0
        || end >= row.len()
        || !row[end - 1].ch.is_ascii_digit()
        || row[end].ch.is_ascii_digit()
    {
        return false;
    }
    let mut start = end - 1;
    while start > 0 && row[start - 1].ch.is_ascii_digit() {
        start -= 1;
    }
    let count = end - start;
    count == 3
        && row[start].em <= 1.15 * em
        && frame(&row[end], size)[0] - frame(&row[end - 1], size)[1] > 1.25 * em
}

// A persistent vertical strip of whitespace distinguishes a narrow column
// gutter from occasional large word advances in justified text. Scan between
// adjacent ink glyphs so an explicit trailing space cannot hide the gutter.
// A candidate is accepted only after paired body evidence, an open vertical
// channel, and aligned column edges have been seen on independent baselines.
fn gutter_bins(
    rows: &[Vec<Glyph>],
    size: [f64; 2],
    em: f64,
    excluded_rows: &[bool],
) -> Vec<GutterBin> {
    use std::collections::{BTreeMap, BTreeSet};
    #[derive(Default)]
    struct Acc {
        turn: u8,
        bin: i32,
        centers: Vec<f64>,
        baselines: BTreeSet<usize>,
        body_pairs: usize,
        body_min: f64,
        body_max: f64,
        pair_min: f64,
        pair_max: f64,
        body_candidates: Vec<(f64, f64)>,
    }
    let mut body_bounds = [(f64::INFINITY, f64::NEG_INFINITY); 4];
    for (row_index, row) in rows.iter().enumerate() {
        if excluded_rows.get(row_index).copied().unwrap_or(false) {
            continue;
        }
        if row.is_empty() || !body_side(row) {
            continue;
        }
        let turn = row[0].turn as usize;
        let baseline = row[0].baseline;
        body_bounds[turn].0 = body_bounds[turn].0.min(baseline);
        body_bounds[turn].1 = body_bounds[turn].1.max(baseline);
    }
    let mut counts = BTreeMap::<(u8, i32), Acc>::new();
    for (row_index, row) in rows.iter().enumerate() {
        if excluded_rows.get(row_index).copied().unwrap_or(false) || row.len() < 2 {
            continue;
        }
        let turn = row[0].turn;
        let Some(first_ink) = row.iter().position(|glyph| !glyph.ch.is_whitespace()) else {
            continue;
        };
        let Some(last_ink) = row.iter().rposition(|glyph| !glyph.ch.is_whitespace()) else {
            continue;
        };
        let row_left = frame(&row[first_ink], size)[0];
        let row_right = frame(&row[last_ink], size)[1];
        let ink = row
            .iter()
            .enumerate()
            .filter(|(_, glyph)| !glyph.ch.is_whitespace());
        for ((_, left), (right_index, right)) in ink.clone().zip(ink.skip(1)) {
            let a = frame(left, size)[1];
            let b = frame(right, size)[0];
            if b - a < 1.25 * em || a - row_left < 6. * em || row_right - b < 6. * em {
                continue;
            }
            let split = right_index;
            let left_body = body_side(&row[..split]);
            let right_body = body_side(&row[split..]);
            let center = (a + b) / 2.;
            let bin = (center / em).floor() as i32;
            let entry = counts.entry((turn, bin)).or_insert_with(|| Acc {
                turn,
                bin,
                pair_min: f64::INFINITY,
                pair_max: f64::NEG_INFINITY,
                ..Default::default()
            });
            entry.centers.push(center);
            entry.baselines.insert(row_index);
            entry.body_min = entry.body_min.min(row[0].baseline);
            entry.body_max = entry.body_max.max(row[0].baseline);
            if left_body && right_body && !detached_numeric_label(row, split, size, em) {
                entry.body_pairs += 1;
                entry.body_candidates.push((row_left, row_right));
                entry.pair_min = entry.pair_min.min(row[0].baseline);
                entry.pair_max = entry.pair_max.max(row[0].baseline);
            }
        }
    }
    counts
        .into_values()
        .filter_map(|entry| {
            let (page_min, page_max) = body_bounds[entry.turn as usize];
            let body_span = (page_max - page_min).max(em);
            let candidate_span = (entry.body_max - entry.body_min + em).max(em);
            let body_height = candidate_span / body_span;
            let body_pairs = entry.body_pairs;
            if body_pairs < 3 || (entry.baselines.len() < 4 && body_height < 0.6) {
                return None;
            }
            let center = entry.centers.iter().sum::<f64>() / entry.centers.len() as f64;
            let center_spread = entry
                .centers
                .iter()
                .map(|value| (value - center).abs())
                .fold(0., f64::max);
            let median = |mut values: Vec<f64>| {
                values.sort_by(f64::total_cmp);
                values[values.len() / 2]
            };
            let left_model = median(
                entry
                    .body_candidates
                    .iter()
                    .map(|(left, _)| *left)
                    .collect(),
            );
            let right_model = median(
                entry
                    .body_candidates
                    .iter()
                    .map(|(_, right)| *right)
                    .collect(),
            );
            let aligned: Vec<_> = entry
                .body_candidates
                .iter()
                .copied()
                .filter(|(left, right)| {
                    (*left - left_model).abs() <= 0.8 * em
                        && (*right - right_model).abs() <= 0.8 * em
                })
                .collect();
            if aligned.len() < 3 || aligned.len() * 2 < entry.body_candidates.len() {
                return None;
            }
            let left_spread = aligned
                .iter()
                .map(|(left, _)| *left)
                .fold(f64::NEG_INFINITY, f64::max)
                - aligned
                    .iter()
                    .map(|(left, _)| *left)
                    .fold(f64::INFINITY, f64::min);
            let right_spread = aligned
                .iter()
                .map(|(_, right)| *right)
                .fold(f64::NEG_INFINITY, f64::max)
                - aligned
                    .iter()
                    .map(|(_, right)| *right)
                    .fold(f64::INFINITY, f64::min);
            if center_spread > 0.8 * em || left_spread > 0.8 * em || right_spread > 0.8 * em {
                return None;
            }

            // A real gutter is a continuous vertical channel. A justified
            // single-column line may have the same local gap, but other body
            // rows then paint through the proposed middle. Keep that ratio at
            // zero for short evidence and at most one fifth for longer bands.
            let mut body_rows = 0;
            let mut crossing_rows = 0;
            for (row_index, row) in rows.iter().enumerate() {
                if excluded_rows.get(row_index).copied().unwrap_or(false)
                    || row.first().is_none_or(|glyph| glyph.turn != entry.turn)
                    || row[0].baseline < entry.pair_min
                    || row[0].baseline > entry.pair_max
                    || !body_side(row)
                {
                    continue;
                }
                body_rows += 1;
                if row
                    .iter()
                    .filter(|glyph| !glyph.ch.is_whitespace())
                    .any(|glyph| {
                        let [left, right, ..] = frame(glyph, size);
                        left < center + 0.4 * em && right > center - 0.4 * em
                    })
                {
                    crossing_rows += 1;
                }
            }
            if body_rows == 0 || crossing_rows * 5 > body_rows {
                return None;
            }
            Some(GutterBin {
                turn: entry.turn,
                bin: entry.bin,
                center,
                total: entry.centers.len(),
                body_pairs,
                score: 0.,
            })
        })
        .collect()
}

fn glyph_text(glyphs: &[Glyph]) -> String {
    glyphs.iter().map(|glyph| glyph.ch).collect()
}

fn caption_split(row: &[Glyph], size: [f64; 2], em: f64) -> Option<f64> {
    for split in 1..row.len() {
        let Some(left_first) = row[..split]
            .iter()
            .position(|glyph| !glyph.ch.is_whitespace())
        else {
            continue;
        };
        let Some(right_offset) = row[split..]
            .iter()
            .position(|glyph| !glyph.ch.is_whitespace())
        else {
            continue;
        };
        let right_first = split + right_offset;
        let left_text = glyph_text(&row[left_first..split]);
        let right_text = glyph_text(&row[right_first..]);
        if super::blocks::caption(left_text.trim()).is_none()
            || super::blocks::caption(right_text.trim()).is_none()
        {
            continue;
        }
        let left_last = row[..split]
            .iter()
            .rposition(|glyph| !glyph.ch.is_whitespace())
            .unwrap();
        let gap = frame(&row[right_first], size)[0] - frame(&row[left_last], size)[1];
        if gap >= 0.1 * em {
            return Some(
                (frame(&row[left_last], size)[1] + frame(&row[right_first], size)[0]) / 2.,
            );
        }
    }
    None
}

fn caption_row_sides(row: &[Glyph], size: [f64; 2], gutter: f64) -> Option<(bool, bool)> {
    let mut left = false;
    let mut right = false;
    for glyph in row.iter().filter(|glyph| !glyph.ch.is_whitespace()) {
        let [start, end, ..] = frame(glyph, size);
        if end <= gutter {
            left = true;
        } else if start >= gutter {
            right = true;
        } else {
            return None;
        }
    }
    (left || right).then_some((left, right))
}

// Detect only a short, repeated pair of caption tracks. These rows are kept
// out of page-wide gutter evidence, so a local figure pair cannot reclassify
// the full-width prose above or below it as a two-column page.
fn caption_band_rows(
    rows: &[Vec<Glyph>],
    size: [f64; 2],
    em: f64,
) -> (Vec<bool>, Vec<Option<f64>>) {
    let mut marked = vec![false; rows.len()];
    let mut gutters = vec![None; rows.len()];
    let mut claimed = vec![false; rows.len()];
    for seed in 0..rows.len() {
        if claimed[seed] {
            continue;
        }
        let Some(gutter) = caption_split(&rows[seed], size, em) else {
            continue;
        };
        let turn = rows[seed].first().map_or(0, |glyph| glyph.turn);
        let mut indices = vec![seed];
        let mut sides = caption_row_sides(&rows[seed], size, gutter).unwrap_or((false, false));
        let mut previous = rows[seed][0].baseline;
        for (index, row) in rows.iter().enumerate().skip(seed + 1) {
            if row.first().is_none_or(|glyph| glyph.turn != turn) {
                continue;
            }
            let baseline = row[0].baseline;
            if (baseline - previous).abs() > 3.5 * em {
                break;
            }
            let Some((left, right)) = caption_row_sides(row, size, gutter) else {
                break;
            };
            let text_len = row.iter().filter(|glyph| !glyph.ch.is_whitespace()).count();
            if text_len == 0 || text_len > 180 {
                break;
            }
            indices.push(index);
            sides.0 |= left;
            sides.1 |= right;
            previous = baseline;
        }
        let left_rows = indices
            .iter()
            .filter(|&&index| caption_row_sides(&rows[index], size, gutter).is_some_and(|s| s.0))
            .count();
        let right_rows = indices
            .iter()
            .filter(|&&index| caption_row_sides(&rows[index], size, gutter).is_some_and(|s| s.1))
            .count();
        if sides.0 && sides.1 && indices.len() >= 3 && left_rows >= 2 && right_rows >= 2 {
            for index in indices {
                marked[index] = true;
                gutters[index] = Some(gutter);
                claimed[index] = true;
            }
        }
    }
    (marked, gutters)
}

fn caption_gap_at(row: &[Glyph], index: usize, size: [f64; 2], em: f64, gutter: f64) -> bool {
    if index == 0 || index >= row.len() {
        return false;
    }
    let Some(left) = row[..index]
        .iter()
        .rposition(|glyph| !glyph.ch.is_whitespace())
    else {
        return false;
    };
    let Some(right_offset) = row[index..]
        .iter()
        .position(|glyph| !glyph.ch.is_whitespace())
    else {
        return false;
    };
    let right = index + right_offset;
    let left_end = frame(&row[left], size)[1];
    let right_start = frame(&row[right], size)[0];
    left_end <= gutter && right_start >= gutter && right_start - left_end >= 0.1 * em
}

#[derive(Clone, Copy)]
struct LocalColumn {
    id: u8,
    interval: [f64; 2],
}

fn local_caption_columns(
    lines: &[Segment],
    size: [f64; 2],
    em: f64,
    caption_rows: &[bool],
) -> Vec<Option<LocalColumn>> {
    use std::collections::BTreeMap;
    let mut groups = BTreeMap::<(u8, usize), Vec<usize>>::new();
    for (index, line) in lines.iter().enumerate() {
        if caption_rows.get(line.row).copied().unwrap_or(false) {
            groups
                .entry((line.glyphs[0].turn, line.row))
                .or_default()
                .push(index);
        }
    }
    let mut result = vec![None; lines.len()];
    let mut claimed = std::collections::BTreeSet::new();
    for ((turn, row), seed_indices) in &groups {
        if claimed.contains(&(*turn, *row)) {
            continue;
        }
        let mut seed = seed_indices.clone();
        seed.sort_by(|a, b| lines[*a].left.total_cmp(&lines[*b].left));
        let Some((left, right)) = seed
            .windows(2)
            .find(|pair| {
                (super::blocks::caption(&lines[pair[0]].text).is_some()
                    || super::blocks::caption(&lines[pair[1]].text).is_some())
                    && lines[pair[0]].right < lines[pair[1]].left
            })
            .map(|pair| (pair[0], pair[1]))
        else {
            continue;
        };
        let width = size[*turn as usize % 2];
        let gutter = (lines[left].right + lines[right].left) / 2.;
        let midpoint = (gutter / width).clamp(0.2, 0.8);
        let mut local = Vec::new();
        let mut left_rows = 0;
        let mut right_rows = 0;
        let mut previous_baseline = lines[seed[0]].y;
        for ((group_turn, group_row), indices) in groups.range((*turn, *row)..) {
            if *group_turn != *turn {
                break;
            }
            let current_baseline = lines[indices[0]].y;
            if *group_row != *row && (current_baseline - previous_baseline).abs() > 3.5 * em {
                break;
            }
            let mut row_sides = [Vec::new(), Vec::new()];
            for &index in indices {
                let line = &lines[index];
                if line.right <= gutter + 0.1 * em {
                    row_sides[0].push(index);
                } else if line.left >= gutter - 0.1 * em {
                    row_sides[1].push(index);
                } else {
                    row_sides = [Vec::new(), Vec::new()];
                    break;
                }
            }
            if row_sides.iter().all(Vec::is_empty) {
                break;
            }
            if !row_sides[0].is_empty() {
                left_rows += 1;
            }
            if !row_sides[1].is_empty() {
                right_rows += 1;
            }
            let [left_lines, right_lines] = row_sides;
            local.extend(left_lines.into_iter().map(|index| {
                (
                    index,
                    LocalColumn {
                        id: 0,
                        interval: [0., midpoint],
                    },
                )
            }));
            local.extend(right_lines.into_iter().map(|index| {
                (
                    index,
                    LocalColumn {
                        id: 1,
                        interval: [midpoint, 1.],
                    },
                )
            }));
            claimed.insert((*group_turn, *group_row));
            previous_baseline = current_baseline;
        }
        if left_rows >= 2 && right_rows >= 2 {
            for (index, column) in local {
                result[index] = Some(column);
            }
        }
    }
    result
}

fn merge_local_caption_runs(lines: &mut Vec<Segment>, em: f64) {
    let mut i = 0;
    while i + 1 < lines.len() {
        let (left, right) = (&lines[i], &lines[i + 1]);
        let same_column = left.column_id == right.column_id
            && left.column_interval == right.column_interval
            && left.column_interval != [0., 1.];
        let same_row = left.row == right.row && left.glyphs[0].turn == right.glyphs[0].turn;
        let gap = right.left - left.right;
        if !same_column
            || !same_row
            || left.artifact
            || right.artifact
            || display_formula(left, em)
            || display_formula(right, em)
            || !(0.1 * em..=4.5 * em).contains(&gap)
        {
            i += 1;
            continue;
        }
        let mut merged = lines.remove(i);
        let next = lines.remove(i);
        if !merged.text.ends_with(char::is_whitespace)
            && !next.text.starts_with(char::is_whitespace)
        {
            merged.text.push(' ');
            merged.source.push(None);
        }
        let offset = merged.glyphs.len() as u32;
        merged.text.push_str(&next.text);
        merged.source.extend(
            next.source
                .into_iter()
                .map(|index| index.map(|index| index + offset)),
        );
        merged.glyphs.extend(next.glyphs);
        merged.right = merged.right.max(next.right);
        merged.solo = false;
        merged.overlaps_graphic |= next.overlaps_graphic;
        lines.insert(i, merged);
    }
}

fn confirmed_gutter(gutters: &[GutterBin], turn: u8, center: f64, em: f64) -> bool {
    gutters.iter().any(|g| {
        g.turn == turn
            && (g.center - center).abs() <= 1.25 * em
            && g.total >= 3
            && g.body_pairs >= 3
    })
}

fn assign_columns(lines: &mut [Segment], size: [f64; 2], em: f64, gutters: &[GutterBin]) {
    let mut split = [Vec::<f64>::new(), Vec::new(), Vec::new(), Vec::new()];
    for turn in 0..4_u8 {
        let width = size[turn as usize % 2];
        let mut candidates: Vec<_> = gutters
            .iter()
            .filter(|g| g.turn == turn && g.center > width * 0.18 && g.center < width * 0.82)
            .collect();
        // Stable tie-breaking is part of the index contract. Never depend on
        // hash iteration order when equal evidence appears in a page.
        candidates.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then(b.total.cmp(&a.total))
                .then_with(|| {
                    (a.center - width / 2.)
                        .abs()
                        .total_cmp(&(b.center - width / 2.).abs())
                })
                .then(a.bin.cmp(&b.bin))
        });
        for candidate in candidates {
            if split[turn as usize]
                .iter()
                .all(|center| (center - candidate.center).abs() > 1.25 * em)
            {
                split[turn as usize].push(candidate.center);
            }
            if split[turn as usize].len() == 31 {
                break;
            }
        }
        split[turn as usize].sort_by(f64::total_cmp);
    }
    for line in lines {
        let turn = line.glyphs[0].turn;
        // frame() returns [left, right, page_width, page_height] for the
        // visual reading direction.  line.left/right and gutter are both in
        // this same page-frame coordinate system.
        let width = size[turn as usize % 2];
        let gutters = &split[turn as usize];
        if gutters.is_empty() {
            line.column_id = 0;
            line.column_interval = [0., 1.];
            continue;
        }
        let left = (line.left / width).clamp(0., 1.);
        let right = (line.right / width).clamp(0., 1.);
        let crossing = gutters
            .iter()
            .copied()
            .filter(|&gutter| line.left < gutter && line.right > gutter)
            .collect::<Vec<_>>();
        if !crossing.is_empty()
            && (crossing.len() > 1 || line.left < crossing[0] - em || line.right > crossing[0] + em)
            && line.right - line.left >= 0.34 * width
        {
            // Only a geometric span can start a band. A short final row
            // needs role and graphic evidence available later in finish().
            line.column_id = 255;
            line.column_interval = [left, right];
        } else {
            let center = (line.left + line.right) * 0.5;
            let column = gutters.partition_point(|&gutter| gutter < center);
            let start = if column == 0 {
                0.
            } else {
                gutters[column - 1] / width
            };
            let end = if column == gutters.len() {
                1.
            } else {
                gutters[column] / width
            };
            line.column_id = column.min(254) as u8;
            line.column_interval = [start, end];
        }
    }
}

fn has_right_formula_label(text: &str) -> bool {
    let text = text.trim_end();
    let Some(without_close) = text.strip_suffix(')') else {
        return false;
    };
    let Some(open) = without_close.rfind('(') else {
        return false;
    };
    let number = &without_close[open + 1..];
    !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
}

fn has_multiletter_script(text: &str) -> bool {
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if !matches!(ch, '_' | '^') {
            continue;
        }
        if chars.peek() == Some(&'{') {
            chars.next();
            let mut count = 0;
            for next in chars.by_ref() {
                if next == '}' {
                    break;
                }
                if next.is_alphabetic() {
                    count += 1;
                }
            }
            if count >= 2 {
                return true;
            }
        } else {
            let mut count = 0;
            while chars.peek().is_some_and(|next| next.is_alphabetic()) {
                chars.next();
                count += 1;
            }
            if count >= 2 {
                return true;
            }
        }
    }
    false
}

fn bare_formula_words(text: &str) -> Vec<String> {
    let mut output = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if matches!(ch, '_' | '^') {
            output.push(' ');
            if chars.peek() == Some(&'{') {
                chars.next();
                for next in chars.by_ref() {
                    if next == '}' {
                        break;
                    }
                }
            } else {
                while chars.peek().is_some_and(|next| next.is_alphabetic()) {
                    chars.next();
                }
            }
        } else {
            output.push(ch);
        }
    }
    output
        .split_whitespace()
        .map(|word| {
            word.chars()
                .filter(|ch| ch.is_alphanumeric())
                .collect::<String>()
        })
        .filter(|word| !word.is_empty())
        .collect()
}

fn explicit_formula_signature(text: &str) -> bool {
    let words = text.split_whitespace().count();
    let bare_words = bare_formula_words(text);
    text.contains('=')
        && text.matches('_').count() + text.matches('^').count() >= 2
        && has_multiletter_script(text)
        && text.contains('(')
        && text.contains(',')
        && has_right_formula_label(text)
        && words <= 10
        && bare_words.iter().all(|word| word.chars().count() <= 2)
}

fn display_formula(line: &Segment, em: f64) -> bool {
    let text = line.text.trim();
    let delimited = (text.starts_with('$') && text.ends_with('$'))
        || (text.starts_with(r"\[") && text.ends_with(r"\]"));
    let non_space = line.glyphs.iter().filter(|g| !g.ch.is_whitespace()).count();
    if non_space == 0 {
        return false;
    }
    if explicit_formula_signature(text) {
        return true;
    }
    let math_like = line
        .glyphs
        .iter()
        .filter(|g| !g.ch.is_whitespace())
        .filter(|g| g.math || "=∑∫√≤≥±×≈∂∏∞∇^_→\\".contains(g.ch))
        .count();
    let commands = [
        r"\vspace", r"\label", r"\prod", r"\sum", r"\frac", r"\mid", r"\vb", r"\mathbb",
        r"\mathit", r"\mathrm", r"\left", r"\right",
    ]
    .iter()
    .filter(|command| text.contains(**command))
    .count();
    let span = line.right - line.left;
    let collapsed = non_space >= 8 && span < em * (1.5 + 0.18 * non_space as f64);
    let words = text.split_whitespace().count();
    let letters = text.chars().filter(|c| c.is_alphabetic()).count();
    let styled_math = line
        .glyphs
        .iter()
        .filter(|g| !g.ch.is_whitespace())
        .all(|g| g.italic || g.math);
    let isolated_formula = non_space <= 12
        && styled_math
        && (text.chars().any(|c| "=+−-*/<>≤≥±×≈^_".contains(c)) || non_space == 1);
    // Italic body glyphs and a couple of superscript symbols occur in normal
    // figure captions. Keep a prose sentence available for translation unless
    // it is overwhelmingly mathematical or explicitly delimited.
    let prose_sentence = words >= 4 && letters >= 12 && !text.contains(['$', '\\']);
    if prose_sentence
        && !collapsed
        && !delimited
        && commands == 0
        && math_like * 100 < non_space * 75
    {
        return false;
    }
    let plain_alphanumeric = text
        .chars()
        .all(|ch| ch.is_alphanumeric() || ch.is_whitespace());
    let collapsed_formula = collapsed && (math_like > 0 || commands > 0 || !plain_alphanumeric);
    delimited
        || collapsed_formula
        || math_like * 100 >= non_space * 60
        || isolated_formula
        || commands >= 2
        || commands == 1
            && (math_like * 100 >= non_space * 40 || !text.contains(char::is_alphabetic))
}

// A review number may be closer to the body than a column gutter.
// Find a possible cut without changing the line until a column is confirmed.
#[derive(Clone, Copy)]
struct Label {
    line: usize,
    value: u32,
    x: f64,
    digits: usize,
}

fn label(
    line: usize,
    s: &Segment,
    size: [f64; 2],
    em: f64,
    right: bool,
    review: bool,
) -> Option<Label> {
    let glyphs = &s.glyphs;
    let at = |i: usize| &glyphs[if right { glyphs.len() - 1 - i } else { i }];
    let edge = |g: &Glyph| {
        let [l, r, w, ..] = frame(g, size);
        if right { [w - r, w - l, w] } else { [l, r, w] }
    };
    let [x, mut end, w] = edge(at(0));
    if (!review && x >= 0.06 * w) || !at(0).ch.is_ascii_digit() {
        return None;
    }
    let mut digits = 1;
    while digits < glyphs.len() {
        let g = at(digits);
        let [start, stop, ..] = edge(g);
        let gap = start - end;
        // Within a normal segment require a real gap and smaller type.
        // Keep ordinary numeric prefixes (including numbered lists) intact.
        if (gap >= 0.75 * em && at(0).em < g.em) || (review && digits == 3 && gap >= 0.5 * em) {
            break;
        }
        if !g.ch.is_ascii_digit() || digits == 5 {
            return None;
        }
        end = stop;
        digits += 1;
    }
    let center = (x + end) / (2. * w);
    if review {
        if digits != 3 || !(center < 0.16 || (0.38..=0.62).contains(&center)) {
            return None;
        }
    } else if center >= 0.06 {
        return None;
    }
    let start = if right { glyphs.len() - digits } else { 0 };
    let value = glyphs[start..start + digits]
        .iter()
        .fold(0, |v, g| v * 10 + (g.ch as u32 - '0' as u32));
    Some(Label {
        line,
        value,
        x,
        digits,
    })
}

// A large heading can absorb the first gutter number into its trailing
// edge. Extend only an already confirmed track by one matching baseline.
fn gutter_predecessor(
    lines: &[Segment],
    first: Label,
    pitch: f64,
    size: [f64; 2],
    em: f64,
) -> Option<usize> {
    let base = &lines[first.line];
    let model = &base.glyphs[0];
    let width = frame(model, size)[2];
    if !(0.38..=0.62).contains(&(first.x / width)) {
        return None;
    }
    let row = base.row.checked_sub(1)?;
    let start = lines[..first.line].partition_point(|s| s.row < row);
    (start..first.line)
        .take_while(|&i| lines[i].row == row)
        .find(|&i| {
            let s = &lines[i];
            let body = &lines[i + 1];
            if body.row != row
                || (base.y - s.y - pitch).abs() >= pitch * 0.2
                || s.glyphs.len() <= first.digits
            {
                return false;
            }
            let (heading, digits) = s.glyphs.split_at(s.glyphs.len() - first.digits);
            let prev = heading.last().unwrap();
            let x = frame(&digits[0], size)[0];
            let gap = body.left - s.right;
            prev.em > em
                && prev.em > model.em
                && frame(prev, size)[1] < x
                && body.glyphs[0].em > model.em
                && (0.5 * em..=5. * em).contains(&gap)
                && (x - first.x).abs() < 0.25 * em
                && digits.iter().all(|g| {
                    g.turn == model.turn
                        && (g.em - model.em).abs() < 0.1 * model.em
                        && g.ch.is_ascii_digit()
                })
                && digits
                    .iter()
                    .fold(0, |v, g| v * 10 + (g.ch as u32 - '0' as u32))
                    + 1
                    == first.value
        })
}

fn mark_numbers(lines: &mut Vec<Segment>, size: [f64; 2], em: f64, right: bool) {
    let mut cuts = vec![0; lines.len()];
    let candidates: Vec<_> = lines
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.artifact)
        .filter_map(|(i, s)| label(i, s, size, em, right, false))
        .collect();
    // Two aligned numbers alone can be paragraph subjects. Require a
    // regular run, counting unnumbered baselines as well as numbered ones.
    for run in candidates.windows(3) {
        let [a, b, c] = [run[0], run[1], run[2]];
        let step = b.value.saturating_sub(a.value);
        let first = &lines[a.line];
        let middle = &lines[b.line];
        let last = &lines[c.line];
        let stride = middle.row - first.row;
        if step == 0 || c.value != b.value + step || last.row - middle.row != stride {
            continue;
        }
        // Sparse line labels must be standalone, with one baseline
        // per counted line. Never bridge prose with numeric prefixes.
        if stride != 1
            && (stride != step as usize
                || run.iter().any(|l| l.digits != lines[l.line].glyphs.len()))
        {
            continue;
        }
        let dy = middle.y - first.y;
        let next = last.y - middle.y;
        if first.glyphs[0].turn == last.glyphs[0].turn
            && (a.x - b.x).abs().max((b.x - c.x).abs()) <= em
            && dy.min(next) >= 0.7 * em * stride as f64
            && dy.max(next) <= 2.5 * em * stride as f64
            && (dy - next).abs() <= 0.25 * dy.min(next)
        {
            for label in run {
                cuts[label.line] = label.digits;
            }
        }
    }
    let mut tails = std::collections::BTreeMap::new();
    if !right {
        // Separate aligned tracks before looking for consecutive numbers.
        // Two-column review copies often restart numbering at the gutter.
        let mut tracks = std::collections::BTreeMap::<(u8, i32), Vec<Label>>::new();
        for (i, line) in lines.iter().enumerate() {
            let Some(candidate) = label(i, line, size, em, false, true) else {
                continue;
            };
            let first = &line.glyphs[0];
            let next = if candidate.digits == line.glyphs.len() {
                lines
                    .get(i + 1)
                    .filter(|s| s.row == line.row)
                    .map(|s| &s.glyphs[0])
            } else {
                line.glyphs.get(candidate.digits)
            };
            let Some(body) = next else { continue };
            // Numbers, punctuation and letters can all start the real text.
            // Require a smaller detached label, not a same-size list prefix.
            let gap = frame(body, size)[0] - frame(&line.glyphs[2], size)[1];
            if first.em >= body.em || !(0.5 * em..=5. * em).contains(&gap) {
                continue;
            }
            tracks
                .entry((first.turn, (candidate.x / em).round() as i32))
                .or_default()
                .push(candidate);
        }
        for track in tracks.values() {
            for run in track.windows(6) {
                let pitch = lines[run[1].line].y - lines[run[0].line].y;
                if (0.7 * em..=2.5 * em).contains(&pitch)
                    && run.windows(2).all(|pair| {
                        let (a, b) = (pair[0], pair[1]);
                        b.value == a.value + 1
                            && (lines[b.line].y - lines[a.line].y - pitch).abs() < pitch * 0.2
                    })
                {
                    if cuts[run[0].line] == 0
                        && let Some(i) = gutter_predecessor(lines, run[0], pitch, size, em)
                    {
                        tails.insert(i, run[0].digits);
                    }
                    for c in run {
                        cuts[c.line] = c.digits;
                    }
                }
            }
        }
    }
    // Never let ambiguous cuts overlap or consume the entire heading.
    tails.retain(|&i, n| cuts[i] + *n < lines[i].glyphs.len());
    // Split the prefix first: a single heading can touch both tracks.
    for (line, digits, right) in cuts
        .into_iter()
        .enumerate()
        .map(|(i, n)| (i, n, right))
        .chain(tails.into_iter().map(|(i, n)| (i, n, true)))
    {
        if digits == 0 {
            continue;
        }
        let s = &mut lines[line];
        if digits == s.glyphs.len() {
            s.artifact = true;
        } else {
            let (a, b) = s.glyphs.split_at(if right {
                s.glyphs.len() - digits
            } else {
                digits
            });
            let (number, body) = if right { (b, a) } else { (a, b) };
            let mut artifact = segment(number, size, em, s.row);
            artifact.artifact = true;
            *s = segment(body, size, em, s.row);
            lines.push(artifact);
        }
    }
}

fn continued_caption(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.starts_with("table ")
        && lower[6..].starts_with(|c: char| c.is_ascii_digit())
        && lower.contains("continued")
}

impl Layout {
    pub fn new(page_index: u32, mut glyphs: Vec<Glyph>, size: [f64; 2]) -> Self {
        let mut sizes: Vec<_> = glyphs.iter().map(|g| g.em).collect();
        let em = if sizes.is_empty() {
            1.
        } else {
            let mid = sizes.len() / 2;
            *sizes.select_nth_unstable_by(mid, f64::total_cmp).1
        };
        glyphs.sort_by(|a, b| a.turn.cmp(&b.turn).then(a.baseline.total_cmp(&b.baseline)));
        let mut rows: Vec<Vec<Glyph>> = Vec::new();
        let mut rest = &mut glyphs[..];
        while let Some(first) = rest.first() {
            let n = rest.partition_point(|g| {
                g.turn == first.turn && g.baseline - first.baseline <= 0.20 * first.em
            });
            let (row, next) = rest.split_at_mut(n);
            rest = next;
            row.sort_by(|a, b| {
                frame(a, size)[0]
                    .total_cmp(&frame(b, size)[0])
                    .then(a.raw.cmp(&b.raw))
            });
            rows.push(row.to_vec());
        }
        let (caption_rows, caption_gutters) = caption_band_rows(&rows, size, em);
        let mut gutters = rast::detect_gutters(&rows, size, em, &caption_rows, &[]);
        // A small synthetic or sparse page may not have enough vertical span
        // for the strict Breuel aspect-ratio guard. Keep the prior geometry
        // probe as a bounded compatibility fallback for those pages. It still
        // requires paired body rows and a continuous non-crossing channel.
        if gutters.is_empty() {
            gutters = gutter_bins(&rows, size, em, &caption_rows);
        }
        attach_scripts(&mut rows, size);
        let mut lines = Vec::new();
        for (row_id, row) in rows
            .iter_mut()
            .enumerate()
            .filter(|(_, row)| !row.is_empty())
        {
            row.sort_by(|a, b| {
                frame(a, size)[0]
                    .total_cmp(&frame(b, size)[0])
                    .then(a.raw.cmp(&b.raw))
            });
            let before = lines.len();
            let mut start = 0;
            let mut right = f64::NEG_INFINITY;
            for i in 0..=row.len() {
                let next_ink = (i < row.len() && !row[i].ch.is_whitespace()).then_some(i);
                if i == row.len()
                    || next_ink.is_some_and(|next| {
                        let left = frame(&row[next], size)[0];
                        let gap = left - right;
                        // Small caps and mixed-size italic runs still belong to
                        // one justified line. Use the page body scale as a floor
                        // so a reduced glyph cannot turn ordinary word spacing
                        // into a synthetic column break.
                        let previous_ink = row[..next]
                            .iter()
                            .rposition(|glyph| !glyph.ch.is_whitespace());
                        let local_em = row[next]
                            .em
                            .max(previous_ink.map_or(0., |index| row[index].em))
                            .max(em);
                        let object_boundary = i == 0 || !row[i - 1].ch.is_whitespace();
                        detached_numeric_label(row, next, size, em)
                            || numeric_label_boundary(row, next, size, em)
                            || caption_rows[row_id]
                                && caption_gutters[row_id].is_some_and(|gutter| {
                                    caption_gap_at(row, next, size, local_em, gutter)
                                })
                            || gap > WORD_GAP * local_em && object_boundary
                            || gap >= 1.25 * local_em
                                && local_em <= 1.15 * em
                                && confirmed_gutter(
                                    &gutters,
                                    row[next].turn,
                                    (left + right) / 2.,
                                    em,
                                )
                    })
                {
                    while start < i && row[start].ch.is_whitespace() {
                        start += 1;
                    }
                    let mut end = i;
                    while end > start && row[end - 1].ch.is_whitespace() {
                        end -= 1;
                    }
                    if start < end {
                        let run = &row[start..end];
                        let bad = run.iter().filter(|g| super::suspicious(g.ch)).count();
                        // If only isolated characters are bad, preserve readable
                        // neighbours as separate runs. Never join across a hole.
                        if bad > 0 && 100 * bad <= 15 * run.len() {
                            for part in run
                                .chunk_by(|a, b| super::suspicious(a.ch) == super::suspicious(b.ch))
                            {
                                if part.iter().any(|g| !g.ch.is_whitespace()) {
                                    lines.push(segment(part, size, em, row_id));
                                }
                            }
                        } else {
                            lines.push(segment(run, size, em, row_id));
                        }
                    }
                    start = i;
                }
                if i < row.len() && !row[i].ch.is_whitespace() {
                    right = right.max(frame(&row[i], size)[1]);
                }
            }
            if lines.len() == before + 1 {
                lines[before].solo = true;
            }
        }
        mark_numbers(&mut lines, size, em, false);
        mark_numbers(&mut lines, size, em, true);
        assign_columns(&mut lines, size, em, &gutters);
        let local_columns = local_caption_columns(&lines, size, em, &caption_rows);
        for (line, local) in lines.iter_mut().zip(local_columns) {
            if let Some(local) = local {
                line.column_id = local.id;
                line.column_interval = local.interval;
            }
        }
        merge_local_caption_runs(&mut lines, em);
        // LaTeX commonly emits a bold paragraph head and the first body run
        // as separate same-baseline text objects. Rejoin only that local pair
        // before reading order and paragraph construction, preserving glyph
        // styles and rejecting column-sized gaps.
        merge_inline_bold_heads(&mut lines, em);
        Self {
            diagnostic: Default::default(),
            page_index,
            lines,
            em,
            size,
            graphics: vec![],
        }
    }

    /// Quarantine before computing edge evidence, words or reading order.
    pub fn diagnose(mut self, mut diagnostic: super::Diagnostic, has_graphics: bool) -> Self {
        use super::PageKind;
        self.lines.retain(|line| {
            if line.glyphs.iter().any(|g| super::suspicious(g.ch)) || display_formula(line, self.em)
            {
                diagnostic.corrupted.push(line.bounds());
                false
            } else {
                true
            }
        });
        let useful = self
            .lines
            .iter()
            .filter(|l| !l.artifact)
            .flat_map(|l| l.text.chars())
            .filter(|c| !c.is_whitespace())
            .count();
        diagnostic.kind = if diagnostic.kind == PageKind::Limited {
            PageKind::Limited
        } else if diagnostic.undecodable > 0 || !diagnostic.corrupted.is_empty() {
            PageKind::Corrupted
        } else if diagnostic.image_percent >= 85 && useful == 0 {
            PageKind::Scan
        } else if useful == 0 {
            if has_graphics {
                PageKind::Graphic
            } else {
                PageKind::Blank
            }
        } else if diagnostic.image_percent > 0 {
            PageKind::Mixed
        } else {
            PageKind::Text
        };
        self.diagnostic = diagnostic;
        self
    }

    // Empty space below the last row says nothing about column structure.
    // Look for repeated columns of short cells under the subdivided header.
    fn has_cell_rows(&self, axis: usize, rule: [f64; 4], start: f64, end: f64) -> bool {
        let cross = 1 - axis;
        let width = rule[axis + 2] - rule[axis];
        let mut previous = None;
        // A long open side has no second rule to distinguish a table
        // from two columns of prose. Require a continuous run of paired
        // cells reaching the page break, in either visual direction.
        let long_open = (start == 0. || end == 1.) && end - start >= 0.45;
        let mut reaches_break = false;
        let mut aligned_pairs = 0;
        for row in self.lines.chunk_by(|a, b| a.row == b.row) {
            let mut first = None;
            let mut last = None;
            for line in row {
                if line.artifact || usize::from(line.glyphs[0].turn) % 2 != axis {
                    continue;
                }
                let r = line.bounds();
                if r[cross] <= start
                    || r[cross + 2] >= end
                    || r[axis + 2] <= rule[axis]
                    || r[axis] >= rule[axis + 2]
                {
                    continue;
                }
                // Check the whole interval, including any prose after an
                // apparent cluster of cells. Do not cover long body lines.
                if r[axis] < rule[axis]
                    || r[axis + 2] > rule[axis + 2]
                    || r[axis + 2] - r[axis] >= width / 3.
                {
                    return false;
                }
                if long_open {
                    if line.text.ends_with(['.', '。', '?', '!']) {
                        return false;
                    }
                    reaches_break |= if start == 0. {
                        r[cross] < 0.16
                    } else {
                        r[cross + 2] > 0.84
                    };
                }
                if first.is_none() {
                    first = Some(line);
                } else {
                    last = Some(line);
                }
            }
            // Overlapping extents allow left, right and centre alignment.
            let overlaps = |a: &Segment, b: &Segment| {
                a.glyphs[0].turn == b.glyphs[0].turn && a.left < b.right && b.left < a.right
            };
            if let (Some(left), Some(right)) = (first, last) {
                if let Some((a, b)) = previous {
                    if overlaps(a, left) && overlaps(b, right) {
                        aligned_pairs += 1;
                    } else if long_open {
                        return false;
                    }
                }
                previous = Some((left, right));
            } else if long_open && first.is_some() {
                return false;
            }
        }
        if long_open {
            aligned_pairs >= 2 && reaches_break
        } else {
            aligned_pairs > 0
        }
    }

    /// Compare each actual line (including inter-word spaces) to visual page
    /// objects. Retain the bounds as hard limits for antialiasing margins.
    pub fn with_graphics(mut self, graphics: &[[f64; 4]]) -> Self {
        if self.lines.len() > 2048 {
            return self;
        }
        self.graphics = graphics.to_vec();
        let mut indexed_rows = std::collections::BTreeMap::<usize, Vec<Glyph>>::new();
        for line in &self.lines {
            indexed_rows
                .entry(line.row)
                .or_default()
                .extend_from_slice(&line.glyphs);
        }
        let rast_rows = indexed_rows.into_values().collect::<Vec<_>>();
        let (rast_excluded_rows, _) = caption_band_rows(&rast_rows, self.size, self.em);
        let mut gutters = rast::detect_gutters(
            &rast_rows,
            self.size,
            self.em,
            &rast_excluded_rows,
            graphics,
        );
        if gutters.is_empty() {
            gutters = gutter_bins(&rast_rows, self.size, self.em, &rast_excluded_rows);
        }
        assign_columns(&mut self.lines, self.size, self.em, &gutters);
        let local_columns =
            local_caption_columns(&self.lines, self.size, self.em, &rast_excluded_rows);
        for (line, local) in self.lines.iter_mut().zip(local_columns) {
            if let Some(local) = local {
                line.column_id = local.id;
                line.column_interval = local.interval;
            }
        }
        // A ruled table can consist solely of three thin paths. Protect
        // the cells between aligned rules, even when they contain prose.
        for axis in 0..2 {
            let cross = 1 - axis;
            let mut rules: Vec<_> = graphics
                .iter()
                .copied()
                .filter(|r| r[axis + 2] - r[axis] > 0.1 && r[cross + 2] - r[cross] < 0.008)
                .collect();
            // Group by both endpoints before looking at row spacing. A
            // cmidrule or a rule in the other column belongs to a different
            // group, regardless of where it falls in the page's paint order.
            const ALIGN: f64 = 0.005;
            rules.sort_by(|a, b| a[axis].total_cmp(&b[axis]));
            let mut groups: Vec<Vec<[f64; 4]>> = Vec::new();
            for &rule in &rules {
                let aligned = groups
                    .iter_mut()
                    .rev()
                    .take_while(|g| rule[axis] - g[0][axis] < ALIGN)
                    .find(|g| (rule[axis + 2] - g[0][axis + 2]).abs() < ALIGN);
                if let Some(group) = aligned {
                    group.push(rule);
                } else {
                    groups.push(vec![rule]);
                }
            }
            for mut group in groups {
                group.sort_by(|a, b| a[cross].total_cmp(&b[cross]));
                // A stroked edge may also have a separate fill.
                group.dedup_by(|b, a| b[cross] <= a[cross + 2]);
                // A continued table often has only two rules. The cross axis
                // can run in either direction after an intrinsic quarter turn.
                if group.len() <= 2 {
                    for pair in group.windows(2) {
                        let (a, b) = (pair[0], pair[1]);
                        let near_edge = a[cross] < 0.16 || b[cross + 2] > 0.84;
                        let continued = self.lines.iter().any(|line| {
                            let r = line.bounds();
                            r[axis] >= a[axis] - ALIGN
                                && r[axis + 2] <= a[axis + 2] + ALIGN
                                && (r[cross] - a[cross]).abs().min((r[cross] - b[cross]).abs())
                                    < 0.09
                                && continued_caption(&line.text)
                        });
                        if (near_edge || continued)
                            && b[cross] - a[cross] < 0.72
                            && self.has_cell_rows(axis, a, a[cross + 2], b[cross])
                        {
                            self.graphics.push(super::blocks::union(a, b));
                        }
                    }
                    // An opening rule with no closing rule (or vice versa).
                    // Require repeated aligned cells all the way to the break.
                    for (rule, start, end) in [
                        (group[0], 0., group[0][cross]),
                        (*group.last().unwrap(), group.last().unwrap()[cross + 2], 1.),
                    ] {
                        if self.has_cell_rows(axis, rule, start, end) {
                            let mut area = rule;
                            area[cross] = start;
                            area[cross + 2] = end;
                            self.graphics.push(area);
                        }
                    }
                }
                for trio in group.windows(3) {
                    let (a, mid, b) = (trio[0], trio[1], trio[2]);
                    let subrule = |start: f64, end: f64| {
                        rules.iter().any(|r| {
                            r[cross] > start
                                && r[cross + 2] < end
                                && r[axis] >= a[axis] - ALIGN
                                && r[axis + 2] <= a[axis + 2] + ALIGN
                                && r[axis + 2] - r[axis] < a[axis + 2] - a[axis] - 2. * ALIGN
                        })
                    };
                    let before = mid[cross] - a[cross];
                    let after = b[cross] - mid[cross];
                    // Beyond the usual quarter-page gap, require a compact
                    // subdivided header at either end and actual cell rows.
                    // Never pair a running head with a footer across the page.
                    let protect = if b[cross] - a[cross] < 0.25 {
                        true
                    } else if before.max(after) < 0.25 {
                        subrule(a[cross + 2], b[cross])
                    } else if before.min(after) >= 0.15 || (a[cross] <= 0.1 && b[cross + 2] >= 0.9)
                    {
                        false
                    } else if before < after {
                        subrule(a[cross + 2], mid[cross])
                            && self.has_cell_rows(axis, a, mid[cross + 2], b[cross])
                    } else {
                        subrule(mid[cross + 2], b[cross])
                            && self.has_cell_rows(axis, a, a[cross + 2], mid[cross])
                    };
                    if protect {
                        self.graphics.push(super::blocks::union(a, b));
                    }
                }
            }
        }
        // Keep the serialized mask bounded even with many short rules.
        if self.graphics.len() > graphics.len() * 2 {
            self.graphics = vec![[0., 0., 1., 1.]];
        }
        // Exclusion boxes also constrain expansion of neighbouring masks.
        if self.graphics.len() + self.diagnostic.corrupted.len() <= 16_384 {
            self.graphics.extend_from_slice(&self.diagnostic.corrupted);
        } else {
            self.graphics = vec![[0., 0., 1., 1.]];
        }
        for line in &mut self.lines {
            let [l, t, r, b] = line.bounds();
            line.overlaps_graphic = continued_caption(&line.text)
                || self
                    .graphics
                    .iter()
                    .any(|&[x, y, u, v]| l < u && r > x && t < v && b > y);
        }
        self.protect_continued_rows();
        self
    }

    /// A caption can be the only cue when a rule disappears at the
    /// page break. Require repeated short rows in the caption's own frame.
    fn protect_continued_rows(&mut self) {
        for i in 0..self.lines.len() {
            let caption = &self.lines[i];
            if !continued_caption(&caption.text) {
                continue;
            }
            let mut end = i + 1;
            let mut rows = 0;
            let mut previous = caption.y;
            let mut columns = Vec::<f64>::new();
            for row in self.lines[i + 1..].chunk_by(|a, b| a.row == b.row) {
                if row.len() < 2
                    || row[0].y <= previous
                    || row[0].y - previous > 6. * self.em
                    || row[0].glyphs[0].turn != caption.glyphs[0].turn
                    || (row[0].left - caption.left).abs() > 3. * self.em
                    || row.iter().any(|line| {
                        line.artifact
                            || line.text.len() > 32
                            || line.text.ends_with(['.', '。', '?', '!'])
                    })
                {
                    break;
                }
                if columns.is_empty() {
                    columns.extend(row.iter().map(|s| s.left));
                } else if row.len() != columns.len()
                    || row
                        .iter()
                        .zip(&columns)
                        .any(|(s, x)| (s.left - x).abs() > 2. * self.em)
                {
                    break;
                }
                previous = row[0].y;
                end += row.len();
                rows += 1;
            }
            if rows >= 2 {
                for line in &mut self.lines[i + 1..end] {
                    line.overlaps_graphic = true;
                }
            }
        }
    }

    pub fn glyph_count(&self) -> usize {
        self.lines.iter().map(|line| line.glyphs.len()).sum()
    }

    // Reading order can move the right half of a paired row far away.
    // Check the original page, including peers outside this column band.
    fn spanning_tail(&self, prev: &Segment, next: &Segment, body_em: f64, span_right: f64) -> bool {
        // Baselines are PDF points. An f32 coordinate difference of 4.95 pt
        // can arrive as 4.950012207 pt, on either side of the row.
        const BASELINE_EPSILON_PT: f64 = 1e-4;
        let turn = prev.glyphs[0].turn;
        if next.column_id != 0
            || next.glyphs[0].turn != turn
            || prev.overlaps_graphic
            || next.overlaps_graphic
            || prev.heading
            || next.heading
            || next.right > prev.right
            || super::blocks::caption(&next.text).is_some()
            || display_formula(prev, self.em)
            || display_formula(next, self.em)
        {
            return false;
        }
        let large = |line: &Segment| line.glyphs.iter().any(|g| g.em > 1.15 * body_em);
        if large(prev) != large(next) {
            return false;
        }
        let em = main_glyph(&prev.glyphs).em;
        let next_em = main_glyph(&next.glyphs).em;
        let gutter = next.column_interval[1] * self.size[turn as usize % 2];
        if !super::blocks::continues(
            (next.y - prev.y) / em,
            next_em / em,
            (next.left - prev.left) / em,
            prev.right - prev.left,
            next.right - next.left,
            &prev.text,
        ) || self.lines.iter().any(|peer| {
            peer.glyphs[0].turn == turn
                && (peer.y - next.y).abs() <= 0.45 * next_em + BASELINE_EPSILON_PT
                && (peer.column_id == 1 || peer.left >= gutter)
        }) {
            return false;
        }
        !super::blocks::separated(
            prev.bounds(),
            next.bounds(),
            turn,
            Some(span_right),
            self.graphics.iter().chain(&self.diagnostic.corrupted),
        )
    }

    pub fn finish(&self, ctx: &Context) -> PageText {
        let (mut body, artifacts): (Vec<_>, Vec<_>) = self
            .lines
            .iter()
            .partition(|l| !l.artifact && !ctx.repeated(l, self.page_index));
        body.sort_by(|a, b| a.order(b));
        let mut ordered = Vec::new();
        let mut left = f64::INFINITY;
        let mut right = f64::NEG_INFINITY;
        for l in &body {
            left = left.min(l.left);
            right = right.max(l.right);
        }
        let mid = (left + right) / 2.;
        let mut start = 0;
        for i in 0..body.len() {
            let l = body[i];
            // A short centered title can also divide bands if whitespace
            // isolates it vertically on both sides.
            let isolated = (i == 0 || l.y - body[i - 1].y > 2. * self.em)
                && body
                    .get(i + 1)
                    .is_none_or(|next| next.y - l.y > 2. * self.em);
            // Continue a spanning block through its short, aligned final
            // line. A second segment on this baseline starts a column band.
            let continuation = i > 0
                && start == i
                && l.glyphs[0].turn == body[i - 1].glyphs[0].turn
                && l.y - body[i - 1].y <= 2. * self.em
                && (l.left - body[i - 1].left).abs() <= self.em
                && body
                    .get(i + 1)
                    .is_none_or(|next| next.y - l.y > 0.35 * self.em);
            if l.left < mid
                && l.right > mid
                && (l.right - l.left > 0.62 * (right - left) || isolated || continuation)
            {
                columns(&mut body[start..i], self.em, &mut ordered);
                ordered.push(l);
                start = i + 1;
            }
        }
        columns(&mut body[start..], self.em, &mut ordered);
        // Resolve at most two tails after sorting. A gutter inside a table
        // can make a single column look spanning. Never use that local
        // classification to reorder the surrounding columns.
        let mut tails = vec![None; ordered.len()];
        if ordered.len() <= 2048 && ordered.iter().any(|l| l.column_id == 255) {
            let body_em = super::blocks::body_em(
                ordered
                    .iter()
                    .filter(|l| !l.overlaps_graphic)
                    .flat_map(|l| &l.glyphs),
            )
            .unwrap_or(self.em);
            for (i, pair) in ordered.windows(2).enumerate() {
                let prev = pair[0];
                let span = if prev.column_id == 255 {
                    Some(prev.column_interval)
                } else {
                    tails[i].filter(|_| i > 0 && ordered[i - 1].column_id == 255)
                };
                tails[i + 1] =
                    span.filter(|interval| self.spanning_tail(prev, pair[1], body_em, interval[1]));
            }
        }
        let mut page = PageText {
            diagnostic: self.diagnostic.clone(),
            page_index: self.page_index,
            glyphs: vec![],
            lines: vec![],
            text: String::new(),
            source: vec![],
        };
        for (i, line) in ordered.iter().chain(&artifacts).enumerate() {
            let start = page.glyphs.len() as u32;
            page.glyphs.extend_from_slice(&line.glyphs);
            let role = if i < ordered.len() {
                Role::Body
            } else {
                Role::MarginArtifact
            };
            let tail = tails.get(i).copied().flatten();
            page.lines.push(Line {
                column_id: if tail.is_some() { 255 } else { line.column_id },
                column_interval: tail.unwrap_or(line.column_interval),
                heading: line.heading,
                overlaps_graphic: line.overlaps_graphic,
                role,
                glyphs: start..page.glyphs.len() as u32,
            });
            if role == Role::MarginArtifact {
                continue;
            }
            if i > 0 {
                let prev = &ordered[i - 1].text;
                let trimmed = prev.trim_end_matches(char::is_whitespace);
                let trailing = prev[trimmed.len()..].chars().count();
                if let Some(left) = trimmed.strip_suffix(['-', '‐', '‑', '‐', '−', '\u{ad}'])
                    && left.ends_with(char::is_alphabetic)
                    && line.text.starts_with(char::is_lowercase)
                {
                    let remove_hyphen = trimmed.chars().count() - left.chars().count();
                    for _ in 0..trailing {
                        page.text.pop();
                        page.source.pop();
                    }
                    if trimmed.ends_with('\u{ad}') || !ctx.keep_hyphen(left, &line.text) {
                        for _ in 0..remove_hyphen {
                            page.text.pop();
                            page.source.pop();
                        }
                    }
                } else {
                    page.text.push('\n');
                    page.source.push(None);
                }
            }
            page.text.push_str(&line.text);
            page.source
                .extend(line.source.iter().map(|g| g.map(|i| i + start)));
        }
        page
    }
}

// Sweep the union of X projections. Each internal gap is empty throughout
// this band. Sorting each connected component independently also handles
// three columns and unequal column widths without a hard-coded center split.
fn columns<'a>(lines: &mut [&'a Segment], em: f64, out: &mut Vec<&'a Segment>) {
    lines.sort_by(|a, b| a.left.total_cmp(&b.left));
    let mut right = f64::NEG_INFINITY;
    let mut start = 0;
    for i in 0..=lines.len() {
        if i == lines.len() || lines[i].left - right > em {
            let col = &mut lines[start..i];
            col.sort_by(|a, b| a.order(b));
            out.extend_from_slice(col);
            start = i;
        }
        if i < lines.len() {
            right = right.max(lines[i].right);
        }
    }
}
