//! The renderer can request an indexed paragraph by ordinal and digest only.
//! Rust rebuilds source and context and checks the route shown by the view.
use super::*;
use pdfx_pdf_worker::Paragraph;

const BOLD_OPEN: &str = "<b>";
const BOLD_CLOSE: &str = "</b>";
const ITALIC_OPEN: &str = "<i>";
const ITALIC_CLOSE: &str = "</i>";

fn marked_source(paragraph: &Paragraph) -> String {
    let mut out = String::with_capacity(paragraph.source.len() + paragraph.styles.len() * 24);
    let mut cursor = 0;
    for style in &paragraph.styles {
        if style.start < cursor || style.end > paragraph.source.len() || style.start >= style.end {
            continue;
        }
        out.push_str(&paragraph.source[cursor..style.start]);
        let text = &paragraph.source[style.start..style.end];
        if style.math {
            // Math is shielded as a whole expression. Style markers are
            // deliberately omitted because formulas must survive byte-for-byte.
            // A PDFium math flag occasionally lands on an isolated comma or
            // sentence mark at a run boundary. Keep ordinary punctuation as
            // prose so it cannot become a standalone formula node.
            let math = text.trim();
            if math.is_empty() || math.chars().all(|ch| ",.;:!?，。；：！？".contains(ch)) {
                out.push_str(text);
            } else {
                out.push_str(r"\(");
                out.push_str(text);
                out.push_str(r"\)");
            }
        } else {
            if style.bold {
                out.push_str(BOLD_OPEN);
            }
            if style.italic {
                out.push_str(ITALIC_OPEN);
            }
            out.push_str(text);
            if style.italic {
                out.push_str(ITALIC_CLOSE);
            }
            if style.bold {
                out.push_str(BOLD_CLOSE);
            }
        }
        cursor = style.end;
    }
    out.push_str(&paragraph.source[cursor..]);
    out
}

fn read(host: &Supervisor, binding: &Binding, index: u32) -> Result<Vec<Paragraph>, ErrorCode> {
    host.translation_blocks(binding.epoch, &binding.doc_handle, &binding.doc_id, index)
}

fn configured() -> Result<(MagpieEndpoint, Route), ErrorCode> {
    let endpoint = discover_endpoint(None)?.endpoint;
    let route = Route::resolve(&endpoint, load_gateway_settings(&pdfx_settings_path())?)?;
    Ok((endpoint, route))
}

pub(super) fn plan(
    library: &PaperLibrary,
    doc: &str,
    index: u32,
    route: Option<&Route>,
    paragraphs: Vec<Paragraph>,
) -> Result<Value, ErrorCode> {
    let blocks: Vec<_> = paragraphs
        .iter()
        .map(|p| {
            cache_block(
                doc,
                Target::Chinese,
                route,
                &marked_source(p),
                &Shield::new(&marked_source(p), "PX"),
            )
        })
        .collect();
    let lookups = library.lookup_many(doc, &blocks, false)?;
    let mut budget = 4 * 1024 * 1024usize;
    let entries: Vec<_> = paragraphs
        .into_iter()
        .zip(blocks)
        .zip(lookups)
        .map(|((p, b), info)| {
            // Oversized cached replies can still travel individually on the stream.
            let cached = info.cached.filter(|text| {
                if text.len() > budget {
                    return false;
                }
                budget -= text.len();
                true
            });
            json!({"bbox":p.bbox,"lines":p.lines,"limits":p.limits,"turn":p.turn,"columnId":p.column_id,
            "columnInterval":p.column_interval,"heading":p.heading,"hash":b.hash,
            "terms":sha256(json!(info.terms).to_string().as_bytes()),"cached":cached})
        })
        .collect();
    Ok(
        json!({"geometryVersion":pdfx_contracts::GeometryVersion::VisualNormalizedV1,"parserVersion":"academic-structure-v3",
            "geometryDigest":sha256(serde_json::to_string(&entries).unwrap_or_default().as_bytes()),
            "pageIndex":index,"route":route,"blocks":entries}),
    )
}

#[tauri::command]
pub(crate) async fn translation_page(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    library: State<'_, PaperLibrary>,
    binding: Binding,
    page_index: u32,
) -> Result<Value, ErrorCode> {
    authorize(&window)?;
    let host = host.inner().clone();
    let library = library.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let paragraphs = read(&host, &binding, page_index)?;
        let route = configured().ok().map(|(_, route)| route);
        let result = plan(
            &library,
            &binding.doc_id,
            page_index,
            route.as_ref(),
            paragraphs,
        )?;
        if host.epoch() != binding.epoch {
            return Err(ErrorCode::StaleHandle);
        }
        Ok(result)
    })
    .await
    .map_err(|_| ErrorCode::IoFailed)?
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Address {
    binding: Binding,
    page_index: u32,
    ordinal: usize,
    hash: String,
    route: Route,
    key: StreamKey,
}

impl Address {
    pub(super) fn prepare(
        self,
        paragraphs: Vec<Paragraph>,
        route: Route,
    ) -> Result<Input, ErrorCode> {
        if self.key.epoch != self.binding.epoch {
            return Err(ErrorCode::StaleHandle);
        }
        let p = paragraphs
            .into_iter()
            .nth(self.ordinal)
            .ok_or(ErrorCode::BadInput)?;
        let source = marked_source(&p);
        if route != self.route || Shield::new(&source, "PX").block_hash() != self.hash {
            return Err(ErrorCode::Conflict);
        }
        Ok(Input {
            selection: Selection {
                epoch: self.key.epoch,
                doc_handle: self.binding.doc_handle,
                anchors: vec![],
            },
            preview: Preview {
                source,
                context: p.context,
                image_digest: None,
                route,
            },
            key: self.key,
            image_png: None,
            confirm_image: false,
            force: false,
            target: Target::Chinese,
        })
    }
}

#[tauri::command]
pub(crate) async fn translate_block(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    runtime: State<'_, GatewayRuntime>,
    library: State<'_, PaperLibrary>,
    input: Address,
    on_event: Channel<Value>,
) -> Result<(), ErrorCode> {
    authorize(&window)?;
    let supervisor = host.inner().clone();
    let prepared = tauri::async_runtime::spawn_blocking(move || {
        let paragraphs = read(&supervisor, &input.binding, input.page_index)?;
        let (endpoint, route) = configured()?;
        let doc = input.binding.doc_id.clone();
        Ok::<_, ErrorCode>((endpoint, input.prepare(paragraphs, route)?, doc))
    })
    .await
    .map_err(|_| ErrorCode::IoFailed)??;
    publish(host, runtime, library.inner().clone(), prepared, on_event).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marked_source_uses_live_tags_and_preserves_math_fragments() {
        let paragraph = Paragraph {
            source: "Bold italic S − ,".into(),
            context: String::new(),
            bbox: [0., 0., 1., 1.],
            lines: vec![[0., 0., 1., 0.1]],
            limits: vec![],
            turn: 0,
            column_id: 0,
            column_interval: [0., 1.],
            heading: false,
            styles: vec![
                pdfx_pdf_worker::InlineStyle {
                    start: 0,
                    end: 4,
                    bold: true,
                    italic: false,
                    math: false,
                },
                pdfx_pdf_worker::InlineStyle {
                    start: 5,
                    end: 11,
                    bold: false,
                    italic: true,
                    math: false,
                },
                pdfx_pdf_worker::InlineStyle {
                    start: 12,
                    end: 17,
                    bold: false,
                    italic: false,
                    math: true,
                },
            ],
        };
        let source = marked_source(&paragraph);
        assert!(source.contains("<b>Bold</b>"));
        assert!(source.contains("<i>italic</i>"));
        assert!(source.contains(r"\(S −\)"));
        assert!(source.ends_with(" ,"));
        assert!(!source.contains("PDFX_BOLD") && !source.contains("PDFX_ITALIC"));
    }

    #[test]
    fn marked_source_distinguishes_prose_emphasis_from_math_atoms_and_captions() {
        let paragraph = Paragraph {
            source:
                "Bold p d q S arg min [83] (0, 1)^⊤ and approaches the free-space pole (0, -1)^⊤"
                    .into(),
            context: String::new(),
            bbox: [0., 0., 1., 1.],
            lines: vec![[0., 0., 1., 0.1]],
            limits: vec![],
            turn: 0,
            column_id: 0,
            column_interval: [0., 1.],
            heading: false,
            styles: vec![
                pdfx_pdf_worker::InlineStyle {
                    start: 0,
                    end: 4,
                    bold: true,
                    italic: false,
                    math: false,
                },
                pdfx_pdf_worker::InlineStyle {
                    start: 5,
                    end: 6,
                    bold: true,
                    italic: true,
                    math: true,
                },
                pdfx_pdf_worker::InlineStyle {
                    start: 7,
                    end: 8,
                    bold: true,
                    italic: true,
                    math: true,
                },
                pdfx_pdf_worker::InlineStyle {
                    start: 9,
                    end: 10,
                    bold: true,
                    italic: true,
                    math: true,
                },
                pdfx_pdf_worker::InlineStyle {
                    start: 11,
                    end: 12,
                    bold: false,
                    italic: true,
                    math: true,
                },
            ],
        };
        let source = marked_source(&paragraph);
        assert!(source.starts_with("<b>Bold</b> \\(p\\) \\(d\\) \\(q\\) \\(S\\) arg min [83]"));
        assert!(source.contains("and approaches the free-space pole"));
        assert!(!source.contains("<b>p</b>") && !source.contains("<i>S</i>"));
        let shield = Shield::new(&source, "PX");
        assert!(shield.masked.contains("<b>Bold</b>"));
        assert!(!shield.masked.contains("<b>⟦PX"));
    }
}
