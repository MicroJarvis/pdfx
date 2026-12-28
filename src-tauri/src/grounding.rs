//! Deterministic semantic citation parsing and PDF grounding.
//!
//! The model is allowed to name evidence that the native host disclosed in the
//! current turn. It never supplies coordinates. Coordinates and document
//! identity come from the native evidence registry and are copied into an
//! immutable snapshot when a citation is accepted.

use pdfx_contracts::GeometryVersion;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const MAX_MARKER_SCALARS: usize = 120;
const MAX_IDS: usize = 8;
pub(crate) const MAX_EVIDENCE_ID_LENGTH: usize = 64;
const PARSER_VERSION: &str = "grounding-v1";

pub(crate) fn valid_evidence_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= MAX_EVIDENCE_ID_LENGTH
        && bytes[0].is_ascii_alphanumeric()
        && bytes[bytes.len() - 1].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_' || *byte == b'-')
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GroundingState {
    Valid,
    Unverified,
    Ambiguous,
    Missing,
    Stale,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GroundingSnapshot {
    pub anchor_id: String,
    pub doc_id: String,
    pub epoch: u32,
    pub page_index: u32,
    pub geometry_version: GeometryVersion,
    pub bbox: [f64; 4],
    pub parser_version: String,
    pub text_fingerprint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GroundingCitation {
    pub evidence_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quote: Option<String>,
    pub start_byte: usize,
    pub end_byte: usize,
    pub state: GroundingState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<GroundingSnapshot>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GroundingEvidence {
    pub evidence_id: String,
    pub anchor_id: String,
    pub doc_id: String,
    pub epoch: u32,
    pub page_index: u32,
    pub geometry_version: GeometryVersion,
    pub bbox: [f64; 4],
    pub text: String,
    pub kind: EvidenceKind,
    pub neighbors: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EvidenceKind {
    Text,
    Region,
    Block,
    Image,
}

#[derive(Debug, Clone, PartialEq)]
struct ParsedMarker {
    ids: Vec<String>,
    quote: Option<String>,
    start_byte: usize,
    end_byte: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GroundingParse {
    pub rendered_text: String,
    pub citations: Vec<GroundingCitation>,
}

#[derive(Debug, Default, Clone)]
pub struct CitationStream {
    text: String,
}

impl CitationStream {
    pub fn push(&mut self, chunk: &str) {
        self.text.push_str(chunk);
        // Keep enough trailing material to complete an SSE-split marker while
        // bounding memory if an untrusted model emits a never-ending prefix.
        if self.text.len() > 2 * 1024 * 1024 {
            let keep = self.text.len().saturating_sub(2 * 1024 * 1024);
            self.text.drain(..keep);
        }
    }

    pub fn finish(
        &self,
        evidence: &BTreeMap<String, GroundingEvidence>,
        doc_id: &str,
        epoch: u32,
    ) -> GroundingParse {
        parse_grounding_answer(&self.text, evidence, doc_id, epoch)
    }
}

pub fn parse_grounding_answer(
    text: &str,
    evidence: &BTreeMap<String, GroundingEvidence>,
    doc_id: &str,
    epoch: u32,
) -> GroundingParse {
    let markers = scan_markers(text);
    let citations = markers
        .into_iter()
        .flat_map(|marker| {
            let mut resolved = Vec::with_capacity(marker.ids.len());
            for id in marker.ids {
                resolved.push(resolve_one(
                    id,
                    marker.quote.clone(),
                    marker.start_byte,
                    marker.end_byte,
                    evidence,
                    doc_id,
                    epoch,
                ));
            }
            resolved
        })
        .collect();
    GroundingParse {
        rendered_text: text.to_owned(),
        citations,
    }
}

fn resolve_one(
    evidence_id: String,
    quote: Option<String>,
    start_byte: usize,
    end_byte: usize,
    evidence: &BTreeMap<String, GroundingEvidence>,
    doc_id: &str,
    epoch: u32,
) -> GroundingCitation {
    let Some(record) = evidence.get(&evidence_id) else {
        return citation_failure(
            evidence_id,
            quote,
            start_byte,
            end_byte,
            GroundingState::Unverified,
            "evidence was not disclosed in this turn",
        );
    };
    if record.doc_id != doc_id || record.epoch != epoch {
        return citation_failure(
            evidence_id,
            quote,
            start_byte,
            end_byte,
            GroundingState::Unverified,
            "evidence belongs to another document or epoch",
        );
    }

    let Some(quote_text) = quote.clone() else {
        return accepted_citation(
            record,
            evidence_id,
            quote,
            start_byte,
            end_byte,
            3,
            "block or region evidence",
        );
    };

    if quote_text.is_empty() {
        return citation_failure(
            evidence_id,
            Some(quote_text),
            start_byte,
            end_byte,
            GroundingState::Unverified,
            "empty quote",
        );
    }

    let exact = occurrences(&record.text, &quote_text);
    if exact.len() == 1 {
        return accepted_citation(
            record,
            evidence_id,
            Some(quote_text),
            start_byte,
            end_byte,
            1,
            "exact substring",
        );
    }
    if exact.len() > 1 {
        return citation_failure(
            evidence_id,
            Some(quote_text),
            start_byte,
            end_byte,
            GroundingState::Ambiguous,
            "quote occurs more than once in the disclosed evidence",
        );
    }

    let normalized_quote = normalize_text(&quote_text);
    let normalized_text = normalize_text(&record.text);
    let normalized_matches = occurrences(&normalized_text, &normalized_quote);
    if normalized_matches.len() == 1 {
        return accepted_citation(
            record,
            evidence_id,
            Some(quote_text),
            start_byte,
            end_byte,
            1,
            "normalized exact substring",
        );
    }
    if normalized_matches.len() > 1 {
        return citation_failure(
            evidence_id,
            Some(quote_text),
            start_byte,
            end_byte,
            GroundingState::Ambiguous,
            "normalized quote occurs more than once",
        );
    }

    let mut candidates = record.neighbors.iter().filter_map(|neighbor| {
        let score = similarity(&normalized_quote, &normalize_text(neighbor));
        (score >= 0.72).then_some(score)
    });
    let best = candidates.next();
    if best.is_some() && candidates.all(|score| score < best.unwrap_or_default()) {
        return accepted_citation(
            record,
            evidence_id,
            Some(quote_text),
            start_byte,
            end_byte,
            2,
            "neighboring block fuzzy match",
        );
    }

    citation_failure(
        evidence_id,
        Some(quote_text),
        start_byte,
        end_byte,
        GroundingState::Unverified,
        "quote could not be located uniquely",
    )
}

fn accepted_citation(
    record: &GroundingEvidence,
    evidence_id: String,
    quote: Option<String>,
    start_byte: usize,
    end_byte: usize,
    tier: u8,
    reason: &str,
) -> GroundingCitation {
    GroundingCitation {
        evidence_id,
        quote: quote.clone(),
        start_byte,
        end_byte,
        state: GroundingState::Valid,
        reason: Some(reason.to_owned()),
        tier: Some(tier),
        snapshot: Some(snapshot(record, quote)),
    }
}

fn citation_failure(
    evidence_id: String,
    quote: Option<String>,
    start_byte: usize,
    end_byte: usize,
    state: GroundingState,
    reason: &str,
) -> GroundingCitation {
    GroundingCitation {
        evidence_id,
        quote,
        start_byte,
        end_byte,
        state,
        reason: Some(reason.to_owned()),
        tier: None,
        snapshot: None,
    }
}

fn snapshot(record: &GroundingEvidence, quote: Option<String>) -> GroundingSnapshot {
    GroundingSnapshot {
        anchor_id: record.anchor_id.clone(),
        doc_id: record.doc_id.clone(),
        epoch: record.epoch,
        page_index: record.page_index,
        geometry_version: record.geometry_version,
        bbox: record.bbox,
        parser_version: PARSER_VERSION.to_owned(),
        text_fingerprint: pdfx_pdf_worker::sha256(record.text.as_bytes()),
        quote,
    }
}

fn scan_markers(text: &str) -> Vec<ParsedMarker> {
    let mut markers = Vec::new();
    let mut cursor = 0;
    let mut code_delimiter = None;
    let mut tilde_fence = 0;
    while cursor < text.len() {
        if code_delimiter.is_none() && (cursor == 0 || text.as_bytes()[cursor - 1] == b'\n') {
            let line = text[cursor..].split_inclusive('\n').next().unwrap();
            let trimmed = line.trim_start_matches(' ');
            let body = trimmed.trim_start_matches('~');
            let run = trimmed.len() - body.len();
            if tilde_fence > 0 || run >= 3 {
                if tilde_fence == 0 {
                    tilde_fence = run;
                } else if run >= tilde_fence && body.trim().is_empty() {
                    tilde_fence = 0;
                }
                cursor += line.len();
                continue;
            }
        }
        if text.as_bytes()[cursor] == b'`' {
            let run_start = cursor;
            while cursor < text.len() && text.as_bytes()[cursor] == b'`' {
                cursor += 1;
            }
            let run_length = cursor - run_start;
            if code_delimiter == Some(run_length) {
                code_delimiter = None;
            } else if code_delimiter.is_none() {
                code_delimiter = Some(run_length);
            }
            continue;
        }
        if code_delimiter.is_none() && text[cursor..].starts_with("[[cite:") {
            let start = cursor;
            let mut end = None;
            let mut scalar_count = 0;
            for (offset, ch) in text[cursor..].char_indices() {
                scalar_count += 1;
                if scalar_count > MAX_MARKER_SCALARS {
                    break;
                }
                if text[cursor + offset..].starts_with("]]") {
                    end = Some(cursor + offset + 2);
                    break;
                }
                let _ = ch;
            }
            if let Some(end_byte) = end {
                let raw = &text[start + "[[cite:".len()..end_byte - 2];
                if let Some((ids, quote)) = parse_marker_body(raw) {
                    markers.push(ParsedMarker {
                        ids,
                        quote,
                        start_byte: start,
                        end_byte,
                    });
                    cursor = end_byte;
                    continue;
                }
            }
        }
        cursor += text[cursor..]
            .chars()
            .next()
            .map(char::len_utf8)
            .unwrap_or(1);
    }
    markers
}

fn parse_marker_body(raw: &str) -> Option<(Vec<String>, Option<String>)> {
    let (ids_raw, quote_raw) = raw
        .split_once('|')
        .map_or((raw, None), |(ids, quote)| (ids, Some(quote)));
    let ids = ids_raw
        .split(',')
        .map(str::trim)
        .map(|id| (valid_id(id)).then(|| id.to_owned()))
        .collect::<Option<Vec<_>>>()?;
    if ids.is_empty() || ids.len() > MAX_IDS {
        return None;
    }
    let quote = match quote_raw {
        None => None,
        Some(raw) => Some(serde_json::from_str::<String>(raw).ok()?),
    };
    Some((ids, quote))
}

fn valid_id(id: &str) -> bool {
    valid_evidence_id(id)
}

fn occurrences(haystack: &str, needle: &str) -> Vec<usize> {
    if needle.is_empty() {
        return Vec::new();
    }
    haystack
        .match_indices(needle)
        .map(|(offset, _)| offset)
        .collect()
}

fn normalize_text(value: &str) -> String {
    let mut normalized = String::new();
    let mut pending_space = false;
    for ch in value.chars() {
        if ch == '\u{00ad}' {
            continue;
        }
        if ch.is_whitespace() {
            pending_space = true;
            continue;
        }
        if pending_space && !normalized.is_empty() {
            normalized.push(' ');
        }
        pending_space = false;
        normalized.extend(ch.to_lowercase());
    }
    normalized.replace("- ", "").replace(['‐', '–', '—'], "-")
}

fn similarity(left: &str, right: &str) -> f64 {
    if left.is_empty() || right.is_empty() {
        return 0.;
    }
    let left_tokens = left
        .split_whitespace()
        .collect::<std::collections::BTreeSet<_>>();
    let right_tokens = right
        .split_whitespace()
        .collect::<std::collections::BTreeSet<_>>();
    let intersection = left_tokens.intersection(&right_tokens).count() as f64;
    let union = left_tokens.union(&right_tokens).count() as f64;
    let jaccard = if union == 0. {
        0.
    } else {
        intersection / union
    };
    let edit = levenshtein(left, right);
    let longest = left.chars().count().max(right.chars().count()) as f64;
    let edit_score = if longest == 0. {
        1.
    } else {
        1. - edit as f64 / longest
    };
    (jaccard + edit_score) / 2.
}

fn levenshtein(left: &str, right: &str) -> usize {
    let right = right.chars().collect::<Vec<_>>();
    let mut previous = (0..=right.len()).collect::<Vec<_>>();
    for (i, left_char) in left.chars().enumerate() {
        let mut current = vec![i + 1; right.len() + 1];
        for (j, right_char) in right.iter().enumerate() {
            current[j + 1] = if left_char == *right_char {
                previous[j]
            } else {
                1 + previous[j].min(previous[j + 1]).min(current[j])
            };
        }
        previous = current;
    }
    previous[right.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evidence() -> BTreeMap<String, GroundingEvidence> {
        BTreeMap::from([
            (
                "p4_b7".into(),
                GroundingEvidence {
                    evidence_id: "p4_b7".into(),
                    anchor_id: "anchor-1".into(),
                    doc_id: "sha256:doc".into(),
                    epoch: 7,
                    page_index: 3,
                    geometry_version: GeometryVersion::VisualNormalizedV1,
                    bbox: [0.1, 0.2, 0.8, 0.4],
                    text: "Decouple view-dependent appearance from geometry".into(),
                    kind: EvidenceKind::Text,
                    neighbors: vec!["decouple view dependent appearance from geometry".into()],
                },
            ),
            (
                "crop_1".into(),
                GroundingEvidence {
                    evidence_id: "crop_1".into(),
                    anchor_id: "binary-1".into(),
                    doc_id: "sha256:doc".into(),
                    epoch: 7,
                    page_index: 4,
                    geometry_version: GeometryVersion::VisualNormalizedV1,
                    bbox: [0.2, 0.2, 0.6, 0.6],
                    text: String::new(),
                    kind: EvidenceKind::Image,
                    neighbors: Vec::new(),
                },
            ),
        ])
    }

    fn production_evidence() -> BTreeMap<String, GroundingEvidence> {
        let mut records = evidence();
        records.insert(
            "text_123e4567-e89b-12d3-a456-426614174000_12".into(),
            GroundingEvidence {
                evidence_id: "text_123e4567-e89b-12d3-a456-426614174000_12".into(),
                anchor_id: "text_123e4567-e89b-12d3-a456-426614174000_12".into(),
                doc_id: "sha256:doc".into(),
                epoch: 7,
                page_index: 0,
                geometry_version: GeometryVersion::VisualNormalizedV1,
                bbox: [0.1, 0.2, 0.8, 0.4],
                text: "selected text".into(),
                kind: EvidenceKind::Text,
                neighbors: Vec::new(),
            },
        );
        records.insert(
            "crop_123e4567-e89b-12d3-a456-426614174000".into(),
            GroundingEvidence {
                evidence_id: "crop_123e4567-e89b-12d3-a456-426614174000".into(),
                anchor_id: "crop_123e4567-e89b-12d3-a456-426614174000".into(),
                doc_id: "sha256:doc".into(),
                epoch: 7,
                page_index: 1,
                geometry_version: GeometryVersion::VisualNormalizedV1,
                bbox: [0.2, 0.2, 0.6, 0.6],
                text: String::new(),
                kind: EvidenceKind::Image,
                neighbors: Vec::new(),
            },
        );
        records.insert(
            "figure-1".into(),
            GroundingEvidence {
                evidence_id: "figure-1".into(),
                anchor_id: "figure-1".into(),
                doc_id: "sha256:doc".into(),
                epoch: 7,
                page_index: 2,
                geometry_version: GeometryVersion::VisualNormalizedV1,
                bbox: [0.3, 0.3, 0.7, 0.7],
                text: "figure".into(),
                kind: EvidenceKind::Region,
                neighbors: Vec::new(),
            },
        );
        records
    }

    #[test]
    fn parses_cross_chunk_markers_and_exact_quotes() {
        let mut stream = CitationStream::default();
        stream.push("回答：中文 [[cite:p4_");
        stream.push("b7|\"Decouple view-dependent appearance from geometry\"]]。 ");
        let parsed = stream.finish(&evidence(), "sha256:doc", 7);
        assert_eq!(parsed.citations.len(), 1);
        assert_eq!(parsed.citations[0].state, GroundingState::Valid);
        assert_eq!(parsed.citations[0].tier, Some(1));
        assert_eq!(parsed.citations[0].start_byte, "回答：中文 ".len());
    }

    #[test]
    fn rejects_forged_stale_and_ambiguous_ids_without_coordinates() {
        let parsed = parse_grounding_answer(
            "[[cite:forged]] [[cite:p4_b7|\"appearance\"]] [[1.0,2.0]]",
            &evidence(),
            "sha256:doc",
            7,
        );
        assert_eq!(parsed.citations[0].state, GroundingState::Unverified);
        assert_eq!(parsed.citations[1].state, GroundingState::Valid);
        let stale = parse_grounding_answer("[[cite:p4_b7]]", &evidence(), "sha256:other", 7);
        assert_eq!(stale.citations[0].state, GroundingState::Unverified);
    }

    #[test]
    fn resolves_each_id_in_a_multi_id_marker_independently() {
        let parsed = parse_grounding_answer("[[cite:p4_b7,forged]]", &evidence(), "sha256:doc", 7);
        assert_eq!(
            parsed
                .citations
                .iter()
                .map(|citation| citation.state)
                .collect::<Vec<_>>(),
            vec![GroundingState::Valid, GroundingState::Unverified]
        );
    }

    #[test]
    fn code_fence_markers_are_plain_text() {
        let parsed = parse_grounding_answer(
            "~~~md\n[[cite:p4_b7]]\n~~~~\n```md\n[[cite:p4_b7]]\n``` and [[cite:p4_b7]]",
            &evidence(),
            "sha256:doc",
            7,
        );
        assert_eq!(parsed.citations.len(), 1);
    }

    #[test]
    fn inline_code_markers_are_plain_text_for_matching_delimiters() {
        let parsed = parse_grounding_answer(
            "`[[cite:p4_b7]]` [[cite:p4_b7]] ``nested ` [[cite:p4_b7]]`` and [[cite:p4_b7]]",
            &evidence(),
            "sha256:doc",
            7,
        );
        assert_eq!(parsed.citations.len(), 2);
        assert!(
            parsed
                .citations
                .iter()
                .all(|citation| citation.state == GroundingState::Valid)
        );
    }

    #[test]
    fn accepts_production_evidence_ids_across_sse_boundaries() {
        let text_id = "text_123e4567-e89b-12d3-a456-426614174000_12";
        let crop_id = "crop_123e4567-e89b-12d3-a456-426614174000";
        assert!(valid_evidence_id(text_id));
        assert!(valid_evidence_id(crop_id));
        assert!(valid_evidence_id("figure-1"));
        assert!(!valid_evidence_id("figure/1"));
        assert!(!valid_evidence_id(&"a".repeat(MAX_EVIDENCE_ID_LENGTH + 1)));

        let mut stream = CitationStream::default();
        stream.push(&format!(
            "[[cite:{text_id}]] [[cite:{crop_id}]] [[cite:figure-"
        ));
        stream.push("1]]");
        let parsed = stream.finish(&production_evidence(), "sha256:doc", 7);
        assert_eq!(parsed.citations.len(), 3);
        assert!(
            parsed
                .citations
                .iter()
                .all(|citation| citation.state == GroundingState::Valid)
        );
    }
}
