use super::{Context, Glyph, Line, PageText, Role};
use std::cmp::Ordering;

pub struct Layout {
    pub(super) page_index: u32,
    pub(super) lines: Vec<Segment>,
    em: f64,
}

pub(super) struct Segment {
    glyphs: Vec<Glyph>,
    pub(super) text: String,
    source: Vec<Option<u32>>,
    left: f64,
    right: f64,
    y: f64,
    margin: u8,
    number: Option<u32>,
    artifact: bool,
}

impl Segment {
    pub(super) fn edge(&self) -> Option<(u8, String)> {
        if self.margin == 0 {
            return None;
        }
        let text = self
            .text
            .split_whitespace()
            .map(|word| {
                if word.chars().all(|c| c.is_ascii_digit()) {
                    "#"
                } else {
                    word
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        Some((self.margin, text))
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

fn segment(glyphs: &[Glyph], size: [f64; 2], em: f64) -> Segment {
    let [left, _, width, height] = frame(&glyphs[0], size);
    let y = glyphs[0].baseline;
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
    let number = if text.len() <= 5 && matches!(margin, 1 | 2) {
        text.parse().ok()
    } else {
        None
    };
    Segment {
        glyphs: glyphs.to_vec(),
        text,
        source,
        left,
        right,
        y,
        margin,
        number,
        artifact: false,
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
        let mut lines = Vec::new();
        let mut rest = &mut glyphs[..];
        while let Some(first) = rest.first() {
            let n = rest.partition_point(|g| {
                g.turn == first.turn && g.baseline - first.baseline <= 0.35 * em
            });
            let (row, next) = rest.split_at_mut(n);
            rest = next;
            row.sort_by(|a, b| {
                frame(a, size)[0]
                    .total_cmp(&frame(b, size)[0])
                    .then(a.raw.cmp(&b.raw))
            });
            let mut start = 0;
            let mut right = f64::NEG_INFINITY;
            for i in 0..=row.len() {
                let gap = i == row.len() || frame(&row[i], size)[0] - right > 1.5 * em;
                if gap {
                    while start < i && row[start].ch.is_whitespace() {
                        start += 1;
                    }
                    let mut end = i;
                    while end > start && row[end - 1].ch.is_whitespace() {
                        end -= 1;
                    }
                    if start < end {
                        lines.push(segment(&row[start..end], size, em));
                    }
                    start = i;
                }
                if i < row.len() {
                    right = right.max(frame(&row[i], size)[1]);
                }
            }
        }
        // An isolated margin value is not evidence of a line-number column.
        for side in [1, 2] {
            let mut previous: Option<(usize, u32)> = None;
            for i in 0..lines.len() {
                if lines[i].margin != side {
                    continue;
                }
                if let Some(n) = lines[i].number {
                    if let Some((j, m)) = previous
                        && n == m + 1
                        && lines[j].y < lines[i].y
                    {
                        lines[j].artifact = true;
                        lines[i].artifact = true;
                    }
                    previous = Some((i, n));
                }
            }
        }
        Self {
            page_index,
            lines,
            em,
        }
    }

    pub fn glyph_count(&self) -> usize {
        self.lines.iter().map(|line| line.glyphs.len()).sum()
    }

    pub fn finish(&self, ctx: &Context) -> PageText {
        let (mut body, artifacts): (Vec<_>, Vec<_>) = self.lines.iter().partition(|l| {
            !l.artifact
                && !l
                    .edge()
                    .is_some_and(|key| ctx.repeated(key, self.page_index))
        });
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
            if l.left < mid
                && l.right > mid
                && (l.right - l.left > 0.62 * (right - left) || isolated)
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
        if i == lines.len() || lines[i].left - right > 1.5 * em {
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
