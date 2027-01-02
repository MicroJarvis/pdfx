//! Translation is a single, tool-free turn bound to registered evidence or indexed text.
mod page;
pub(super) use page::*;
mod shield;
mod streams;
pub(super) use streams::{StreamKey, Streams};
#[cfg(test)]
mod tests;

use super::{
    AssistantCapability, Channel, ErrorCode, EvidenceKind, GatewayRuntime, GatewaySettings,
    Protocol, State, StreamControl, Supervisor, SyntheticVisionProbes, Value, WebviewWindow,
    assistant_models, authorize, discover_endpoint, json, load_gateway_settings,
    pdfx_settings_path, valid_agent_id,
};
use pdfx_assistant::{
    MagpieEndpoint, PromptMaterial, StreamEventKind, stream_protocol_with_history_streaming,
};
use pdfx_library::{
    PaperLibrary,
    translation::{
        Block, Edit, Glossary, normalize,
        preserves_source_style_for_target as preserves_markup_style,
    },
};
use pdfx_pdf_worker::sha256;
use serde::{Deserialize, Serialize};
use shield::Shield;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Selection {
    epoch: u32,
    doc_handle: String,
    anchors: Vec<String>,
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Route {
    origin: String,
    slot: String,
    model_id: String,
    protocol: Protocol,
}

impl Route {
    fn resolve(endpoint: &MagpieEndpoint, settings: GatewaySettings) -> Result<Self, ErrorCode> {
        settings.validate_shape()?;
        let (slot, config) = if settings.translation.model_id.is_some() {
            ("translation", settings.translation)
        } else {
            ("primary", settings.primary)
        };
        let model_id = config
            .model_id
            .filter(|id| !id.trim().is_empty())
            .ok_or(ErrorCode::NotFound)?;
        Ok(Self {
            origin: endpoint.origin().to_owned(),
            slot: slot.into(),
            model_id,
            protocol: config.protocol.unwrap_or(Protocol::AnthropicMessages),
        })
    }
}

#[derive(Serialize, Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Preview {
    route: Route,
    source: String,
    context: String,
    image_digest: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Binding {
    epoch: u32,
    doc_handle: String,
    doc_id: String,
}

impl Binding {
    fn validate(&self, current_id: &str) -> Result<(), ErrorCode> {
        if self.doc_id != current_id {
            return Err(ErrorCode::StaleHandle);
        }
        Ok(())
    }
}

#[tauri::command]
pub(super) async fn document_glossary(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    library: State<'_, PaperLibrary>,
    binding: Binding,
    edit: Option<Edit>,
) -> Result<Glossary, ErrorCode> {
    authorize(&window)?;
    let host = host.inner().clone();
    let library = library.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let doc = host.current_document(binding.epoch, &binding.doc_handle)?;
        binding.validate(doc.doc_id.as_str())?;
        doc.check_access()?;
        let result = library.glossary(doc.doc_id.as_str(), edit)?;
        if host.epoch() != binding.epoch {
            return Err(ErrorCode::StaleHandle);
        }
        Ok(result)
    })
    .await
    .map_err(|_| ErrorCode::IoFailed)?
}

fn prepare(
    host: &Supervisor,
    runtime: &GatewayRuntime,
    selection: &Selection,
) -> Result<(MagpieEndpoint, Preview, String), ErrorCode> {
    let doc = host.current_document(selection.epoch, &selection.doc_handle)?;
    doc.check_access()?;
    let endpoint = discover_endpoint(None)?.endpoint;
    let route = Route::resolve(&endpoint, load_gateway_settings(&pdfx_settings_path())?)?;
    let preview = registered_preview(
        runtime,
        selection,
        doc.doc_id.as_str(),
        route,
        |page_index, bbox, selected| {
            host.text_page(selection.epoch, &selection.doc_handle, page_index)
                .map(|page| {
                    if selected.is_none() && page.diagnostic.intersects(bbox) {
                        // A damaged crop needs explicit image consent, never send a partial transcription.
                        Default::default()
                    } else {
                        page.translation_excerpt(bbox, selected)
                    }
                })
        },
    )?;
    Ok((endpoint, preview, doc.doc_id.as_str().to_owned()))
}

fn registered_preview(
    runtime: &GatewayRuntime,
    selection: &Selection,
    doc_id: &str,
    route: Route,
    excerpt: impl Fn(u32, [f64; 4], Option<&str>) -> Result<(String, String), ErrorCode>,
) -> Result<Preview, ErrorCode> {
    let Selection {
        epoch,
        doc_handle,
        anchors,
    } = selection;
    if anchors.is_empty() || anchors.len() > 8 {
        return Err(ErrorCode::BadInput);
    }
    let mut source = Vec::new();
    let mut contexts = Vec::new();
    let mut image_digest = None;
    for (i, id) in anchors.iter().enumerate() {
        let record = runtime
            .evidence_registry
            .lock()
            .map_err(|_| ErrorCode::Busy)?
            .records
            .get(id)
            .cloned()
            .ok_or(ErrorCode::NotFound)?;
        if record.doc_handle != *doc_handle
            || record.doc_id != doc_id
            || record.epoch != *epoch
            || anchors[..i].contains(id)
        {
            return Err(ErrorCode::Denied);
        }
        let (text, context) = match record.kind {
            EvidenceKind::Text { text, .. } if id.starts_with("text_") => {
                excerpt(record.page_index, record.bbox, Some(&text))?
            }
            EvidenceKind::Image { digest } if id.starts_with("crop_") && anchors.len() == 1 => {
                // A registered crop remains previewable with no text index. Do
                // not convert a pending index or access error into image consent.
                let excerpt = match excerpt(record.page_index, record.bbox, None) {
                    Err(ErrorCode::NotFound | ErrorCode::Unsupported) => Default::default(),
                    result => result?,
                };
                if excerpt.0.trim().is_empty() {
                    image_digest = Some(digest);
                    Default::default()
                } else {
                    excerpt
                }
            }
            _ => return Err(ErrorCode::Denied),
        };
        if !text.is_empty() {
            source.push(text);
        }
        if !context.is_empty() {
            contexts.push(context);
        }
    }
    let source = source.join("\n");
    let context = contexts.join("\n");
    if source.is_empty() && image_digest.is_none() {
        return Err(ErrorCode::BadInput);
    }
    if source.len() + context.len() > 32 * 1024 {
        return Err(ErrorCode::Limit);
    }
    Ok(Preview {
        route,
        source,
        context,
        image_digest,
    })
}

#[tauri::command]
pub(super) async fn translation_preview(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    runtime: State<'_, GatewayRuntime>,
    selection: Selection,
) -> Result<Preview, ErrorCode> {
    authorize(&window)?;
    prepare(&host, &runtime, &selection).map(|(_, preview, _)| preview)
}

// Preview verification has no PNG or inference input. The streaming path
// independently checks the current catalogue again before the only POST.
#[tauri::command]
pub(super) async fn translation_vision(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    runtime: State<'_, GatewayRuntime>,
    selection: Selection,
    preview: Preview,
) -> Result<bool, ErrorCode> {
    authorize(&window)?;
    let (endpoint, registered, _) = prepare(&host, &runtime, &selection)?;
    if preview != registered || registered.image_digest.is_none() {
        return Err(ErrorCode::Conflict);
    }
    let catalogue = tauri::async_runtime::spawn_blocking(move || assistant_models(&endpoint))
        .await
        .map_err(|_| ErrorCode::Offline)??;
    host.current_document(selection.epoch, &selection.doc_handle)?;
    let route = &registered.route;
    let model = catalogue
        .data
        .iter()
        .find(|m| m.id == route.model_id)
        .ok_or(ErrorCode::NotFound)?;
    Ok(
        model.supports_protocol(route.protocol) != AssistantCapability::Unsupported
            && verified_input(
                &runtime.synthetic_vision_probes,
                route,
                model.modalities.as_ref(),
            )?,
    )
}

fn verified_input(
    probes: &SyntheticVisionProbes,
    route: &Route,
    metadata: Option<&Value>,
) -> Result<bool, ErrorCode> {
    let key = (
        route.origin.clone(),
        format!("{:?}", route.protocol),
        route.model_id.clone(),
    );
    let mut probes = probes.lock().map_err(|_| ErrorCode::Busy)?;
    if metadata.is_some_and(|v| !v.is_null()) {
        probes.remove(&key);
    }
    let probe = probes
        .get(&key)
        .copied()
        .unwrap_or(AssistantCapability::Unknown);
    Ok(accepts_crop(metadata, probe))
}

#[derive(Deserialize, Clone, Copy)]
enum Target {
    #[serde(rename = "zh")]
    Chinese,
    #[serde(rename = "en")]
    English,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Input {
    selection: Selection,
    preview: Preview,
    image_png: Option<Vec<u8>>,
    target: Target,
    key: StreamKey,
    confirm_image: bool,
    #[serde(default)]
    force: bool,
}

impl Input {
    fn material(
        &self,
        shield: &Shield,
        terms: &[(String, String)],
    ) -> Result<PromptMaterial, ErrorCode> {
        let target = match self.target {
            Target::Chinese => "Simplified Chinese",
            Target::English => "English",
        };
        let (system, text) = if let Some(digest) = &self.preview.image_digest {
            if !self.confirm_image {
                return Err(ErrorCode::Denied);
            }
            let png = self.image_png.as_deref().ok_or(ErrorCode::BadInput)?;
            if png.len() > 5 * 1024 * 1024 {
                return Err(ErrorCode::Limit);
            }
            if &sha256(png) != digest {
                return Err(ErrorCode::Denied);
            }
            (
                "Translate the visible academic text in the image. Preserve formulas, symbols and citations exactly.",
                json!({"selection":"attached crop"}),
            )
        } else {
            if self.image_png.is_some() || self.confirm_image {
                return Err(ErrorCode::Denied);
            }
            (
                "Translate only the selection field. Context is read-only. Use glossary [source, target] pairs where applicable to the target language. Copy every ⟦PXn⟧ token literally exactly once, in any natural translated order. Preserve controlled <b>...</b> and <i>...</i> formatting with balanced pairs. For Simplified Chinese, source italics may be omitted when the target typography has no useful italic face, but source bold must remain. Keep inline math commands and inequalities intact. Never include context tokens, scripts, or arbitrary HTML.",
                json!({"selection":shield.masked,"glossary":terms,"context":Shield::new(&self.preview.context,"CTX").masked}),
            )
        };
        Ok(PromptMaterial {
            system: Some(format!(
                "You are an academic translator. Target language is {target}. {system} {} Return only translated plain text.",
                pdfx_assistant::DOCUMENT_POLICY
            )),
            text: pdfx_assistant::document_data("translation", text),
            image_png: self.image_png.clone(),
            images: vec![],
            tools: vec![],
        })
    }
}

// Only image *input* support authorizes a document crop. A model may generate
// images while accepting text alone. An absent catalogue field needs a probe.
fn accepts_crop(modalities: Option<&Value>, probe: AssistantCapability) -> bool {
    let Some(metadata) = modalities.filter(|m| !m.is_null()) else {
        return probe == AssistantCapability::Supported;
    };
    let input = metadata.get("input").unwrap_or(metadata);
    let image = |v: &Value| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case("image"));
    image(input)
        || input
            .as_array()
            .is_some_and(|values| values.iter().any(image))
}

fn cache_block<'a>(
    doc: &'a str,
    target: Target,
    route: Option<&Route>,
    source: &str,
    shield: &Shield,
) -> Block<'a> {
    Block {
        doc,
        target: match target {
            Target::Chinese => "zh",
            Target::English => "en",
        },
        model_key: route
            .map(|route| json!(["translation-v8-flow", route]).to_string())
            .unwrap_or_default(),
        hash: shield.block_hash(),
        source: normalize(source),
    }
}

fn preserves_source_style(source: &str, translation: &str, target: Target) -> bool {
    preserves_markup_style(
        source,
        translation,
        match target {
            Target::Chinese => "zh",
            Target::English => "en",
        },
    )
}

// All outcomes, including preflight errors, converge on one terminal publication.
fn run(
    endpoint: &MagpieEndpoint,
    input: &Input,
    control: &StreamControl,
    probes: &SyntheticVisionProbes,
    cache: Option<(&PaperLibrary, &str)>,
    current: impl Fn() -> bool,
    mut send: impl FnMut(Value),
) {
    let route = &input.preview.route;
    let StreamKey {
        request_id,
        stream_id,
        epoch,
    } = &input.key;
    let mut seq = 0;
    let mut emit = |kind: &str, data: Value| {
        send(json!({"v":1,"requestId":request_id,"streamId":stream_id,
            "epoch":epoch,"seq":seq,"type":kind,"data":data}));
        seq += 1;
    };
    let mut cache_hit = false;
    let mut block_hash = None;
    let mut damaged = false;
    let mut translated = String::new();
    let mut execute = || -> Result<(), ErrorCode> {
        if control.is_cancelled() || !current() {
            return Err(ErrorCode::Cancelled);
        }
        let shield = Shield::new(&input.preview.source, "PX");
        let lookup =
            if let Some((library, doc)) = cache.filter(|_| input.preview.image_digest.is_none()) {
                if input.image_png.is_some() || input.confirm_image {
                    return Err(ErrorCode::Denied);
                }
                let block = cache_block(
                    doc,
                    input.target,
                    Some(route),
                    &input.preview.source,
                    &shield,
                );
                let lookup = library.lookup(&block, input.force)?;
                if control.is_cancelled() || !current() {
                    return Err(ErrorCode::Cancelled);
                }
                block_hash = Some(block.hash.clone());
                if let Some(text) = &lookup.cached {
                    cache_hit = true;
                    translated.clone_from(text);
                    emit("accepted", json!(route));
                    if control.is_cancelled() || !current() {
                        return Err(ErrorCode::Cancelled);
                    }
                    emit("delta", json!({"text":text}));
                    return Ok(());
                }
                Some((library, block, lookup))
            } else {
                None
            };
        let terms = lookup
            .as_ref()
            .map_or(&[][..], |(_, _, lookup)| lookup.terms.as_slice());
        let material = input.material(&shield, terms)?;
        let catalogue = assistant_models(endpoint)?;
        let model = catalogue
            .data
            .iter()
            .find(|m| m.id == route.model_id)
            .ok_or(ErrorCode::NotFound)?;
        if model.supports_protocol(route.protocol) == AssistantCapability::Unsupported {
            return Err(ErrorCode::Unsupported);
        }
        if material.image_png.is_some()
            && !verified_input(probes, route, model.modalities.as_ref())?
        {
            return Err(ErrorCode::Denied);
        }
        if control.is_cancelled() || !current() {
            return Err(ErrorCode::Cancelled);
        }
        emit("accepted", json!(route));
        let mut decoder = shield.decoder();
        let mut result = Err(ErrorCode::StreamBroken);
        let mut done = false;
        stream_protocol_with_history_streaming(
            endpoint,
            route.protocol,
            &route.model_id,
            &material,
            &[],
            request_id,
            stream_id,
            *epoch,
            control,
            |event| {
                if done {
                    return;
                }
                if control.is_cancelled() || !current() {
                    control.cancel();
                    result = Err(ErrorCode::Cancelled);
                    done = true;
                    return;
                }
                match &event.kind {
                    StreamEventKind::Text(delta) => match decoder.push(delta) {
                        Ok(text) if translated.len() + text.len() <= 128 * 1024 => {
                            if !text.is_empty() {
                                translated.push_str(&text);
                                emit("delta", json!({"text":text}));
                            }
                        }
                        bad => {
                            damaged = bad.is_err();
                            result = Err(if damaged {
                                ErrorCode::ProtocolError
                            } else {
                                ErrorCode::Limit
                            });
                            done = true;
                            control.cancel();
                        }
                    },
                    StreamEventKind::Thinking(_) => {}
                    terminal => {
                        done = true;
                        result = match terminal {
                            StreamEventKind::Completed => {
                                damaged = !decoder.complete();
                                if damaged || translated.trim().is_empty() {
                                    Err(ErrorCode::ProtocolError)
                                } else {
                                    Ok(())
                                }
                            }
                            StreamEventKind::Cancelled => Err(ErrorCode::Cancelled),
                            StreamEventKind::Failed(e) => Err(e.clone().into()),
                            _ => Err(ErrorCode::ProtocolError),
                        };
                    }
                }
            },
        )?;
        result?;
        if !preserves_source_style(&input.preview.source, &translated, input.target) {
            return Err(ErrorCode::ProtocolError);
        }
        if control.is_cancelled() || !current() {
            return Err(ErrorCode::Cancelled);
        }
        if let Some((library, block, lookup)) = lookup {
            library.store_translation(&block, &lookup, &translated)?;
        }
        Ok(())
    };
    let result = execute();
    let terminal = if !current()
        || result == Err(ErrorCode::Cancelled)
        || (result.is_ok() && control.is_cancelled())
    {
        json!({"state":"cancelled"})
    } else if damaged {
        json!({"state":"failed","code":"PLACEHOLDER_MISMATCH","fallback":input.preview.source})
    } else if let Err(code) = result {
        json!({"state":"failed","code":code})
    } else {
        json!({"state":"completed","text":translated,"cacheHit":cache_hit,"blockHash":block_hash})
    };
    emit("terminal", terminal);
}

#[tauri::command]
pub(super) fn cancel_translation(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    runtime: State<'_, GatewayRuntime>,
    key: StreamKey,
) -> Result<bool, ErrorCode> {
    authorize(&window)?;
    runtime
        .translation_streams
        .lock()
        .map_err(|_| ErrorCode::Busy)?
        .cancel(key, host.epoch())
}

#[tauri::command]
pub(super) async fn translate_stream(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    runtime: State<'_, GatewayRuntime>,
    library: State<'_, PaperLibrary>,
    input: Input,
    on_event: Channel<Value>,
) -> Result<(), ErrorCode> {
    authorize(&window)?;
    if input.selection.epoch != input.key.epoch {
        return Err(ErrorCode::StaleHandle);
    }
    // Reconstruct trusted material and freeze the route shown at confirmation.
    let library = library.inner().clone();
    let (endpoint, preview, doc_id) = prepare(&host, &runtime, &input.selection)?;
    if input.preview != preview {
        return Err(ErrorCode::Conflict);
    }
    publish(host, runtime, library, (endpoint, input, doc_id), on_event).await
}

async fn publish(
    host: State<'_, Supervisor>,
    runtime: State<'_, GatewayRuntime>,
    library: PaperLibrary,
    (endpoint, input, doc_id): (MagpieEndpoint, Input, String),
    on_event: Channel<Value>,
) -> Result<(), ErrorCode> {
    let probes = runtime.synthetic_vision_probes.clone();
    let key = input.key.clone();
    let control = {
        let mut streams = runtime
            .translation_streams
            .lock()
            .map_err(|_| ErrorCode::Busy)?;
        if input.selection.anchors.is_empty() {
            streams.admit(&key, host.epoch(), true)?
        } else {
            streams.register(&key, host.epoch())?
        }
    };
    let host = host.inner().clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        run(
            &endpoint,
            &input,
            &control,
            &probes,
            Some((&library, &doc_id)),
            || host.epoch() == input.selection.epoch,
            |event| {
                if on_event.send(event).is_err() {
                    control.cancel();
                }
            },
        );
    })
    .await;
    runtime
        .translation_streams
        .lock()
        .map_err(|_| ErrorCode::Busy)?
        .finish(&key);
    result.map_err(|_| ErrorCode::Offline)
}
