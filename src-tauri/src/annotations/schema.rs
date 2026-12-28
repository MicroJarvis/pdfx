//! The companion is the only one-based boundary. Page geometry has already
//! been rotated by PDFium. No CSS pixels, paths or runtime grants are stored.
use crate::grounding::valid_evidence_id;
use pdfx_contracts::{DocId, ErrorCode, GeometryVersion, PageIndex, Point, Rect};
use pdfx_library::pages::{export_page, import_page};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const SCHEMA: &str = "pdfx/1";
type Result<T> = std::result::Result<T, ErrorCode>;
type Quad = [[f64; 2]; 4];

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Snapshot<P = PageIndex> {
    pub doc_id: DocId,
    pub revision: u32,
    pub annotations: Vec<Note<Anchor<P>>>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Note<A> {
    id: String,
    kind: String,
    color: String,
    body: String,
    excerpt: String,
    anchors: Vec<A>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(super) struct Anchor<P> {
    page_index: P,
    bbox: [f64; 4],
    quads: Vec<Quad>,
    #[serde(skip_serializing_if = "Option::is_none")]
    citation: Option<Citation>,
}

// Navigation-only provenance, never re-registered as evidence or a grant.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Citation {
    doc_id: DocId,
    anchor_id: String,
    evidence_id: String,
    parser_version: String,
    text_fingerprint: String,
    epoch: u32,
    start_byte: u32,
    end_byte: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    tier: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    quote: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Companion {
    schema: String,
    coordinate_space: GeometryVersion,
    doc_sha256: String,
    revision: u32,
    anchors: Vec<StoredAnchor>,
    annotations: Vec<Note<String>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredAnchor {
    anchor_id: String,
    rects: [StoredRect; 1],
    #[serde(skip_serializing_if = "Option::is_none")]
    citation: Option<Citation>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredRect {
    page: u32,
    rect: [f64; 4],
    quads: Vec<Quad>,
}

fn require(ok: bool) -> Result<()> {
    ok.then_some(()).ok_or(ErrorCode::BadInput)
}

// Serde's derived structs also accept positional tuples. Enforce named
// objects recursively, including otherwise valid tuples inside arrays.
fn named<T: Serialize>(raw: &Value, parsed: T) -> Result<T> {
    fn shape(raw: &Value, typed: &Value) -> bool {
        match (raw, typed) {
            (Value::Array(a), Value::Array(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| shape(x, y))
            }
            (Value::Object(a), Value::Object(b)) => {
                a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|x| shape(v, x)))
            }
            (_, Value::Object(_)) => false,
            _ => true,
        }
    }
    require(shape(
        raw,
        &serde_json::to_value(&parsed).map_err(|_| ErrorCode::BadInput)?,
    ))?;
    Ok(parsed)
}

impl<A> Note<A> {
    fn map<B>(self, mut convert: impl FnMut(&str, usize, A) -> Result<B>) -> Result<Note<B>> {
        let anchors = self
            .anchors
            .into_iter()
            .enumerate()
            .map(|(i, a)| convert(&self.id, i, a))
            .collect::<Result<_>>()?;
        Ok(Note {
            id: self.id,
            kind: self.kind,
            color: self.color,
            body: self.body,
            excerpt: self.excerpt,
            anchors,
        })
    }
}

impl Snapshot {
    pub fn from_ipc(raw: Value, id: &DocId, count: u32) -> Result<Self> {
        let wire: Snapshot<u32> = named(
            &raw,
            Deserialize::deserialize(&raw).map_err(|_| ErrorCode::BadInput)?,
        )?;
        require(&wire.doc_id == id)?;
        let mut annotations = Vec::new();
        for note in wire.annotations {
            annotations.push(note.map(|_, _, a| {
                Ok(Anchor {
                    page_index: PageIndex::new(a.page_index, count)?,
                    bbox: a.bbox,
                    quads: a.quads,
                    citation: a.citation,
                })
            })?);
        }
        let data = Self {
            doc_id: wire.doc_id,
            revision: wire.revision,
            annotations,
        };
        data.validate()?;
        Ok(data)
    }

    fn validate(&self) -> Result<()> {
        let mut ids = BTreeSet::new();
        for note in &self.annotations {
            require(
                valid_evidence_id(&note.id)
                    && ids.insert(&note.id)
                    && matches!(note.color.as_str(), "yellow" | "mint" | "blue" | "pink")
                    && !note.anchors.is_empty(),
            )?;
            let cited = note.anchors[0].citation.is_some();
            require(match note.kind.as_str() {
                "highlight" => !note.excerpt.trim().is_empty(),
                "region" => note.anchors.len() == 1,
                "note" => note.anchors.len() == 1 && !note.body.trim().is_empty(),
                "answer" => (cited || note.anchors.len() == 1) && !note.body.trim().is_empty(),
                _ => false,
            })?;
            for anchor in &note.anchors {
                Rect::try_from(anchor.bbox).map_err(|_| ErrorCode::GeometryUnsafe)?;
                require(note.kind == "highlight" || anchor.quads.is_empty())?;
                let [left, top, right, bottom] = anchor.bbox;
                for quad in &anchor.quads {
                    for point in quad {
                        Point::try_from(*point).map_err(|_| ErrorCode::GeometryUnsafe)?;
                        require(
                            (left..=right).contains(&point[0])
                                && (top..=bottom).contains(&point[1]),
                        )?;
                    }
                }
                require(anchor.citation.is_some() == cited)?;
                if let Some(c) = &anchor.citation {
                    require(
                        note.kind == "answer"
                            && c.doc_id == self.doc_id
                            && valid_evidence_id(&c.anchor_id)
                            && valid_evidence_id(&c.evidence_id)
                            && c.parser_version == "grounding-v1"
                            && c.epoch > 0
                            && matches!(c.text_fingerprint.len(), 16 | 64)
                            && c.text_fingerprint.bytes().all(|b| b.is_ascii_hexdigit())
                            && c.start_byte < c.end_byte
                            && c.tier.is_none_or(|t| (1..=4).contains(&t)),
                    )?;
                }
            }
        }
        Ok(())
    }

    pub fn encode(self) -> Result<Vec<u8>> {
        let mut anchors = Vec::new();
        let mut annotations = Vec::new();
        for note in self.annotations {
            annotations.push(note.map(|id, i, anchor| {
                let anchor_id = format!("{id}_{i}");
                let page = export_page(anchor.page_index);
                anchors.push(StoredAnchor {
                    anchor_id: anchor_id.clone(),
                    rects: [StoredRect {
                        page,
                        rect: anchor.bbox,
                        quads: anchor.quads,
                    }],
                    citation: anchor.citation,
                });
                Ok(anchor_id)
            })?);
        }
        serde_json::to_vec_pretty(&Companion {
            schema: SCHEMA.into(),
            coordinate_space: GeometryVersion::VisualNormalizedV1,
            doc_sha256: self.doc_id.as_str()["sha256:".len()..].into(),
            revision: self.revision,
            anchors,
            annotations,
        })
        .map_err(|_| ErrorCode::BadInput)
    }

    pub fn decode(bytes: &[u8], id: &DocId, count: u32) -> Result<Self> {
        let raw: Value = serde_json::from_slice(bytes).map_err(|_| ErrorCode::Corrupt)?;
        if raw["schema"].as_str().is_some_and(|v| v != SCHEMA) {
            return Err(ErrorCode::BadVersion);
        }
        // Parse the typed document from bytes to catch duplicate fields,
        // which a generic JSON object would silently collapse.
        let file: Companion = named(
            &raw,
            serde_json::from_slice(bytes).map_err(|_| ErrorCode::BadInput)?,
        )?;
        require(file.doc_sha256 == id.as_str()["sha256:".len()..])?;
        let mut anchors = BTreeMap::new();
        for StoredAnchor {
            anchor_id,
            rects: [r],
            citation,
        } in file.anchors
        {
            let page_index = import_page(r.page, count)?;
            require(
                !anchor_id.is_empty()
                    && anchors
                        .insert(
                            anchor_id,
                            Anchor {
                                page_index,
                                bbox: r.rect,
                                quads: r.quads,
                                citation,
                            },
                        )
                        .is_none(),
            )?;
        }
        let mut annotations = Vec::new();
        for note in file.annotations {
            annotations
                .push(note.map(|_, _, key| anchors.remove(&key).ok_or(ErrorCode::BadInput))?);
        }
        require(anchors.is_empty())?;
        let data = Self {
            doc_id: id.clone(),
            revision: file.revision,
            annotations,
        };
        data.validate()?;
        Ok(data)
    }
}
