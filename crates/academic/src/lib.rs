//! Deterministic, local academic structure parsing over copied PDFium text.
//!
//! The parser deliberately consumes only `PageText` and an immutable PDF byte
//! snapshot. It never opens a second PDF engine, calls the network, or asks a
//! model to infer structure. Coordinates are the normalized PDFium coordinates
//! already carried by the text index.

use pdfx_paper::{PageText, Role};
use serde::{Deserialize, Serialize};

pub const PARSER_VERSION: &str = "academic-structure-v1";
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
}

#[derive(Clone, Debug)]
struct LineInfo {
    page_index: u32,
    ordinal: usize,
    text: String,
    bbox: [f64; 4],
    em: f64,
    centered: bool,
    body: bool,
}

#[derive(Clone, Debug)]
struct Caption {
    kind: EntityKind,
    number: String,
    label: String,
    text: String,
}

impl AcademicIndex {
    pub fn parse(pages: &[PageText], raw_pdf: &[u8]) -> Self {
        let lines = pages.iter().flat_map(page_lines).collect::<Vec<_>>();
        let blocks = lines
            .iter()
            .filter(|line| line.body && !line.text.trim().is_empty())
            .map(|line| Block {
                id: format!("p{}_b{}", line.page_index, line.ordinal),
                page_index: line.page_index,
                ordinal: line.ordinal as u32,
                text: line.text.trim().to_owned(),
                bbox: line.bbox,
            })
            .collect::<Vec<_>>();

        let outline_titles = extract_outline_titles(raw_pdf);
        let sections = if outline_titles.is_empty() {
            heuristic_sections(&lines, pages.len() as u32)
        } else {
            outline_sections(&outline_titles, &lines, pages.len() as u32)
        };
        let (references, reference_start) = parse_references(&lines);
        let has_goto_links = has_goto_links(raw_pdf);
        let mut mentions =
            parse_citation_mentions(&lines, &references, reference_start, has_goto_links);
        let mut references = references;
        for mention in &mentions {
            for reference_id in &mention.reference_ids {
                if let Some(reference) = references.iter_mut().find(|item| &item.id == reference_id)
                {
                    reference.mentions.push(mention.id.clone());
                }
            }
        }
        let mut entities = parse_entities(&lines);
        bind_entity_mentions(&mut entities, &lines);
        mentions.truncate(MAX_MENTIONS);
        Self {
            parser_version: PARSER_VERSION.to_owned(),
            geometry_version: GEOMETRY_VERSION.to_owned(),
            sections,
            entities,
            references,
            mentions,
            blocks,
        }
    }

    pub fn compact_structure(&self, limit: usize) -> Vec<String> {
        let mut values = self
            .sections
            .iter()
            .take(limit)
            .map(|section| {
                format!(
                    "{} · 第 {} 页 · {} tokens",
                    section.title,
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
                        entity.caption
                    )
                }),
        );
        values
    }

    pub fn section(&self, id: &str) -> Option<&Section> {
        self.sections.iter().find(|section| section.id == id)
    }

    pub fn entity(&self, id: &str) -> Option<&Entity> {
        self.entities.iter().find(|entity| entity.id == id)
    }

    pub fn blocks_for_section(&self, section: &Section, offset: usize, limit: usize) -> Vec<Block> {
        self.blocks
            .iter()
            .filter(|block| {
                block.page_index >= section.start_page && block.page_index <= section.end_page
            })
            .skip(offset)
            .take(limit)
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
                            .filter(|mention| reference.mentions.contains(&mention.id))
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

pub fn extract_outline_titles(raw_pdf: &[u8]) -> Vec<String> {
    let raw = String::from_utf8_lossy(raw_pdf);
    if !raw.contains("/Outlines") {
        return Vec::new();
    }
    let mut titles = Vec::new();
    let mut cursor = 0;
    while let Some(relative) = raw[cursor..].find("/Title") {
        let start = cursor + relative + "/Title".len();
        let tail = raw[start..].trim_start();
        if let Some(value) = tail.strip_prefix('(').and_then(parse_literal_string)
            && usable_title(&value)
        {
            titles.push(value);
        }
        cursor = start;
        if titles.len() >= MAX_SECTIONS {
            break;
        }
    }
    titles
}

pub fn has_goto_links(raw_pdf: &[u8]) -> bool {
    let raw = String::from_utf8_lossy(raw_pdf);
    raw.contains("/Subtype /Link") && (raw.contains("/Dest [") || raw.contains("/S /GoTo"))
}

fn page_lines(page: &PageText) -> Vec<LineInfo> {
    page.lines
        .iter()
        .enumerate()
        .filter_map(|(ordinal, line)| {
            let glyphs = page
                .glyphs
                .get(line.glyphs.start as usize..line.glyphs.end as usize)?;
            if glyphs.is_empty() {
                return None;
            }
            let mut bbox: [f64; 4] = [1., 1., 0., 0.];
            let mut em = 0.;
            let mut text = String::new();
            let mut previous_right = None;
            for glyph in glyphs {
                let [left, top, right, bottom] = glyph.bbox;
                bbox[0] = bbox[0].min(left);
                bbox[1] = bbox[1].min(top);
                bbox[2] = bbox[2].max(right);
                bbox[3] = bbox[3].max(bottom);
                if let Some(previous_right) = previous_right
                    && !text.ends_with(char::is_whitespace)
                    && left - previous_right > glyph.em * 0.25
                {
                    text.push(' ');
                }
                text.push(glyph.ch);
                previous_right = Some(right);
                em += glyph.em;
            }
            let text = text.trim().to_owned();
            if text.is_empty() {
                return None;
            }
            Some(LineInfo {
                page_index: page.page_index,
                ordinal,
                text,
                bbox,
                em: em / glyphs.len() as f64,
                centered: (bbox[0] + bbox[2]) / 2. > 0.32 && (bbox[0] + bbox[2]) / 2. < 0.68,
                body: line.role == Role::Body,
            })
        })
        .collect()
}

fn outline_sections(titles: &[String], lines: &[LineInfo], page_count: u32) -> Vec<Section> {
    titles
        .iter()
        .take(MAX_SECTIONS)
        .enumerate()
        .map(|(index, title)| {
            let page = lines
                .iter()
                .find(|line| normalize(&line.text) == normalize(title))
                .map(|line| line.page_index)
                .unwrap_or(index.min(page_count.saturating_sub(1) as usize) as u32);
            Section {
                id: format!("section-{}", index + 1),
                title: title.clone(),
                level: 1,
                start_page: page,
                end_page: page,
                estimated_tokens: 0,
                bbox: lines
                    .iter()
                    .find(|line| {
                        line.page_index == page && normalize(&line.text) == normalize(title)
                    })
                    .map(|line| line.bbox)
                    .unwrap_or([0., 0., 1., 1.]),
                source: "pdf-outlines".into(),
            }
        })
        .collect::<Vec<_>>()
        .pipe_with_ranges(page_count)
}

fn heuristic_sections(lines: &[LineInfo], page_count: u32) -> Vec<Section> {
    let mut sections = Vec::new();
    let mut median_em = median(
        lines
            .iter()
            .filter(|line| line.body)
            .map(|line| line.em)
            .collect(),
    );
    if median_em <= 0. {
        median_em = 1.;
    }
    for line in lines.iter().filter(|line| line.body) {
        let trimmed = line.text.trim();
        if let Some((level, title)) = heading_title(trimmed, line.em, median_em, line.centered) {
            if sections.len() >= MAX_SECTIONS {
                break;
            }
            sections.push(Section {
                id: format!("section-{}", sections.len() + 1),
                title,
                level,
                start_page: line.page_index,
                end_page: line.page_index,
                estimated_tokens: 0,
                bbox: line.bbox,
                source: "deterministic-layout".into(),
            });
        }
    }
    if sections.is_empty() && page_count > 0 {
        sections.push(Section {
            id: "section-1".into(),
            title: "Document".into(),
            level: 1,
            start_page: 0,
            end_page: page_count - 1,
            estimated_tokens: 0,
            bbox: [0., 0., 1., 1.],
            source: "fallback".into(),
        });
    }
    sections.pipe_with_ranges(page_count)
}

trait SectionRanges {
    fn pipe_with_ranges(self, page_count: u32) -> Self;
}

impl SectionRanges for Vec<Section> {
    fn pipe_with_ranges(mut self, page_count: u32) -> Self {
        for index in 0..self.len() {
            let end = self
                .get(index + 1)
                .map(|next| next.start_page.saturating_sub(1))
                .unwrap_or(page_count.saturating_sub(1));
            self[index].end_page = end.max(self[index].start_page);
            self[index].estimated_tokens =
                (self[index].end_page.saturating_sub(self[index].start_page) + 1) * 350;
        }
        self
    }
}

fn heading_title(text: &str, em: f64, median_em: f64, centered: bool) -> Option<(u8, String)> {
    let mut level = 1;
    let mut rest = text;
    if let Some((number, title)) = text.split_once(char::is_whitespace) {
        let number = number.trim_end_matches(['.', ')']);
        if !number.is_empty()
            && number
                .split('.')
                .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
        {
            level = number.matches('.').count() as u8 + 1;
            rest = title;
        }
    }
    let known = [
        "abstract",
        "introduction",
        "related work",
        "background",
        "method",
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
        "appendix",
        "ethics statement",
        "broader impact",
    ];
    let normalized = normalize(rest);
    if !known.iter().any(|item| normalized == *item)
        && !(em >= median_em * 1.18 && text.chars().count() <= 96 && !text.ends_with('.'))
    {
        return None;
    }
    if centered || em >= median_em * 1.12 || known.iter().any(|item| normalized == *item) {
        Some((level.min(6), rest.trim().to_owned()))
    } else {
        None
    }
}

fn parse_references(lines: &[LineInfo]) -> (Vec<ReferenceEntry>, Option<usize>) {
    let Some(start) = lines
        .iter()
        .position(|line| is_references_heading(&line.text))
    else {
        return (Vec::new(), None);
    };
    let mut entries = Vec::new();
    let mut current: Option<ReferenceEntry> = None;
    for line in lines.iter().skip(start + 1).filter(|line| line.body) {
        if is_appendix_heading(&line.text) {
            break;
        }
        if let Some(label) = reference_label(&line.text) {
            if let Some(previous) = current.take() {
                entries.push(previous);
            }
            let text = line.text.trim().to_owned();
            let (authors, year) = author_year(&text);
            current = Some(ReferenceEntry {
                id: format!("ref_{label}"),
                label,
                text,
                page_index: line.page_index,
                bbox: line.bbox,
                authors,
                year,
                mentions: Vec::new(),
                confidence: 0.96,
            });
            if entries.len() >= MAX_REFERENCES {
                break;
            }
        } else if let Some(previous) = current.as_mut() {
            if previous.text.len() < 16 * 1024 {
                previous.text.push(' ');
                previous.text.push_str(line.text.trim());
                previous.bbox = union(previous.bbox, line.bbox);
            }
        }
    }
    if let Some(previous) = current {
        entries.push(previous);
    }
    (entries, Some(start))
}

fn parse_citation_mentions(
    lines: &[LineInfo],
    references: &[ReferenceEntry],
    reference_start: Option<usize>,
    has_goto_links: bool,
) -> Vec<CitationMention> {
    let mut mentions = Vec::new();
    for (line_index, line) in lines.iter().enumerate().filter(|(_, line)| line.body) {
        if reference_start.is_some_and(|index| line_index >= index) {
            continue;
        }
        let mut cursor = 0;
        let bytes = line.text.as_bytes();
        while let Some(relative) = line.text[cursor..].find('[') {
            let start = cursor + relative;
            let Some(end_rel) = line.text[start..].find(']') else {
                break;
            };
            let end = start + end_rel;
            let content = &line.text[start + 1..end];
            if content
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, ',' | '-' | ' '))
                && content.chars().any(|c| c.is_ascii_digit())
            {
                let labels = expand_labels(content);
                let reference_ids = labels
                    .iter()
                    .filter_map(|label| {
                        references
                            .iter()
                            .find(|reference| reference.label == *label)
                            .map(|reference| reference.id.clone())
                    })
                    .collect::<Vec<_>>();
                let confidence = if has_goto_links {
                    0.99
                } else if reference_ids.len() == labels.len() {
                    0.92
                } else {
                    0.58
                };
                let mut bbox = line.bbox;
                let fraction0 = start as f64 / line.text.len().max(1) as f64;
                let fraction1 = (end + 1) as f64 / line.text.len().max(1) as f64;
                bbox[0] = bbox[0] + (bbox[2] - bbox[0]) * fraction0;
                bbox[2] =
                    (line.bbox[0] + (line.bbox[2] - line.bbox[0]) * fraction1).max(bbox[0] + 1e-6);
                mentions.push(CitationMention {
                    id: format!("mention-{}", mentions.len() + 1),
                    page_index: line.page_index,
                    text: line.text[start..=end].to_owned(),
                    bbox,
                    reference_ids,
                    confidence,
                    confirmed: confidence >= 0.75,
                    method: if has_goto_links {
                        "pdf-link-goto".into()
                    } else {
                        "numeric-rule".into()
                    },
                });
            }
            cursor = end + 1;
            if cursor >= bytes.len() {
                break;
            }
        }
        for (offset, _) in line.text.match_indices('(') {
            let Some(end_rel) = line.text[offset..].find(')') else {
                continue;
            };
            let end = offset + end_rel;
            let content = &line.text[offset + 1..end];
            if !content.contains("19") && !content.contains("20") {
                continue;
            }
            let years = content
                .split(|c: char| !c.is_ascii_digit())
                .filter_map(|part| {
                    (part.len() == 4 && (part.starts_with("19") || part.starts_with("20")))
                        .then(|| part.parse::<u16>().ok())
                        .flatten()
                })
                .collect::<Vec<_>>();
            if years.is_empty() {
                continue;
            }
            let surname = line.text[..offset]
                .split_whitespace()
                .last()
                .unwrap_or("")
                .trim_matches(|c: char| !c.is_alphabetic())
                .to_lowercase();
            let reference_ids = references
                .iter()
                .filter(|reference| {
                    reference.year.is_some_and(|year| years.contains(&year))
                        && reference
                            .authors
                            .iter()
                            .any(|author| author.to_lowercase().contains(&surname))
                })
                .map(|reference| reference.id.clone())
                .collect::<Vec<_>>();
            let confidence = if reference_ids.len() == 1 {
                0.84
            } else if reference_ids.is_empty() {
                0.55
            } else {
                0.72
            };
            mentions.push(CitationMention {
                id: format!("mention-{}", mentions.len() + 1),
                page_index: line.page_index,
                text: line.text[offset..=end].to_owned(),
                bbox: line.bbox,
                reference_ids,
                confidence,
                confirmed: confidence >= 0.75,
                method: "author-year-rule".into(),
            });
        }
        if mentions.len() >= MAX_MENTIONS {
            break;
        }
    }
    mentions
}

fn parse_entities(lines: &[LineInfo]) -> Vec<Entity> {
    let mut entities = Vec::new();
    for (index, line) in lines.iter().enumerate().filter(|(_, line)| line.body) {
        let Some(caption) = parse_caption(&line.text) else {
            continue;
        };
        if entities.len() >= MAX_ENTITIES {
            break;
        }
        let mut bbox = line.bbox;
        if matches!(caption.kind, EntityKind::Figure | EntityKind::Table) {
            let nearby = if line.bbox[1] > 0.45 {
                lines[..index]
                    .iter()
                    .rev()
                    .take(4)
                    .filter(|candidate| candidate.page_index == line.page_index)
                    .collect::<Vec<_>>()
            } else {
                lines[index + 1..]
                    .iter()
                    .take(4)
                    .filter(|candidate| candidate.page_index == line.page_index)
                    .collect::<Vec<_>>()
            };
            for candidate in nearby {
                bbox = union(bbox, candidate.bbox);
            }
        }
        let prefix = match caption.kind {
            EntityKind::Figure => "figure",
            EntityKind::Table => "table",
            EntityKind::Equation => "equation",
            EntityKind::Algorithm => "algorithm",
        };
        entities.push(Entity {
            id: format!(
                "{prefix}-{}",
                caption.number.to_lowercase().replace('.', "-")
            ),
            kind: caption.kind,
            label: caption.label,
            number: caption.number,
            caption: caption.text,
            page_index: line.page_index,
            bbox,
            caption_bbox: line.bbox,
            mentions: Vec::new(),
            confidence: 0.86,
        });
    }
    for (index, line) in lines.iter().enumerate().filter(|(_, line)| line.body) {
        if line.text.len() > 180
            || line.text.ends_with('.')
            || !line.text.contains('=')
            || line.text.contains("Figure")
            || line.text.contains("Table")
        {
            continue;
        }
        if line.bbox[2] - line.bbox[0] < 0.75
            && !entities.iter().any(|entity| {
                entity.page_index == line.page_index
                    && entity.bbox[1] <= line.bbox[1]
                    && entity.bbox[3] >= line.bbox[3]
            })
        {
            entities.push(Entity {
                id: format!("equation-auto-{}-{}", line.page_index, index),
                kind: EntityKind::Equation,
                label: "Equation".into(),
                number: String::new(),
                caption: line.text.clone(),
                page_index: line.page_index,
                bbox: line.bbox,
                caption_bbox: line.bbox,
                mentions: Vec::new(),
                confidence: 0.64,
            });
        }
    }
    entities
}

fn bind_entity_mentions(entities: &mut [Entity], lines: &[LineInfo]) {
    for entity in entities {
        let number = entity.number.to_lowercase();
        let kind = match entity.kind {
            EntityKind::Figure => ["figure", "fig."].as_slice(),
            EntityKind::Table => ["table", "tab."].as_slice(),
            EntityKind::Equation => ["eq.", "equation"].as_slice(),
            EntityKind::Algorithm => ["algorithm"].as_slice(),
        };
        for line in lines.iter().filter(|line| line.body) {
            let lower = line.text.to_lowercase();
            if kind.iter().any(|prefix| {
                lower.contains(&format!("{prefix} {}", number))
                    || lower.contains(&format!("{prefix} ({})", number))
            }) {
                entity
                    .mentions
                    .push(format!("p{}_b{}", line.page_index, line.ordinal));
            }
        }
    }
}

fn parse_caption(text: &str) -> Option<Caption> {
    let trimmed = text.trim();
    let lower = trimmed.to_lowercase();
    let candidates = [
        (EntityKind::Figure, ["figure", "fig.", "fig"].as_slice()),
        (EntityKind::Table, ["table", "tab.", "tab"].as_slice()),
        (EntityKind::Equation, ["equation", "eq.", "eq"].as_slice()),
        (EntityKind::Algorithm, ["algorithm"].as_slice()),
    ];
    for (kind, prefixes) in candidates {
        for prefix in prefixes {
            let Some(rest) = lower.strip_prefix(prefix) else {
                continue;
            };
            let rest = rest.trim_start_matches([' ', '.', ':']);
            let mut digits = String::new();
            for character in rest.chars() {
                if character.is_ascii_digit() || character == '.' || character.is_ascii_alphabetic()
                {
                    digits.push(character);
                } else {
                    break;
                }
            }
            if digits.is_empty() {
                continue;
            }
            let number = digits.trim_end_matches('.').to_owned();
            let after = trimmed[prefix.len()..].trim_start_matches([' ', '.', ':']);
            let caption = after[number.len().min(after.len())..]
                .trim_start_matches([' ', '.', ':'])
                .trim()
                .to_owned();
            let label = match kind {
                EntityKind::Figure => "Figure",
                EntityKind::Table => "Table",
                EntityKind::Equation => "Equation",
                EntityKind::Algorithm => "Algorithm",
            };
            return Some(Caption {
                kind,
                number,
                label: label.into(),
                text: caption,
            });
        }
    }
    None
}

fn reference_label(text: &str) -> Option<String> {
    let trimmed = text.trim_start();
    if let Some(rest) = trimmed.strip_prefix('[') {
        let end = rest.find(']')?;
        let label = &rest[..end];
        if !label.is_empty() && label.chars().all(|c| c.is_ascii_digit()) {
            return Some(label.to_owned());
        }
    }
    let mut digits = String::new();
    for character in trimmed.chars() {
        if character.is_ascii_digit() {
            digits.push(character);
        } else {
            break;
        }
    }
    if !digits.is_empty() && trimmed[digits.len()..].starts_with(['.', ')', ' ']) {
        Some(digits)
    } else {
        None
    }
}

fn expand_labels(value: &str) -> Vec<String> {
    let mut labels = Vec::new();
    for part in value
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
    {
        if let Some((left, right)) = part.split_once('-')
            && let (Ok(left), Ok(right)) = (left.trim().parse::<u32>(), right.trim().parse::<u32>())
            && right >= left
            && right - left <= 64
        {
            labels.extend((left..=right).map(|value| value.to_string()));
        } else if part.chars().all(|c| c.is_ascii_digit()) {
            labels.push(part.to_owned());
        }
    }
    labels
}

fn author_year(text: &str) -> (Vec<String>, Option<u16>) {
    let year: Option<u16> = text.split(|c: char| !c.is_ascii_digit()).find_map(|part| {
        (part.len() == 4 && (part.starts_with("19") || part.starts_with("20")))
            .then(|| part.parse().ok())
            .flatten()
    });
    let before_year = year
        .and_then(|year| text.find(&year.to_string()).map(|index| &text[..index]))
        .unwrap_or(text);
    let authors = before_year
        .split([',', '&', ';'])
        .map(str::trim)
        .filter_map(|part| {
            let token = part
                .split_whitespace()
                .last()
                .unwrap_or("")
                .trim_matches(|c: char| !c.is_alphabetic());
            (token.len() > 1).then(|| token.to_lowercase())
        })
        .take(8)
        .collect();
    (authors, year)
}

fn is_references_heading(text: &str) -> bool {
    matches!(
        normalize(text).as_str(),
        "references" | "bibliography" | "works cited" | "参考文献"
    )
}

fn is_appendix_heading(text: &str) -> bool {
    let value = normalize(text);
    value == "appendix" || value == "supplementary material" || value.starts_with("a. proofs")
}

fn union(left: [f64; 4], right: [f64; 4]) -> [f64; 4] {
    [
        left[0].min(right[0]),
        left[1].min(right[1]),
        left[2].max(right[2]),
        left[3].max(right[3]),
    ]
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

fn usable_title(value: &str) -> bool {
    let text = value.trim();
    text.len() > 1 && text.len() < 512 && !text.contains("Microsoft Word")
}

fn parse_literal_string(input: &str) -> Option<String> {
    let mut output = String::new();
    let mut escaped = false;
    let mut depth = 0_u32;
    for character in input.chars() {
        if escaped {
            output.push(match character {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                other => other,
            });
            escaped = false;
            continue;
        }
        match character {
            '\\' => escaped = true,
            '(' => {
                depth += 1;
                if depth > 1 {
                    output.push(character);
                }
            }
            ')' => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
                if depth == 0 {
                    break;
                }
                output.push(character);
            }
            other => output.push(other),
        }
    }
    (depth == 0 && usable_title(&output)).then_some(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdfx_paper::{Glyph, Line};
    use std::ops::Range;

    fn page(page_index: u32, rows: &[(&str, f64, f64)]) -> PageText {
        let mut glyphs = Vec::new();
        let mut lines = Vec::new();
        for (ordinal, (text, left, top)) in rows.iter().enumerate() {
            let start = glyphs.len() as u32;
            for (offset, ch) in text.chars().enumerate() {
                let x = *left + offset as f64 * 0.02;
                glyphs.push(Glyph {
                    raw: glyphs.len() as u32,
                    ch,
                    bbox: [x, *top, (x + 0.015).min(1.), (*top + 0.02).min(1.)],
                    turn: 0,
                    baseline: *top,
                    em: if ordinal == 0 { 14. } else { 10. },
                });
            }
            lines.push(Line {
                role: Role::Body,
                glyphs: Range {
                    start,
                    end: glyphs.len() as u32,
                },
            });
        }
        let text = rows
            .iter()
            .map(|(text, _, _)| *text)
            .collect::<Vec<_>>()
            .join("\n");
        let source = glyphs
            .iter()
            .enumerate()
            .map(|(index, _)| Some(index as u32))
            .collect();
        PageText {
            page_index,
            glyphs,
            lines,
            text,
            source,
        }
    }

    #[test]
    fn parses_outlines_before_heuristic_headings_and_goto_links() {
        let pages = vec![page(
            0,
            &[("Introduction", 0.2, 0.1), ("[1] Paper A 2024", 0.1, 0.8)],
        )];
        let raw =
            b"/Outlines 2 0 R /Title (Intro) /Title (Method) /Subtype /Link /Dest [3 0 R /XYZ]";
        let index = AcademicIndex::parse(&pages, raw);
        assert_eq!(index.sections[0].source, "pdf-outlines");
        assert_eq!(index.sections[0].title, "Intro");
        assert!(extract_outline_titles(raw).len() >= 2);
    }

    #[test]
    fn binds_numeric_author_year_references_and_entities() {
        let pages = vec![page(
            0,
            &[
                ("Introduction [1] Figure 1 shows x.", 0.1, 0.1),
                ("Figure 1: Model overview", 0.1, 0.3),
                ("References", 0.1, 0.6),
                ("[1] Vaswani et al. 2017", 0.1, 0.8),
            ],
        )];
        let index = AcademicIndex::parse(&pages, &[]);
        assert_eq!(index.references.len(), 1);
        assert_eq!(index.references[0].mentions.len(), 1);
        assert_eq!(index.entities[0].id, "figure-1");
        assert!(index.mentions[0].confirmed);
    }

    #[test]
    fn rejects_junk_outline_title() {
        assert!(
            extract_outline_titles(b"/Outlines /Title (Microsoft Word - draft.tex)").is_empty()
        );
    }
}
