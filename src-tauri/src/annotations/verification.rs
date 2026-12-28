use super::{Result, schema::Anchor};
use crate::{
    EvidenceKind, EvidenceRegistry, GatewayRuntime, context_evidence_id,
    grounding::{GroundingCitation, GroundingState},
};
use pdfx_contracts::{DocId, ErrorCode, PageIndex};
use pdfx_pdf_worker::{Supervisor, sha256};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Mutex;
use tauri::{State, WebviewWindow};

// Bind the exact parser decision (including UTF-8 span and quote) to
// the disclosed payload. Image citations have an empty text fingerprint,
// and fuzzy quotes can depend on neighboring blocks.
fn binding(registry: &EvidenceRegistry, citation: &GroundingCitation) -> Option<String> {
    if citation.state != GroundingState::Valid {
        return None;
    }
    let record = registry
        .records
        .get(&citation.snapshot.as_ref()?.anchor_id)?;
    let payload = match &record.kind {
        EvidenceKind::Text { digest, .. } => ("text", digest),
        EvidenceKind::Image { digest } => ("image", digest),
    };
    let bytes = serde_json::to_vec(&(citation, payload, &record.neighbors)).ok()?;
    Some(sha256(&bytes))
}

pub(crate) fn remember(
    registry: Option<&Mutex<EvidenceRegistry>>,
    turn: &str,
    citations: &[GroundingCitation],
) -> Result<()> {
    if let Some(registry) = registry {
        let mut registry = registry.lock().map_err(|_| ErrorCode::Busy)?;
        let slots = citations.iter().map(|c| binding(&registry, c)).collect();
        registry.accepted.insert(turn.to_owned(), slots);
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Source {
    message_id: String,
    citations: Vec<Value>,
}

impl Source {
    pub(super) fn verify(
        &self,
        registry: &EvidenceRegistry,
        handle: &str,
        id: &DocId,
        epoch: u32,
        count: u32,
    ) -> Vec<Option<Anchor<PageIndex>>> {
        let original = registry.accepted.get(&self.message_id);
        self.citations
            .iter()
            .enumerate()
            .map(|(index, supplied)| {
                let expected = original?.get(index)?.as_ref()?;
                let candidate = GroundingCitation::deserialize(supplied).ok()?;
                if binding(registry, &candidate)?.as_str() != expected {
                    return None;
                }
                let s = candidate.snapshot.as_ref()?;
                let record = registry.records.get(&s.anchor_id)?;
                let evidence_id = if s.anchor_id.starts_with("ctx_") {
                    context_evidence_id(record.page_index)
                } else {
                    s.anchor_id.clone()
                };
                let fingerprint = match &record.kind {
                    EvidenceKind::Text { text, digest } if sha256(text.as_bytes()) == *digest => {
                        digest.clone()
                    }
                    EvidenceKind::Text { .. } => return None,
                    EvidenceKind::Image { .. } => sha256(b""),
                };
                if record.doc_handle != handle
                    || record.doc_id != id.as_str()
                    || record.epoch != epoch
                    || record.turn_id.as_ref() != Some(&self.message_id)
                    || s.doc_id != record.doc_id
                    || s.epoch != epoch
                    || s.page_index != record.page_index
                    || s.bbox != record.bbox
                    || s.geometry_version != record.geometry_version
                    || s.text_fingerprint != fingerprint
                    || candidate.evidence_id != evidence_id
                    || candidate.quote != s.quote
                {
                    return None;
                }
                Anchor::verified(&candidate, id, count)
            })
            .collect()
    }
}

#[tauri::command]
pub(crate) fn verify_annotation_citations(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    runtime: State<'_, GatewayRuntime>,
    epoch: u32,
    doc_handle: String,
    source: Source,
) -> Result<Vec<bool>> {
    crate::authorize(&window)?;
    let doc = host.current_document(epoch, &doc_handle)?;
    let registry = runtime
        .evidence_registry
        .lock()
        .map_err(|_| ErrorCode::Busy)?;
    Ok(source
        .verify(
            &registry,
            &doc_handle,
            &doc.doc_id,
            epoch,
            doc.page_count as u32,
        )
        .iter()
        .map(Option::is_some)
        .collect())
}
