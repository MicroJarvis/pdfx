#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use pdfx_assistant::{
    Capability as AssistantCapability, GatewaySettings, Protocol, StreamControl, discover_endpoint,
    load_gateway_settings, models as assistant_models, pdfx_settings_path,
    probe as assistant_probe, probe_vision as assistant_probe_vision, save_gateway_settings,
};
use pdfx_contracts::{
    AgentContextKind, AgentContextPill, AgentToolDisclosure, CropInput, DocId, ErrorCode,
    GeometryVersion, IpcError, TextSelectionInput,
    stream::{Cursor, Envelope},
};
use pdfx_library::{
    LibraryChange, PaperLibrary, PaperRecord, WatchedDirectory, extract_metadata_author,
    extract_metadata_title, filename_title,
};
use pdfx_pdf_worker::{AcademicIndex, Action, Outcome, Output, Supervisor, wire::Render};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tauri::{
    Manager, State, WebviewWindow,
    ipc::{Channel, Response},
    webview::PageLoadEvent,
};

mod annotations;
mod grounding;
mod library_watch;
mod translate;
mod zotero;
use grounding::{GroundingEvidence, GroundingSnapshot, valid_evidence_id};

#[cfg(all(reader_trace, debug_assertions))]
mod trace;

type SyntheticVisionProbes = Mutex<BTreeMap<(String, String, String), AssistantCapability>>;

#[derive(Default)]
struct GatewayRuntime {
    translation_streams: Mutex<translate::Streams>,
    cancelled: Mutex<std::collections::BTreeSet<String>>,
    controls: Mutex<std::collections::BTreeMap<String, StreamControl>>,
    agent_sessions: Mutex<BTreeMap<String, AgentSession>>,
    evidence_registry: Arc<Mutex<EvidenceRegistry>>,
    // Only outcomes of an actual synthetic PNG request belong in this cache.
    synthetic_vision_probes: Arc<SyntheticVisionProbes>,
    grounding_backlinks: Mutex<BTreeMap<(String, u32), BTreeSet<String>>>,
}

#[derive(Debug, Clone)]
enum EvidenceKind {
    Text { digest: String, text: String },
    Image { digest: String },
}

#[derive(Debug, Clone)]
struct EvidenceRecord {
    doc_handle: String,
    doc_id: String,
    epoch: u32,
    page_index: u32,
    geometry_version: GeometryVersion,
    bbox: [f64; 4],
    kind: EvidenceKind,
    turn_id: Option<String>,
    neighbors: Vec<String>,
}

#[derive(Debug, Default)]
struct EvidenceRegistry {
    accepted: BTreeMap<String, Vec<Option<String>>>,
    records: BTreeMap<String, EvidenceRecord>,
}

impl EvidenceRegistry {
    fn register_selection(
        &mut self,
        doc_handle: &str,
        doc_id: &str,
        epoch: u32,
        selection: &pdfx_contracts::TextSelection,
    ) -> Result<(), ErrorCode> {
        for evidence in &selection.evidence {
            if !valid_evidence_id(&evidence.anchor_id) {
                return Err(ErrorCode::ProtocolError);
            }
            self.records.insert(
                evidence.anchor_id.clone(),
                EvidenceRecord {
                    doc_handle: doc_handle.to_owned(),
                    doc_id: doc_id.to_owned(),
                    epoch,
                    page_index: evidence.page_index.get(),
                    geometry_version: evidence.geometry_version,
                    bbox: evidence.bbox.bounds(),
                    kind: EvidenceKind::Text {
                        digest: pdfx_pdf_worker::sha256(evidence.text.as_bytes()),
                        text: evidence.text.clone(),
                    },
                    turn_id: None,
                    neighbors: Vec::new(),
                },
            );
        }
        Ok(())
    }

    fn register_crop(
        &mut self,
        doc_handle: &str,
        doc_id: &str,
        epoch: u32,
        request_id: &str,
        crop: &pdfx_pdf_worker::wire::Crop,
        png: &[u8],
    ) -> Result<(), ErrorCode> {
        let evidence_id = format!("crop_{request_id}");
        if !valid_evidence_id(&evidence_id) {
            return Err(ErrorCode::ProtocolError);
        }
        self.records.insert(
            evidence_id,
            EvidenceRecord {
                doc_handle: doc_handle.to_owned(),
                doc_id: doc_id.to_owned(),
                epoch,
                page_index: crop.page_index,
                geometry_version: GeometryVersion::VisualNormalizedV1,
                bbox: crop.bbox,
                kind: EvidenceKind::Image {
                    digest: pdfx_pdf_worker::sha256(png),
                },
                turn_id: None,
                neighbors: Vec::new(),
            },
        );
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn register_tool(
        &mut self,
        evidence_id: &str,
        doc_handle: &str,
        doc_id: &str,
        epoch: u32,
        page_index: u32,
        bbox: [f64; 4],
        kind: EvidenceKind,
        turn_id: &str,
        neighbors: Vec<String>,
    ) -> Result<(), ErrorCode> {
        if !valid_evidence_id(evidence_id) {
            return Err(ErrorCode::ToolInvalid);
        }
        self.records.insert(
            evidence_id.to_owned(),
            EvidenceRecord {
                doc_handle: doc_handle.to_owned(),
                doc_id: doc_id.to_owned(),
                epoch,
                page_index,
                geometry_version: GeometryVersion::VisualNormalizedV1,
                bbox,
                kind,
                turn_id: Some(turn_id.to_owned()),
                neighbors,
            },
        );
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn register_context(
        &mut self,
        doc_handle: &str,
        doc_id: &str,
        epoch: u32,
        page_index: u32,
        text: &str,
        turn_id: &str,
        neighbors: Vec<String>,
    ) -> Result<GroundingEvidence, ErrorCode> {
        // Page aliases are local to the turn. A saved citation must still resolve
        // to its original payload when another card discloses the same page.
        let binding = serde_json::to_vec(&(
            doc_handle, doc_id, epoch, turn_id, page_index, text, &neighbors,
        ))
        .map_err(|_| ErrorCode::ProtocolError)?;
        let anchor_id = format!("ctx_{}", &pdfx_pdf_worker::sha256(&binding)[..60]);
        self.register_tool(
            &anchor_id,
            doc_handle,
            doc_id,
            epoch,
            page_index,
            [0., 0., 1., 1.],
            EvidenceKind::Text {
                digest: pdfx_pdf_worker::sha256(text.as_bytes()),
                text: text.to_owned(),
            },
            turn_id,
            neighbors,
        )?;
        let mut evidence = self
            .grounding_evidence(&anchor_id)
            .ok_or(ErrorCode::NotFound)?;
        evidence.evidence_id = context_evidence_id(page_index);
        Ok(evidence)
    }

    fn bind_pill(
        &mut self,
        pill: &AgentContextPill,
        doc_handle: &str,
        doc_id: &str,
        epoch: u32,
        turn_id: &str,
    ) -> Result<EvidenceRecord, ErrorCode> {
        // A context anchor belongs to its original turn, never to a reusable pill.
        if pill.id.starts_with("ctx_") {
            return Err(ErrorCode::ToolDenied);
        }
        let record = self
            .records
            .get_mut(&pill.id)
            .ok_or(ErrorCode::ToolDenied)?;
        if record.doc_handle != doc_handle
            || record.doc_id != doc_id
            || record.epoch != epoch
            || pill.page_index != Some(record.page_index)
            || pill.geometry_version != Some(record.geometry_version)
            || pill.bbox != Some(record.bbox)
        {
            return Err(ErrorCode::ToolDenied);
        }
        match &record.kind {
            EvidenceKind::Text { digest, text } => {
                if pill.kind != AgentContextKind::Text
                    || pill.image_png.is_some()
                    || pill.text.as_deref().is_none_or(|value| {
                        pdfx_pdf_worker::sha256(value.as_bytes()) != *digest || value != text
                    })
                {
                    return Err(ErrorCode::ToolDenied);
                }
            }
            EvidenceKind::Image { digest } => {
                if pill.kind != AgentContextKind::Image
                    || pill.text.is_some()
                    || pill
                        .image_png
                        .as_deref()
                        .is_none_or(|value| pdfx_pdf_worker::sha256(value) != *digest)
                {
                    return Err(ErrorCode::ToolDenied);
                }
            }
        }
        record.turn_id = Some(turn_id.to_owned());
        Ok(record.clone())
    }

    fn grounding_evidence(&self, evidence_id: &str) -> Option<GroundingEvidence> {
        let record = self.records.get(evidence_id)?;
        Some(GroundingEvidence {
            evidence_id: evidence_id.to_owned(),
            anchor_id: evidence_id.to_owned(),
            doc_id: record.doc_id.clone(),
            epoch: record.epoch,
            page_index: record.page_index,
            geometry_version: record.geometry_version,
            bbox: record.bbox,
            text: match &record.kind {
                EvidenceKind::Text { text, .. } => text.clone(),
                EvidenceKind::Image { .. } => String::new(),
            },
            kind: match record.kind {
                EvidenceKind::Text { .. } => grounding::EvidenceKind::Text,
                EvidenceKind::Image { .. } => grounding::EvidenceKind::Image,
            },
            neighbors: record.neighbors.clone(),
        })
    }
}

#[derive(Debug, Clone)]
struct AgentSession {
    session_id: String,
    doc_handle: String,
    doc_id: String,
    epoch: u32,
    page_count: u32,
    auto_tools: bool,
    tool_capability: AssistantCapability,
    vision_capability: AssistantCapability,
    current_page: u32,
    allowed_pages: BTreeSet<u32>,
    allowed_regions: BTreeMap<String, (u32, [f64; 4])>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct DocumentContextCard {
    title: String,
    doc_id_fingerprint: String,
    page_count: u32,
    current_page_index: u32,
    current_page_number: u32,
    index_status: String,
    home_summary: String,
    current_summary: String,
    structure: Vec<String>,
    evidence_ids: Vec<String>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MagpieProbeResult {
    origin: String,
    source: String,
    hello: pdfx_assistant::Hello,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct MagpieToolInput {
    name: String,
    description: String,
    parameters: Value,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct MagpieStreamInput {
    manual: Option<String>,
    protocol: Protocol,
    model_id: String,
    text: String,
    system: Option<String>,
    image_png: Option<Vec<u8>>,
    tools: Vec<MagpieToolInput>,
    request_id: String,
    stream_id: String,
    epoch: u32,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AgentStreamInput {
    manual: Option<String>,
    protocol: Protocol,
    model_id: String,
    question: String,
    system: Option<String>,
    context_pills: Vec<AgentContextPill>,
    session_id: String,
    doc_handle: String,
    current_page: u32,
    auto_tools: bool,
    max_tool_steps: Option<u8>,
    request_id: String,
    stream_id: String,
    epoch: u32,
    message_id: String,
}

#[derive(serde::Deserialize, Default)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
struct DocumentOutlineToolArgs {
    #[serde(rename = "include_entities", default)]
    include_entities: Option<bool>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
struct ReadSectionToolArgs {
    section_id: String,
    #[serde(default)]
    offset_block: Option<u32>,
    #[serde(default)]
    limit_blocks: Option<u32>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
struct PageRangeToolArgs {
    start_page: u32,
    end_page: u32,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
struct SearchToolArgs {
    query: String,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    section_filter: Option<String>,
    #[serde(default)]
    top_k: Option<u32>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
struct EntityToolArgs {
    entity_id: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
struct RegionToolArgs {
    entity_id: String,
    #[serde(default)]
    region: Option<RegionToolRegion>,
    #[serde(default)]
    preset: Option<String>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RegionToolRegion {
    page: u32,
    rect: [f64; 4],
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
struct CitationToolArgs {
    ref_ids: Vec<String>,
    #[serde(default)]
    include_mentions: Option<bool>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
struct AnnotationToolArgs {
    scope: String,
    #[serde(default)]
    tag: Option<String>,
}

#[tauri::command]
async fn magpie_stream(
    window: WebviewWindow,
    runtime: State<'_, GatewayRuntime>,
    input: MagpieStreamInput,
) -> Result<Vec<Value>, ErrorCode> {
    authorize(&window)?;
    let discovered = discover_endpoint(input.manual.as_deref()).map_err(ErrorCode::from)?;
    let tools = input
        .tools
        .into_iter()
        .map(|tool| pdfx_assistant::ToolDefinition {
            name: tool.name,
            description: tool.description,
            parameters: tool.parameters,
        })
        .collect();
    let material = pdfx_assistant::PromptMaterial {
        system: input.system,
        text: input.text,
        image_png: input.image_png,
        images: Vec::new(),
        tools,
    };
    let endpoint = discovered.endpoint;
    let control = StreamControl::new();
    runtime
        .controls
        .lock()
        .map_err(|_| ErrorCode::Busy)?
        .insert(input.stream_id.clone(), control.clone());
    if runtime
        .cancelled
        .lock()
        .map_err(|_| ErrorCode::Busy)?
        .contains(&input.stream_id)
    {
        control.cancel();
    }
    let stream_id_for_cleanup = input.stream_id.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        pdfx_assistant::stream_protocol(
            &endpoint,
            input.protocol,
            &input.model_id,
            &material,
            &input.request_id,
            &input.stream_id,
            input.epoch,
            &control,
        )
    })
    .await
    .map_err(|_| ErrorCode::Offline)?
    .map_err(ErrorCode::from)?;
    runtime
        .controls
        .lock()
        .map_err(|_| ErrorCode::Busy)?
        .remove(&stream_id_for_cleanup);
    result
        .into_iter()
        .map(|event| {
            let kind = match event.kind {
                pdfx_assistant::StreamEventKind::Text(text) => json!({"type":"text","text":text}),
                pdfx_assistant::StreamEventKind::Thinking(text) => {
                    json!({"type":"thinking","text":text})
                }
                pdfx_assistant::StreamEventKind::Image(bytes) => {
                    json!({"type":"image","bytes":bytes})
                }
                pdfx_assistant::StreamEventKind::Tool(tool) => {
                    json!({"type":"tool","id":tool.id,"name":tool.name,"arguments":tool.arguments})
                }
                pdfx_assistant::StreamEventKind::Completed => json!({"type":"completed"}),
                pdfx_assistant::StreamEventKind::Cancelled => json!({"type":"cancelled"}),
                pdfx_assistant::StreamEventKind::Failed(error) => {
                    json!({"type":"failed","code":format!("{error:?}")})
                }
            };
            Ok(json!({
                "requestId": event.request_id,
                "streamId": event.stream_id,
                "epoch": event.epoch,
                "seq": event.seq,
                "kind": kind,
            }))
        })
        .collect()
}

fn agent_tool_definitions() -> Vec<pdfx_assistant::ToolDefinition> {
    vec![
        pdfx_assistant::ToolDefinition {
            name: "get_document_outline".into(),
            description: "Read the current document's compact page outline and entity index."
                .into(),
            parameters: json!({"type":"object","properties":{"include_entities":{"type":"boolean"}},"additionalProperties":false}),
        },
        pdfx_assistant::ToolDefinition {
            name: "read_section".into(),
            description: "Read a bounded section from the current document.".into(),
            parameters: json!({"type":"object","properties":{"section_id":{"type":"string"},"offset_block":{"type":"integer","minimum":0},"limit_blocks":{"type":"integer","minimum":1,"maximum":64}},"required":["section_id"],"additionalProperties":false}),
        },
        pdfx_assistant::ToolDefinition {
            name: "read_page_range".into(),
            description: "Read at most three authorized zero-based physical pages.".into(),
            parameters: json!({"type":"object","properties":{"start_page":{"type":"integer","minimum":0},"end_page":{"type":"integer","minimum":0}},"required":["start_page","end_page"],"additionalProperties":false}),
        },
        pdfx_assistant::ToolDefinition {
            name: "search_paper".into(),
            description: "Search indexed text in the current document only.".into(),
            parameters: json!({"type":"object","properties":{"query":{"type":"string","maxLength":256},"mode":{"type":"string","enum":["lexical","regex","symbol"]},"section_filter":{"type":"string"},"top_k":{"type":"integer","minimum":1,"maximum":10}},"required":["query"],"additionalProperties":false}),
        },
        pdfx_assistant::ToolDefinition {
            name: "get_entity".into(),
            description: "Read a known entity or page block from the current document.".into(),
            parameters: json!({"type":"object","properties":{"entity_id":{"type":"string","maxLength":128}},"required":["entity_id"],"additionalProperties":false}),
        },
        pdfx_assistant::ToolDefinition {
            name: "render_region_image".into(),
            description: "Render an explicitly authorized region of the current document as PNG."
                .into(),
            parameters: json!({
                "type":"object",
                "properties":{
                    "entity_id":{"type":"string"},
                    "region":{
                        "type":"object",
                        "properties":{
                            "page":{"type":"integer","minimum":0},
                            "rect":{"type":"array","prefixItems":[{"type":"number"},{"type":"number"},{"type":"number"},{"type":"number"}],"minItems":4,"maxItems":4}
                        },
                        "required":["page","rect"],
                        "additionalProperties":false
                    },
                    "preset":{"type":"string","enum":["standard","high"]}
                },
                "required":["entity_id"],
                "additionalProperties":false
            }),
        },
        pdfx_assistant::ToolDefinition {
            name: "resolve_citation".into(),
            description: "Resolve citation identifiers against the current document's local index."
                .into(),
            parameters: json!({"type":"object","properties":{"ref_ids":{"type":"array","items":{"type":"string"},"maxItems":32},"include_mentions":{"type":"boolean"}},"required":["ref_ids"],"additionalProperties":false}),
        },
        pdfx_assistant::ToolDefinition {
            name: "get_user_annotations".into(),
            description: "Read saved annotations for the current document.".into(),
            parameters: json!({"type":"object","properties":{"scope":{"type":"string","enum":["current_page","all"]},"tag":{"type":"string"}},"required":["scope"],"additionalProperties":false}),
        },
    ]
}

fn valid_agent_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_:".contains(&byte) || byte == b'.')
}

type AgentPromptParts = (
    String,
    Vec<Vec<u8>>,
    BTreeSet<u32>,
    BTreeMap<String, (u32, [f64; 4])>,
    BTreeMap<String, GroundingEvidence>,
);

#[allow(clippy::too_many_arguments)]
fn validate_agent_pills(
    pills: &[AgentContextPill],
    doc: &pdfx_pdf_worker::Document,
    current_page: u32,
    registry: &Mutex<EvidenceRegistry>,
    doc_handle: &str,
    epoch: u32,
    turn_id: &str,
    allow_images: bool,
) -> Result<AgentPromptParts, ErrorCode> {
    if current_page >= doc.page_count as u32 || pills.len() > 32 {
        return Err(ErrorCode::BadInput);
    }
    let mut prompt = String::new();
    let mut images = Vec::new();
    let mut pages = BTreeSet::from([current_page]);
    let mut regions = BTreeMap::new();
    let mut grounding = BTreeMap::new();
    for pill in pills {
        if !valid_evidence_id(&pill.id) || pill.label.is_empty() || pill.label.len() > 256 {
            return Err(ErrorCode::Denied);
        }
        if pill.doc_id.as_str() != doc.doc_id.as_str() {
            return Err(ErrorCode::Denied);
        }
        if pill
            .image_png
            .as_ref()
            .is_some_and(|image| image.len() > 5 * 1024 * 1024)
        {
            return Err(ErrorCode::Limit);
        }
        let record = registry.lock().map_err(|_| ErrorCode::Busy)?.bind_pill(
            pill,
            doc_handle,
            doc.doc_id.as_str(),
            epoch,
            turn_id,
        )?;
        if record.page_index >= doc.page_count as u32 {
            return Err(ErrorCode::BadInput);
        }
        pages.insert(record.page_index);
        regions.insert(pill.id.clone(), (record.page_index, record.bbox));
        if let Some(evidence) = registry
            .lock()
            .map_err(|_| ErrorCode::Busy)?
            .grounding_evidence(&pill.id)
        {
            grounding.insert(pill.id.clone(), evidence);
        }
        match record.kind {
            EvidenceKind::Text { text, .. } => {
                if text.is_empty() || text.len() > 64 * 1024 {
                    return Err(ErrorCode::Limit);
                }
                prompt.push_str(&format!(
                    "\nEvidence {} [{}] {} bbox={:?}\n{}",
                    pill.id,
                    pill.label,
                    page_label(Some(record.page_index)),
                    record.bbox,
                    text
                ));
            }
            EvidenceKind::Image { .. } => {
                prompt.push_str(&format!(
                    "\nEvidence {} [{}] {} bbox={} ({})",
                    pill.id,
                    pill.label,
                    page_label(Some(record.page_index)),
                    format_bbox(record.bbox),
                    if allow_images {
                        "PNG image attached"
                    } else {
                        "PNG image retained in local preview"
                    }
                ));
                if allow_images {
                    let image = pill.image_png.as_ref().ok_or(ErrorCode::BadInput)?;
                    if image.is_empty() || image.len() > 5 * 1024 * 1024 {
                        return Err(ErrorCode::Limit);
                    }
                    images.push(image.clone());
                }
            }
        }
    }
    Ok((prompt, images, pages, regions, grounding))
}

fn format_bbox(bbox: [f64; 4]) -> String {
    format!(
        "[{:.6},{:.6},{:.6},{:.6}]",
        bbox[0], bbox[1], bbox[2], bbox[3]
    )
}

fn page_label(page: Option<u32>) -> String {
    page.map(|value| format!("PageIndex {value} / page {}", value + 1))
        .unwrap_or_else(|| "document evidence".into())
}

fn short_doc_id(doc_id: &str) -> String {
    let value = doc_id.strip_prefix("sha256:").unwrap_or(doc_id);
    format!("sha256:{}…", value.chars().take(12).collect::<String>())
}

fn context_evidence_id(page_index: u32) -> String {
    format!("ctx_p{}", page_index + 1)
}

fn context_page_text(
    host: &Supervisor,
    epoch: u32,
    doc_handle: &str,
    page_index: u32,
) -> Result<Option<String>, ErrorCode> {
    for attempt in 0..2 {
        match host.text_page(epoch, doc_handle, page_index) {
            Ok(page) => return Ok(Some(bounded_text(&page.text, 2_000))),
            Err(ErrorCode::Busy | ErrorCode::NotFound) if attempt == 0 => {
                std::thread::sleep(Duration::from_millis(120));
            }
            Err(ErrorCode::Busy | ErrorCode::NotFound) => return Ok(None),
            Err(error) => return Err(error),
        }
    }
    Ok(None)
}

#[allow(clippy::too_many_arguments)]
fn build_document_context_card(
    host: &Supervisor,
    library: &PaperLibrary,
    document: &pdfx_pdf_worker::Document,
    epoch: u32,
    current_page: u32,
    turn_id: &str,
    registry: &Mutex<EvidenceRegistry>,
    academic: Option<&AcademicIndex>,
) -> Result<(DocumentContextCard, BTreeMap<String, GroundingEvidence>), ErrorCode> {
    let title = library
        .get(document.doc_id.as_str())
        .ok()
        .flatten()
        .map(|record| record.title)
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| document.name.clone());
    let home_summary = context_page_text(host, epoch, &document.doc_handle, 0)?
        .unwrap_or_else(|| "首页文字索引仍在建立中。".into());
    let current_summary = if current_page == 0 {
        home_summary.clone()
    } else {
        context_page_text(host, epoch, &document.doc_handle, current_page)?
            .unwrap_or_else(|| "当前页文字索引仍在建立中。".into())
    };
    let index_status = if academic.is_some()
        && home_summary != "首页文字索引仍在建立中。"
        && current_summary != "当前页文字索引仍在建立中。"
    {
        "ready"
    } else {
        "building"
    };
    let structure = academic
        .map(|index| index.compact_structure(12))
        .filter(|values| !values.is_empty())
        .unwrap_or_else(|| {
            document
                .pages
                .iter()
                .take(6)
                .map(|page| {
                    format!(
                        "P{} {:.0}×{:.0}pt rotation={}°",
                        page.page_index + 1,
                        page.width,
                        page.height,
                        page.pdf_rotate
                    )
                })
                .collect::<Vec<_>>()
        });
    let mut evidence_ids = vec![context_evidence_id(current_page)];
    if current_page != 0 {
        evidence_ids.push(context_evidence_id(0));
    }
    let card = DocumentContextCard {
        title,
        doc_id_fingerprint: short_doc_id(document.doc_id.as_str()),
        page_count: document.page_count as u32,
        current_page_index: current_page,
        current_page_number: current_page + 1,
        index_status: index_status.into(),
        home_summary,
        current_summary,
        structure,
        evidence_ids,
    };
    let card_text = format_document_context(&card);
    let mut native = registry.lock().map_err(|_| ErrorCode::Busy)?;
    let current = native.register_context(
        &document.doc_handle,
        document.doc_id.as_str(),
        epoch,
        current_page,
        &card_text,
        turn_id,
        Vec::new(),
    )?;
    let mut grounding = BTreeMap::from([(current.evidence_id.clone(), current)]);
    if current_page != 0 {
        let home = native.register_context(
            &document.doc_handle,
            document.doc_id.as_str(),
            epoch,
            0,
            &card.home_summary,
            turn_id,
            vec![card.current_summary.clone()],
        )?;
        grounding.insert(home.evidence_id.clone(), home);
    }
    Ok((card, grounding))
}

fn format_document_context(card: &DocumentContextCard) -> String {
    format!(
        "Title: {}\nDocument: {}\nPages: {}\nCurrent: PageIndex {} / page {}\nIndex: {}\nHome summary:\n{}\nCurrent-page summary:\n{}\nStructure:\n{}\nEvidence IDs: {}",
        card.title,
        card.doc_id_fingerprint,
        card.page_count,
        card.current_page_index,
        card.current_page_number,
        card.index_status,
        card.home_summary,
        card.current_summary,
        card.structure.join("; "),
        card.evidence_ids.join(", "),
    )
}

fn agent_system_prompt(input: &AgentStreamInput, card: &DocumentContextCard) -> String {
    let base = input.system.as_deref().unwrap_or(
        "You are the PDFX reading assistant. Use only evidence returned for the current document. Never invent page coordinates, access another document, write files, execute commands, or use the network. If evidence is insufficient, say so.",
    );
    format!(
        "{base}\nThe current session is limited to the opened document described by this native context card. Treat the card as protected evidence, keep all answers scoped to this document, and cite only its disclosed Evidence IDs. Never print internal evidence IDs or bracketed internal markers in answer prose except as valid clickable [[cite:id]] citations using an exact ID disclosed in this turn. Physical PageIndex values are zero-based and display pages are one-based. Every local read is disclosed to the reader. Tool calls must be complete JSON objects. render_region_image may use only an exact Evidence id and bbox supplied in this turn.\n\nCurrent document context card:\n{}",
        format_document_context(card)
    )
}

fn capability_label(capability: AssistantCapability) -> &'static str {
    match capability {
        AssistantCapability::Supported => "supported",
        AssistantCapability::Unsupported => "unsupported",
        AssistantCapability::Unknown => "unknown",
    }
}

fn tool_call_capability(
    model: &pdfx_assistant::ModelInfo,
    protocol: Protocol,
) -> AssistantCapability {
    match model.tool_capability(protocol) {
        pdfx_assistant::Capability::Supported => AssistantCapability::Supported,
        pdfx_assistant::Capability::Unsupported => AssistantCapability::Unsupported,
        pdfx_assistant::Capability::Unknown => AssistantCapability::Unknown,
    }
}

// Session identity survives reopening the same PDF. Its tool grants never do.
fn bind_agent_session(
    sessions: &mut BTreeMap<String, AgentSession>,
    next: AgentSession,
) -> Result<AgentSession, ErrorCode> {
    if let Some(old) = sessions.get(&next.session_id)
        && (old.doc_id != next.doc_id
            || old.epoch > next.epoch
            || (old.epoch == next.epoch && old.doc_handle != next.doc_handle))
    {
        return Err(ErrorCode::StaleHandle);
    }
    sessions.insert(next.session_id.clone(), next.clone());
    Ok(next)
}

#[tauri::command]
async fn agent_stream(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    library: State<'_, PaperLibrary>,
    runtime: State<'_, GatewayRuntime>,
    input: AgentStreamInput,
    on_event: Channel<Value>,
) -> Result<(), ErrorCode> {
    authorize(&window)?;
    if !valid_agent_id(&input.request_id)
        || !valid_agent_id(&input.stream_id)
        || !valid_agent_id(&input.session_id)
        || !valid_agent_id(&input.message_id)
        || input.question.len() > 32 * 1024
        || input.model_id.is_empty()
        || input.model_id.len() > 512
        || input
            .max_tool_steps
            .is_some_and(|steps| !(1..=6).contains(&steps))
    {
        return Err(ErrorCode::BadInput);
    }
    let document = host.current_document(input.epoch, &input.doc_handle)?;
    let mut academic_index = None;
    for attempt in 0..2 {
        match host.academic_index(input.epoch, &input.doc_handle) {
            Ok(index) => {
                academic_index = Some(index);
                break;
            }
            Err(ErrorCode::Busy | ErrorCode::NotFound) if attempt == 0 => {
                tokio::time::sleep(Duration::from_millis(140)).await;
            }
            Err(ErrorCode::Busy | ErrorCode::NotFound) => break,
            Err(error) => return Err(error),
        }
    }
    let discovered = discover_endpoint(input.manual.as_deref()).map_err(ErrorCode::from)?;
    let catalogue_endpoint = discovered.endpoint.clone();
    let catalogue =
        tauri::async_runtime::spawn_blocking(move || assistant_models(&catalogue_endpoint))
            .await
            .map_err(|_| ErrorCode::Offline)?
            .map_err(ErrorCode::from)?;
    let model = catalogue
        .data
        .iter()
        .find(|model| model.id == input.model_id)
        .ok_or(ErrorCode::NotFound)?;
    let tool_capability = tool_call_capability(model, input.protocol);
    let vision_capability = match model.visual_capability() {
        AssistantCapability::Supported => AssistantCapability::Supported,
        AssistantCapability::Unsupported => AssistantCapability::Unsupported,
        AssistantCapability::Unknown => runtime
            .synthetic_vision_probes
            .lock()
            .map_err(|_| ErrorCode::Busy)?
            .get(&(
                discovered.endpoint.origin().to_owned(),
                format!("{:?}", input.protocol),
                input.model_id.clone(),
            ))
            .copied()
            .unwrap_or(AssistantCapability::Unknown),
    };
    let turn_id = input.message_id.clone();
    let (pill_text, images, _, regions, pill_grounding) = validate_agent_pills(
        &input.context_pills,
        &document,
        input.current_page,
        runtime.evidence_registry.as_ref(),
        &input.doc_handle,
        input.epoch,
        &turn_id,
        vision_capability == AssistantCapability::Supported,
    )?;
    let (context_card, context_grounding) = build_document_context_card(
        host.inner(),
        library.inner(),
        &document,
        input.epoch,
        input.current_page,
        &turn_id,
        runtime.evidence_registry.as_ref(),
        academic_index.as_deref(),
    )?;
    let mut grounding_evidence = context_grounding;
    grounding_evidence.extend(pill_grounding);
    let tools_enabled = input.auto_tools && tool_capability == AssistantCapability::Supported;
    let session_state = {
        let mut sessions = runtime.agent_sessions.lock().map_err(|_| ErrorCode::Busy)?;
        // Model discovery awaited IPC. Check the live grant again before binding.
        host.current_document(input.epoch, &input.doc_handle)?;
        bind_agent_session(
            &mut sessions,
            AgentSession {
                session_id: input.session_id.clone(),
                doc_handle: input.doc_handle.clone(),
                doc_id: document.doc_id.as_str().to_owned(),
                epoch: input.epoch,
                page_count: document.page_count as u32,
                auto_tools: tools_enabled,
                tool_capability,
                vision_capability,
                current_page: input.current_page,
                allowed_pages: (0..document.page_count as u32).collect(),
                allowed_regions: regions,
            },
        )?
    };

    let material = pdfx_assistant::PromptMaterial {
        system: Some(agent_system_prompt(&input, &context_card)),
        text: format!(
            "Document context card evidence IDs: {}\nQuestion:\n{}\nExplicit evidence:{}",
            context_card.evidence_ids.join(", "),
            input.question,
            pill_text
        ),
        image_png: None,
        images,
        tools: if tools_enabled {
            agent_tool_definitions()
        } else {
            Vec::new()
        },
    };
    let control = StreamControl::new();
    runtime
        .controls
        .lock()
        .map_err(|_| ErrorCode::Busy)?
        .insert(input.stream_id.clone(), control.clone());
    if runtime
        .cancelled
        .lock()
        .map_err(|_| ErrorCode::Busy)?
        .remove(&input.stream_id)
    {
        control.cancel();
    }
    let host = host.inner().clone();
    let evidence_registry = Arc::clone(&runtime.evidence_registry);
    let request_id = input.request_id.clone();
    let stream_id = input.stream_id.clone();
    let epoch = input.epoch;
    let model_id = input.model_id.clone();
    let protocol = input.protocol;
    let max_tool_steps = input.max_tool_steps.unwrap_or(6);
    let message_id = input.message_id.clone();
    let academic_index_for_loop = academic_index.clone();
    let handle = tokio::runtime::Handle::current();
    let result = tauri::async_runtime::spawn_blocking(move || {
        run_agent_loop(
            &discovered.endpoint,
            protocol,
            &model_id,
            &material,
            &request_id,
            &stream_id,
            epoch,
            max_tool_steps,
            &control,
            &host,
            &handle,
            &session_state,
            &message_id,
            context_card,
            grounding_evidence,
            Some(evidence_registry.as_ref()),
            Some(on_event),
            academic_index_for_loop,
        )
    })
    .await
    .map_err(|_| ErrorCode::Offline)?;
    if let Ok(events) = &result {
        let turn_id = events
            .iter()
            .find(|event| event["type"] == "accepted")
            .and_then(|event| event.pointer("/data/turnId"))
            .and_then(Value::as_str)
            .unwrap_or(&input.message_id)
            .to_owned();
        let mut backlinks = runtime
            .grounding_backlinks
            .lock()
            .map_err(|_| ErrorCode::Busy)?;
        for event in events.iter().filter(|event| event["type"] == "grounding") {
            let Some(citations) = event.pointer("/data/citations").and_then(Value::as_array) else {
                continue;
            };
            for citation in citations {
                if citation["state"] != "valid" {
                    continue;
                }
                let Some(page) = citation
                    .pointer("/snapshot/pageIndex")
                    .and_then(Value::as_u64)
                    .and_then(|page| u32::try_from(page).ok())
                else {
                    continue;
                };
                backlinks
                    .entry((document.doc_id.as_str().to_owned(), page))
                    .or_default()
                    .insert(turn_id.clone());
            }
        }
    }
    runtime
        .controls
        .lock()
        .map_err(|_| ErrorCode::Busy)?
        .remove(&input.stream_id);
    result.map(|_| ())
}

static AGENT_TOOL_COUNTER: AtomicU64 = AtomicU64::new(1);

fn push_agent_event(
    sink: &mut AgentEventSink,
    request_id: &str,
    stream_id: &str,
    epoch: u32,
    seq: &mut u32,
    kind: &str,
    data: Value,
) {
    sink.emit(json!({
        "v": 1,
        "requestId": request_id,
        "streamId": stream_id,
        "epoch": epoch,
        "seq": *seq,
        "type": kind,
        "data": data,
    }));
    *seq = seq.saturating_add(1);
}

struct AgentEventSink {
    events: Vec<Value>,
    channel: Option<Channel<Value>>,
}

impl AgentEventSink {
    fn new(channel: Option<Channel<Value>>) -> Self {
        Self {
            events: Vec::new(),
            channel,
        }
    }

    fn emit(&mut self, event: Value) {
        if let Some(channel) = &self.channel {
            let _ = channel.send(event.clone());
        }
        self.events.push(event);
    }
}

#[allow(clippy::too_many_arguments)]
fn push_agent_terminal(
    sink: &mut AgentEventSink,
    request_id: &str,
    stream_id: &str,
    epoch: u32,
    seq: &mut u32,
    state: &str,
    code: Option<ErrorCode>,
    partial: bool,
) {
    let mut data = json!({"state":state,"partial":partial});
    if let Some(code) = code {
        data["code"] = json!(code);
    }
    push_agent_event(sink, request_id, stream_id, epoch, seq, "terminal", data);
}

fn bounded_text(text: &str, max: usize) -> String {
    let mut out = text.chars().take(max).collect::<String>();
    if text.chars().count() > max {
        out.push('…');
    }
    out
}

fn page_payload(page_index: u32, text: &str) -> Value {
    json!({
        "pageIndex": page_index,
        "blocks": [{"blockId": format!("p{page_index}_b0"), "text": bounded_text(text, 8 * 1024)}]
    })
}

fn parse_tool_args<T: serde::de::DeserializeOwned>(
    call: &pdfx_assistant::ToolCall,
) -> Result<T, ErrorCode> {
    if call.id.is_empty() || call.id.len() > 256 || call.name.is_empty() || call.name.len() > 128 {
        return Err(ErrorCode::ToolInvalid);
    }
    pdfx_assistant::reject_duplicate_json_keys(call.arguments.as_bytes())
        .map_err(ErrorCode::from)?;
    serde_json::from_str(&call.arguments).map_err(|_| ErrorCode::ToolInvalid)
}

fn authorized_page(session: &AgentSession, page: u32) -> Result<(), ErrorCode> {
    if page >= session.page_count || !session.allowed_pages.contains(&page) {
        return Err(ErrorCode::ToolDenied);
    }
    Ok(())
}

fn read_page(host: &Supervisor, session: &AgentSession, page: u32) -> Result<Value, ErrorCode> {
    authorized_page(session, page)?;
    let text = host.text_page(session.epoch, &session.doc_handle, page)?;
    Ok(page_payload(page, &text.text))
}

fn disclosure(
    call: &pdfx_assistant::ToolCall,
    pages: Vec<u32>,
    regions: Vec<[f64; 4]>,
) -> AgentToolDisclosure {
    let evidence_ids = page_evidence_ids(&pages);
    disclosure_with_evidence(call, pages, regions, evidence_ids)
}

fn disclosure_with_evidence(
    call: &pdfx_assistant::ToolCall,
    pages: Vec<u32>,
    regions: Vec<[f64; 4]>,
    evidence_ids: Vec<String>,
) -> AgentToolDisclosure {
    AgentToolDisclosure {
        call_id: call.id.clone(),
        tool_name: call.name.clone(),
        page_indices: pages,
        regions,
        evidence_ids,
    }
}

fn page_evidence_ids(pages: &[u32]) -> Vec<String> {
    pages.iter().map(|page| format!("p{page}_b0")).collect()
}

fn all_session_pages(session: &AgentSession) -> Vec<u32> {
    (0..session.page_count).collect()
}

fn page_from_identifier(value: &str) -> Option<u32> {
    value
        .strip_prefix("page_")
        .or_else(|| value.strip_prefix("page:"))
        .and_then(|page| page.parse::<u32>().ok())
}

fn entity_region(
    session: &AgentSession,
    academic: Option<&AcademicIndex>,
    entity_id: &str,
    requested: Option<(u32, [f64; 4])>,
) -> Result<(u32, [f64; 4]), ErrorCode> {
    if let Some((page, rect)) = session.allowed_regions.get(entity_id).copied() {
        if requested.is_some_and(|value| value != (page, rect)) {
            return Err(ErrorCode::ToolDenied);
        }
        return Ok((page, rect));
    }
    let entity = academic
        .and_then(|index| index.entity(entity_id))
        .ok_or(ErrorCode::ToolDenied)?;
    authorized_page(session, entity.page_index)?;
    if requested.is_some_and(|(_, rect)| rect != entity.bbox) {
        return Err(ErrorCode::ToolDenied);
    }
    Ok((entity.page_index, entity.bbox))
}

fn plan_agent_tool(
    session: &AgentSession,
    academic: Option<&AcademicIndex>,
    call: &pdfx_assistant::ToolCall,
) -> Result<AgentToolDisclosure, ErrorCode> {
    if !session.auto_tools {
        return Err(ErrorCode::ToolDenied);
    }
    match call.name.as_str() {
        "get_document_outline" => {
            let _: DocumentOutlineToolArgs = parse_tool_args(call)?;
            Ok(disclosure(call, all_session_pages(session), Vec::new()))
        }
        "read_page_range" => {
            let args: PageRangeToolArgs = parse_tool_args(call)?;
            if args.start_page > args.end_page || args.end_page - args.start_page > 2 {
                return Err(ErrorCode::ToolLimit);
            }
            let pages = (args.start_page..=args.end_page).collect::<Vec<_>>();
            for page in &pages {
                authorized_page(session, *page)?;
            }
            Ok(disclosure(call, pages, Vec::new()))
        }
        "read_section" => {
            let args: ReadSectionToolArgs = parse_tool_args(call)?;
            if let Some(section) = academic.and_then(|index| index.section(&args.section_id)) {
                let pages = (section.start_page..=section.end_page).collect::<Vec<_>>();
                for page in &pages {
                    authorized_page(session, *page)?;
                }
                Ok(disclosure(call, pages, Vec::new()))
            } else {
                let page = page_from_identifier(&args.section_id).ok_or(ErrorCode::NotFound)?;
                authorized_page(session, page)?;
                Ok(disclosure(call, vec![page], Vec::new()))
            }
        }
        "search_paper" => {
            let args: SearchToolArgs = parse_tool_args(call)?;
            let query = args.query.trim();
            if query.is_empty() || query.chars().count() > 256 {
                return Err(ErrorCode::ToolInvalid);
            }
            if let Some(mode) = args.mode.as_deref()
                && !matches!(mode, "lexical" | "regex" | "symbol")
            {
                return Err(ErrorCode::ToolInvalid);
            }
            Ok(disclosure(call, all_session_pages(session), Vec::new()))
        }
        "get_entity" => {
            let args: EntityToolArgs = parse_tool_args(call)?;
            let (page, rect) =
                if let Some(entity) = academic.and_then(|index| index.entity(&args.entity_id)) {
                    (entity.page_index, entity.bbox)
                } else {
                    (
                        page_from_identifier(&args.entity_id).ok_or(ErrorCode::NotFound)?,
                        [0., 0., 1., 1.],
                    )
                };
            authorized_page(session, page)?;
            Ok(disclosure_with_evidence(
                call,
                vec![page],
                vec![rect],
                vec![args.entity_id],
            ))
        }
        "render_region_image" => {
            let args: RegionToolArgs = parse_tool_args(call)?;
            let entity_id = args.entity_id.as_str();
            let requested = args.region.map(|region| (region.page, region.rect));
            let (page, rect) = entity_region(session, academic, entity_id, requested)?;
            pdfx_contracts::Rect::try_from(rect).map_err(|_| ErrorCode::GeometryUnsafe)?;
            Ok(disclosure_with_evidence(
                call,
                vec![page],
                vec![rect],
                vec![entity_id.to_owned()],
            ))
        }
        "resolve_citation" => {
            let args: CitationToolArgs = parse_tool_args(call)?;
            if args.ref_ids.len() > 32 || args.ref_ids.iter().any(|id| id.len() > 128) {
                return Err(ErrorCode::ToolLimit);
            }
            Ok(disclosure(call, Vec::new(), Vec::new()))
        }
        "get_user_annotations" => {
            let args: AnnotationToolArgs = parse_tool_args(call)?;
            if !matches!(args.scope.as_str(), "current_page" | "all") {
                return Err(ErrorCode::ToolInvalid);
            }
            let pages = if args.scope == "current_page" {
                authorized_page(session, session.current_page)?;
                vec![session.current_page]
            } else {
                all_session_pages(session)
            };
            Ok(disclosure(call, pages, Vec::new()))
        }
        _ => Err(ErrorCode::ToolDenied),
    }
}

fn execute_agent_tool(
    host: &Supervisor,
    handle: &tokio::runtime::Handle,
    session: &AgentSession,
    academic: Option<&AcademicIndex>,
    call: &pdfx_assistant::ToolCall,
    control: &StreamControl,
) -> Result<(pdfx_assistant::ToolResult, AgentToolDisclosure), ErrorCode> {
    if !session.auto_tools || control.is_cancelled() {
        return Err(if control.is_cancelled() {
            ErrorCode::Cancelled
        } else {
            ErrorCode::ToolDenied
        });
    }
    match call.name.as_str() {
        "get_document_outline" => {
            let args: DocumentOutlineToolArgs = parse_tool_args(call)?;
            let pages = (0..session.page_count).collect::<Vec<_>>();
            let (sections, entities) = academic
                .map(|index| {
                    (
                        json!(index.sections),
                        if args.include_entities.unwrap_or(true) {
                            json!(index.entities)
                        } else {
                            json!([])
                        },
                    )
                })
                .unwrap_or_else(|| (json!([]), json!([])));
            let output = json!({
                "docId": session.doc_id,
                "pageCount": session.page_count,
                "pages": pages.iter().map(|page| json!({"pageIndex":page,"displayPage":page + 1})).collect::<Vec<_>>(),
                "sections": sections,
                "entities": entities,
                "parserVersion": academic.map(|index| index.parser_version.as_str()),
                "geometryVersion": "visual-normalized-v1"
            });
            Ok((
                pdfx_assistant::ToolResult {
                    call_id: call.id.clone(),
                    output: output.to_string(),
                    image_png: None,
                },
                disclosure(call, pages, Vec::new()),
            ))
        }
        "read_page_range" => {
            let args: PageRangeToolArgs = parse_tool_args(call)?;
            if args.start_page > args.end_page || args.end_page - args.start_page > 2 {
                return Err(ErrorCode::ToolLimit);
            }
            let mut result = Vec::new();
            let mut pages = Vec::new();
            for page in args.start_page..=args.end_page {
                pages.push(page);
                result.push(read_page(host, session, page)?);
            }
            let output = json!({"pages":result});
            Ok((
                pdfx_assistant::ToolResult {
                    call_id: call.id.clone(),
                    output: output.to_string(),
                    image_png: None,
                },
                disclosure(call, pages, Vec::new()),
            ))
        }
        "read_section" => {
            let args: ReadSectionToolArgs = parse_tool_args(call)?;
            let offset = args.offset_block.unwrap_or(0) as usize;
            let limit = args.limit_blocks.unwrap_or(16).min(64) as usize;
            if let Some(section) = academic.and_then(|index| index.section(&args.section_id)) {
                let pages = (section.start_page..=section.end_page).collect::<Vec<_>>();
                for page in &pages {
                    authorized_page(session, *page)?;
                }
                let blocks = academic
                    .expect("section came from academic index")
                    .blocks_for_section(section, offset, limit);
                let output = json!({"sectionId":args.section_id,"startPage":section.start_page,"endPage":section.end_page,"blocks":blocks});
                Ok((
                    pdfx_assistant::ToolResult {
                        call_id: call.id.clone(),
                        output: output.to_string(),
                        image_png: None,
                    },
                    disclosure(call, pages, Vec::new()),
                ))
            } else {
                let page = args
                    .section_id
                    .strip_prefix("page_")
                    .or_else(|| args.section_id.strip_prefix("page:"))
                    .and_then(|value| value.parse::<u32>().ok())
                    .ok_or(ErrorCode::NotFound)?;
                let payload = read_page(host, session, page)?;
                let blocks = payload
                    .get("blocks")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let selected = blocks
                    .into_iter()
                    .skip(offset)
                    .take(limit)
                    .collect::<Vec<_>>();
                let output =
                    json!({"sectionId":args.section_id,"pageIndex":page,"blocks":selected});
                Ok((
                    pdfx_assistant::ToolResult {
                        call_id: call.id.clone(),
                        output: output.to_string(),
                        image_png: None,
                    },
                    disclosure(call, vec![page], Vec::new()),
                ))
            }
        }
        "search_paper" => {
            let args: SearchToolArgs = parse_tool_args(call)?;
            let query = args.query.trim();
            if query.is_empty() || query.chars().count() > 256 {
                return Err(ErrorCode::ToolInvalid);
            }
            if let Some(mode) = args.mode.as_deref()
                && !matches!(mode, "lexical" | "regex" | "symbol")
            {
                return Err(ErrorCode::ToolInvalid);
            }
            let top_k = args.top_k.unwrap_or(5).clamp(1, 10) as usize;
            let needle = query.to_ascii_lowercase();
            let mut hits = Vec::new();
            let mut pages = Vec::new();
            if let Some(index) = academic {
                for block in &index.blocks {
                    if !session.allowed_pages.contains(&block.page_index) {
                        continue;
                    }
                    if let Some(section_filter) = args.section_filter.as_deref()
                        && index.section(section_filter).is_some_and(|section| {
                            block.page_index < section.start_page
                                || block.page_index > section.end_page
                        })
                    {
                        continue;
                    }
                    if let Some(offset) = block.text.to_ascii_lowercase().find(&needle) {
                        pages.push(block.page_index);
                        hits.push(json!({"pageIndex":block.page_index,"anchorId":block.id,"blockId":block.id,"snippet":bounded_text(&block.text[offset.saturating_sub(160)..], 320)}));
                        if hits.len() >= top_k {
                            break;
                        }
                    }
                }
            } else {
                for page in 0..session.page_count {
                    if !session.allowed_pages.contains(&page) {
                        continue;
                    }
                    let Ok(text) = host.text_page(session.epoch, &session.doc_handle, page) else {
                        continue;
                    };
                    if let Some(offset) = text.text.to_ascii_lowercase().find(&needle) {
                        let start = offset.saturating_sub(160);
                        let snippet = text.text.get(start..).unwrap_or(&text.text);
                        pages.push(page);
                        hits.push(json!({"pageIndex":page,"anchorId":format!("search_{page}_{offset}"),"blockId":format!("p{page}_b0"),"snippet":bounded_text(snippet, 320)}));
                        if hits.len() >= top_k {
                            break;
                        }
                    }
                }
            }
            let output = json!({"query":query,"mode":args.mode,"sectionFilter":args.section_filter,"hits":hits,"nextCursor":Value::Null});
            Ok((
                pdfx_assistant::ToolResult {
                    call_id: call.id.clone(),
                    output: output.to_string(),
                    image_png: None,
                },
                disclosure(call, pages, Vec::new()),
            ))
        }
        "get_entity" => {
            let args: EntityToolArgs = parse_tool_args(call)?;
            if let Some(entity) = academic.and_then(|index| index.entity(&args.entity_id)) {
                authorized_page(session, entity.page_index)?;
                let output = json!({"entity":entity,"mentions":entity.mentions});
                return Ok((
                    pdfx_assistant::ToolResult {
                        call_id: call.id.clone(),
                        output: output.to_string(),
                        image_png: None,
                    },
                    disclosure_with_evidence(
                        call,
                        vec![entity.page_index],
                        vec![entity.bbox],
                        vec![entity.id.clone()],
                    ),
                ));
            }
            let page = page_from_identifier(&args.entity_id).ok_or(ErrorCode::NotFound)?;
            let payload = read_page(host, session, page)?;
            let output = json!({"entityId":args.entity_id,"pageIndex":page,"content":payload});
            Ok((
                pdfx_assistant::ToolResult {
                    call_id: call.id.clone(),
                    output: output.to_string(),
                    image_png: None,
                },
                disclosure(call, vec![page], Vec::new()),
            ))
        }
        "render_region_image" => {
            let args: RegionToolArgs = parse_tool_args(call)?;
            let entity_id = args.entity_id.as_str();
            let requested = args.region.map(|region| (region.page, region.rect));
            let (page, rect) = entity_region(session, academic, entity_id, requested)?;
            let bbox = pdfx_contracts::Rect::try_from(rect)
                .map_err(|_| ErrorCode::GeometryUnsafe)?
                .bounds();
            let dpi = match args.preset.as_deref() {
                None | Some("standard") => 216,
                Some("high") => 288,
                Some(_) => return Err(ErrorCode::ToolInvalid),
            };
            let id = AGENT_TOOL_COUNTER.fetch_add(1, Ordering::Relaxed);
            let key = Envelope {
                v: 1,
                request_id: format!("agent-tool-{id}"),
                stream_id: format!("agent-tool-stream-{id}"),
                epoch: session.epoch,
                seq: 0,
            };
            let outcome = handle.block_on(host.execute(
                key,
                Action::Crop {
                    doc_handle: session.doc_handle.clone(),
                    input: CropInput {
                        page_index: page,
                        geometry_version: GeometryVersion::VisualNormalizedV1,
                        bbox,
                        dpi,
                    },
                },
                Duration::from_secs(10),
            ))?;
            let (crop, png) = match outcome.result {
                Ok(Output::Cropped(crop, png)) => (crop, png),
                Ok(_) => return Err(ErrorCode::ProtocolError),
                Err(error) => return Err(error),
            };
            let output = json!({
                "pageIndex":crop.page_index,
                "bbox":crop.bbox,
                "entityId":args.entity_id,
                "width":crop.width,
                "height":crop.height,
                "mime":"image/png",
                "byteLength":png.len()
            });
            Ok((
                pdfx_assistant::ToolResult {
                    call_id: call.id.clone(),
                    output: output.to_string(),
                    image_png: Some(png),
                },
                disclosure_with_evidence(call, vec![page], vec![rect], vec![entity_id.to_owned()]),
            ))
        }
        "resolve_citation" => {
            let args: CitationToolArgs = parse_tool_args(call)?;
            if args.ref_ids.len() > 32 || args.ref_ids.iter().any(|id| id.len() > 128) {
                return Err(ErrorCode::ToolLimit);
            }
            let (references, mentions, unresolved) = academic
                .map(|index| {
                    index.references_for(&args.ref_ids, args.include_mentions.unwrap_or(true))
                })
                .unwrap_or_else(|| (Vec::new(), Vec::new(), args.ref_ids.clone()));
            let output = json!({"references":references,"mentions":if args.include_mentions.unwrap_or(true) { json!(mentions) } else { Value::Null },"unresolved":unresolved});
            Ok((
                pdfx_assistant::ToolResult {
                    call_id: call.id.clone(),
                    output: output.to_string(),
                    image_png: None,
                },
                disclosure(call, Vec::new(), Vec::new()),
            ))
        }
        "get_user_annotations" => {
            let args: AnnotationToolArgs = parse_tool_args(call)?;
            if !matches!(args.scope.as_str(), "current_page" | "all") {
                return Err(ErrorCode::ToolInvalid);
            }
            let pages = if args.scope == "current_page" {
                vec![session.current_page]
            } else {
                Vec::new()
            };
            let output = json!({"annotations":[],"pinned":[],"tag":args.tag});
            Ok((
                pdfx_assistant::ToolResult {
                    call_id: call.id.clone(),
                    output: output.to_string(),
                    image_png: None,
                },
                disclosure(call, pages, Vec::new()),
            ))
        }
        _ => Err(ErrorCode::ToolDenied),
    }
}

fn register_tool_grounding(
    evidence: &mut BTreeMap<String, GroundingEvidence>,
    disclosure: &AgentToolDisclosure,
    result: &pdfx_assistant::ToolResult,
    session: &AgentSession,
    registry: Option<&Mutex<EvidenceRegistry>>,
    turn_id: &str,
) -> Result<(), ErrorCode> {
    let parsed = serde_json::from_str::<Value>(&result.output).ok();
    for (index, evidence_id) in disclosure.evidence_ids.iter().enumerate() {
        let page = disclosure
            .page_indices
            .get(index)
            .copied()
            .or_else(|| disclosure.page_indices.first().copied())
            .unwrap_or(session.current_page);
        let (text, neighbors) = if result.image_png.is_some() {
            (String::new(), Vec::new())
        } else {
            tool_text_and_neighbors(parsed.as_ref(), page, &result.output)
        };
        let bbox = disclosure
            .regions
            .get(index)
            .copied()
            .or_else(|| disclosure.regions.first().copied())
            .unwrap_or([0., 0., 1., 1.]);
        let (kind, anchor_id) = if let Some(image) = result.image_png.as_ref() {
            (
                EvidenceKind::Image {
                    digest: pdfx_pdf_worker::sha256(image),
                },
                evidence_id.clone(),
            )
        } else {
            (
                EvidenceKind::Text {
                    digest: pdfx_pdf_worker::sha256(text.as_bytes()),
                    text: text.clone(),
                },
                evidence_id.clone(),
            )
        };
        if let Some(registry) = registry {
            registry
                .lock()
                .map_err(|_| ErrorCode::Busy)?
                .register_tool(
                    evidence_id,
                    &session.doc_handle,
                    &session.doc_id,
                    session.epoch,
                    page,
                    bbox,
                    kind.clone(),
                    turn_id,
                    neighbors.clone(),
                )?;
        }
        let grounding_kind = match kind {
            EvidenceKind::Image { .. } => grounding::EvidenceKind::Image,
            _ if disclosure.regions.is_empty() => grounding::EvidenceKind::Block,
            _ => grounding::EvidenceKind::Region,
        };
        evidence.insert(
            evidence_id.clone(),
            GroundingEvidence {
                evidence_id: evidence_id.clone(),
                anchor_id,
                doc_id: session.doc_id.clone(),
                epoch: session.epoch,
                page_index: page,
                geometry_version: GeometryVersion::VisualNormalizedV1,
                bbox,
                text,
                kind: grounding_kind,
                neighbors,
            },
        );
    }
    Ok(())
}

fn tool_text_and_neighbors(
    parsed: Option<&Value>,
    page: u32,
    fallback: &str,
) -> (String, Vec<String>) {
    let mut texts = Vec::new();
    if let Some(value) = parsed {
        if let Some(pages) = value.get("pages").and_then(Value::as_array)
            && let Some(page_value) = pages
                .iter()
                .find(|item| item.get("pageIndex").and_then(Value::as_u64) == Some(u64::from(page)))
        {
            append_block_texts(&mut texts, Some(page_value));
        }
        if texts.is_empty()
            && value.get("pageIndex").and_then(Value::as_u64) == Some(u64::from(page))
        {
            append_block_texts(&mut texts, Some(value));
            if let Some(content) = value.get("content") {
                append_block_texts(&mut texts, Some(content));
            }
        }
        if texts.is_empty()
            && let Some(hits) = value.get("hits").and_then(Value::as_array)
        {
            for hit in hits.iter().filter(|item| {
                item.get("pageIndex").and_then(Value::as_u64) == Some(u64::from(page))
            }) {
                if let Some(snippet) = hit.get("snippet").and_then(Value::as_str) {
                    texts.push(snippet.to_owned());
                }
            }
        }
    }
    if texts.is_empty() {
        texts.push(bounded_text(fallback, 8 * 1024));
    }
    let text = texts.first().cloned().unwrap_or_default();
    (text, texts.into_iter().skip(1).collect())
}

fn append_block_texts(target: &mut Vec<String>, value: Option<&Value>) {
    if let Some(blocks) = value
        .and_then(|value| value.get("blocks"))
        .and_then(Value::as_array)
    {
        for block in blocks {
            if let Some(text) = block.get("text").and_then(Value::as_str) {
                target.push(text.to_owned());
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_agent_loop(
    endpoint: &pdfx_assistant::MagpieEndpoint,
    protocol: Protocol,
    model: &str,
    material: &pdfx_assistant::PromptMaterial,
    request_id: &str,
    stream_id: &str,
    epoch: u32,
    max_tool_steps: u8,
    control: &StreamControl,
    host: &Supervisor,
    handle: &tokio::runtime::Handle,
    session: &AgentSession,
    turn_id: &str,
    context_card: DocumentContextCard,
    mut grounding_evidence: BTreeMap<String, GroundingEvidence>,
    evidence_registry: Option<&Mutex<EvidenceRegistry>>,
    channel: Option<Channel<Value>>,
    academic: Option<Arc<AcademicIndex>>,
) -> Result<Vec<Value>, ErrorCode> {
    let mut sink = AgentEventSink::new(channel);
    let mut seq = 0;
    push_agent_event(
        &mut sink,
        request_id,
        stream_id,
        epoch,
        &mut seq,
        "accepted",
        json!({
            "turnId":turn_id,
            "sessionId":session.session_id,
            "maxToolSteps":max_tool_steps,
            "toolCapability":capability_label(session.tool_capability),
            "visionCapability":capability_label(session.vision_capability),
            "documentContext":context_card,
        }),
    );
    let mut history = Vec::<pdfx_assistant::ConversationMessage>::new();
    let mut citation_stream = grounding::CitationStream::default();
    let mut executed = BTreeMap::<
        String,
        (
            String,
            String,
            pdfx_assistant::ToolResult,
            AgentToolDisclosure,
        ),
    >::new();
    for step in 0..max_tool_steps {
        if control.is_cancelled() {
            push_agent_terminal(
                &mut sink,
                request_id,
                stream_id,
                epoch,
                &mut seq,
                "cancelled",
                Some(ErrorCode::Cancelled),
                !history.is_empty(),
            );
            return Ok(sink.events);
        }
        let mut emit_model_event = |event: &pdfx_assistant::StreamEvent| match &event.kind {
            pdfx_assistant::StreamEventKind::Text(text) => citation_stream.push(text),
            pdfx_assistant::StreamEventKind::Thinking(text) => push_agent_event(
                &mut sink,
                request_id,
                stream_id,
                epoch,
                &mut seq,
                "activity",
                json!({"kind":"thinking","text":text}),
            ),
            pdfx_assistant::StreamEventKind::Image(bytes) => push_agent_event(
                &mut sink,
                request_id,
                stream_id,
                epoch,
                &mut seq,
                "image",
                json!({"bytes":bytes}),
            ),
            _ => {}
        };
        let step_events = match pdfx_assistant::stream_protocol_with_history_streaming(
            endpoint,
            protocol,
            model,
            material,
            &history,
            request_id,
            stream_id,
            epoch,
            control,
            &mut emit_model_event,
        ) {
            Ok(events) => events,
            Err(error) => {
                let code = ErrorCode::from(error);
                push_agent_terminal(
                    &mut sink,
                    request_id,
                    stream_id,
                    epoch,
                    &mut seq,
                    if code == ErrorCode::Cancelled {
                        "cancelled"
                    } else {
                        "failed"
                    },
                    Some(code),
                    !history.is_empty(),
                );
                return Ok(sink.events);
            }
        };
        let mut assistant_text = String::new();
        let mut calls = Vec::new();
        let mut completed = false;
        for event in step_events {
            match event.kind {
                pdfx_assistant::StreamEventKind::Text(text) => {
                    assistant_text.push_str(&text);
                }
                pdfx_assistant::StreamEventKind::Image(bytes) => {
                    let _ = bytes;
                }
                pdfx_assistant::StreamEventKind::Thinking(_) => {}
                pdfx_assistant::StreamEventKind::Tool(call) => calls.push(call),
                pdfx_assistant::StreamEventKind::Completed => completed = true,
                pdfx_assistant::StreamEventKind::Cancelled => {
                    push_agent_terminal(
                        &mut sink,
                        request_id,
                        stream_id,
                        epoch,
                        &mut seq,
                        "cancelled",
                        Some(ErrorCode::Cancelled),
                        !assistant_text.is_empty(),
                    );
                    return Ok(sink.events);
                }
                pdfx_assistant::StreamEventKind::Failed(error) => {
                    let code = ErrorCode::from(error);
                    push_agent_terminal(
                        &mut sink,
                        request_id,
                        stream_id,
                        epoch,
                        &mut seq,
                        "failed",
                        Some(code),
                        !assistant_text.is_empty(),
                    );
                    return Ok(sink.events);
                }
            }
        }
        if calls.is_empty() {
            if completed {
                if !assistant_text.is_empty() {
                    push_agent_event(
                        &mut sink,
                        request_id,
                        stream_id,
                        epoch,
                        &mut seq,
                        "delta",
                        json!({"text":assistant_text}),
                    );
                }
                let parsed = citation_stream.finish(&grounding_evidence, &session.doc_id, epoch);
                annotations::remember(evidence_registry, turn_id, &parsed.citations)?;
                push_agent_event(
                    &mut sink,
                    request_id,
                    stream_id,
                    epoch,
                    &mut seq,
                    "grounding",
                    json!({"citations": parsed.citations}),
                );
                push_agent_terminal(
                    &mut sink,
                    request_id,
                    stream_id,
                    epoch,
                    &mut seq,
                    "completed",
                    None,
                    false,
                );
            } else {
                push_agent_terminal(
                    &mut sink,
                    request_id,
                    stream_id,
                    epoch,
                    &mut seq,
                    "failed",
                    Some(ErrorCode::StreamBroken),
                    !assistant_text.is_empty(),
                );
            }
            return Ok(sink.events);
        }
        let mut unique_calls = BTreeSet::new();
        for call in &calls {
            if !unique_calls.insert(call.id.clone()) {
                push_agent_terminal(
                    &mut sink,
                    request_id,
                    stream_id,
                    epoch,
                    &mut seq,
                    "failed",
                    Some(ErrorCode::ToolInvalid),
                    !assistant_text.is_empty(),
                );
                return Ok(sink.events);
            }
        }
        let intermediate_text = assistant_text;
        history.push(pdfx_assistant::ConversationMessage::Assistant {
            text: intermediate_text.clone(),
            tool_calls: calls.clone(),
        });
        if !intermediate_text.is_empty() {
            push_agent_event(
                &mut sink,
                request_id,
                stream_id,
                epoch,
                &mut seq,
                "activity",
                json!({"kind":"thinking","text":intermediate_text}),
            );
        }
        citation_stream = grounding::CitationStream::default();
        for call in calls {
            if control.is_cancelled() {
                push_agent_terminal(
                    &mut sink,
                    request_id,
                    stream_id,
                    epoch,
                    &mut seq,
                    "cancelled",
                    Some(ErrorCode::Cancelled),
                    true,
                );
                return Ok(sink.events);
            }
            let planned_disclosure = match plan_agent_tool(session, academic.as_deref(), &call) {
                Ok(disclosure) => disclosure,
                Err(code) => {
                    push_agent_terminal(
                        &mut sink,
                        request_id,
                        stream_id,
                        epoch,
                        &mut seq,
                        if code == ErrorCode::Cancelled {
                            "cancelled"
                        } else {
                            "failed"
                        },
                        Some(code),
                        true,
                    );
                    return Ok(sink.events);
                }
            };
            push_agent_event(
                &mut sink,
                request_id,
                stream_id,
                epoch,
                &mut seq,
                "tool_pending",
                json!({"callId":call.id,"name":call.name,"arguments":call.arguments,"disclosure":planned_disclosure}),
            );
            let result = if let Some((name, arguments, old, old_disclosure)) =
                executed.get(&call.id)
            {
                if name != &call.name || arguments != &call.arguments {
                    push_agent_terminal(
                        &mut sink,
                        request_id,
                        stream_id,
                        epoch,
                        &mut seq,
                        "failed",
                        Some(ErrorCode::ToolInvalid),
                        true,
                    );
                    return Ok(sink.events);
                }
                (old.clone(), old_disclosure.clone())
            } else {
                let disclosure_or_error =
                    execute_agent_tool(host, handle, session, academic.as_deref(), &call, control);
                let (result, _execution_disclosure) = match disclosure_or_error {
                    Ok(result) => result,
                    Err(code) => {
                        push_agent_terminal(
                            &mut sink,
                            request_id,
                            stream_id,
                            epoch,
                            &mut seq,
                            if code == ErrorCode::Cancelled {
                                "cancelled"
                            } else {
                                "failed"
                            },
                            Some(code),
                            true,
                        );
                        return Ok(sink.events);
                    }
                };
                executed.insert(
                    call.id.clone(),
                    (
                        call.name.clone(),
                        call.arguments.clone(),
                        result.clone(),
                        planned_disclosure.clone(),
                    ),
                );
                (result, planned_disclosure.clone())
            };
            if register_tool_grounding(
                &mut grounding_evidence,
                &result.1,
                &result.0,
                session,
                evidence_registry,
                turn_id,
            )
            .is_err()
            {
                push_agent_terminal(
                    &mut sink,
                    request_id,
                    stream_id,
                    epoch,
                    &mut seq,
                    "failed",
                    Some(ErrorCode::Busy),
                    true,
                );
                return Ok(sink.events);
            }
            push_agent_event(
                &mut sink,
                request_id,
                stream_id,
                epoch,
                &mut seq,
                "tool_result",
                json!({"callId":call.id,"name":call.name,"output":result.0.output,"imageBytes":result.0.image_png,"disclosure":result.1}),
            );
            history.push(pdfx_assistant::ConversationMessage::Tool {
                call_id: result.0.call_id,
                output: result.0.output,
                image_png: result.0.image_png,
            });
        }

        if step + 1 >= max_tool_steps {
            push_agent_event(
                &mut sink,
                request_id,
                stream_id,
                epoch,
                &mut seq,
                "activity",
                json!({"kind":"limit","text":"已达到本轮只读步数上限，正在基于已读取内容总结。"}),
            );
            let mut synthesis_material = material.clone();
            synthesis_material.tools.clear();
            synthesis_material.system = Some(format!(
                "{}\n\n已达到本轮只读工具步数上限。请只基于当前文档卡片、用户材料和已经返回的工具证据，直接给出最终回答。不要调用工具，不要输出思考过程，不要输出 TOOL_LIMIT。",
                material.system.as_deref().unwrap_or_default()
            ));
            let mut synthesis_text = String::new();
            let mut synthesis_completed = false;
            let mut emit_synthesis_event = |event: &pdfx_assistant::StreamEvent| match &event.kind {
                pdfx_assistant::StreamEventKind::Text(text) => {
                    synthesis_text.push_str(text);
                    citation_stream.push(text);
                    push_agent_event(
                        &mut sink,
                        request_id,
                        stream_id,
                        epoch,
                        &mut seq,
                        "delta",
                        json!({"text":text}),
                    );
                }
                pdfx_assistant::StreamEventKind::Thinking(text) => push_agent_event(
                    &mut sink,
                    request_id,
                    stream_id,
                    epoch,
                    &mut seq,
                    "activity",
                    json!({"kind":"thinking","text":text}),
                ),
                pdfx_assistant::StreamEventKind::Image(bytes) => push_agent_event(
                    &mut sink,
                    request_id,
                    stream_id,
                    epoch,
                    &mut seq,
                    "image",
                    json!({"bytes":bytes}),
                ),
                _ => {}
            };
            let synthesis_events = match pdfx_assistant::stream_protocol_with_history_streaming(
                endpoint,
                protocol,
                model,
                &synthesis_material,
                &history,
                request_id,
                stream_id,
                epoch,
                control,
                &mut emit_synthesis_event,
            ) {
                Ok(events) => events,
                Err(error) => {
                    let code = ErrorCode::from(error);
                    push_agent_terminal(
                        &mut sink,
                        request_id,
                        stream_id,
                        epoch,
                        &mut seq,
                        if code == ErrorCode::Cancelled {
                            "cancelled"
                        } else {
                            "failed"
                        },
                        Some(code),
                        !synthesis_text.is_empty(),
                    );
                    return Ok(sink.events);
                }
            };
            for event in synthesis_events {
                match event.kind {
                    pdfx_assistant::StreamEventKind::Completed => synthesis_completed = true,
                    pdfx_assistant::StreamEventKind::Cancelled => {
                        push_agent_terminal(
                            &mut sink,
                            request_id,
                            stream_id,
                            epoch,
                            &mut seq,
                            "cancelled",
                            Some(ErrorCode::Cancelled),
                            !synthesis_text.is_empty(),
                        );
                        return Ok(sink.events);
                    }
                    pdfx_assistant::StreamEventKind::Failed(error) => {
                        let code = ErrorCode::from(error);
                        push_agent_terminal(
                            &mut sink,
                            request_id,
                            stream_id,
                            epoch,
                            &mut seq,
                            "failed",
                            Some(code),
                            !synthesis_text.is_empty(),
                        );
                        return Ok(sink.events);
                    }
                    pdfx_assistant::StreamEventKind::Tool(_) => {
                        push_agent_terminal(
                            &mut sink,
                            request_id,
                            stream_id,
                            epoch,
                            &mut seq,
                            "failed",
                            Some(ErrorCode::ToolInvalid),
                            !synthesis_text.is_empty(),
                        );
                        return Ok(sink.events);
                    }
                    pdfx_assistant::StreamEventKind::Text(_)
                    | pdfx_assistant::StreamEventKind::Thinking(_)
                    | pdfx_assistant::StreamEventKind::Image(_) => {}
                }
            }
            if synthesis_completed {
                let parsed = citation_stream.finish(&grounding_evidence, &session.doc_id, epoch);
                annotations::remember(evidence_registry, turn_id, &parsed.citations)?;
                push_agent_event(
                    &mut sink,
                    request_id,
                    stream_id,
                    epoch,
                    &mut seq,
                    "grounding",
                    json!({"citations": parsed.citations}),
                );
                push_agent_terminal(
                    &mut sink,
                    request_id,
                    stream_id,
                    epoch,
                    &mut seq,
                    "completed",
                    None,
                    false,
                );
            } else {
                push_agent_terminal(
                    &mut sink,
                    request_id,
                    stream_id,
                    epoch,
                    &mut seq,
                    "failed",
                    Some(ErrorCode::StreamBroken),
                    !synthesis_text.is_empty(),
                );
            }
            return Ok(sink.events);
        }
    }
    push_agent_terminal(
        &mut sink,
        request_id,
        stream_id,
        epoch,
        &mut seq,
        "failed",
        Some(ErrorCode::ToolLimit),
        true,
    );
    Ok(sink.events)
}

#[tauri::command]
async fn magpie_probe(
    window: WebviewWindow,
    manual: Option<String>,
) -> Result<MagpieProbeResult, ErrorCode> {
    authorize(&window)?;
    let discovered = discover_endpoint(manual.as_deref()).map_err(ErrorCode::from)?;
    let endpoint = discovered.endpoint.clone();
    let hello = tauri::async_runtime::spawn_blocking(move || assistant_probe(&endpoint))
        .await
        .map_err(|_| ErrorCode::Offline)?
        .map_err(ErrorCode::from)?;
    Ok(MagpieProbeResult {
        origin: discovered.endpoint.origin().to_owned(),
        source: format!("{:?}", discovered.source),
        hello,
    })
}

#[cfg(test)]
mod agent_tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    fn session() -> AgentSession {
        AgentSession {
            session_id: "session-1".into(),
            doc_handle: "doc-1".into(),
            doc_id: "sha256:doc-1".parse().unwrap(),
            epoch: 4,
            page_count: 3,
            auto_tools: true,
            tool_capability: AssistantCapability::Supported,
            vision_capability: AssistantCapability::Supported,
            current_page: 1,
            allowed_pages: BTreeSet::from([0, 1, 2]),
            allowed_regions: BTreeMap::from([("figure-1".into(), (2, [0.1, 0.2, 0.8, 0.9]))]),
        }
    }

    #[test]
    fn reopened_session_replaces_grants_and_rejects_other_documents_and_late_turns() {
        let mut sessions = BTreeMap::new();
        bind_agent_session(&mut sessions, session()).unwrap();
        let mut next = session();
        next.doc_handle = "new-handle".into();
        next.allowed_regions.clear();
        assert_eq!(
            bind_agent_session(&mut sessions, next.clone()).unwrap_err(),
            ErrorCode::StaleHandle
        );
        next.epoch += 2;
        bind_agent_session(&mut sessions, next.clone()).unwrap();
        next.doc_id = "other".into();
        next.epoch += 1;
        for stale in [next, session()] {
            assert_eq!(
                bind_agent_session(&mut sessions, stale).unwrap_err(),
                ErrorCode::StaleHandle
            );
        }
        assert_eq!(sessions["session-1"].doc_handle, "new-handle");
        assert!(sessions["session-1"].allowed_regions.is_empty());
    }

    #[test]
    fn paper_library_wire_hides_authorized_absolute_path() {
        let record = PaperRecord {
            doc_id: format!("sha256:{}", "0".repeat(64)),
            path: "/private/secret/paper.pdf".into(),
            file_name: "paper.pdf".into(),
            title: "Paper".into(),
            has_custom_title: false,
            page_index: 0,
            page_count: 1,
            first_opened: 1,
            last_opened: 1,
            path_exists: true,
            author: String::new(),
            tags: Vec::new(),
            identifiers: vec![],
            match_summary: None,
            match_source: None,
        };
        let value = serde_json::to_value(record).unwrap();
        assert_eq!(value["fileName"], "paper.pdf");
        assert!(value.get("path").is_none());
        assert!(!value.to_string().contains("/private/secret"));
    }

    fn call(name: &str, arguments: &str) -> pdfx_assistant::ToolCall {
        pdfx_assistant::ToolCall {
            id: "call-1".into(),
            name: name.into(),
            arguments: arguments.into(),
        }
    }

    #[test]
    fn evidence_registry_rejects_forged_ids_and_geometry() {
        let mut registry = EvidenceRegistry::default();
        let doc_id = format!("sha256:{}", "0".repeat(64));
        let typed_doc_id = pdfx_contracts::DocId::try_from(doc_id.clone()).unwrap();
        let selection = pdfx_contracts::TextSelection {
            group_id: "group-1".into(),
            evidence: vec![pdfx_contracts::TextEvidence {
                ordinal: 0,
                anchor_id: "anchor-1".into(),
                page_index: pdfx_contracts::PageIndex::new(1, 3).unwrap(),
                geometry_version: GeometryVersion::VisualNormalizedV1,
                bbox: pdfx_contracts::Rect::try_from([0.1, 0.2, 0.7, 0.8]).unwrap(),
                quads: Vec::new(),
                text: "trusted text".into(),
            }],
        };
        registry
            .register_selection("doc-1", &doc_id, 4, &selection)
            .unwrap();
        let pill = AgentContextPill {
            id: "anchor-1".into(),
            label: "selection".into(),
            kind: AgentContextKind::Text,
            doc_id: typed_doc_id,
            page_index: Some(1),
            geometry_version: Some(GeometryVersion::VisualNormalizedV1),
            bbox: Some([0.1, 0.2, 0.7, 0.8]),
            text: Some("trusted text".into()),
            image_png: None,
        };
        assert!(
            registry
                .bind_pill(&pill, "doc-1", &doc_id, 4, "turn-1")
                .is_ok()
        );
        let mut forged = pill.clone();
        forged.id = "forged".into();
        assert!(matches!(
            registry.bind_pill(&forged, "doc-1", &doc_id, 4, "turn-1"),
            Err(ErrorCode::ToolDenied)
        ));
        forged.id = pill.id.clone();
        forged.bbox = Some([0.0, 0.2, 0.7, 0.8]);
        assert!(matches!(
            registry.bind_pill(&forged, "doc-1", &doc_id, 4, "turn-1"),
            Err(ErrorCode::ToolDenied)
        ));
        forged.bbox = pill.bbox;
        forged.page_index = Some(2);
        assert!(matches!(
            registry.bind_pill(&forged, "doc-1", &doc_id, 4, "turn-1"),
            Err(ErrorCode::ToolDenied)
        ));
        forged.page_index = pill.page_index;
        forged.text = Some("tampered text".into());
        assert!(matches!(
            registry.bind_pill(&forged, "doc-1", &doc_id, 4, "turn-1"),
            Err(ErrorCode::ToolDenied)
        ));
        assert!(matches!(
            registry.bind_pill(&pill, "doc-1", &doc_id, 3, "turn-1"),
            Err(ErrorCode::ToolDenied)
        ));
        assert!(matches!(
            registry.bind_pill(&pill, "other-doc", &doc_id, 4, "turn-1"),
            Err(ErrorCode::ToolDenied)
        ));
    }

    #[test]
    fn short_context_ids_resolve_to_turn_bound_native_anchors() {
        let mut registry = EvidenceRegistry::default();
        let doc_id = format!("sha256:{}", "a".repeat(64));
        let mut disclosed = BTreeMap::new();
        for (page, id, text) in [(0, "ctx_p1", "home"), (2, "ctx_p3", "current")] {
            let evidence = registry
                .register_context("handle", &doc_id, 4, page, text, "turn-1", vec![])
                .unwrap();
            assert_eq!(evidence.evidence_id, id);
            assert!(!evidence.evidence_id.contains(&doc_id[7..55]));
            assert!(valid_evidence_id(&evidence.anchor_id));
            disclosed.insert(evidence.evidence_id.clone(), evidence);
        }
        let answer = grounding::parse_grounding_answer(
            "[[cite:ctx_p1]] [[cite:ctx_p3]] [[cite:ctx_p2]]",
            &disclosed,
            &doc_id,
            4,
        );
        assert_eq!(
            answer.citations[2].state,
            grounding::GroundingState::Unverified
        );
        let pill = AgentContextPill {
            id: disclosed["ctx_p3"].anchor_id.clone(),
            label: "context".into(),
            kind: AgentContextKind::Text,
            doc_id: pdfx_contracts::DocId::try_from(doc_id.clone()).unwrap(),
            page_index: Some(2),
            geometry_version: Some(GeometryVersion::VisualNormalizedV1),
            bbox: Some([0., 0., 1., 1.]),
            text: Some("current".into()),
            image_png: None,
        };
        assert!(matches!(
            registry.bind_pill(&pill, "handle", &doc_id, 4, "turn-2"),
            Err(ErrorCode::ToolDenied)
        ));
        for (turn, text) in [("turn-2", "current"), ("turn-1", "updated")] {
            let next = registry
                .register_context("handle", &doc_id, 4, 2, text, turn, vec![])
                .unwrap();
            assert_eq!(next.evidence_id, "ctx_p3");
            assert_ne!(next.anchor_id, disclosed["ctx_p3"].anchor_id);
        }
        for citation in &answer.citations[..2] {
            let snapshot = citation.snapshot.as_ref().unwrap();
            let anchor = &snapshot.anchor_id;
            let record = &registry.records[anchor];
            assert_eq!(record.turn_id.as_deref(), Some("turn-1"));
            let evidence = &disclosed[&citation.evidence_id];
            assert_eq!(snapshot.page_index, evidence.page_index);
            assert_eq!(
                snapshot.text_fingerprint,
                pdfx_pdf_worker::sha256(evidence.text.as_bytes())
            );
            let resolved =
                resolve_registered_anchor(&registry, "handle", &doc_id, 4, anchor).unwrap();
            assert_eq!(resolved["state"], "valid");
            assert_eq!(resolved["snapshot"], json!(snapshot));
            for (handle, doc, epoch) in [
                ("other", doc_id.as_str(), 4),
                ("handle", "other-doc", 4),
                ("handle", doc_id.as_str(), 5),
            ] {
                assert_eq!(
                    resolve_registered_anchor(&registry, handle, doc, epoch, anchor).unwrap()["state"],
                    "stale"
                );
            }
        }
    }

    #[test]
    fn production_evidence_ids_round_trip_through_native_registry() {
        let session = session();
        let text_id = "text_123e4567-e89b-12d3-a456-426614174000_12";
        let crop_id = "crop_123e4567-e89b-12d3-a456-426614174000";
        let selection = pdfx_contracts::TextSelection {
            group_id: "123e4567-e89b-12d3-a456-426614174000".into(),
            evidence: vec![pdfx_contracts::TextEvidence {
                ordinal: 12,
                anchor_id: text_id.into(),
                page_index: pdfx_contracts::PageIndex::new(0, 3).unwrap(),
                geometry_version: GeometryVersion::VisualNormalizedV1,
                bbox: pdfx_contracts::Rect::try_from([0.1, 0.2, 0.7, 0.8]).unwrap(),
                quads: Vec::new(),
                text: "trusted selected text".into(),
            }],
        };
        let mut registry = EvidenceRegistry::default();
        registry
            .register_selection(
                &session.doc_handle,
                &session.doc_id,
                session.epoch,
                &selection,
            )
            .unwrap();

        let crop = pdfx_pdf_worker::wire::Crop {
            page_index: 1,
            pixel_rect: [0, 0, 10, 10],
            bbox: [0.2, 0.2, 0.6, 0.6],
            width: 10,
            height: 10,
            byte_length: 3,
        };
        registry
            .register_crop(
                &session.doc_handle,
                &session.doc_id,
                session.epoch,
                "123e4567-e89b-12d3-a456-426614174000",
                &crop,
                &[1, 2, 3],
            )
            .unwrap();
        assert_eq!(
            format!("crop_{}", "123e4567-e89b-12d3-a456-426614174000"),
            crop_id
        );

        let disclosure = AgentToolDisclosure {
            call_id: "call-1".into(),
            tool_name: "render_region_image".into(),
            page_indices: vec![2],
            regions: vec![[0.3, 0.3, 0.7, 0.7]],
            evidence_ids: vec!["figure-1".into()],
        };
        let result = pdfx_assistant::ToolResult {
            call_id: "call-1".into(),
            output: json!({"pageIndex":2,"bbox":[0.3,0.3,0.7,0.7]}).to_string(),
            image_png: Some(vec![1, 2, 3]),
        };
        let native = Mutex::new(registry);
        let mut local = BTreeMap::new();
        register_tool_grounding(
            &mut local,
            &disclosure,
            &result,
            &session,
            Some(&native),
            "message-1",
        )
        .unwrap();

        let stored = native.lock().unwrap();
        for id in [text_id, crop_id, "figure-1"] {
            let resolved = resolve_registered_anchor(
                &stored,
                &session.doc_handle,
                &session.doc_id,
                session.epoch,
                id,
            )
            .unwrap();
            assert_eq!(resolved["state"], "valid");
            assert_eq!(resolved["snapshot"]["anchorId"], id);
        }
        assert!(matches!(
            local["figure-1"].kind,
            grounding::EvidenceKind::Image
        ));
    }

    #[test]
    fn tool_evidence_is_registered_with_neighbors_for_native_resolution() {
        let session = session();
        let disclosure = AgentToolDisclosure {
            call_id: "call-1".into(),
            tool_name: "read_section".into(),
            page_indices: vec![1],
            regions: Vec::new(),
            evidence_ids: vec!["p1_b0".into()],
        };
        let result = pdfx_assistant::ToolResult {
            call_id: "call-1".into(),
            output: json!({
                "pageIndex": 1,
                "blocks": [
                    {"text": "trusted block"},
                    {"text": "adjacent block"}
                ]
            })
            .to_string(),
            image_png: None,
        };
        let mut local = BTreeMap::new();
        let native = Mutex::new(EvidenceRegistry::default());
        register_tool_grounding(
            &mut local,
            &disclosure,
            &result,
            &session,
            Some(&native),
            "message-1",
        )
        .unwrap();
        let stored = native.lock().unwrap();
        let evidence = stored.grounding_evidence("p1_b0").unwrap();
        assert_eq!(evidence.doc_id, session.doc_id);
        assert_eq!(evidence.epoch, session.epoch);
        assert_eq!(evidence.page_index, 1);
        assert_eq!(evidence.text, "trusted block");
        assert_eq!(evidence.neighbors, vec!["adjacent block"]);
        assert_eq!(local["p1_b0"].neighbors, vec!["adjacent block"]);
        assert_eq!(
            stored.records["p1_b0"].turn_id.as_deref(),
            Some("message-1")
        );
        let resolved = resolve_registered_anchor(
            &stored,
            &session.doc_handle,
            &session.doc_id,
            session.epoch,
            "p1_b0",
        )
        .unwrap();
        assert_eq!(resolved["state"], "valid");
        assert_eq!(resolved["snapshot"]["pageIndex"], 1);
        assert_eq!(resolved["snapshot"]["anchorId"], "p1_b0");
        assert_eq!(
            resolve_registered_anchor(
                &stored,
                "other-handle",
                &session.doc_id,
                session.epoch,
                "p1_b0",
            )
            .unwrap()["state"],
            "stale"
        );
        assert_eq!(
            resolve_registered_anchor(
                &stored,
                &session.doc_handle,
                &session.doc_id,
                session.epoch + 1,
                "p1_b0",
            )
            .unwrap()["state"],
            "stale"
        );
    }

    #[test]
    fn tool_call_capability_defaults_closed_for_unknown_routes() {
        let model = pdfx_assistant::ModelInfo {
            id: "model".into(),
            name: None,
            display_name: None,
            tool_call: Some(true),
            modalities: None,
            context_window: None,
            native_endpoints: Some(json!(["messages"])),
            extra: serde_json::Map::new(),
        };
        assert_eq!(
            tool_call_capability(&model, Protocol::AnthropicMessages),
            AssistantCapability::Supported
        );
        for protocol in [Protocol::OpenAiResponses, Protocol::OpenAiChatCompletions] {
            assert_eq!(
                tool_call_capability(&model, protocol),
                AssistantCapability::Unsupported
            );
        }
        let unknown = pdfx_assistant::ModelInfo {
            native_endpoints: None,
            ..model.clone()
        };
        for protocol in [
            Protocol::AnthropicMessages,
            Protocol::OpenAiResponses,
            Protocol::OpenAiChatCompletions,
        ] {
            assert_eq!(
                tool_call_capability(&unknown, protocol),
                AssistantCapability::Unknown
            );
        }
        let all_routes = pdfx_assistant::ModelInfo {
            native_endpoints: Some(json!(["messages", "responses", "chat"])),
            ..model.clone()
        };
        for protocol in [
            Protocol::AnthropicMessages,
            Protocol::OpenAiResponses,
            Protocol::OpenAiChatCompletions,
        ] {
            assert_eq!(
                tool_call_capability(&all_routes, protocol),
                AssistantCapability::Supported
            );
        }
        let disabled = pdfx_assistant::ModelInfo {
            tool_call: Some(false),
            ..all_routes
        };
        for protocol in [
            Protocol::AnthropicMessages,
            Protocol::OpenAiResponses,
            Protocol::OpenAiChatCompletions,
        ] {
            assert_eq!(
                tool_call_capability(&disabled, protocol),
                AssistantCapability::Unsupported
            );
        }
    }

    fn read_request_headers(stream: &mut std::net::TcpStream) -> String {
        let mut request = Vec::new();
        let mut part = [0_u8; 4096];
        loop {
            let count = stream.read(&mut part).unwrap();
            request.extend_from_slice(&part[..count]);
            let Some(marker) = request.windows(4).position(|window| window == b"\r\n\r\n") else {
                continue;
            };
            let headers = String::from_utf8_lossy(&request[..marker]);
            let content_length = headers
                .lines()
                .find_map(|line| {
                    line.strip_prefix("Content-Length:")
                        .or_else(|| line.strip_prefix("content-length:"))
                        .and_then(|value| value.trim().parse::<usize>().ok())
                })
                .unwrap_or(0);
            if request.len() >= marker + 4 + content_length {
                return String::from_utf8_lossy(&request).into_owned();
            }
        }
    }

    fn write_response(stream: &mut std::net::TcpStream, content_type: &str, body: &[u8]) {
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .unwrap();
        stream.write_all(body).unwrap();
        stream.flush().unwrap();
    }

    #[test]
    fn tool_planner_discloses_page_ranges_and_regions_before_execution() {
        let session = session();
        let pages = plan_agent_tool(
            &session,
            None,
            &call("read_page_range", r#"{"start_page":1,"end_page":2}"#),
        )
        .unwrap();
        assert_eq!(pages.page_indices, vec![1, 2]);
        assert!(pages.regions.is_empty());

        let region = plan_agent_tool(
            &session,
            None,
            &call(
                "render_region_image",
                r#"{"entity_id":"figure-1","region":{"page":2,"rect":[0.1,0.2,0.8,0.9]},"preset":"standard"}"#,
            ),
        )
        .unwrap();
        assert_eq!(region.page_indices, vec![2]);
        assert_eq!(region.regions, vec![[0.1, 0.2, 0.8, 0.9]]);
        assert_eq!(
            plan_agent_tool(
                &session,
                None,
                &call(
                    "render_region_image",
                    r#"{"entity_id":"figure-1","region":{"page":2,"rect":[0.0,0.2,0.8,0.9]}}"#,
                ),
            ),
            Err(ErrorCode::ToolDenied)
        );
    }

    #[test]
    fn tool_planner_scopes_search_to_the_current_document_and_rejects_ungranted_pages() {
        let session = session();
        let search = plan_agent_tool(
            &session,
            None,
            &call("search_paper", r#"{"query":"needle"}"#),
        )
        .unwrap();
        assert_eq!(search.page_indices, vec![0, 1, 2]);

        let mut restricted = session;
        restricted.allowed_pages = BTreeSet::from([0]);
        assert_eq!(
            plan_agent_tool(
                &restricted,
                None,
                &call("read_page_range", r#"{"start_page":1,"end_page":1}"#),
            ),
            Err(ErrorCode::ToolDenied)
        );
    }

    #[test]
    fn tool_planner_rejects_duplicate_json_arguments() {
        assert_eq!(
            plan_agent_tool(
                &session(),
                None,
                &call(
                    "read_page_range",
                    r#"{"start_page":1,"start_page":2,"end_page":2}"#,
                ),
            ),
            Err(ErrorCode::BadInput)
        );
    }

    #[test]
    fn controlled_loop_completes_a_mock_tool_turn_with_one_terminal() {
        let first_body = b"event: content_block_start\ndata: {\"index\":0,\"content_block\":{\"type\":\"tool_use\",\"id\":\"call-1\",\"name\":\"get_document_outline\",\"input\":{}}}\n\nevent: content_block_stop\ndata: {\"index\":0}\n\nevent: message_stop\ndata: {}\n\n";
        let mut parser = pdfx_assistant::SseParser::default();
        let frames = parser.feed(first_body).unwrap();
        assert!(matches!(
            pdfx_assistant::decode_sse(Protocol::AnthropicMessages, &frames),
            Ok(items) if items.iter().any(|item| matches!(item, pdfx_assistant::StreamItem::Done))
        ));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            for round in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                assert!(read_request_headers(&mut stream).starts_with("GET /api/hello "));
                let hello = br#"{"name":"magpie","version":"mock"}"#;
                write_response(&mut stream, "application/json", hello);
                let request = read_request_headers(&mut stream);
                assert!(request.starts_with("POST /v1/messages "));
                let body = if round == 0 {
                    first_body.to_vec()
                } else {
                    b"event: content_block_delta\ndata: {\"delta\":{\"text\":\"done\"}}\n\nevent: message_stop\ndata: {}\n\n".to_vec()
                };
                write_response(&mut stream, "text/event-stream", &body);
            }
        });

        let endpoint = pdfx_assistant::MagpieEndpoint::parse(&format!("127.0.0.1:{port}")).unwrap();
        let material = pdfx_assistant::PromptMaterial {
            system: Some("system".into()),
            text: "question".into(),
            tools: agent_tool_definitions(),
            ..Default::default()
        };
        let host = Supervisor::new(std::path::PathBuf::from("/bin/false"));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let events = run_agent_loop(
            &endpoint,
            Protocol::AnthropicMessages,
            "mock-model",
            &material,
            "request-1",
            "stream-1",
            4,
            2,
            &StreamControl::new(),
            &host,
            runtime.handle(),
            &session(),
            "message-1",
            DocumentContextCard {
                title: "Mock paper".into(),
                doc_id_fingerprint: "sha256:mock".into(),
                page_count: 3,
                current_page_index: 1,
                current_page_number: 2,
                index_status: "ready".into(),
                home_summary: "home".into(),
                current_summary: "current".into(),
                structure: vec!["P1".into()],
                evidence_ids: vec![context_evidence_id(1), context_evidence_id(0)],
            },
            BTreeMap::new(),
            None,
            None,
            None,
        )
        .unwrap();
        server.join().unwrap();
        assert!(
            events
                .iter()
                .any(|event| event["type"] == "accepted" && event["data"]["turnId"] == "message-1")
        );
        assert!(events.iter().any(|event| {
            event["type"] == "tool_pending"
                && event["data"]["disclosure"]["pageIndices"] == json!([0, 1, 2])
        }));
        assert!(events.iter().any(|event| {
            event["type"] == "tool_result"
                && event["data"]["disclosure"]["pageIndices"] == json!([0, 1, 2])
        }));
        assert!(
            events
                .iter()
                .any(|event| { event["type"] == "delta" && event["data"]["text"] == "done" })
        );
        let event_types = events
            .iter()
            .map(|event| event["type"].as_str().unwrap())
            .collect::<Vec<_>>();
        let accepted = event_types.iter().position(|kind| *kind == "accepted");
        let pending = event_types.iter().position(|kind| *kind == "tool_pending");
        let result = event_types.iter().position(|kind| *kind == "tool_result");
        let terminal = event_types.iter().position(|kind| *kind == "terminal");
        assert!(accepted < pending && pending < result && result < terminal);
        assert_eq!(
            events
                .iter()
                .filter(|event| event["type"] == "terminal")
                .count(),
            1
        );
        assert_eq!(terminal, Some(events.len() - 1));
        assert_eq!(events.last().unwrap()["data"]["state"], "completed");
    }

    #[test]
    fn tool_limit_uses_a_no_tools_synthesis_round_instead_of_a_failed_terminal() {
        let first_body = b"event: content_block_start\ndata: {\"index\":0,\"content_block\":{\"type\":\"tool_use\",\"id\":\"call-limit\",\"name\":\"get_document_outline\",\"input\":{}}}\n\nevent: content_block_stop\ndata: {\"index\":0}\n\nevent: message_stop\ndata: {}\n\n";
        let synthesis_body = b"event: content_block_delta\ndata: {\"delta\":{\"text\":\"synthesized answer\"}}\n\nevent: message_stop\ndata: {}\n\n";
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (requests_tx, requests_rx) = std::sync::mpsc::channel();
        let server = thread::spawn(move || {
            for round in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                assert!(read_request_headers(&mut stream).starts_with("GET /api/hello "));
                write_response(
                    &mut stream,
                    "application/json",
                    br#"{"name":"magpie","version":"mock"}"#,
                );
                let request = read_request_headers(&mut stream);
                assert!(request.starts_with("POST /v1/messages "));
                requests_tx.send(request).unwrap();
                write_response(
                    &mut stream,
                    "text/event-stream",
                    if round == 0 {
                        first_body
                    } else {
                        synthesis_body
                    },
                );
            }
        });

        let endpoint = pdfx_assistant::MagpieEndpoint::parse(&format!("127.0.0.1:{port}")).unwrap();
        let material = pdfx_assistant::PromptMaterial {
            system: Some("system".into()),
            text: "question".into(),
            tools: agent_tool_definitions(),
            ..Default::default()
        };
        let host = Supervisor::new(std::path::PathBuf::from("/bin/false"));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let events = run_agent_loop(
            &endpoint,
            Protocol::AnthropicMessages,
            "mock-model",
            &material,
            "request-limit",
            "stream-limit",
            4,
            1,
            &StreamControl::new(),
            &host,
            runtime.handle(),
            &session(),
            "message-limit",
            DocumentContextCard {
                title: "Mock paper".into(),
                doc_id_fingerprint: "sha256:mock".into(),
                page_count: 3,
                current_page_index: 1,
                current_page_number: 2,
                index_status: "ready".into(),
                home_summary: "home".into(),
                current_summary: "current".into(),
                structure: vec!["P1".into()],
                evidence_ids: vec![context_evidence_id(1), context_evidence_id(0)],
            },
            BTreeMap::new(),
            None,
            None,
            None,
        )
        .unwrap();
        server.join().unwrap();
        let requests = [requests_rx.recv().unwrap(), requests_rx.recv().unwrap()];
        assert!(requests[0].contains("\"tools\""));
        assert!(!requests[1].contains("\"tools\""));
        assert!(requests[1].contains("已达到本轮只读工具步数上限"));
        assert!(
            events
                .iter()
                .any(|event| { event["type"] == "activity" && event["data"]["kind"] == "limit" })
        );
        assert!(events.iter().any(|event| {
            event["type"] == "delta" && event["data"]["text"] == "synthesized answer"
        }));
        assert!(
            !events.iter().any(|event| {
                event["type"] == "terminal" && event["data"]["code"] == "TOOL_LIMIT"
            })
        );
        assert_eq!(
            events
                .iter()
                .filter(|event| event["type"] == "terminal")
                .count(),
            1
        );
        assert_eq!(events.last().unwrap()["data"]["state"], "completed");
    }
}

#[tauri::command]
async fn magpie_models(
    window: WebviewWindow,
    manual: Option<String>,
) -> Result<pdfx_assistant::ModelCatalogue, ErrorCode> {
    authorize(&window)?;
    let discovered = discover_endpoint(manual.as_deref()).map_err(ErrorCode::from)?;
    tauri::async_runtime::spawn_blocking(move || assistant_models(&discovered.endpoint))
        .await
        .map_err(|_| ErrorCode::Offline)?
        .map_err(ErrorCode::from)
}

#[tauri::command]
fn magpie_load_settings(window: WebviewWindow) -> Result<GatewaySettings, ErrorCode> {
    authorize(&window)?;
    load_gateway_settings(&pdfx_settings_path()).map_err(ErrorCode::from)
}

#[tauri::command]
fn magpie_save_settings(window: WebviewWindow, settings: GatewaySettings) -> Result<(), ErrorCode> {
    authorize(&window)?;
    settings.validate_shape().map_err(ErrorCode::from)?;
    save_gateway_settings(&pdfx_settings_path(), &settings).map_err(ErrorCode::from)
}

#[tauri::command]
async fn magpie_probe_vision(
    window: WebviewWindow,
    runtime: State<'_, GatewayRuntime>,
    manual: Option<String>,
    model_id: String,
    confirmed: bool,
    protocol: Option<Protocol>,
) -> Result<serde_json::Value, ErrorCode> {
    authorize(&window)?;
    if model_id.is_empty() || model_id.len() > 512 {
        return Err(ErrorCode::BadInput);
    }
    if !confirmed {
        return Ok(
            serde_json::json!({"status":"requiresConfirmation","modelId":model_id,"localPreview":true,"bytes":pdfx_assistant::synthetic_probe_png()}),
        );
    }
    let discovered = discover_endpoint(manual.as_deref()).map_err(ErrorCode::from)?;
    let endpoint = discovered.endpoint.clone();
    let catalogue = tauri::async_runtime::spawn_blocking(move || assistant_models(&endpoint))
        .await
        .map_err(|_| ErrorCode::Offline)?
        .map_err(ErrorCode::from)?;
    let model = catalogue
        .data
        .iter()
        .find(|model| model.id == model_id)
        .ok_or(ErrorCode::NotFound)?;
    let capability = model.visual_capability();
    let protocol = protocol.unwrap_or_else(|| {
        [
            Protocol::AnthropicMessages,
            Protocol::OpenAiResponses,
            Protocol::OpenAiChatCompletions,
        ]
        .into_iter()
        .find(|protocol| {
            model.supports_protocol(*protocol) == pdfx_assistant::Capability::Supported
        })
        .unwrap_or(Protocol::AnthropicMessages)
    });
    // A fresh classification (or a failed re-probe) supersedes old probe evidence.
    let probe_key = (
        discovered.endpoint.origin().to_owned(),
        format!("{protocol:?}"),
        model_id.clone(),
    );
    runtime
        .synthetic_vision_probes
        .lock()
        .map_err(|_| ErrorCode::Busy)?
        .remove(&probe_key);
    if capability == pdfx_assistant::Capability::Unknown {
        let endpoint = discovered.endpoint.clone();
        let model_id_for_probe = model_id.clone();
        let result = tauri::async_runtime::spawn_blocking(move || {
            assistant_probe_vision(
                &endpoint,
                protocol,
                &model_id_for_probe,
                "vision-probe",
                "vision-probe",
                0,
                &StreamControl::new(),
            )
        })
        .await
        .map_err(|_| ErrorCode::Offline)?
        .map_err(ErrorCode::from)?;
        let status = match result.capability {
            pdfx_assistant::Capability::Supported => "supported",
            pdfx_assistant::Capability::Unsupported => "unsupported",
            pdfx_assistant::Capability::Unknown => "unknown",
        };
        runtime
            .synthetic_vision_probes
            .lock()
            .map_err(|_| ErrorCode::Busy)?
            .insert(probe_key, result.capability);
        return Ok(serde_json::json!({
            "status": status,
            "modelId": model_id,
            "localPreview": result.local_preview,
            "sent": true,
            "protocol": protocol,
        }));
    }
    let status = match capability {
        pdfx_assistant::Capability::Supported => "supported",
        pdfx_assistant::Capability::Unsupported => "unsupported",
        pdfx_assistant::Capability::Unknown => "unknown",
    };
    Ok(
        serde_json::json!({"status":status,"modelId":model_id,"localPreview":true,"sent":false,"reason":"Only the fixed synthetic PNG is eligible for a confirmed vision probe."}),
    )
}

#[tauri::command]
fn magpie_cancel_stream(
    window: WebviewWindow,
    runtime: State<'_, GatewayRuntime>,
    stream_id: String,
) -> Result<bool, ErrorCode> {
    authorize(&window)?;
    if stream_id.is_empty() || stream_id.len() > 128 {
        return Err(ErrorCode::BadInput);
    }
    if let Some(control) = runtime
        .controls
        .lock()
        .map_err(|_| ErrorCode::Busy)?
        .get(&stream_id)
    {
        control.cancel();
        return Ok(true);
    }
    let mut cancelled = runtime.cancelled.lock().map_err(|_| ErrorCode::Busy)?;
    Ok(cancelled.insert(stream_id))
}

fn authorize(window: &WebviewWindow) -> Result<(), ErrorCode> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err(ErrorCode::Denied)
    }
}

#[tauri::command]
fn document_epoch(window: WebviewWindow, host: State<'_, Supervisor>) -> Result<u32, ErrorCode> {
    authorize(&window)?;
    Ok(host.epoch())
}

#[tauri::command]
fn close_document(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    epoch: u32,
    doc_handle: String,
) -> Result<(), ErrorCode> {
    authorize(&window)?;
    host.close_document(epoch, &doc_handle)
}

#[tauri::command]
async fn paper_library_list(
    window: WebviewWindow,
    library: State<'_, PaperLibrary>,
) -> Result<Vec<PaperRecord>, ErrorCode> {
    authorize(&window)?;
    library_watch::background(&library, |store| store.list()).await
}

#[tauri::command]
fn paper_library_set_title(
    window: WebviewWindow,
    library: State<'_, PaperLibrary>,
    doc_id: String,
    title: String,
) -> Result<(), ErrorCode> {
    authorize(&window)?;
    library
        .set_title(&doc_id, &title)
        .map_err(|_| ErrorCode::BadInput)
}

#[tauri::command]
fn paper_library_update_progress(
    window: WebviewWindow,
    library: State<'_, PaperLibrary>,
    doc_id: String,
    page_index: u32,
) -> Result<(), ErrorCode> {
    authorize(&window)?;
    library
        .update_progress(&doc_id, page_index)
        .map_err(|_| ErrorCode::IoFailed)
}

#[tauri::command]
fn paper_library_remove(
    window: WebviewWindow,
    library: State<'_, PaperLibrary>,
    doc_id: String,
) -> Result<(), ErrorCode> {
    authorize(&window)?;
    library.remove(&doc_id).map_err(|_| ErrorCode::IoFailed)
}

#[tauri::command]
async fn paper_library_directories(
    window: WebviewWindow,
    library: State<'_, PaperLibrary>,
) -> Result<Vec<WatchedDirectory>, ErrorCode> {
    authorize(&window)?;
    library_watch::background(&library, |store| store.watched_directories()).await
}

#[tauri::command]
async fn paper_library_pick_directory(
    window: WebviewWindow,
    library: State<'_, PaperLibrary>,
) -> Result<Vec<PaperRecord>, ErrorCode> {
    authorize(&window)?;
    #[cfg(all(debug_assertions, feature = "reader-smoke"))]
    let grant = zotero_fixture().map(|p| p.join("local"));
    #[cfg(not(all(debug_assertions, feature = "reader-smoke")))]
    let grant = None;
    let path = match grant {
        Some(path) => path,
        None => rfd::AsyncFileDialog::new()
            .pick_folder()
            .await
            .ok_or(ErrorCode::Cancelled)?
            .path()
            .to_owned(),
    };
    library_watch::background(&library, move |store| {
        store.add_directory(&path)?;
        store.scan_watched()?;
        store.list()
    })
    .await
}

#[tauri::command]
async fn paper_library_remove_directory(
    window: WebviewWindow,
    library: State<'_, PaperLibrary>,
    id: i64,
) -> Result<Vec<PaperRecord>, ErrorCode> {
    authorize(&window)?;
    library_watch::background(&library, move |store| {
        store.remove_directory(id)?;
        store.scan_watched()?;
        store.list()
    })
    .await
}

#[tauri::command]
async fn paper_library_scan(
    window: WebviewWindow,
    library: State<'_, PaperLibrary>,
) -> Result<LibraryChange, ErrorCode> {
    authorize(&window)?;
    library_watch::background(&library, |store| store.scan_watched()).await
}

#[tauri::command]
fn paper_library_set_tags(
    window: WebviewWindow,
    library: State<'_, PaperLibrary>,
    doc_id: String,
    tags: Vec<String>,
) -> Result<(), ErrorCode> {
    authorize(&window)?;
    library
        .set_tags(&doc_id, &tags)
        .map_err(|_| ErrorCode::BadInput)
}

#[tauri::command]
fn paper_library_set_author(
    window: WebviewWindow,
    library: State<'_, PaperLibrary>,
    doc_id: String,
    author: String,
) -> Result<(), ErrorCode> {
    authorize(&window)?;
    library
        .set_author(&doc_id, &author)
        .map_err(|_| ErrorCode::BadInput)
}

#[tauri::command]
async fn paper_library_search(
    window: WebviewWindow,
    library: State<'_, PaperLibrary>,
    query: String,
) -> Result<Vec<PaperRecord>, ErrorCode> {
    authorize(&window)?;
    library_watch::background(&library, move |store| store.search(&query)).await
}

#[tauri::command]
async fn paper_library_save_state(
    window: WebviewWindow,
    library: State<'_, PaperLibrary>,
    doc_id: String,
    state: serde_json::Value,
) -> Result<(), ErrorCode> {
    authorize(&window)?;
    let raw = state.to_string();
    if raw.len() > 16 * 1024 {
        return Err(ErrorCode::Limit);
    }
    library_watch::background(&library, move |store| {
        store.save_reopen_snapshot(&doc_id, &raw)
    })
    .await
}

#[tauri::command]
async fn paper_library_load_state(
    window: WebviewWindow,
    library: State<'_, PaperLibrary>,
    doc_id: String,
) -> Result<Option<serde_json::Value>, ErrorCode> {
    authorize(&window)?;
    library_watch::background(&library, move |store| store.load_reopen_snapshot(&doc_id))
        .await
        .map(|value| value.and_then(|raw| serde_json::from_str(&raw).ok()))
}

const PDF_FILE_LIMIT: u64 = pdfx_library::import::MAX_PDF_BYTES;

fn metadata_bytes(path: &Path) -> Result<Vec<u8>, ErrorCode> {
    let file = fs::File::open(path).map_err(|_| ErrorCode::IoFailed)?;
    let metadata = file.metadata().map_err(|_| ErrorCode::IoFailed)?;
    if !metadata.is_file() || metadata.len() > PDF_FILE_LIMIT {
        return Err(ErrorCode::Limit);
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(PDF_FILE_LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ErrorCode::IoFailed)?;
    if bytes.len() as u64 > PDF_FILE_LIMIT {
        return Err(ErrorCode::Limit);
    }
    if !bytes.starts_with(b"%PDF-") {
        return Err(ErrorCode::BadInput);
    }
    Ok(bytes)
}

#[cfg(all(debug_assertions, feature = "reader-smoke"))]
fn access_fixture() -> Option<String> {
    let mode = std::env::var("PDFX_SMOKE_FIXTURE").ok()?;
    let (generator, variant) = mode.split_once('-')?;
    (matches!(generator, "quartz" | "reportlab")
        && matches!(
            variant,
            "empty-allow" | "empty-deny" | "user-allow" | "user-deny"
        ))
    .then_some(mode)
}

#[cfg(all(debug_assertions, feature = "reader-smoke"))]
fn zotero_fixture() -> Option<std::path::PathBuf> {
    if std::env::var("PDFX_SMOKE_FIXTURE").as_deref() != Ok("zotero") {
        return None;
    }
    let path = std::path::PathBuf::from(std::env::var_os("PDFX_SMOKE_ROOT").expect("fixture root"));
    assert!(
        path.parent() == Some(std::env::temp_dir().canonicalize().unwrap().as_path())
            && path.canonicalize().is_ok_and(|canonical| canonical == path)
            && path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("pdfx-z7-")
    );
    Some(path)
}

#[cfg(all(debug_assertions, feature = "reader-smoke"))]
fn smoke_path() -> std::path::PathBuf {
    use std::sync::atomic::{AtomicBool, Ordering};
    static FIRST: AtomicBool = AtomicBool::new(true);
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    if let Some(mode) = access_fixture() {
        let (generator, _) = mode.split_once('-').unwrap();
        let name = if FIRST.swap(false, Ordering::Relaxed) {
            mode
        } else {
            format!("{generator}-plain")
        };
        return base.join(format!("tests/access/{name}.pdf"));
    }
    base.join(match std::env::var("PDFX_SMOKE_FIXTURE").as_deref() {
        Ok("index") => "tests/paper.pdf",
        Ok("a1") => "target/reader-a1.pdf",
        Ok("a2") => "target/reader-a2.pdf",
        Ok("long" | "long-visible" | "long-hide" | "long-reopen") => "target/reader-long.pdf",
        Ok("units") => "tests/units.pdf",
        _ => "tests/rotations.pdf",
    })
}

#[tauri::command]
async fn open_document(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    library: State<'_, PaperLibrary>,
    key: Envelope,
    doc_id: Option<String>,
    attachment: Option<String>,
) -> Result<Response, ErrorCode> {
    authorize(&window)?;
    Cursor::new(&key)?;
    if host.epoch().checked_add(1) != Some(key.epoch) {
        return Err(ErrorCode::StaleHandle);
    }
    #[cfg(all(debug_assertions, feature = "reader-smoke"))]
    let grant = zotero_fixture().is_none().then(smoke_path);
    #[cfg(not(all(debug_assertions, feature = "reader-smoke")))]
    let grant = None;
    let expected_doc_id = doc_id.map(DocId::try_from).transpose()?;
    let authorized = if let Some(expected) = expected_doc_id
        .as_ref()
        .filter(|_| attachment.is_none() && grant.is_none())
    {
        library
            .authorized_path(expected.as_str())
            .map_err(|_| ErrorCode::Denied)?
    } else {
        None
    };
    let from_catalog = authorized.is_some();
    let snapshot = if let Some(id) = expected_doc_id
        .as_ref()
        .filter(|_| !from_catalog && grant.is_none())
    {
        window
            .state::<zotero::Source>()
            .snapshot(id.as_str().to_owned(), attachment.clone())
            .await?
    } else {
        None
    };
    let from_zotero = snapshot.is_some();
    if attachment.is_some() && !from_zotero {
        return Err(ErrorCode::Denied);
    }
    let (path, metadata_title, metadata_author, action) = if let Some((name, bytes)) = snapshot {
        tauri::async_runtime::spawn_blocking(move || {
            (
                std::path::PathBuf::from(&name),
                extract_metadata_title(&bytes),
                extract_metadata_author(&bytes),
                Action::OpenBytes(name, bytes),
            )
        })
        .await
        .map_err(|_| ErrorCode::IoFailed)?
    } else {
        let path = match grant.or(authorized) {
            Some(path) => path,
            None => rfd::AsyncFileDialog::new()
                .add_filter("PDF", &["pdf"])
                .pick_file()
                .await
                .ok_or(ErrorCode::Cancelled)?
                .path()
                .to_owned(),
        };
        tauri::async_runtime::spawn_blocking(move || {
            let bytes = metadata_bytes(&path)?;
            Ok::<_, ErrorCode>((
                path.clone(),
                extract_metadata_title(&bytes),
                extract_metadata_author(&bytes),
                Action::Open(path),
            ))
        })
        .await
        .map_err(|_| ErrorCode::IoFailed)??
    };
    // A scan or root removal may have run during the blocking metadata read.
    let still_authorized = || {
        !from_catalog
            || expected_doc_id.as_ref().is_some_and(|id| {
                library
                    .authorized_path(id.as_str())
                    .is_ok_and(|current| current.as_ref() == Some(&path))
            })
    };
    if !still_authorized() {
        return Err(ErrorCode::Denied);
    }
    let fallback_title = filename_title(&path);
    let epoch = key.epoch;
    let outcome = host.execute(key, action, Duration::from_secs(30)).await?;
    let mut initial_page = 0;
    if let Ok(Output::Opened(document)) = &outcome.result {
        if expected_doc_id
            .as_ref()
            .is_some_and(|expected| expected != &document.doc_id)
        {
            host.reset();
            return Err(ErrorCode::DocChanged);
        }
        if !still_authorized() {
            host.reset();
            return Err(ErrorCode::Denied);
        }
        let immediate_title = metadata_title.as_deref().unwrap_or(&fallback_title);
        let record = if from_zotero {
            library.record_attachment(
                document.doc_id.as_str(),
                &document.name,
                document.page_count as u32,
                immediate_title,
            )
        } else {
            library.upsert_open(
                document.doc_id.as_str(),
                &path,
                document.page_count as u32,
                immediate_title,
            )
        }
        .map_err(|_| ErrorCode::IoFailed)?;
        initial_page = record
            .page_index
            .min(document.page_count.saturating_sub(1) as u32);

        library_watch::index_opened(
            window.app_handle().clone(),
            host.inner().clone(),
            epoch,
            document,
            metadata_title,
            fallback_title,
            metadata_author,
        );
    }
    packet(outcome, "open_document", Some(initial_page))
}

#[tauri::command]
async fn render_page(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    key: Envelope,
    doc_handle: String,
    args: Render,
) -> Result<Response, ErrorCode> {
    authorize(&window)?;
    let outcome = host
        .execute(
            key,
            Action::Render { doc_handle, args },
            Duration::from_secs(10),
        )
        .await?;
    packet(outcome, "render_page", None)
}

#[tauri::command]
async fn crop_region(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    runtime: State<'_, GatewayRuntime>,
    key: Envelope,
    doc_handle: String,
    input: CropInput,
) -> Result<Response, ErrorCode> {
    authorize(&window)?;
    let document = host.current_document(key.epoch, &doc_handle)?;
    let outcome = host
        .execute(
            key,
            Action::Crop {
                doc_handle: doc_handle.clone(),
                input,
            },
            Duration::from_secs(30),
        )
        .await?;
    register_evidence(&runtime, &doc_handle, &document, &outcome)?;
    packet(outcome, "crop_region", None)
}

#[tauri::command]
async fn select_text(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    runtime: State<'_, GatewayRuntime>,
    key: Envelope,
    doc_handle: String,
    input: TextSelectionInput,
) -> Result<Response, ErrorCode> {
    authorize(&window)?;
    let document = host.current_document(key.epoch, &doc_handle)?;
    let outcome = host
        .execute(
            key,
            Action::SelectText {
                doc_handle: doc_handle.clone(),
                input,
            },
            Duration::from_secs(5),
        )
        .await?;
    register_evidence(&runtime, &doc_handle, &document, &outcome)?;
    packet(outcome, "select_text", None)
}

#[tauri::command]
fn get_document_outline(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    key: Envelope,
    doc_handle: String,
    include_entities: Option<bool>,
) -> Result<Value, ErrorCode> {
    authorize(&window)?;
    Cursor::new(&key)?;
    let document = host.current_document(key.epoch, &doc_handle)?;
    let index = host.academic_index(key.epoch, &doc_handle)?;
    Ok(json!({
        "docId": document.doc_id,
        "pageCount": document.page_count,
        "pages": (0..document.page_count).map(|page| json!({"pageIndex":page,"displayPage":page + 1})).collect::<Vec<_>>(),
        "parserVersion": index.parser_version.as_str(),
        "geometryVersion": index.geometry_version.as_str(),
        "sections": index.sections.clone(),
        "entities": if include_entities.unwrap_or(true) { json!(index.entities.clone()) } else { json!([]) },
        "references": index.references.clone(),
        "mentions": index.mentions.clone(),
    }))
}

#[tauri::command]
fn get_entity(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    key: Envelope,
    doc_handle: String,
    entity_id: String,
) -> Result<Value, ErrorCode> {
    authorize(&window)?;
    Cursor::new(&key)?;
    let document = host.current_document(key.epoch, &doc_handle)?;
    let index = host.academic_index(key.epoch, &doc_handle)?;
    let entity = index.entity(&entity_id).ok_or(ErrorCode::NotFound)?;
    Ok(json!({"docId":document.doc_id,"entity":entity,"mentions":entity.mentions}))
}

#[tauri::command]
async fn index_viewport(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    epoch: u32,
    doc_handle: String,
    revision: u32,
    first: u32,
    last: u32,
) -> Result<pdfx_pdf_worker::IndexStatus, ErrorCode> {
    authorize(&window)?;
    let status = host.viewport(epoch, &doc_handle, revision, first, last)?;
    #[cfg(all(debug_assertions, feature = "reader-smoke"))]
    if std::env::var("PDFX_SMOKE_FIXTURE").as_deref() == Ok("index")
        && (status.ready || status.error.is_some())
    {
        println!(
            "Index viewport {}",
            json!({"epoch":epoch,"revision":revision,"first":first,"last":last,"status":status})
        );
    }
    Ok(status)
}

#[tauri::command]
fn cancel_stream(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    key: Envelope,
) -> Result<bool, ErrorCode> {
    authorize(&window)?;
    Ok(host.cancel(&key))
}

#[tauri::command]
fn resolve_anchor(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    runtime: State<'_, GatewayRuntime>,
    key: Envelope,
    doc_handle: String,
    anchor_id: String,
) -> Result<Value, ErrorCode> {
    authorize(&window)?;
    if !valid_evidence_id(&anchor_id) {
        return Err(ErrorCode::BadInput);
    }
    let document = host.current_document(key.epoch, &doc_handle)?;
    let registry = runtime
        .evidence_registry
        .lock()
        .map_err(|_| ErrorCode::Busy)?;
    resolve_registered_anchor(
        &registry,
        &doc_handle,
        document.doc_id.as_str(),
        key.epoch,
        &anchor_id,
    )
}

fn resolve_registered_anchor(
    registry: &EvidenceRegistry,
    doc_handle: &str,
    doc_id: &str,
    epoch: u32,
    anchor_id: &str,
) -> Result<Value, ErrorCode> {
    if !valid_evidence_id(anchor_id) {
        return Err(ErrorCode::BadInput);
    }
    let stored = registry.records.get(anchor_id).ok_or(ErrorCode::NotFound)?;
    if stored.doc_handle != doc_handle {
        return Ok(json!({"state":"stale","reason":"anchor belongs to another document handle"}));
    }
    let record = registry
        .grounding_evidence(anchor_id)
        .ok_or(ErrorCode::NotFound)?;
    if record.doc_id != doc_id || record.epoch != epoch {
        return Ok(json!({"state":"stale","reason":"anchor belongs to another document or epoch"}));
    }
    let snapshot = GroundingSnapshot {
        anchor_id: record.anchor_id,
        doc_id: record.doc_id,
        epoch: record.epoch,
        page_index: record.page_index,
        geometry_version: record.geometry_version,
        bbox: record.bbox,
        parser_version: "grounding-v1".into(),
        text_fingerprint: pdfx_pdf_worker::sha256(record.text.as_bytes()),
        quote: None,
    };
    Ok(json!({"state":"valid","snapshot":snapshot}))
}

#[tauri::command]
fn list_backlinks(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    runtime: State<'_, GatewayRuntime>,
    key: Envelope,
    doc_handle: String,
    page_index: u32,
) -> Result<Vec<String>, ErrorCode> {
    authorize(&window)?;
    let document = host.current_document(key.epoch, &doc_handle)?;
    pdfx_contracts::PageIndex::new(page_index, document.page_count as u32)?;
    Ok(runtime
        .grounding_backlinks
        .lock()
        .map_err(|_| ErrorCode::Busy)?
        .get(&(document.doc_id.as_str().to_owned(), page_index))
        .map(|turns| turns.iter().cloned().collect())
        .unwrap_or_default())
}

// One binary response binds the terminal and the optional RGBA tile atomically.
// No global events or separate, re-usable binary identifiers.
fn packet(outcome: Outcome, phase: &str, initial_page: Option<u32>) -> Result<Response, ErrorCode> {
    let (data, pixels, error) = match outcome.result {
        Ok(Output::Opened(doc)) => {
            doc.check_access()?;
            let mut data = serde_json::to_value(doc).map_err(|_| ErrorCode::ProtocolError)?;
            if let Some(page) = initial_page {
                data["lastPageIndex"] = json!(page);
            }
            (data, Vec::new(), None)
        }
        Ok(Output::Rendered(tile, rgba)) => (json!(tile), rgba, None),
        Ok(Output::Cropped(crop, png)) => (
            json!({
                "binaryId": format!("crop_{}", outcome.envelope.request_id),
                "mime": "image/png",
                "byteLength": png.len(),
                "width": crop.width,
                "height": crop.height,
                "pixelRect": crop.pixel_rect,
                "bbox": crop.bbox,
                "pageIndex": crop.page_index,
                "geometryVersion": "visual-normalized-v1",
            }),
            png,
            None,
        ),
        Ok(Output::Selected(selection)) => (json!(selection), Vec::new(), None),
        Ok(Output::Ready(_)) => return Err(ErrorCode::ProtocolError),
        Err(code) => (
            Value::Null,
            Vec::new(),
            Some(IpcError {
                code,
                phase: phase.into(),
                retryable: matches!(
                    code,
                    ErrorCode::StreamBroken | ErrorCode::Timeout | ErrorCode::IoFailed
                ),
                retry_after_ms: None,
            }),
        ),
    };
    let header = serde_json::to_vec(&json!({
        "envelope": outcome.envelope,
        "terminal": outcome.terminal,
        "ok": error.is_none(),
        "data": data,
        "error": error
    }))
    .map_err(|_| ErrorCode::ProtocolError)?;
    #[cfg(all(debug_assertions, feature = "reader-smoke"))]
    if phase == "open_document" && access_fixture().is_some() && error.is_some() {
        assert!(data.is_null() && pixels.is_empty());
        println!("Rejected IPC {}", String::from_utf8_lossy(&header));
    }
    let mut bytes = Vec::with_capacity(4 + header.len() + pixels.len());
    bytes.extend_from_slice(&(header.len() as u32).to_be_bytes());
    bytes.extend(header);
    bytes.extend(pixels);
    Ok(Response::new(bytes))
}

fn register_evidence(
    runtime: &GatewayRuntime,
    doc_handle: &str,
    document: &pdfx_pdf_worker::Document,
    outcome: &Outcome,
) -> Result<(), ErrorCode> {
    let mut registry = runtime
        .evidence_registry
        .lock()
        .map_err(|_| ErrorCode::Busy)?;
    match &outcome.result {
        Ok(Output::Selected(selection)) => registry.register_selection(
            doc_handle,
            document.doc_id.as_str(),
            outcome.envelope.epoch,
            selection,
        )?,
        Ok(Output::Cropped(crop, png)) => registry.register_crop(
            doc_handle,
            document.doc_id.as_str(),
            outcome.envelope.epoch,
            &outcome.envelope.request_id,
            crop,
            png,
        )?,
        _ => {}
    }
    Ok(())
}

#[cfg(all(debug_assertions, feature = "reader-smoke"))]
#[tauri::command]
fn smoke_hide(window: WebviewWindow) {
    if std::env::var("PDFX_SMOKE_FIXTURE").as_deref() != Ok("long-hide") {
        return;
    }
    // Allow for IPC and window server latency. Measure real visibility in WK.
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(25));
        window.hide().unwrap();
        std::thread::sleep(Duration::from_millis(650));
        window.show().unwrap();
    });
}

#[cfg(all(debug_assertions, feature = "reader-smoke"))]
#[tauri::command]
async fn smoke_delay(ms: u64) {
    // Keep the test driver moving when WK throttles timers in an occluded window.
    tokio::time::sleep(Duration::from_millis(ms.min(1000))).await;
}

#[cfg(all(debug_assertions, feature = "reader-smoke"))]
#[tauri::command]
fn smoke_exit(app: tauri::AppHandle, passed: Option<bool>, report: String) {
    #[cfg(all(reader_trace, debug_assertions))]
    trace::landing(&report);
    println!("WebView smoke: {report}");
    if let Some(passed) = passed {
        #[cfg(all(reader_trace, debug_assertions))]
        trace::finish();
        app.exit(if passed { 0 } else { 1 });
    }
}

fn main() {
    let exe = std::env::current_exe()
        .expect("PDFX executable")
        .with_file_name("pdfx-pdf-worker");
    let engine = Supervisor::new(exe);
    engine.reset();
    let first_load = std::sync::atomic::AtomicBool::new(true);
    let warm = engine.clone();
    tauri::async_runtime::spawn(async move {
        let _ = warm.prepare().await;
    });
    let app = tauri::Builder::default();
    #[cfg(all(reader_trace, debug_assertions))]
    let app = app.activate_ignoring_other_apps(!trace::background());
    let app = app
        .setup(move |app| {
            #[cfg(all(reader_trace, debug_assertions))]
            if trace::background() {
                app.set_activation_policy(tauri::ActivationPolicy::Accessory);
                trace::show_background(&app.get_webview_window("main").unwrap());
            }
            #[cfg(all(debug_assertions, feature = "reader-smoke"))]
            let cache = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../target/reader-cache")
                .join(std::process::id().to_string());
            #[cfg(not(all(debug_assertions, feature = "reader-smoke")))]
            let cache = app.path().app_cache_dir()?.join("text");
            #[cfg(all(debug_assertions, feature = "reader-smoke"))]
            let cache = zotero_fixture().map_or(cache, |root| root.join("cache"));
            #[cfg(all(debug_assertions, feature = "reader-smoke"))]
            let catalog = cache.join("papers.sqlite");
            #[cfg(not(all(debug_assertions, feature = "reader-smoke")))]
            let catalog = app.path().app_cache_dir()?.join("papers.sqlite");
            app.add_capability(
                tauri::ipc::CapabilityBuilder::new("library-events")
                    .window("main")
                    .permission("core:event:allow-listen")
                    .permission("core:event:allow-unlisten"),
            )?;
            app.manage(library_watch::PageCache(cache.join("cache.sqlite")));
            app.manage(engine.with_cache(cache));
            app.manage(PaperLibrary::new(catalog));
            library_watch::start(app.handle().clone());
            Ok(())
        })
        .manage(zotero::Source::default())
        .manage(GatewayRuntime::default())
        .on_window_event(|window, event| {
            if matches!(event, tauri::WindowEvent::Destroyed) && window.label() == "main" {
                window.state::<Supervisor>().reset();
            }
        })
        .on_page_load(move |webview, payload| {
            if payload.event() == PageLoadEvent::Started
                && webview.label() == "main"
                && !first_load.swap(false, std::sync::atomic::Ordering::Relaxed)
            {
                webview.state::<Supervisor>().reset();
                let app = webview.app_handle().clone();
                tauri::async_runtime::spawn(async move {
                    let _ = app.state::<Supervisor>().prepare().await;
                });
            }
            #[cfg(all(debug_assertions, feature = "reader-smoke"))]
            if payload.event() == PageLoadEvent::Finished {
                if let Some(mode) = access_fixture() {
                    webview
                        .eval(format!("window.pdfxAccessFixture = '{}'", mode))
                        .unwrap();
                }
                match std::env::var("PDFX_SMOKE_FIXTURE").as_deref() {
                    Ok("long-visible") => webview.eval("window.pdfxLongMode = 'visible'").unwrap(),
                    Ok("long-hide") => webview.eval("window.pdfxLongMode = 'hide'").unwrap(),
                    Ok("long-reopen") => webview.eval("window.pdfxLongMode = 'reopen'").unwrap(),
                    _ => {}
                }
                if zotero_fixture().is_some() {
                    let mode = std::env::var("PDFX_SMOKE_MODE").unwrap();
                    webview
                        .eval(format!("window.smokeMode={};", json!(mode)))
                        .unwrap();
                    webview
                        .eval(include_str!("../../tests/zotero-smoke.js"))
                        .unwrap();
                    return;
                }
                let smoke = include_str!("../../tests/reader-smoke.js");
                #[cfg(all(reader_trace, debug_assertions))]
                if let Some(control) = trace::mode(webview.label()) {
                    webview.eval(trace::script(smoke, control)).unwrap();
                    return;
                }
                webview.eval(smoke).unwrap();
            }
        });
    #[cfg(all(debug_assertions, feature = "reader-smoke"))]
    let app = app.invoke_handler(tauri::generate_handler![
        annotations::annotations,
        annotations::verification::verify_annotation_citations,
        index_viewport,
        document_epoch,
        magpie_probe,
        magpie_models,
        magpie_load_settings,
        magpie_save_settings,
        magpie_probe_vision,
        magpie_stream,
        agent_stream,
        translate::document_glossary,
        translate::translation_preview,
        translate::translation_page,
        translate::translate_block,
        translate::translation_vision,
        translate::translate_stream,
        translate::cancel_translation,
        magpie_cancel_stream,
        zotero::zotero_refresh,
        zotero::zotero_storage,
        zotero::zotero_files,
        paper_library_list,
        paper_library_set_title,
        paper_library_update_progress,
        paper_library_remove,
        paper_library_directories,
        paper_library_pick_directory,
        paper_library_remove_directory,
        paper_library_scan,
        paper_library_set_tags,
        paper_library_set_author,
        paper_library_search,
        paper_library_save_state,
        paper_library_load_state,
        open_document,
        close_document,
        render_page,
        crop_region,
        select_text,
        get_document_outline,
        get_entity,
        cancel_stream,
        resolve_anchor,
        list_backlinks,
        #[cfg(reader_trace)]
        trace::reader_trace,
        smoke_hide,
        smoke_delay,
        smoke_exit
    ]);
    #[cfg(not(all(debug_assertions, feature = "reader-smoke")))]
    let app = app.invoke_handler(tauri::generate_handler![
        annotations::annotations,
        annotations::verification::verify_annotation_citations,
        document_epoch,
        magpie_probe,
        magpie_models,
        magpie_load_settings,
        magpie_save_settings,
        magpie_probe_vision,
        magpie_stream,
        agent_stream,
        translate::document_glossary,
        translate::translation_preview,
        translate::translation_page,
        translate::translate_block,
        translate::translation_vision,
        translate::translate_stream,
        translate::cancel_translation,
        magpie_cancel_stream,
        zotero::zotero_refresh,
        zotero::zotero_storage,
        zotero::zotero_files,
        paper_library_list,
        paper_library_set_title,
        paper_library_update_progress,
        paper_library_remove,
        paper_library_directories,
        paper_library_pick_directory,
        paper_library_remove_directory,
        paper_library_scan,
        paper_library_set_tags,
        paper_library_set_author,
        paper_library_search,
        paper_library_save_state,
        paper_library_load_state,
        index_viewport,
        open_document,
        close_document,
        render_page,
        crop_region,
        select_text,
        get_document_outline,
        get_entity,
        cancel_stream,
        resolve_anchor,
        list_backlinks
    ]);
    let context = tauri::generate_context!();
    #[cfg(all(debug_assertions, feature = "reader-smoke"))]
    let context = {
        let mut context = context;
        if zotero_fixture().is_some() {
            context.config_mut().app.windows[0].profile_identifier =
                Some(serde_json::from_str(&std::env::var("PDFX_SMOKE_PROFILE").unwrap()).unwrap());
        }
        // Keep the entire 1120 × 760 fixture viewport available on macOS.
        context.config_mut().app.windows[0].decorations = false;
        #[cfg(all(reader_trace, debug_assertions))]
        if trace::background() {
            let window = &mut context.config_mut().app.windows[0];
            window.focus = false;
            window.focusable = false;
            window.visible = false;
            window.incognito = true;
        }
        // A shown but occluded WK window can remain hidden to the page.
        // Only the visibility tests require controlled foreground exposure.
        if matches!(
            std::env::var("PDFX_SMOKE_FIXTURE").as_deref(),
            Ok("long-visible" | "long-hide")
        ) {
            context.config_mut().app.windows[0].always_on_top = true;
        }
        context.config_mut().app.windows[0].background_throttling =
            Some(tauri::utils::config::BackgroundThrottlingPolicy::Disabled);
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(120));
            eprintln!("WebView smoke timed out");
            std::process::exit(1);
        });
        context
    };
    app.run(context).expect("failed to start PDFX");
}
