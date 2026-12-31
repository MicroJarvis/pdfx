//! Local structure over a bounded, immutable batch of PDFium primitives.
use super::{PageText, Role, blocks::union};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};
mod citations;
mod entities;

type Bounds = [f64; 4];
pub const CONFIRMED: f32 = 0.75;
#[derive(Debug, Serialize, Deserialize, Default)]
pub struct Features {
    pub diagnostic: super::Diagnostic,
    pub size: [f64; 2],
    pub graphics: Vec<Bounds>,
    pub links: Vec<Link>,
    pub bookmarks: Vec<Bookmark>,
    pub bold: Vec<u32>,
    pub italic: Vec<u32>,
    pub math: Vec<u32>,
}
#[derive(Debug, Serialize, Deserialize, Copy, Clone)]
pub struct Target {
    pub page: u32,
    pub point: Option<[f64; 2]>,
    pub has_x: bool,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Link {
    pub bbox: Bounds,
    pub target: Target,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Bookmark {
    pub title: String,
    pub level: u8,
    pub target: Target,
}
impl Features {
    pub fn valid(&self, count: usize) -> bool {
        let valid = |t: Target| {
            (t.page as usize) < count
                && t.point
                    .is_none_or(|p| p.iter().all(|v| (0.0..=1.0).contains(v)))
        };
        self.diagnostic.valid()
            && self.size.iter().all(|v| v.is_finite() && *v > 0.)
            && self.links.len() <= 512
            && self.bookmarks.len() <= 512
            && self.bold.len() <= super::MAX_CHARS
            && self.italic.len() <= super::MAX_CHARS
            && self.math.len() <= super::MAX_CHARS
            && self
                .links
                .iter()
                .all(|l| valid(l.target) && pdfx_contracts::Rect::try_from(l.bbox).is_ok())
            && self
                .bookmarks
                .iter()
                .all(|b| valid(b.target) && b.title.len() <= 512 && (1..=12).contains(&b.level))
    }
}
pub const PARSER_VERSION: &str = "academic-structure-v3";
pub const GEOMETRY_VERSION: &str = "visual-normalized-v1";
const MAX_SECTIONS: usize = 512;
const MAX_ENTITIES: usize = 512;
const MAX_REFERENCES: usize = 4096;
const MAX_MENTIONS: usize = 8192;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AcademicIndex {
    pub parser_version: String,
    pub geometry_version: String,
    pub sections: Vec<Section>,
    pub entities: Vec<Entity>,
    pub references: Vec<ReferenceEntry>,
    pub mentions: Vec<CitationMention>,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub id: String,
    pub title: String,
    pub level: u8,
    pub start_page: u32,
    pub end_page: u32,
    pub estimated_tokens: u32,
    pub bbox: [f64; 4],
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Entity {
    pub id: String,
    pub kind: EntityKind,
    pub label: String,
    pub number: String,
    pub caption: String,
    pub page_index: u32,
    pub bbox: [f64; 4],
    pub caption_bbox: [f64; 4],
    pub mentions: Vec<String>,
    pub confidence: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum EntityKind {
    Figure,
    Table,
    Equation,
    Algorithm,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ReferenceEntry {
    pub id: String,
    pub label: String,
    pub text: String,
    pub page_index: u32,
    pub bbox: [f64; 4],
    pub authors: Vec<String>,
    pub year: Option<u16>,
    pub mentions: Vec<String>,
    pub confidence: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CitationMention {
    pub id: String,
    pub page_index: u32,
    pub text: String,
    pub bbox: [f64; 4],
    pub reference_ids: Vec<String>,
    pub confidence: f32,
    pub confirmed: bool,
    pub method: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    pub id: String,
    pub page_index: u32,
    pub ordinal: u32,
    pub text: String,
    pub bbox: [f64; 4],
    pub role: BlockRole,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum BlockRole {
    Body,
    Reference,
}

struct LineInfo {
    page_index: u32,
    ordinal: usize,
    text: String,
    bbox: Bounds,
    em: f64,
    turn: u8,
    bold: bool,
    math: bool,
    baseline: f64,
    art: bool,
    ink: Vec<(usize, Bounds)>,
}
impl LineInfo {
    fn local(&self) -> Bounds {
        local(self.bbox, self.turn)
    }
    fn span(&self, start: usize, end: usize) -> Bounds {
        self.ink
            .iter()
            .filter(|(i, _)| (start..end).contains(i))
            .map(|(_, b)| *b)
            .reduce(union)
            .unwrap_or(self.bbox)
    }
    fn id(&self) -> String {
        format!("p{}_b{}", self.page_index, self.ordinal)
    }
}
fn local(mut r: Bounds, turn: u8) -> Bounds {
    for _ in 0..turn {
        r = [r[1], 1. - r[2], r[3], 1. - r[0]];
    }
    r
}
fn overlap(a: Bounds, b: Bounds) -> bool {
    a[0] < b[2] && a[2] > b[0] && a[1] < b[3] && a[3] > b[1]
}
// Bridge small inferred gaps inside bracketed numbers and four-digit years.
// An actual space in the source, or a column break, must survive.
fn number_bearing(prefix: &str, next: char, gap: f64) -> bool {
    if gap >= 0.5 || !(next.is_ascii_digit() || matches!(next, ']' | ')')) {
        return false;
    }
    if next.is_ascii_digit() {
        let start = prefix.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        let digits = &prefix[start..];
        if matches!(digits.len(), 2..=3)
            && ["18", "19", "20"].iter().any(|y| digits.starts_with(y))
            && (digits.ends_with('1') || next == '1')
            && gap < 0.32
        {
            return true;
        }
    }
    let mut chars = prefix.chars().rev().take(9).peekable();
    if !next.is_ascii_digit() && !chars.peek().is_some_and(char::is_ascii_digit) {
        return false;
    }
    matches!(chars.find(|ch| !ch.is_ascii_digit()), Some('[' | '('))
}

#[test]
fn bracketed_numbers_keep_narrow_digits() {
    for (left, right) in [("[1", ']'), ("(", '1'), ("(1", '2'), ("(12", ')')] {
        assert!(number_bearing(left, right, 0.26));
        assert!(!number_bearing(left, right, 1.0));
    }
    assert!(!number_bearing("[1 ", '2', 0.26));
    assert!(number_bearing("Paper. 201", '5', 0.26));
    assert!(!number_bearing("Paper. 201 ", '5', 0.26));
    assert!(!number_bearing("Paper. 201", '5', 0.45));
    assert!(!number_bearing("count 1", '2', 0.26));
}

fn page_lines(page: &PageText, f: &Features) -> Vec<LineInfo> {
    page.lines
        .iter()
        .enumerate()
        .filter_map(|(ordinal, l)| {
            if l.role != Role::Body {
                return None;
            }
            let g = &page.glyphs[l.glyphs.start as usize..l.glyphs.end as usize];
            let turn = g.first()?.turn;
            let width = f.size[turn as usize % 2];
            let mut ink = vec![];
            let mut text = String::new();
            let mut right = 1.;
            for c in g {
                let r = local(c.bbox, turn);
                if !text.is_empty()
                    && !text.ends_with(' ')
                    && !c.ch.is_whitespace()
                    // A narrow digit (notably Helvetica 1) has generous side
                    // bearings. Do not synthesize a gap before its punctuation.
                    && (r[0] - right) * width > c.em * 0.19
                    && !(matches!(c.ch, '.' | ':' | '：') && text.ends_with(|ch:char|ch.is_ascii_digit()))
                    && !number_bearing(&text,c.ch,(r[0]-right)*width/c.em)
                {
                    text.push(' ');
                }
                right = r[2];
                if c.ch.is_whitespace() && text.is_empty() {
                    continue;
                }
                ink.push((text.len(), c.bbox));
                text.push(c.ch);
            }
            let text = text.trim_end().to_owned();
            if text.is_empty() {
                return None;
            }
            Some(LineInfo {
                page_index: page.page_index,
                ordinal,
                text,
                bbox: g.iter().map(|c| c.bbox).reduce(union)?,
                em: g.iter().map(|c| c.em).sum::<f64>() / g.len() as f64,
                turn,
                baseline: g[0].baseline,
                bold: g
                    .iter()
                    .take(10)
                    .any(|c| f.bold.binary_search(&c.raw).is_ok()),
                math: g.iter().any(|c| f.math.binary_search(&c.raw).is_ok()),
                art: l.overlaps_graphic,
                ink,
            })
        })
        .collect()
}
impl AcademicIndex {
    pub fn empty() -> Self {
        Self {
            parser_version: PARSER_VERSION.into(),
            geometry_version: GEOMETRY_VERSION.into(),
            sections: vec![],
            entities: vec![],
            references: vec![],
            mentions: vec![],
            blocks: vec![],
        }
    }

    pub fn parse(pages: &[Arc<PageText>], features: &BTreeMap<u32, Features>) -> Option<Self> {
        let mut lines = vec![];
        let mut entities = vec![];
        let mut page_blocks = vec![];
        for p in pages {
            let f = features.get(&p.page_index)?;
            if p.lines.len() > 2048 {
                return None;
            }
            let rows = page_lines(p, f);
            if rows.iter().any(|l| l.text.len() > 8192) || lines.len() + rows.len() > 16384 {
                return None;
            }
            entities::detect(&rows, f, &mut entities);
            page_blocks.push((p.page_index, p.translation_blocks(f.size)));
            lines.extend(rows);
        }
        let median_em = median(lines.iter().map(|l| l.em).collect());
        let sections = sections(
            &lines,
            &features.get(&0)?.bookmarks,
            pages.len() as u32,
            median_em,
        );
        let reference_span = citations::reference_span(&lines, median_em);
        let (references, mentions, body) = citations::bind(&lines, features, median_em);
        entities::bind(&mut entities, body);
        let mut blocks = Vec::new();
        for (page_index, paragraphs) in page_blocks {
            for (ordinal, paragraph) in paragraphs.into_iter().enumerate() {
                let role = reference_span
                    .as_ref()
                    .filter(|span| {
                        lines[span.start..span.end].iter().any(|line| {
                            line.page_index == page_index && overlap(line.bbox, paragraph.bbox)
                        })
                    })
                    .map_or(BlockRole::Body, |_| BlockRole::Reference);
                blocks.push(Block {
                    id: format!("p{}_para{}", page_index, ordinal),
                    page_index,
                    ordinal: ordinal as u32,
                    text: paragraph.source,
                    bbox: paragraph.bbox,
                    role,
                });
            }
        }
        Some(Self {
            parser_version: PARSER_VERSION.into(),
            geometry_version: GEOMETRY_VERSION.into(),
            sections,
            entities,
            references,
            mentions,
            blocks,
        })
    }

    /// Return false only for a block that the current structural index has
    /// classified as a reference. Unknown blocks remain translatable so a
    /// partial or graphics-filtered page never loses ordinary prose.
    pub fn translation_allowed(&self, page_index: u32, bbox: Bounds, text: &str) -> bool {
        self.blocks
            .iter()
            .find(|block| {
                block.page_index == page_index
                    && block.text == text
                    && block
                        .bbox
                        .iter()
                        .zip(bbox)
                        .all(|(left, right)| (*left - right).abs() <= 1e-9)
            })
            .is_none_or(|block| block.role == BlockRole::Body)
    }
    pub fn compact_structure(&self, limit: usize) -> Vec<String> {
        let mut values = self
            .sections
            .iter()
            .take(limit.min(12))
            .map(|section| {
                format!(
                    "{} · 第 {} 页 · {} tokens",
                    section.title.chars().take(96).collect::<String>(),
                    section.start_page + 1,
                    section.estimated_tokens
                )
            })
            .collect::<Vec<_>>();
        values.extend(
            self.entities
                .iter()
                .take(limit.saturating_sub(values.len()))
                .map(|entity| {
                    format!(
                        "{} {} · 第 {} 页 · {}",
                        entity.label,
                        entity.number,
                        entity.page_index + 1,
                        entity.caption.chars().take(96).collect::<String>()
                    )
                }),
        );
        values
    }

    pub fn section(&self, id: &str) -> Option<&Section> {
        self.sections.iter().find(|section| section.id == id)
    }

    pub fn entity(&self, id: &str) -> Option<&Entity> {
        self.entities
            .iter()
            .find(|entity| entity.id == id && entity.confidence >= CONFIRMED)
    }

    pub fn blocks_for_section(&self, section: &Section, offset: usize, limit: usize) -> Vec<Block> {
        self.blocks
            .iter()
            .filter(|block| {
                block.page_index >= section.start_page && block.page_index <= section.end_page
            })
            .skip(offset)
            .take(limit.min(12))
            .cloned()
            .collect()
    }

    pub fn references_for(
        &self,
        ids: &[String],
        include_mentions: bool,
    ) -> (Vec<ReferenceEntry>, Vec<CitationMention>, Vec<String>) {
        let mut found = Vec::new();
        let mut mentions = Vec::new();
        let mut unresolved = Vec::new();
        for id in ids.iter().take(32) {
            if let Some(reference) = self
                .references
                .iter()
                .find(|reference| &reference.id == id || &reference.label == id)
            {
                found.push(reference.clone());
                if include_mentions {
                    mentions.extend(
                        self.mentions
                            .iter()
                            .filter(|mention| {
                                mention.confirmed && mention.reference_ids.contains(&reference.id)
                            })
                            .take(128)
                            .cloned(),
                    );
                }
            } else {
                unresolved.push(id.clone());
            }
        }
        (found, mentions, unresolved)
    }
}

fn sections(lines: &[LineInfo], marks: &[Bookmark], count: u32, em: f64) -> Vec<Section> {
    let mut result = vec![];
    let mut push = |title: String, level: u8, page: u32, bbox: Bounds, source: &str| {
        result.push(Section {
            id: format!("section-{}", result.len() + 1),
            title,
            level,
            start_page: page,
            end_page: page,
            estimated_tokens: 0,
            bbox,
            source: source.into(),
        });
    };
    // A PDF outline is only trusted after its target resolves to an actual
    // heading line. Some publishers leave author names, running labels, or
    // stale bookmark titles in the outline tree. Keep the hierarchy supplied
    // by PDFium, but bind the rectangle to the visible heading that validates
    // it. Fewer than three validated nodes means the outline is incomplete and
    // deterministic layout reconstruction is safer.
    let resolved = marks
        .iter()
        .filter_map(|mark| {
            let line = lines
                .iter()
                .filter(|line| line.page_index == mark.target.page)
                .filter(|line| heading(line, em).is_some())
                .filter_map(|line| {
                    let score =
                        outline_match_score(&mark.title, &line.text, mark.target.point, line);
                    (score >= 0.85).then_some((score, line))
                })
                .max_by(|a, b| a.0.total_cmp(&b.0))?;
            Some((mark, line.1))
        })
        .collect::<Vec<_>>();
    if resolved.len() < 3 {
        let mut started = false;
        for (l, (level, title)) in lines
            .iter()
            .filter_map(|l| heading(l, em).map(|h| (l, h)))
            .take(MAX_SECTIONS)
        {
            let normalized = normalize(&title);
            let anchor = normalized == "abstract"
                || normalized == "introduction"
                || normalized.starts_with("1 ")
                || normalized.starts_with("1.")
                || ["i.", "ii.", "iii.", "iv.", "v."]
                    .iter()
                    .any(|prefix| normalized.starts_with(prefix));
            if !started && !anchor {
                continue;
            }
            started = true;
            push(title, level, l.page_index, l.bbox, "deterministic-layout");
        }
    } else {
        for (mark, line) in resolved {
            push(
                mark.title.clone(),
                mark.level,
                line.page_index,
                line.bbox,
                "pdf-outlines",
            );
        }
    }
    for i in 0..result.len() {
        let s = &result[i];
        let end = result[i + 1..]
            .iter()
            .find(|n| n.level <= s.level)
            .map_or(count.saturating_sub(1), |n| {
                n.start_page.saturating_sub(1).max(s.start_page)
            });
        result[i].estimated_tokens = (end - s.start_page + 1) * 350;
        result[i].end_page = end;
    }
    result
}

fn outline_match_score(title: &str, text: &str, point: Option<[f64; 2]>, line: &LineInfo) -> f64 {
    let a = normalize(title);
    let b = normalize(text);
    let equivalent = |left: &str, right: &str| {
        left == right
            || left.starts_with(&format!("{right} "))
            || right.starts_with(&format!("{left} "))
    };
    let mut score = if equivalent(&a, &b) {
        1.0
    } else {
        let stripped = b
            .split_once(char::is_whitespace)
            .filter(|(prefix, _)| {
                prefix
                    .trim_end_matches(['.', ')'])
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == '.')
            })
            .map_or(b.as_str(), |(_, tail)| tail.trim());
        if equivalent(&a, stripped) { 0.9 } else { 0.0 }
    };
    if let Some([_, y]) = point {
        let local = line.local();
        let distance = (local[1] - y).abs();
        score -= (distance * 0.25).min(0.1);
    }
    score
}
fn heading(l: &LineInfo, em: f64) -> Option<(u8, String)> {
    let text = l.text.as_str();
    if l.art
        || text.len() > 120
        || text.ends_with('.')
        || text.contains('=')
        || text.starts_with(['(', '['])
    {
        return None;
    }
    let (n, tail) = text.split_once(char::is_whitespace).unwrap_or(("", text));
    let raw_n = n;
    let n = n.trim_end_matches(['.', ')']);
    let numbered = !n.is_empty()
        && n.len() < 12
        && (n
            .split('.')
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
            || n.chars().all(|c| "IVX".contains(c))
            || (raw_n.ends_with(['.', ')'])
                && n.len() == 1
                && n.chars().all(|c| c.is_ascii_uppercase())));
    let rest = if numbered { tail.trim() } else { text };
    let numbered_heading = numbered && rest.starts_with(char::is_uppercase);
    let level = if numbered {
        1 + n.matches('.').count() as u8
    } else {
        1
    };
    let known = [
        "abstract",
        "introduction",
        "related work",
        "background",
        "methodology",
        "experiments",
        "results",
        "discussion",
        "limitations",
        "conclusion",
        "conclusions",
        "acknowledgements",
        "references",
        "bibliography",
        "works cited",
        "literature cited",
        "appendix",
        "supplementary",
        "supplementary material",
        "supporting information",
        "ethics statement",
        "broader impact",
    ];

    let known = known.contains(&normalize(rest).as_str());
    let styled = l.bold || l.em > em * 1.10;
    let all_caps = text.chars().all(|c| !c.is_lowercase())
        && text.chars().filter(|c| c.is_alphabetic()).count() >= 6;
    let styled_heading = styled
        && l.bold
        && !numbered
        && !text.contains('.')
        && text.len() <= 80
        && rest.starts_with(char::is_uppercase);
    (known
        || numbered_heading
        || styled_heading
        || (all_caps && text.split_whitespace().count() <= 12))
        .then(|| (level.min(6), text.to_owned()))
}
fn median(mut values: Vec<f64>) -> f64 {
    if values.is_empty() {
        return 0.;
    }
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

fn normalize(value: &str) -> String {
    value
        .replace(['‐', '–', '—'], "-")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_blocks_are_index_only_while_unknown_body_blocks_translate() {
        let index = AcademicIndex {
            parser_version: PARSER_VERSION.into(),
            geometry_version: GEOMETRY_VERSION.into(),
            sections: vec![],
            entities: vec![],
            references: vec![],
            mentions: vec![],
            blocks: vec![
                Block {
                    id: "p2_para0".into(),
                    page_index: 2,
                    ordinal: 0,
                    text: "[1] Ada Lovelace. Analytical engines. 1843.".into(),
                    bbox: [0.1, 0.2, 0.9, 0.24],
                    role: BlockRole::Reference,
                },
                Block {
                    id: "p3_para0".into(),
                    page_index: 3,
                    ordinal: 0,
                    text: "Appendix prose remains translatable.".into(),
                    bbox: [0.1, 0.2, 0.9, 0.24],
                    role: BlockRole::Body,
                },
            ],
        };
        assert!(!index.translation_allowed(
            2,
            [0.1, 0.2, 0.9, 0.24],
            "[1] Ada Lovelace. Analytical engines. 1843."
        ));
        assert!(index.translation_allowed(
            3,
            [0.1, 0.2, 0.9, 0.24],
            "Appendix prose remains translatable."
        ));
        assert!(index.translation_allowed(9, [0.1, 0.2, 0.9, 0.24], "Unknown body"));
    }
}
