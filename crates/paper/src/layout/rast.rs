//! Page-local Breuel-style maximal empty rectangle scanning.
//!
//! The layout layer deliberately keeps this module independent from PDFium and
//! from the serialized `PageText` representation.  It consumes copied glyphs
//! and normalized graphic boxes, and returns only bounded gutter evidence.

use super::{Glyph, GutterBin, body_side, frame};
use std::cmp::Ordering;
use std::collections::BinaryHeap;

pub(crate) const N_MAX: usize = 8192;
pub(crate) const L_MAX: usize = 8192;
pub(crate) const X_MAX: usize = 32_770;
pub(crate) const K_WORK: usize = 4096;
pub(crate) const K_KEEP: usize = 128;
pub(crate) const GRID_SIDE: usize = 2048;
pub(crate) const RAST_BYTES_LIMIT: usize = 16 * 1024 * 1024;
pub(crate) const RAST_BYTES: usize = X_MAX * 8
    + N_MAX * 128
    + L_MAX * 128
    + (GRID_SIDE * GRID_SIDE / 8)
    + K_WORK * 160
    + K_KEEP * 256
    + 4_194_304
    + 4_194_304;
pub(crate) const RAST_HEADROOM: usize = RAST_BYTES_LIMIT - RAST_BYTES;
const _: () = assert!(RAST_BYTES == 11_960_336);
const _: () = assert!(RAST_BYTES <= RAST_BYTES_LIMIT);
const _: () = assert!(RAST_HEADROOM == 4_816_880);

#[derive(Clone, Copy, Debug)]
struct BoxPt {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

#[derive(Clone, Debug)]
struct RowSegment {
    x0: f64,
    x1: f64,
    raws: Vec<u32>,
}

#[derive(Clone, Debug)]
struct RowEvidence {
    index: usize,
    turn: u8,
    bounds: BoxPt,
    active: bool,
    eligible: bool,
    segments: Vec<RowSegment>,
}

impl BoxPt {
    fn overlaps(self, other: Self) -> bool {
        self.x0 < other.x1 && other.x0 < self.x1 && self.y0 < other.y1 && other.y0 < self.y1
    }
}

#[derive(Clone, Copy, Debug)]
struct Candidate {
    turn: u8,
    x0: f64,
    x1: f64,
    center: f64,
    score: f64,
    body_pairs: usize,
    penetration: f64,
    area: f64,
}

impl Candidate {
    fn key_cmp(self, other: Self, width: f64) -> Ordering {
        self.score
            .total_cmp(&other.score)
            .then(self.body_pairs.cmp(&other.body_pairs))
            .then(self.penetration.total_cmp(&other.penetration))
            .then(other.turn.cmp(&self.turn))
            .then_with(|| {
                let a = (self.center / width * 1_000_000.).round();
                let b = (other.center / width * 1_000_000.).round();
                b.total_cmp(&a)
            })
            .then_with(|| {
                let a = (self.x0 / width * 1_000_000.).round();
                let b = (other.x0 / width * 1_000_000.).round();
                b.total_cmp(&a)
            })
            .then_with(|| {
                let a = (self.x1 / width * 1_000_000.).round();
                let b = (other.x1 / width * 1_000_000.).round();
                b.total_cmp(&a)
            })
    }
}

#[derive(Clone, Copy, Debug)]
struct QueueEntry(Candidate);

impl PartialEq for QueueEntry {
    fn eq(&self, other: &Self) -> bool {
        self.0.turn == other.0.turn
            && self.0.x0.to_bits() == other.0.x0.to_bits()
            && self.0.x1.to_bits() == other.0.x1.to_bits()
    }
}

impl Eq for QueueEntry {}

impl PartialOrd for QueueEntry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for QueueEntry {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.key_cmp(other.0, 1.)
    }
}

fn normalized_graphic(graphic: [f64; 4], size: [f64; 2], turn: u8) -> BoxPt {
    let [l, t, r, b] = graphic;
    let [w, h] = size;
    match turn {
        0 => BoxPt {
            x0: l * w,
            y0: t * h,
            x1: r * w,
            y1: b * h,
        },
        1 => BoxPt {
            x0: t * h,
            y0: l * w,
            x1: b * h,
            y1: r * w,
        },
        2 => BoxPt {
            x0: (1. - r) * w,
            y0: (1. - b) * h,
            x1: (1. - l) * w,
            y1: (1. - t) * h,
        },
        _ => BoxPt {
            x0: (1. - b) * h,
            y0: (1. - r) * w,
            x1: (1. - t) * h,
            y1: (1. - l) * w,
        },
    }
}

fn row_box(row: &[Glyph], size: [f64; 2]) -> Option<BoxPt> {
    let mut result: Option<BoxPt> = None;
    for glyph in row.iter().filter(|g| !g.ch.is_whitespace()) {
        let [x0, x1, _, _] = frame(glyph, size);
        let [_, y0, _, y1] = match glyph.turn {
            0 => [
                glyph.bbox[0] * size[0],
                glyph.bbox[1] * size[1],
                glyph.bbox[2] * size[0],
                glyph.bbox[3] * size[1],
            ],
            1 => [
                glyph.bbox[1] * size[1],
                glyph.bbox[0] * size[0],
                glyph.bbox[3] * size[1],
                glyph.bbox[2] * size[0],
            ],
            2 => [
                (1. - glyph.bbox[2]) * size[0],
                (1. - glyph.bbox[3]) * size[1],
                (1. - glyph.bbox[0]) * size[0],
                (1. - glyph.bbox[1]) * size[1],
            ],
            _ => [
                (1. - glyph.bbox[3]) * size[1],
                (1. - glyph.bbox[2]) * size[0],
                (1. - glyph.bbox[1]) * size[1],
                (1. - glyph.bbox[0]) * size[0],
            ],
        };
        let b = BoxPt { x0, y0, x1, y1 };
        result = Some(match result {
            Some(old) => BoxPt {
                x0: old.x0.min(b.x0),
                y0: old.y0.min(b.y0),
                x1: old.x1.max(b.x1),
                y1: old.y1.max(b.y1),
            },
            None => b,
        });
    }
    result
}

fn merged_row_segments(row: &[Glyph], size: [f64; 2], em: f64) -> Vec<RowSegment> {
    let mut ink = row
        .iter()
        .filter(|glyph| !glyph.ch.is_whitespace())
        .map(|glyph| {
            let [x0, x1, ..] = frame(glyph, size);
            (x0, x1, glyph.raw)
        })
        .collect::<Vec<_>>();
    ink.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut segments: Vec<RowSegment> = Vec::new();
    for (x0, x1, raw) in ink {
        if let Some(last) = segments.last_mut()
            && x0 - last.x1 <= em
        {
            last.x1 = last.x1.max(x1);
            last.raws.push(raw);
        } else {
            segments.push(RowSegment {
                x0,
                x1,
                raws: vec![raw],
            });
        }
    }
    segments
}

fn row_evidence(
    rows: &[Vec<Glyph>],
    size: [f64; 2],
    em: f64,
    excluded_rows: &[bool],
) -> Vec<RowEvidence> {
    rows.iter()
        .enumerate()
        .filter_map(|(index, row)| {
            let bounds = row_box(row, size)?;
            let turn = row.first()?.turn;
            let excluded = excluded_rows.get(index).copied().unwrap_or(false);
            let eligible = !excluded
                && !formula_row(row, size, em)
                && !margin_row(row, size)
                && body_side(row);
            Some(RowEvidence {
                index,
                turn,
                bounds,
                active: !excluded,
                eligible,
                segments: merged_row_segments(row, size, em),
            })
        })
        .collect()
}

fn formula_row(row: &[Glyph], size: [f64; 2], em: f64) -> bool {
    let Some(bounds) = row_box(row, size) else {
        return false;
    };
    let count = row.iter().filter(|g| !g.ch.is_whitespace()).count();
    if count == 0 {
        return false;
    }
    let math = row
        .iter()
        .filter(|g| g.math || "=∑∫√≤≥±×≈∂∏∞∇^_→\\".contains(g.ch))
        .count();
    let text: String = row.iter().map(|g| g.ch).collect();
    let delimiter = text.contains("$$")
        || text.contains("\\[")
        || text.contains("\\(")
        || text.contains("\\begin")
        || text.contains("\u{27e8}")
        || text.contains("\u{27e9}");
    delimiter
        || math * 100 >= count * 35
        || (bounds.y1 - bounds.y0 > 1.35 * em && bounds.x1 - bounds.x0 > 0.55 * size[0])
}

fn margin_row(row: &[Glyph], size: [f64; 2]) -> bool {
    let Some(bounds) = row_box(row, size) else {
        return false;
    };
    let width = size[row.first().map_or(0, |g| usize::from(g.turn % 2))];
    let height = size[1 - row.first().map_or(0, |g| usize::from(g.turn % 2))];
    let center = (bounds.x0 + bounds.x1) / 2. / width;
    center < 0.06 || center > 0.94 || bounds.y0 < 0.08 * height || bounds.y1 > 0.92 * height
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

fn clamp01(value: f64) -> f64 {
    value.clamp(0., 1.)
}

fn score_upper_bound(gap: f64, height: f64) -> f64 {
    let aspect_ratio = clamp01(((height / gap.max(f64::EPSILON)) - 4.) / 8.);
    clamp01(0.25 + 0.20 + 0.15 + 0.10 * aspect_ratio + 0.15 + 0.10)
}

/// Streaming q95 implementation.  The lower max heap contains the quantile
/// and the upper min heap contains the largest values after it.
fn raw_vote(
    raws: &[u32],
    rows: &[&[Glyph]],
    size: [f64; 2],
    em: f64,
    turn: u8,
    x0: f64,
    x1: f64,
) -> f64 {
    if raws.is_empty() {
        return 0.;
    }
    let mut lower = BinaryHeap::<u32>::new();
    let mut upper = BinaryHeap::<std::cmp::Reverse<u32>>::new();
    let mut revisit_jumps = 0usize;
    let min_raw = raws.iter().copied().min().unwrap_or(0);
    let max_raw = raws.iter().copied().max().unwrap_or(0);
    let span = max_raw.saturating_sub(min_raw).saturating_add(1);
    let jump_floor = 2_u32.max((f64::from(span) * 0.05).ceil() as u32);
    for (index, &raw) in raws.iter().enumerate() {
        if index > 0 {
            let n = index;
            let rank = ((0.95 * (n - 1) as f64).floor()) as usize;
            let alpha = 0.95 * (n - 1) as f64 - rank as f64;
            let lower_value = f64::from(*lower.peek().unwrap_or(&raw));
            let upper_value = upper.peek().map_or(lower_value, |value| f64::from(value.0));
            let q95 = lower_value + alpha * (upper_value - lower_value);
            if f64::from(raw) <= q95 - f64::from(jump_floor) {
                revisit_jumps += 1;
            }
        }
        if upper.peek().is_none_or(|value| raw <= value.0) {
            lower.push(raw);
        } else {
            upper.push(std::cmp::Reverse(raw));
        }
        let n = index + 1;
        let rank = (0.95 * (n - 1) as f64).floor() as usize;
        let target_upper = n.saturating_sub(rank + 1);
        while upper.len() < target_upper {
            if let Some(value) = lower.pop() {
                upper.push(std::cmp::Reverse(value));
            } else {
                break;
            }
        }
        while upper.len() > target_upper {
            if let Some(value) = upper.pop() {
                lower.push(value.0);
            } else {
                break;
            }
        }
        while let (Some(&lo), Some(&std::cmp::Reverse(hi))) = (lower.peek(), upper.peek()) {
            if lo <= hi {
                break;
            }
            let lo = lower.pop().unwrap();
            let hi = upper.pop().unwrap().0;
            lower.push(hi);
            upper.push(std::cmp::Reverse(lo));
        }
    }
    let backward_pairs = raws.windows(2).filter(|pair| pair[1] < pair[0]).count();
    let mono = 1. - backward_pairs as f64 / (raws.len().saturating_sub(1).max(1) as f64);
    let revisit = 1. - (revisit_jumps as f64 / (raws.len() as f64 / 8.).max(1.)).min(1.);
    let mut pair_count = 0usize;
    let mut breaks = 0.;
    let gap_floor = (1.25 * em).max(0.008 * size[turn as usize % 2]);
    for row in rows {
        let mut ink = row
            .iter()
            .filter(|g| !g.ch.is_whitespace())
            .filter_map(|g| {
                let [left, right, ..] = frame(g, size);
                (right <= x0 || left >= x1).then_some((left, right, right - left))
            })
            .collect::<Vec<_>>();
        ink.sort_by(|a, b| a.0.total_cmp(&b.0));
        for pair in ink.windows(2) {
            pair_count += 1;
            let gap = (pair[1].0 - pair[0].1).max(0.);
            let span = pair[0].2.min(pair[1].2).max(0.5);
            breaks += clamp01((gap - gap_floor) / gap_floor.max(span));
        }
    }
    let horizontal_breaks = breaks / pair_count.max(1) as f64;
    let continuity = 1. - horizontal_breaks;
    clamp01(0.40 * clamp01(mono) + 0.25 * clamp01(revisit) + 0.35 * clamp01(continuity))
}

#[allow(clippy::too_many_arguments)]
fn candidate_for(
    evidence: &[RowEvidence],
    rows: &[Vec<Glyph>],
    locks: &[BoxPt],
    size: [f64; 2],
    em: f64,
    turn: u8,
    x0: f64,
    x1: f64,
    graphics: &[[f64; 4]],
) -> Option<Candidate> {
    let width = size[turn as usize % 2];
    if x1 <= x0 {
        return None;
    }
    let eligible = evidence
        .iter()
        .filter(|row| row.active && row.turn == turn && row.eligible)
        .collect::<Vec<_>>();
    if eligible.is_empty() {
        return None;
    }
    let mut body_y0 = f64::INFINITY;
    let mut body_y1 = f64::NEG_INFINITY;
    let mut pair_y0 = f64::INFINITY;
    let mut pair_y1 = f64::NEG_INFINITY;
    let mut body_pairs = 0usize;
    let mut independent_rows = 0usize;
    let mut body_rows = 0usize;
    let mut crossing_rows = 0usize;
    let mut left_edges = Vec::new();
    let mut right_edges = Vec::new();
    let mut raw_rows = Vec::new();
    for row in &eligible {
        body_y0 = body_y0.min(row.bounds.y0);
        body_y1 = body_y1.max(row.bounds.y1);
        body_rows += 1;
        let mut left = f64::NEG_INFINITY;
        let mut right = f64::INFINITY;
        let mut crosses = false;
        let mut left_raw = Vec::new();
        let mut right_raw = Vec::new();
        for segment in &row.segments {
            if segment.x0 < x1 && segment.x1 > x0 {
                crosses = true;
            }
            if segment.x1 <= x0 {
                left = left.max(segment.x1);
                left_raw.extend_from_slice(&segment.raws);
            } else if segment.x0 >= x1 {
                right = right.min(segment.x0);
                right_raw.extend_from_slice(&segment.raws);
            }
        }
        if crosses {
            crossing_rows += 1;
            continue;
        }
        if left.is_finite() && right.is_finite() {
            body_pairs += 1;
            independent_rows += 1;
            pair_y0 = pair_y0.min(row.bounds.y0);
            pair_y1 = pair_y1.max(row.bounds.y1);
            left_edges.push(left);
            right_edges.push(right);
            left_raw.sort_unstable();
            right_raw.sort_unstable();
            raw_rows.push((row.index, left, right, left_raw, right_raw));
        }
    }
    if body_pairs < 3 || body_rows == 0 || crossing_rows > 0 {
        return None;
    }
    let min_gap = (1.25 * em).max(0.008 * width);
    if x1 - x0 < min_gap || (x1 - x0).abs() < f64::EPSILON {
        return None;
    }
    let height = (pair_y1 - pair_y0).max(0.5);
    let body_span = (body_y1 - body_y0).max(0.5);
    let body_height_raw = height / body_span;
    let body_height = clamp01(body_height_raw);
    if height / (x1 - x0) < 4. || (independent_rows < 4 && body_height < 0.60) {
        return None;
    }
    let left_med = median(&mut left_edges);
    let right_med = median(&mut right_edges);
    let mut left_deviation = left_edges
        .iter()
        .map(|value| (value - left_med).abs())
        .collect::<Vec<_>>();
    let mut right_deviation = right_edges
        .iter()
        .map(|value| (value - right_med).abs())
        .collect::<Vec<_>>();
    let mad_left = median(&mut left_deviation);
    let mad_right = median(&mut right_deviation);
    let aligned = raw_rows
        .iter()
        .filter(|(_, left, right, _, _)| {
            (*left - left_med).abs() <= 0.8 * em && (*right - right_med).abs() <= 0.8 * em
        })
        .count();
    if aligned < 3 || aligned * 2 < body_pairs {
        return None;
    }
    let edge_alignment =
        0.5 * (clamp01(1. - mad_left / (0.8 * em)) + clamp01(1. - mad_right / (0.8 * em)));
    let s = (0.25 * width).min((6. * em).max(4. * (x1 - x0)));
    let d_left = eligible
        .iter()
        .filter(|row| {
            row.segments
                .iter()
                .any(|segment| segment.x0 < x0 && segment.x1 > x0 - s)
        })
        .count() as f64
        / body_rows.max(1) as f64;
    let d_right = eligible
        .iter()
        .filter(|row| {
            row.segments
                .iter()
                .any(|segment| segment.x0 < x1 + s && segment.x1 > x1)
        })
        .count() as f64
        / body_rows.max(1) as f64;
    let bilateral_text_density = (clamp01(d_left) * clamp01(d_right)).sqrt();
    if bilateral_text_density < 0.60 {
        return None;
    }
    let penetration = clamp01(height / body_span);
    if penetration < 0.60 {
        return None;
    }
    let mut raws = Vec::new();
    let mut raw_only_rows = Vec::new();
    for (index, _left, _right, left, right) in raw_rows {
        raws.extend(left);
        raws.extend(right);
        raw_only_rows.push(rows[index].as_slice());
    }
    let content_stream_vote = raw_vote(&raws, &raw_only_rows, size, em, turn, x0, x1);
    let graphic_locks = graphics
        .iter()
        .map(|&graphic| normalized_graphic(graphic, size, turn))
        .collect::<Vec<_>>();
    let candidate_box = BoxPt {
        x0,
        y0: body_y0,
        x1,
        y1: body_y1,
    };
    if locks.iter().any(|lock| candidate_box.overlaps(*lock))
        || graphic_locks
            .iter()
            .any(|lock| candidate_box.overlaps(*lock))
    {
        return None;
    }
    let channel = 1.;
    let aspect_ratio = clamp01(((height / (x1 - x0)) - 4.) / 8.);
    let score0 = 0.25 * channel
        + 0.20 * bilateral_text_density
        + 0.15 * edge_alignment
        + 0.10 * aspect_ratio
        + 0.15 * penetration
        + 0.10 * content_stream_vote;
    let score = clamp01(score0);
    (score >= 0.78).then_some(Candidate {
        turn,
        x0,
        x1,
        center: (x0 + x1) / 2.,
        score,
        body_pairs,
        penetration,
        area: (x1 - x0) * (body_y1 - body_y0),
    })
}

fn candidate_to_bin(candidate: Candidate) -> GutterBin {
    GutterBin {
        turn: candidate.turn,
        bin: (candidate.center / 1.).floor() as i32,
        center: candidate.center,
        total: candidate.body_pairs,
        body_pairs: candidate.body_pairs,
        score: candidate.score,
    }
}

fn streaming_cut(
    rows: &[Vec<Glyph>],
    excluded_rows: &[bool],
    locks: &[BoxPt],
    size: [f64; 2],
    em: f64,
    graphics: &[[f64; 4]],
) -> Vec<GutterBin> {
    let evidence = row_evidence(rows, size, em, excluded_rows);
    let mut boundaries = Vec::<(u8, f64, f64, f64, usize)>::with_capacity(128);
    for row in &evidence {
        if !row.active || !row.eligible {
            continue;
        }
        let turn = row.turn;
        for pair in row.segments.windows(2) {
            let x0 = pair[0].x1;
            let x1 = pair[1].x0;
            if x1 <= x0 || x1 - x0 < (1.25 * em).max(0.008 * size[turn as usize % 2]) {
                continue;
            }
            let center = (x0 + x1) / 2.;
            if center < 0.18 * size[turn as usize % 2]
                || center > 0.82 * size[turn as usize % 2]
                || boundaries.iter().any(|(old_turn, _, _, old_center, _)| {
                    *old_turn == turn && (*old_center - center).abs() <= 1.25 * em
                })
            {
                continue;
            }
            let item = (turn, x0, x1, center, row.index);
            if boundaries.len() < 128 {
                boundaries.push(item);
            } else if let Some((index, smallest)) = boundaries
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| (a.2 - a.1).total_cmp(&(b.2 - b.1)))
                && x1 - x0 > smallest.2 - smallest.1
            {
                boundaries[index] = item;
            }
        }
    }
    boundaries.sort_by(|a, b| {
        (b.2 - b.1)
            .total_cmp(&(a.2 - a.1))
            .then(a.0.cmp(&b.0))
            .then(a.3.total_cmp(&b.3))
            .then(a.4.cmp(&b.4))
    });
    let mut best = Vec::<Candidate>::with_capacity(31);
    for (turn, x0, x1, _, _) in boundaries.into_iter().take(31) {
        let Some(candidate) =
            candidate_for(&evidence, rows, locks, size, em, turn, x0, x1, graphics)
        else {
            continue;
        };
        if let Some(existing) = best.iter_mut().find(|item| {
            item.turn == candidate.turn && (item.center - candidate.center).abs() <= 1.25 * em
        }) {
            if candidate.key_cmp(*existing, size[turn as usize % 2]) == Ordering::Greater {
                *existing = candidate;
            }
        } else {
            best.push(candidate);
        }
    }
    best.sort_by(|a, b| {
        a.turn
            .cmp(&b.turn)
            .then(a.center.total_cmp(&b.center))
            .then(b.score.total_cmp(&a.score))
    });
    best.into_iter().map(candidate_to_bin).collect()
}

/// Detect accepted maximal empty rectangles.  All temporary collections are
/// bounded before scanning, and every overflow goes through streaming cut.
pub(crate) fn detect_gutters(
    rows: &[Vec<Glyph>],
    size: [f64; 2],
    em: f64,
    excluded_rows: &[bool],
    graphics: &[[f64; 4]],
) -> Vec<GutterBin> {
    let mut locks = Vec::with_capacity(N_MAX.min(rows.len() + graphics.len()));
    let mut body_lines = 0usize;
    for (index, row) in rows.iter().enumerate() {
        if excluded_rows.get(index).copied().unwrap_or(false) {
            if let Some(bounds) = row_box(row, size) {
                locks.push(bounds);
            }
            continue;
        }
        if formula_row(row, size, em) {
            if let Some(mut bounds) = row_box(row, size) {
                let pad = em * 0.25;
                bounds.x0 = (bounds.x0 - pad).max(0.);
                bounds.x1 =
                    (bounds.x1 + pad).min(size[row.first().map_or(0, |g| usize::from(g.turn % 2))]);
                locks.push(bounds);
            }
        } else if body_side(row) && !margin_row(row, size) {
            body_lines = body_lines.saturating_add(1);
        }
    }
    if body_lines > L_MAX || locks.len().saturating_add(graphics.len()) > N_MAX {
        return streaming_cut(rows, excluded_rows, &locks, size, em, graphics);
    }
    let evidence = row_evidence(rows, size, em, excluded_rows);
    let mut all = Vec::<GutterBin>::with_capacity(K_KEEP.min(31));
    for turn in 0..4_u8 {
        let width = size[turn as usize % 2];
        let mut x = Vec::<u32>::with_capacity(X_MAX);
        x.push(0);
        x.push(1_000_000);
        for row in &evidence {
            if !row.active || row.turn != turn {
                continue;
            }
            for segment in &row.segments {
                x.push(
                    (segment.x0 / width * 1_000_000.)
                        .round()
                        .clamp(0., 1_000_000.) as u32,
                );
                x.push(
                    (segment.x1 / width * 1_000_000.)
                        .round()
                        .clamp(0., 1_000_000.) as u32,
                );
                if x.len() > X_MAX {
                    return streaming_cut(rows, excluded_rows, &locks, size, em, graphics);
                }
            }
        }
        for lock in &locks {
            x.push((lock.x0 / width * 1_000_000.).round().clamp(0., 1_000_000.) as u32);
            x.push((lock.x1 / width * 1_000_000.).round().clamp(0., 1_000_000.) as u32);
            if x.len() > X_MAX {
                return streaming_cut(rows, excluded_rows, &locks, size, em, graphics);
            }
        }
        x.sort_unstable();
        x.dedup();
        if x.len() > X_MAX {
            return streaming_cut(rows, excluded_rows, &locks, size, em, graphics);
        }
        let mut queue = BinaryHeap::<QueueEntry>::with_capacity(K_WORK);
        let mut scanned = 0usize;
        let mut best_score: f64 = 0.;
        let mut best_area: f64 = 0.;
        for (x_index, pair) in x.windows(2).enumerate() {
            let x0 = pair[0] as f64 * width / 1_000_000.;
            for &x1_quantum in &x[x_index + 1..] {
                let x1 = x1_quantum as f64 * width / 1_000_000.;
                let gap = x1 - x0;
                let center = (x0 + x1) * 0.5;
                let min_gap = (1.0 * em).max(0.008 * width);
                let score_upper = score_upper_bound(gap, size[1 - turn as usize % 2]);
                let area_upper = gap * size[1 - turn as usize % 2];
                if gap < min_gap
                    || center < 0.18 * width
                    || center > 0.82 * width
                    || (score_upper < best_score && area_upper < best_area)
                {
                    continue;
                }
                scanned = scanned.saturating_add(1);
                if scanned > 4 * K_WORK {
                    return streaming_cut(rows, excluded_rows, &locks, size, em, graphics);
                }
                let Some(candidate) =
                    candidate_for(&evidence, rows, &locks, size, em, turn, x0, x1, graphics)
                else {
                    continue;
                };
                best_score = best_score.max(candidate.score);
                best_area = best_area.max(candidate.area);
                let entry = QueueEntry(candidate);
                if queue.len() < K_WORK {
                    queue.push(entry);
                } else {
                    let mut entries = queue.clone().into_vec();
                    if let Some((worst_index, worst)) = entries
                        .iter()
                        .enumerate()
                        .min_by(|(_, a), (_, b)| a.0.key_cmp(b.0, width))
                        && candidate.key_cmp(worst.0, width) == Ordering::Greater
                    {
                        entries[worst_index] = entry;
                        queue = BinaryHeap::from(entries);
                    }
                }
            }
        }
        let mut candidates = queue.into_vec();
        candidates.sort_by(|a, b| b.0.key_cmp(a.0, width));
        for entry in candidates.into_iter().take(K_KEEP) {
            let candidate = entry.0;
            if !all
                .iter()
                .any(|old| old.turn == turn && (old.center - candidate.center).abs() <= 1.25 * em)
            {
                all.push(candidate_to_bin(candidate));
            }
        }
    }
    all.sort_by(|a, b| {
        a.turn
            .cmp(&b.turn)
            .then(a.center.total_cmp(&b.center))
            .then(b.score.total_cmp(&a.score))
    });
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body_row(raw: &mut u32, baseline: f64) -> Vec<Glyph> {
        let mut row = Vec::new();
        for (index, ch) in "lefttext".chars().enumerate() {
            row.push(Glyph {
                raw: *raw,
                ch,
                bbox: [
                    (40. + index as f64 * 6.) / 600.,
                    (baseline - 8.) / 800.,
                    (45. + index as f64 * 6.) / 600.,
                    baseline / 800.,
                ],
                turn: 0,
                baseline,
                em: 10.,
                bold: false,
                italic: false,
                math: false,
            });
            *raw += 1;
        }
        for (index, ch) in "righttxt".chars().enumerate() {
            row.push(Glyph {
                raw: *raw,
                ch,
                bbox: [
                    (330. + index as f64 * 6.) / 600.,
                    (baseline - 8.) / 800.,
                    (335. + index as f64 * 6.) / 600.,
                    baseline / 800.,
                ],
                turn: 0,
                baseline,
                em: 10.,
                bold: false,
                italic: false,
                math: false,
            });
            *raw += 1;
        }
        row
    }

    #[test]
    fn q95_and_jump_floor_are_deterministic() {
        let raws = [0, 1, 2, 3, 4, 5, 0];
        let vote_a = raw_vote(&raws, &[], [600., 800.], 10., 0, 0., 1.);
        let vote_b = raw_vote(&raws, &[], [600., 800.], 10., 0, 0., 1.);
        assert_eq!(vote_a.to_bits(), vote_b.to_bits());
        assert!((0. ..=1.).contains(&vote_a));
    }

    #[test]
    fn static_budget_matches_layout_contract() {
        assert_eq!(RAST_BYTES, 11_960_336);
        assert_eq!(RAST_HEADROOM, 4_816_880);
    }

    #[test]
    fn preflight_streaming_cut_is_bounded_and_repeatable() {
        let mut raw = 0;
        let rows = (0..N_MAX + 1)
            .map(|index| body_row(&mut raw, 20. + index as f64 * 12.))
            .collect::<Vec<_>>();
        let excluded = vec![false; rows.len()];
        let first = detect_gutters(&rows, [600., 800.], 10., &excluded, &[]);
        let second = detect_gutters(&rows, [600., 800.], 10., &excluded, &[]);
        assert_eq!(first.len(), second.len());
        assert!(
            first
                .iter()
                .zip(second)
                .all(|(a, b)| a.turn == b.turn && a.center.to_bits() == b.center.to_bits())
        );
    }
}
