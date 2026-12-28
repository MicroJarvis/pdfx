use super::*;
use pdfx_assistant::SlotConfig;
use std::{
    cell::Cell,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

fn sample(route: Route) -> Input {
    Input {
        selection: Selection {
            epoch: 7,
            doc_handle: "test".into(),
            anchors: vec!["text_1".into()],
        },
        preview: Preview {
            source: "The energy is $E=mc^2$ [1].".into(),
            context: String::new(),
            image_digest: None,
            route,
        },
        key: StreamKey {
            request_id: "request".into(),
            stream_id: "stream".into(),
            epoch: 7,
        },
        confirm_image: false,
        force: false,
        image_png: None,
        target: Target::Chinese,
    }
}

fn settings(protocol: Protocol) -> GatewaySettings {
    GatewaySettings {
        translation: SlotConfig {
            model_id: Some("fast".into()),
            protocol: Some(protocol),
        },
        primary: SlotConfig {
            model_id: Some("primary".into()),
            protocol: Some(Protocol::OpenAiResponses),
        },
    }
}

#[test]
fn prefer_lightweight_only_fallback_when_unconfigured() {
    let endpoint = MagpieEndpoint::parse("127.0.0.1:3425").unwrap();
    let mut config = settings(Protocol::OpenAiChatCompletions);
    assert_eq!(
        Route::resolve(&endpoint, config.clone()).unwrap().model_id,
        "fast"
    );
    config.translation.model_id = None;
    let route = Route::resolve(&endpoint, config).unwrap();
    assert_eq!(route.slot, "primary");
    assert_eq!(route.protocol, Protocol::OpenAiResponses);
    assert_eq!(
        Route::resolve(&endpoint, GatewaySettings::default()),
        Err(ErrorCode::NotFound)
    );
}

fn request(stream: &mut TcpStream, start: &str) -> String {
    let mut reader = BufReader::new(stream);
    let mut lines = reader.by_ref().lines();
    assert!(lines.next().unwrap().unwrap().starts_with(start));
    let mut len = 0;
    for line in lines {
        let line = line.unwrap();
        if line.is_empty() {
            break;
        }
        if let Some(count) = line.to_lowercase().strip_prefix("content-length: ") {
            len = count.parse().unwrap();
        }
    }
    let mut body = vec![0; len];
    reader.read_exact(&mut body).unwrap();
    String::from_utf8(body).unwrap()
}

fn response(stream: &mut TcpStream, mime: &str, body: &str) {
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
}

fn mock(
    protocol: Protocol,
    frames: Option<String>,
) -> (MagpieEndpoint, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = MagpieEndpoint::parse(&listener.local_addr().unwrap().to_string()).unwrap();
    let handle = thread::spawn(move || serve(&listener, protocol, frames, &AtomicUsize::new(0)));
    (endpoint, handle)
}

fn serve(
    listener: &TcpListener,
    protocol: Protocol,
    frames: Option<String>,
    requests: &AtomicUsize,
) -> String {
    let verified = || {
        let (mut stream, _) = listener.accept().unwrap();
        request(&mut stream, "GET /api/hello ");
        requests.fetch_add(1, Ordering::SeqCst);
        response(
            &mut stream,
            "application/json",
            r#"{"name":"magpie","version":"mock"}"#,
        );
        stream
    };
    let mut catalogue = verified();
    request(&mut catalogue, "GET /v1/models ");
    requests.fetch_add(1, Ordering::SeqCst);
    response(
        &mut catalogue,
        "application/json",
        r#"{"data":[{"id":"fast"}]}"#,
    );
    let Some(frames) = frames else {
        return String::new();
    };
    let mut stream = verified();
    let body = request(&mut stream, &format!("POST {} ", protocol.path()));
    requests.fetch_add(1, Ordering::SeqCst);
    response(&mut stream, "text/event-stream", &frames);
    body
}

fn frames(protocol: Protocol, text: &str, complete: bool) -> String {
    let mut out = String::new();
    for chunk in ["能量为", text] {
        let (name, value) = match protocol {
            Protocol::AnthropicMessages => ("content_block_delta", json!({"delta":{"text":chunk}})),
            Protocol::OpenAiResponses => ("response.output_text.delta", json!({"delta":chunk})),
            Protocol::OpenAiChatCompletions => {
                ("message", json!({"choices":[{"delta":{"content":chunk}}]}))
            }
        };
        out.push_str(&format!("event: {name}\ndata: {value}\n\n"));
    }
    if complete {
        out.push_str(match protocol {
            Protocol::AnthropicMessages => "event: message_stop\ndata: {}\n\n",
            Protocol::OpenAiResponses => "event: response.completed\ndata: {}\n\n",
            Protocol::OpenAiChatCompletions => "data: [DONE]\n\n",
        });
    }
    out
}

fn replay(protocol: Protocol, reply: &str, mode: &str) -> Vec<Value> {
    let (endpoint, server) = mock(protocol, Some(frames(protocol, reply, mode != "broken")));
    let mut input = sample(Route::resolve(&endpoint, settings(protocol)).unwrap());
    input.preview.context = "In Fig. 1 the energy is $E=mc^2$ [1].".into();
    let control = StreamControl::new();
    let current = Cell::new(true);
    let mut events = vec![];
    run(
        &endpoint,
        &input,
        &control,
        &SyntheticVisionProbes::default(),
        None,
        || current.get(),
        |event| {
            if event["type"] == "delta" {
                if mode == "cancel" {
                    control.cancel();
                }
                if mode == "stale" {
                    current.set(false);
                }
            }
            events.push(event);
        },
    );
    let body = server.join().unwrap();
    assert!(body.contains("⟦PX0⟧") && body.contains("⟦CTX0⟧"));
    assert!(!body.contains("E=mc") && !body.contains("[1]") && !body.contains("tools"));
    for (i, event) in events.iter().enumerate() {
        assert_eq!(event["seq"], i);
        assert_eq!(event["epoch"], 7);
        assert_eq!(event["requestId"], "request");
        assert_eq!(event["streamId"], "stream");
        assert_eq!(event["type"] == "terminal", i + 1 == events.len());
    }
    assert_eq!(events[0]["data"]["slot"], "translation");
    assert_eq!(events[0]["data"]["modelId"], "fast");
    events
}

#[test]
fn verified_loopback_translates_on_all_three_protocols() {
    for protocol in [
        Protocol::AnthropicMessages,
        Protocol::OpenAiResponses,
        Protocol::OpenAiChatCompletions,
    ] {
        let events = replay(protocol, "⟦PX0⟧ ⟦PX1⟧。", "ok");
        assert_eq!(events[1]["data"]["text"], "能量为");
        assert_eq!(
            events.last().unwrap()["data"],
            json!({"state":"completed","cacheHit":false,"blockHash":null,"text":"能量为$E=mc^2$ [1]。"})
        );
    }
}

#[test]
fn cancellation_epoch_switch_and_broken_stream_each_end_once() {
    for mode in ["cancel", "stale", "broken"] {
        let events = replay(Protocol::OpenAiResponses, "⟦PX0⟧ ⟦PX1⟧", mode);
        let terminal = &events.last().unwrap()["data"];
        if mode == "broken" {
            assert_eq!(terminal["code"], "STREAM_BROKEN");
        } else {
            assert_eq!(events.len(), 3);
            assert_eq!(terminal["state"], "cancelled");
        }
    }
}

#[test]
fn damaged_translation_only_returns_original_as_fallback() {
    for reply in ["⟦PX0⟧", "⟦PX0⟧ ⟦PX2⟧"] {
        let events = replay(Protocol::AnthropicMessages, reply, "ok");
        assert_eq!(
            events.last().unwrap()["data"],
            json!({"state":"failed","code":"PLACEHOLDER_MISMATCH","fallback":"The energy is $E=mc^2$ [1]."})
        );
    }
}

#[test]
fn output_only_images_and_explicit_text_only_override_cached_probe() {
    for metadata in [
        json!({"output":["image"]}),
        json!({"input":["text"],"output":["image"]}),
        json!(["text"]),
    ] {
        assert!(!accepts_crop(
            Some(&metadata),
            AssistantCapability::Supported
        ));
    }
    assert!(accepts_crop(
        Some(&json!({"input":["text","image"]})),
        AssistantCapability::Unknown
    ));
}

#[test]
fn registered_crop_without_text_can_be_previewed_but_stale_and_denied_cannot() {
    let runtime = GatewayRuntime::default();
    let endpoint = MagpieEndpoint::parse("127.0.0.1:3425").unwrap();
    let route = || Route::resolve(&endpoint, settings(Protocol::OpenAiResponses)).unwrap();
    let png = pdfx_assistant::synthetic_probe_png();
    let crop = pdfx_pdf_worker::wire::Crop {
        page_index: 0,
        pixel_rect: [0, 0, 1, 1],
        width: 1,
        height: 1,
        bbox: [0., 0., 0.2, 0.3],
        byte_length: png.len(),
    };
    runtime
        .evidence_registry
        .lock()
        .unwrap()
        .register_crop("h", "doc", 7, "sample", &crop, png)
        .unwrap();
    let selection = Selection {
        doc_handle: "h".into(),
        epoch: 7,
        anchors: vec!["crop_sample".into()],
    };
    for empty in [
        Ok(Default::default()),
        Err(ErrorCode::NotFound),
        Err(ErrorCode::Unsupported),
    ] {
        let preview = registered_preview(&runtime, &selection, "doc", route(), |_, _, _| {
            empty.clone()
        })
        .unwrap();
        assert_eq!(preview.image_digest, Some(sha256(png)));
        assert!(preview.source.is_empty());
    }
    let preview = registered_preview(&runtime, &selection, "doc", route(), |_, _, _| {
        Ok(("ink".into(), "context".into()))
    })
    .unwrap();
    assert!(preview.image_digest.is_none());
    for error in [ErrorCode::Denied, ErrorCode::StaleHandle, ErrorCode::Busy] {
        assert_eq!(
            registered_preview(&runtime, &selection, "doc", route(), |_, _, _| Err(error)),
            Err(error)
        );
    }
    assert_eq!(
        registered_preview(
            &runtime,
            &selection,
            "other",
            route(),
            |_, _, _| unreachable!()
        ),
        Err(ErrorCode::Denied)
    );
}

#[test]
fn catalogue_support_is_not_a_persistent_synthetic_probe() {
    let probes = SyntheticVisionProbes::default();
    let endpoint = MagpieEndpoint::parse("127.0.0.1:3425").unwrap();
    let route = Route::resolve(&endpoint, settings(Protocol::OpenAiResponses)).unwrap();
    let allowed = |metadata: Option<&Value>| verified_input(&probes, &route, metadata).unwrap();
    assert!(allowed(Some(&json!({"input":["image"]}))));
    assert!(!allowed(None));
    let key = (
        route.origin.clone(),
        format!("{:?}", route.protocol),
        route.model_id.clone(),
    );
    probes
        .lock()
        .unwrap()
        .insert(key, AssistantCapability::Supported);
    assert!(allowed(None));
    assert!(!allowed(Some(&json!({"input":["text"]}))));
    assert!(!allowed(None));
}

#[test]
fn no_text_requires_verified_vision_and_exact_crop() {
    let protocol = Protocol::OpenAiChatCompletions;
    for allowed in [false, true] {
        let (endpoint, server) = mock(protocol, allowed.then(|| frames(protocol, "质量", true)));
        let mut input = sample(Route::resolve(&endpoint, settings(protocol)).unwrap());
        let png = pdfx_assistant::synthetic_probe_png();
        input.preview.source.clear();
        input.preview.image_digest = Some(sha256(png));
        input.image_png = Some(png.to_vec());
        assert!(matches!(
            input.material(&Shield::default(), &[]),
            Err(ErrorCode::Denied)
        ));
        input.confirm_image = true;
        input.image_png = Some(vec![1, 2]);
        assert!(matches!(
            input.material(&Shield::default(), &[]),
            Err(ErrorCode::Denied)
        ));
        input.image_png = Some(png.to_vec());
        let mut events = vec![];
        let probes = SyntheticVisionProbes::default();
        if allowed {
            let route = &input.preview.route;
            probes.lock().unwrap().insert(
                (
                    route.origin.clone(),
                    format!("{:?}", route.protocol),
                    route.model_id.clone(),
                ),
                AssistantCapability::Supported,
            );
        }
        run(
            &endpoint,
            &input,
            &StreamControl::new(),
            &probes,
            None,
            || true,
            |e| events.push(e),
        );
        let body = server.join().unwrap();
        if allowed {
            assert!(body.contains("data:image/png;base64,"));
            assert_eq!(events.last().unwrap()["data"]["state"], "completed");
        } else {
            assert!(body.is_empty());
            assert_eq!(events[0]["data"]["code"], "DENIED");
        }
    }
}

#[test]
#[ignore = "explicit opt-in only: sends one synthetic sentence to local Magpie"]
fn live_academic_translation() {
    let endpoint = MagpieEndpoint::parse("127.0.0.1:3425").unwrap();
    let route = Route::resolve(
        &endpoint,
        load_gateway_settings(&pdfx_settings_path()).unwrap(),
    )
    .unwrap();
    let input = sample(route);
    let mut events = vec![];
    run(
        &endpoint,
        &input,
        &StreamControl::new(),
        &SyntheticVisionProbes::default(),
        None,
        || true,
        |event| events.push(event),
    );
    let terminal = &events.last().unwrap()["data"];
    println!(
        "{:?} {} -> {}",
        input.preview.route, input.preview.source, terminal
    );
    assert_eq!(terminal["state"], "completed");
    let text = terminal["text"].as_str().unwrap();
    assert!(text.contains("$E=mc^2$") && text.contains("[1]"));
}

#[test]
fn stale_glossary_binding_and_protected_whitespace() {
    let binding = Binding {
        epoch: 7,
        doc_handle: "test".into(),
        doc_id: "old".into(),
    };
    assert_eq!(binding.validate("new"), Err(ErrorCode::StaleHandle));
    let hash = |s| Shield::new(s, "PX").block_hash();
    assert_eq!(hash("The  cat"), hash("The cat"));
    assert_ne!(hash("The $x + y$"), hash("The $x  + y$"));
}

#[test]
fn persistent_hits_and_unrelated_edits_skip_every_http_request() {
    use pdfx_library::translation::Rule;
    let protocol = Protocol::OpenAiResponses;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let path = std::env::temp_dir().join(format!(
        "pdfx-translate-{}-{}.sqlite",
        std::process::id(),
        addr.port()
    ));
    let endpoint = MagpieEndpoint::parse(&addr.to_string()).unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let requests = count.clone();
    let server = thread::spawn(move || {
        ["甲", "乙", "丙", "丁", "戊", "己", "庚"].map(|answer| {
            serve(
                &listener,
                protocol,
                Some(frames(protocol, answer, true)),
                &requests,
            )
        })
    });
    let translate = |doc: &str, source: &str, force: bool, hit: bool, answer: &str| {
        let mut input = sample(Route::resolve(&endpoint, settings(protocol)).unwrap());
        input.preview.source = source.into();
        input.preview.context = "The neural network.".into();
        input.force = force;
        let mut events = vec![];
        let before = count.load(Ordering::SeqCst);
        run(
            &endpoint,
            &input,
            &StreamControl::new(),
            &SyntheticVisionProbes::default(),
            Some((&PaperLibrary::new(path.clone()), doc)),
            || true,
            |event| events.push(event),
        );
        let calls = count.load(Ordering::SeqCst) - before;
        println!("{doc} {source} force={force} cacheHit={hit} HTTP={calls}");
        assert_eq!(calls, if hit { 0 } else { 4 });
        let terminal = &events.last().unwrap()["data"];
        assert_eq!(terminal["state"], "completed", "{events:?}");
        assert_eq!(terminal["cacheHit"], hit);
        assert_eq!(terminal["text"], format!("能量为{answer}"));
        assert_eq!(terminal["blockHash"].as_str().unwrap().len(), 64);
        if hit {
            assert_eq!(events.len(), 3);
            assert_eq!(events[1]["data"]["text"], terminal["text"]);
        }
    };
    let a = "A baseline study.";
    let b = "A separate paragraph.";
    translate("first", a, false, false, "甲");
    translate("first", "A  baseline study.", false, true, "甲");
    translate("first", b, false, false, "乙");
    let result = PaperLibrary::new(path.clone())
        .glossary(
            "first",
            Some(Edit {
                expected_version: 0,
                previous: Some("baseline".into()),
                visible_block: None,
                replacement: Some(Rule {
                    source_term: "baseline".into(),
                    target_term: "基准".into(),
                    case_sensitive: false,
                    whole_word: true,
                }),
            }),
        )
        .unwrap();
    assert_eq!(result.invalidated, 1);
    translate("first", b, false, true, "乙");
    translate("first", a, false, false, "丙");
    translate("first", a, true, false, "丁");
    translate("first", a, false, true, "丁");
    translate("other", a, false, false, "戊");
    let lib = PaperLibrary::new(path.clone());
    for (version, answer) in [(1, "己"), (2, "庚")] {
        let add = version == 2;
        let edit = Edit {
            expected_version: version,
            previous: (!add).then(|| "baseline".into()),
            replacement: add.then(|| Rule {
                source_term: "study".into(),
                target_term: "研究".into(),
                case_sensitive: false,
                whole_word: true,
            }),
            visible_block: None,
        };
        let changed = lib.glossary("first", Some(edit)).unwrap();
        assert_eq!(changed.invalidated, 1);
        translate("first", b, false, true, "乙");
        translate("first", a, false, false, answer);
        translate("first", a, false, true, answer);
    }
    let prompts = server.join().unwrap();
    assert!(!prompts[5].contains("基准") && prompts[6].contains("研究"));
    assert!(prompts[0].contains("基线") && prompts[4].contains("基线"));
    assert!(!prompts[1].contains("基线"));
    assert!(prompts[2].contains("基准") && prompts[3].contains("基准"));
    assert!(prompts.iter().all(|body| !body.contains("神经网络")));
    std::fs::remove_file(path).unwrap();
}
