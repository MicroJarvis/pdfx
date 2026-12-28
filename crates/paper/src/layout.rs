use super::{Context, Edge, Glyph, Line, PageText, Role};
use std::cmp::Ordering;

pub struct Layout {
    pub(super) page_index: u32,
    pub(super) lines: Vec<Segment>,
    em: f64,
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
            && glyphs[i - 1].raw.abs_diff(g.raw) > 1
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
    }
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
            if run.len() > 6
                || !run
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
                for g in &base[at.saturating_sub(2)..(at + 2).min(base.len())] {
                    let dy = (g.baseline - first.baseline).abs() / g.em;
                    let [x, u, ..] = frame(g, size);
                    let gap = (x - r).max(l - u).max(0.) / g.em;
                    if !g.ch.is_whitespace()
                        && gap <= 0.65
                        && (0.12..=0.56).contains(&dy)
                        && run.iter().all(|m| m.em <= 0.87 * g.em)
                        && gap + dy < score
                    {
                        score = gap + dy;
                        best = Some(j);
                    }
                }
            }
            if let Some(j) = best {
                moves.push((i, from, end, j));
            }
        }
    }
    for (i, start, end, j) in moves.into_iter().rev() {
        let moved: Vec<_> = rows[i].drain(start..end).collect();
        rows[j].extend(moved);
    }
}

// A persistent vertical strip of whitespace distinguishes a narrow column
// gutter from occasional large word advances in justified text.
fn gutter_bins(
    rows: &[Vec<Glyph>],
    size: [f64; 2],
    em: f64,
) -> std::collections::HashMap<(u8, i32), usize> {
    let mut counts = std::collections::HashMap::new();
    for row in rows {
        for pair in row.windows(2) {
            let a = frame(&pair[0], size)[1];
            let b = frame(&pair[1], size)[0];
            if b - a >= em
                && a - frame(&row[0], size)[0] > 6. * em
                && frame(row.last().unwrap(), size)[1] - b > 6. * em
            {
                *counts
                    .entry((pair[0].turn, ((a + b) / em).round() as i32))
                    .or_default() += 1;
            }
        }
    }
    counts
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

fn label(line: usize, s: &Segment, size: [f64; 2], em: f64, right: bool) -> Option<Label> {
    let glyphs = &s.glyphs;
    let at = |i: usize| &glyphs[if right { glyphs.len() - 1 - i } else { i }];
    let edge = |g: &Glyph| {
        let [l, r, w, ..] = frame(g, size);
        if right { [w - r, w - l, w] } else { [l, r, w] }
    };
    let [x, mut end, w] = edge(at(0));
    if x >= 0.06 * w || !at(0).ch.is_ascii_digit() {
        return None;
    }
    let mut digits = 1;
    while digits < glyphs.len() {
        let g = at(digits);
        let [start, stop, ..] = edge(g);
        let gap = start - end;
        // Within a normal segment require a real gap and smaller type.
        // Keep ordinary numeric prefixes (including numbered lists) intact.
        if gap >= 0.75 * em && at(0).em < g.em {
            break;
        }
        if !g.ch.is_ascii_digit() || digits == 5 {
            return None;
        }
        end = stop;
        digits += 1;
    }
    if (x + end) / 2. >= 0.06 * w {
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

fn mark_numbers(lines: &mut Vec<Segment>, size: [f64; 2], em: f64, right: bool) {
    let mut cuts = vec![0; lines.len()];
    let candidates: Vec<_> = lines
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.artifact)
        .filter_map(|(i, s)| label(i, s, size, em, right))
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
    for (line, digits) in cuts.into_iter().enumerate() {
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
        let gutters = gutter_bins(&rows, size, em);
        attach_scripts(&mut rows, size);
        let mut lines = Vec::new();
        for (row_id, row) in rows.iter_mut().filter(|r| !r.is_empty()).enumerate() {
            row.sort_by(|a, b| {
                frame(a, size)[0]
                    .total_cmp(&frame(b, size)[0])
                    .then(a.raw.cmp(&b.raw))
            });
            let before = lines.len();
            let mut start = 0;
            let mut right = f64::NEG_INFINITY;
            for i in 0..=row.len() {
                if i == row.len() || {
                    let left = frame(&row[i], size)[0];
                    let gap = left - right;
                    let bin = ((left + right) / em).round() as i32;
                    let local_em = row[i].em.max(row[i.saturating_sub(1)].em);
                    gap > WORD_GAP * local_em
                        || gap >= local_em
                            && local_em <= 1.15 * em
                            && gutters.get(&(row[i].turn, bin)).is_some_and(|n| *n >= 3)
                } {
                    while start < i && row[start].ch.is_whitespace() {
                        start += 1;
                    }
                    let mut end = i;
                    while end > start && row[end - 1].ch.is_whitespace() {
                        end -= 1;
                    }
                    if start < end {
                        lines.push(segment(&row[start..end], size, em, row_id));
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
        Self {
            page_index,
            lines,
            em,
            graphics: vec![],
        }
    }

    // Empty space below the last row says nothing about column structure.
    // Look for repeated columns of short cells under the subdivided header.
    fn has_cell_rows(&self, axis: usize, rule: [f64; 4], start: f64, end: f64) -> bool {
        let cross = 1 - axis;
        let width = rule[axis + 2] - rule[axis];
        let mut previous = None;
        let mut repeated = false;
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
                    repeated |= overlaps(a, left) && overlaps(b, right);
                }
                previous = Some((left, right));
            }
        }
        repeated
    }

    /// Compare each actual line (including inter-word spaces) to visual page
    /// objects. Retain the bounds as hard limits for antialiasing margins.
    pub fn with_graphics(mut self, graphics: &[[f64; 4]]) -> Self {
        if graphics.is_empty() || self.lines.len() > 2048 {
            return self;
        }
        self.graphics = graphics.to_vec();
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
        for line in &mut self.lines {
            let [l, t, r, b] = line.bounds();
            line.overlaps_graphic = self
                .graphics
                .iter()
                .any(|&[x, y, u, v]| l < u && r > x && t < v && b > y);
        }
        self
    }

    pub fn glyph_count(&self) -> usize {
        self.lines.iter().map(|line| line.glyphs.len()).sum()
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
        let mut page = PageText {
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
            page.lines.push(Line {
                overlaps_graphic: line.overlaps_graphic,
                role,
                glyphs: start..page.glyphs.len() as u32,
            });
            if role == Role::MarginArtifact {
                continue;
            }
            if i > 0 {
                let prev = &ordered[i - 1].text;
                if let Some(left) = prev.strip_suffix(['-', '‐', '\u{ad}'])
                    && left.ends_with(char::is_alphabetic)
                    && line.text.starts_with(char::is_lowercase)
                {
                    if prev.ends_with('\u{ad}') || !ctx.keep_hyphen(left, &line.text) {
                        page.text.pop();
                        page.source.pop();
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
