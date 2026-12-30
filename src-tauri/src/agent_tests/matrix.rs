//! Scripted responses and independent outbound checks live in gateway.py.
use super::*;
use pdfx_assistant::{
    GatewayError, MagpieEndpoint, PromptMaterial, SlotConfig, StreamEventKind as Kind,
    stream_protocol_with_history_streaming,
};
use std::{fs, path::Path, time::Instant};

fn interruption(endpoint: &MagpieEndpoint, protocol: Protocol, model: &str, cancel: bool) {
    let control = StreamControl::new();
    let start = Instant::now();
    let mut observed = vec![];
    let events = stream_protocol_with_history_streaming(
        endpoint,
        protocol,
        model,
        &PromptMaterial {
            text: if cancel { "cancel" } else { "timeout" }.into(),
            ..Default::default()
        },
        &[],
        "request",
        "stream",
        1,
        &control,
        |e| {
            observed.push(e.clone());
            if cancel && matches!(e.kind, Kind::Text(_)) {
                control.cancel()
            }
        },
    )
    .unwrap();
    assert_eq!(events, observed);
    let kinds = events.into_iter().map(|e| e.kind).collect::<Vec<_>>();
    if cancel {
        assert_eq!(kinds, [Kind::Text("ready".into()), Kind::Cancelled]);
    } else {
        assert_eq!(kinds, [Kind::Failed(GatewayError::Timeout)]);
        assert!((45..55).contains(&start.elapsed().as_secs()));
    }
    println!("{protocol:?} {model} cancel={cancel} {:?}", start.elapsed());
}

#[tokio::test]
#[ignore = "python3 tests/acceptance/run.py"]
async fn gateway_matrix() {
    let port = std::env::var("PDFX_MATRIX_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    assert_ne!(port, 3425);
    assert!(MagpieEndpoint::parse(&format!("192.0.2.1:{port}")).is_err());
    let endpoint = MagpieEndpoint::parse(&format!("127.0.0.1:{port}")).unwrap();
    assert_eq!(assistant_models(&endpoint), Err(GatewayError::WrongService));
    let catalogue = assistant_models(&endpoint).unwrap();
    let dir = std::env::var("PDFX_GOLDEN_ROOT").unwrap();
    let root = Path::new(&dir);
    let exe = std::env::var_os("PDFX_SECURITY_TEST_WORKER").unwrap();
    let host = Supervisor::new(exe.into()).with_cache(root.join("matrix"));
    let key = |name: &str| Envelope {
        v: 1,
        request_id: name.into(),
        stream_id: name.into(),
        epoch: 1,
        seq: 0,
    };
    let Output::Opened(doc) = host
        .execute(
            key("doc"),
            Action::Open(root.join("01.pdf")),
            Duration::from_secs(15),
        )
        .await
        .unwrap()
        .result
        .unwrap()
    else {
        panic!()
    };
    let id = doc.doc_id.as_str();
    let handle = &doc.doc_handle;
    let start = Instant::now();
    loop {
        let status = host.viewport(1, handle, 1, 0, 3).unwrap();
        assert!(status.error.is_none() && start.elapsed() < Duration::from_secs(10));
        if status.ready && status.pages == 4 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let index = host.academic_index(1, handle).unwrap();
    let library = PaperLibrary::new(root.join("matrix.sqlite"));
    library
        .upsert_open(id, &root.join("01.pdf"), 4, "Synthetic vision")
        .unwrap();
    let measured: Value = serde_json::from_slice(&fs::read(root.join("1.json")).unwrap()).unwrap();
    let bbox = measured["targets"]["crop"]["bbox"].clone();
    let Output::Cropped(crop, png) = host
        .execute(
            key("patch"),
            Action::Crop {
                doc_handle: handle.clone(),
                input: CropInput {
                    page_index: 1,
                    geometry_version: GeometryVersion::VisualNormalizedV1,
                    bbox: serde_json::from_value(bbox).unwrap(),
                    dpi: 288,
                },
            },
            Duration::from_secs(10),
        )
        .await
        .unwrap()
        .result
        .unwrap()
    else {
        panic!()
    };
    let pill = AgentContextPill {
        id: "crop_patch".into(),
        label: "Patch".into(),
        kind: AgentContextKind::Image,
        doc_id: doc.doc_id.clone(),
        page_index: Some(1),
        geometry_version: Some(GeometryVersion::VisualNormalizedV1),
        bbox: Some(crop.bbox),
        text: None,
        image_png: Some(png.clone()),
    };
    let mut timeouts = vec![];
    for protocol in [
        Protocol::AnthropicMessages,
        Protocol::OpenAiResponses,
        Protocol::OpenAiChatCompletions,
    ] {
        let slot = |id: &str| SlotConfig {
            model_id: Some(id.into()),
            protocol: Some(protocol),
        };
        let settings = GatewaySettings {
            primary: slot("group/primary"),
            translation: slot("group/light"),
            endpoint: None,
        };
        settings.validate(&catalogue).unwrap();
        let path = root.join("routes.json");
        save_gateway_settings(&path, &settings).unwrap();
        let persisted = load_gateway_settings(&path).unwrap();
        assert_eq!(persisted, settings);
        for slot in [persisted.primary, persisted.translation] {
            let model = slot.model_id.unwrap();
            let protocol = slot.protocol.unwrap();
            let route = catalogue.data.iter().find(|r| r.id == model).unwrap();
            assert_eq!(
                route.tool_capability(protocol),
                AssistantCapability::Supported
            );
            let probe = assistant_probe_vision(
                &endpoint,
                protocol,
                &model,
                "probe",
                "vision",
                1,
                &StreamControl::new(),
            )
            .unwrap();
            assert_eq!(probe.capability, AssistantCapability::Supported);
            let registry = Mutex::new(EvidenceRegistry::default());
            registry
                .lock()
                .unwrap()
                .register_crop(handle, id, 1, "patch", &crop, &png)
                .unwrap();
            let confirmed = [pill.id.clone()];
            let grant = |allow, ids: &[String]| {
                validate_agent_pills(
                    std::slice::from_ref(&pill),
                    &doc,
                    0,
                    &registry,
                    handle,
                    1,
                    "turn",
                    allow,
                    ids,
                )
            };
            assert!(grant(true, &[]).is_err());
            assert!(grant(false, &confirmed).is_err());
            let (cards, images, anchors) = grant(true, &confirmed).unwrap();
            let (card, mut grounding) = build_document_context_card(
                &host,
                &library,
                &doc,
                1,
                0,
                "turn",
                &registry,
                Some(&index),
            )
            .unwrap();
            grounding.extend(anchors);
            let material = agent_material("check-23", &card, cards, images, true);
            let session = AgentSession {
                doc_id: id.to_string(),
                doc_handle: handle.clone(),
                epoch: 1,
                page_count: 4,
                current_page: 0,
                allowed_pages: BTreeSet::from([0, 1]),
                ..session()
            };
            let events = run_agent_loop(
                &endpoint,
                protocol,
                &model,
                &material,
                "ask",
                "answer",
                1,
                1,
                &StreamControl::new(),
                &host,
                || host.check_document(1, handle, id),
                &session,
                "turn",
                card,
                grounding,
                Some(&registry),
                None,
                Some(index.clone()),
            )
            .unwrap();
            for (i, event) in events.iter().enumerate() {
                assert_eq!(event["seq"], i);
                assert_eq!(event["type"] == "terminal", i + 1 == events.len());
            }
            assert_eq!(
                events.last().unwrap()["data"]["state"],
                "completed",
                "{protocol:?} {model}"
            );
            assert!(
                events
                    .iter()
                    .any(|e| e["type"] == "activity" && e["data"]["text"] == "reason")
            );
            for (name, n) in [
                ("tool_pending", 1),
                ("tool_result", 1),
                ("grounding", 1),
                ("delta", 2),
            ] {
                assert_eq!(
                    events.iter().filter(|e| e["type"] == name).count(),
                    n,
                    "{name}"
                );
            }
            let citations =
                events.iter().find(|e| e["type"] == "grounding").unwrap()["data"]["citations"]
                    .as_array()
                    .unwrap();
            assert_eq!(citations.len(), 3);
            for (n, anchor) in ["p1_b0", "crop_patch"].into_iter().enumerate() {
                assert_eq!(citations[n]["state"], "valid");
                assert_eq!(citations[n]["snapshot"]["anchorId"], anchor);
                assert_eq!(citations[n]["snapshot"]["pageIndex"], 1);
                let resolved =
                    resolve_registered_anchor(&registry.lock().unwrap(), handle, id, 1, anchor)
                        .unwrap();
                assert_eq!(
                    resolved["snapshot"]["bbox"],
                    citations[n]["snapshot"]["bbox"]
                );
            }
            assert!(citations[2]["snapshot"].is_null() && citations[2]["state"] != "valid");
            interruption(&endpoint, protocol, &model, true);
            let ep = endpoint.clone();
            timeouts.push(thread::spawn(move || {
                interruption(&ep, protocol, &model, false)
            }));
        }
    }
    for t in timeouts {
        t.join().unwrap()
    }
    host.reset();
}
