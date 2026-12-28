use super::*;
use pdfx_contracts::stream::Envelope;
use pdfx_library::PaperLibrary;
use pdfx_pdf_worker::{Action, Output, sha256};
use std::time::Duration;

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        // Concurrent tests can observe the same system clock tick.
        let root = std::env::temp_dir().join(format!(
            "pdfx-annotations-{}-{:?}-{}",
            std::process::id(),
            std::thread::current().id(),
            stamp()
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const PDF_HASH: &str = "426377988a1ac61fb58b5e0b323b22216f5853e0ccee2c9d6988a891fe286a2a";

fn identity(hash: &str) -> DocId {
    DocId::try_from(format!("sha256:{hash}")).unwrap()
}

fn example(id: &DocId) -> Value {
    json!({"docId":id, "revision":0, "annotations":[
        {"id":"a","kind":"highlight","color":"yellow","body":"","excerpt":"text",
         "anchors":[{"pageIndex":0,"bbox":[0.1,0.2,0.6,0.3],"quads":[[[0.1,0.2],[0.6,0.2],[0.6,0.3],[0.1,0.3]]]}]},
        {"id":"b","kind":"region","color":"mint","body":"crop","excerpt":"",
         "anchors":[{"pageIndex":1,"bbox":[0.2,0.2,0.9,0.7],"quads":[]}]},
        {"id":"c","kind":"note","color":"blue","body":"**核对** $x$","excerpt":"",
         "anchors":[{"pageIndex":2,"bbox":[0.0,0.0,1.0,1.0],"quads":[]}]},
        {"id":"d","kind":"answer","color":"pink","body":"See [P4]","excerpt":"",
         "anchors":[{"pageIndex":3,"bbox":[0.3,0.4,0.5,0.6],"quads":[],"citation":{
            "docId":id,"epoch":2,"evidenceId":"e1","anchorId":"e1","parserVersion":"grounding-v1",
            "textFingerprint":sha256(b"test"),"quote":"test","tier":1,"startByte":4,"endByte":22}}]}
    ]})
}

#[test]
fn strict_one_based_companion_and_zero_based_ipc() {
    let id = identity(PDF_HASH);
    let data = example(&id);
    let bytes = Snapshot::from_ipc(data.clone(), &id, 4)
        .unwrap()
        .encode()
        .unwrap();
    let raw: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(raw["schema"], "pdfx/1");
    assert_eq!(raw["coordinate_space"], "visual-normalized-v1");
    assert_eq!(raw["doc_sha256"], PDF_HASH);
    assert!(!raw.to_string().contains("pageIndex"));
    let duplicate = raw
        .to_string()
        .replacen("\"page\":1", "\"page\":0,\"page\":1", 1);
    assert!(Snapshot::decode(duplicate.as_bytes(), &id, 4).is_err());
    for i in 0..4 {
        assert_eq!(raw["anchors"][i]["rects"][0]["page"], i + 1);
    }
    assert_eq!(
        serde_json::to_value(Snapshot::decode(&bytes, &id, 4).unwrap()).unwrap(),
        data
    );
    assert!(Snapshot::decode(&bytes, &identity(&"a".repeat(64)), 4).is_err());
    for bad in [
        json!(0),
        json!(-1),
        json!(1.5),
        json!("1"),
        json!([1]),
        json!({"page":1}),
        json!(null),
        json!(true),
        json!(5),
    ] {
        let mut damaged = raw.clone();
        damaged["anchors"][3]["rects"][0]["page"] = bad;
        assert!(Snapshot::decode(damaged.to_string().as_bytes(), &id, 4).is_err());
    }
    for (pointer, bad) in [
        ("/anchors/0/rects/0", json!([1, [0, 0, 1, 1], []])),
        ("/annotations/0/anchors", json!(["unknown"])),
        ("/annotations/1/id", json!("a")),
        ("/anchors/0/rects/0/quads/0/0/0", json!(-0.1)),
        ("/anchors/0/rects/0/rect", json!([0, 0, 0, 1])),
        ("/coordinate_space", json!("pixels")),
        (
            "/anchors/3/citation/docId",
            json!(identity(&"b".repeat(64))),
        ),
        ("/annotations/0/color", json!("url(unsafe)")),
    ] {
        let mut damaged = raw.clone();
        *damaged.pointer_mut(pointer).unwrap() = bad;
        assert!(
            Snapshot::decode(damaged.to_string().as_bytes(), &id, 4).is_err(),
            "{pointer}"
        );
    }
    for bad in [json!(4), json!(-1), json!(0.5), json!("0"), json!(null)] {
        let mut malformed = data.clone();
        malformed["annotations"][0]["anchors"][0]["pageIndex"] = bad;
        assert!(Snapshot::from_ipc(malformed, &id, 4).is_err());
    }
}

#[test]
fn interruption_corruption_and_stale_writes_preserve_committed_data() {
    let tmp = Scratch::new();
    let id = identity(PDF_HASH);
    let store = authorized_store(&tmp.0, &id);
    let first = store.access(Some(example(&id))).unwrap();
    assert_eq!(store.access(Some(example(&id))), Err(ErrorCode::Conflict));
    let mut edit = first["data"].clone();
    edit["annotations"][0]["body"] = json!("edited");
    let second = store.access(Some(edit)).unwrap();
    assert_eq!(second["data"]["revision"], 2);
    assert_eq!(
        atomic_write(&store.primary, b"interrupted", || Err(io::Error::other(
            "power loss"
        ))),
        Err(ErrorCode::IoFailed)
    );
    fs::write(store.primary.with_added_extension("tmp.abandoned"), b"{").unwrap();
    assert_eq!(store.access(None).unwrap(), second);
    fs::write(&store.primary, b"{bad json").unwrap();
    let restored = store.access(None).unwrap();
    assert_eq!(restored["data"], second["data"]);
    assert_eq!(restored["recovered"], true);
    assert!(fs::read_dir(&tmp.0).unwrap().flatten().any(|entry| {
        entry
            .file_name()
            .to_string_lossy()
            .contains(".pdfx.json.corrupt.")
            && fs::read(entry.path()).unwrap() == b"{bad json"
    }));
    assert_eq!(store.access(None).unwrap(), second);
    fs::write(&store.primary, br#"{"schema":"pdfx/2"}"#).unwrap();
    assert_eq!(store.access(None), Err(ErrorCode::BadVersion));
    fs::write(&store.primary, b"{").unwrap();
    fs::write(&store.backup, b"{").unwrap();
    let empty = store.access(None).unwrap();
    assert_eq!(empty["recovered"], true);
    assert_eq!(empty["data"]["annotations"], json!([]));
}

// Workspace runs can exercise the real PDFium worker without making a
// standalone host unit-test build depend on a separately built executable.
async fn reopen(path: &Path) -> DocId {
    let digest = sha256(&fs::read(path).unwrap());
    assert_eq!(digest, PDF_HASH);
    let id = identity(&digest);
    if let Some(exe) = std::env::var_os("PDFX_ANNOTATION_TEST_WORKER") {
        let host = Supervisor::new(exe.into());
        let key = Envelope {
            v: 1,
            request_id: "reopen".into(),
            stream_id: "annotations".into(),
            epoch: 1,
            seq: 0,
        };
        let opened = host
            .execute(key, Action::Open(path.to_owned()), Duration::from_secs(10))
            .await
            .unwrap();
        let Output::Opened(doc) = opened.result.unwrap() else {
            panic!()
        };
        assert_eq!(doc.doc_id, id);
        assert_eq!(doc.page_count, 4);
        host.close_document(1, &doc.doc_handle).unwrap();
        println!("PDFium opened {} with SHA-256 {digest}", doc.name);
    }
    id
}

#[tokio::test]
async fn move_rename_reopen_preserves_pdf_session_and_all_anchors() {
    let tmp = Scratch::new();
    let dir = tmp.0.join("private");
    let db = dir.join("papers.sqlite");
    let old = tmp.0.join("before.pdf");
    let new = tmp.0.join("moved/renamed.pdf");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/rotations.pdf"),
        &old,
    )
    .unwrap();
    let modified = fs::metadata(&old).unwrap().modified().unwrap();
    let check = |step: &str, path: &Path| {
        let digest = sha256(&fs::read(path).unwrap());
        let mtime = fs::metadata(path).unwrap().modified().unwrap();
        assert_eq!(digest, PDF_HASH);
        assert_eq!(mtime, modified);
        println!(
            "{step} mtime_ns={} sha256={digest}",
            mtime.duration_since(UNIX_EPOCH).unwrap().as_nanos()
        );
    };
    check("before", &old);
    let id = reopen(&old).await;
    let library = PaperLibrary::new(db.clone());
    library
        .upsert_open(id.as_str(), &old, 4, "original")
        .unwrap();
    library.update_progress(id.as_str(), 2).unwrap();
    let store = authorized_store(&dir, &id);
    let saved = store.access(Some(example(&id))).unwrap();
    assert!(
        !fs::read_to_string(&store.primary)
            .unwrap()
            .contains(tmp.0.to_str().unwrap())
    );
    assert!(!saved.to_string().contains(tmp.0.to_str().unwrap()));
    check("saved", &old);
    assert!(
        atomic_write(&store.primary, b"interrupted", || Err(io::Error::other(
            "power loss"
        )))
        .is_err()
    );
    fs::write(&store.primary, b"{broken").unwrap();
    let restored = store.access(None).unwrap();
    assert_eq!(restored["recovered"], true);
    assert_eq!(restored["data"], saved["data"]);
    check("recovered", &old);
    fs::create_dir(new.parent().unwrap()).unwrap();
    fs::rename(old, &new).unwrap();
    check("moved", &new);
    fs::write(&store.primary, b"{broken").unwrap();
    let reopened = reopen(&new).await;
    let paper = PaperLibrary::new(db)
        .upsert_open(reopened.as_str(), &new, 4, "renamed")
        .unwrap();
    assert_eq!(paper.page_index, 2);
    assert_eq!(paper.file_name, "renamed.pdf");
    let recovered = Store::new(&dir, &reopened, 4).access(None).unwrap();
    assert_eq!(recovered["recovered"], true);
    assert_eq!(recovered["data"], saved["data"]);
    assert_eq!(Store::new(&dir, &reopened, 4).access(None).unwrap(), saved);
    let other = identity(&sha256(b"different file"));
    let other_store = Store::new(&dir, &other, 4);
    assert_eq!(
        other_store.access(None).unwrap()["data"]["annotations"],
        json!([])
    );
    assert_eq!(
        other_store.access(Some(example(&id))),
        Err(ErrorCode::BadInput)
    );
    check("reopened", &new);
}
fn registry(id: &DocId) -> (crate::EvidenceRegistry, Value) {
    let mut registry = crate::EvidenceRegistry::default();
    registry
        .register_tool(
            "e1",
            "handle",
            id.as_str(),
            2,
            3,
            [0.3, 0.4, 0.5, 0.6],
            crate::EvidenceKind::Text {
                text: "test".into(),
                digest: sha256(b"test"),
            },
            "message",
            vec![],
        )
        .unwrap();
    let evidence = registry.grounding_evidence("e1").unwrap();
    let parsed = crate::grounding::parse_grounding_answer(
        r#"See [[cite:e1|"test"]]"#,
        &std::collections::BTreeMap::from([("e1".to_owned(), evidence)]),
        id.as_str(),
        2,
    );
    let mutex = std::sync::Mutex::new(registry);
    remember(Some(&mutex), "message", &parsed.citations).unwrap();
    (
        mutex.into_inner().unwrap(),
        json!({"messageId":"message","citations":parsed.citations}),
    )
}

fn authorized_store<'a>(dir: &Path, id: &'a DocId) -> Store<'a> {
    let (registry, raw) = registry(id);
    let source: Source = serde_json::from_value(raw).unwrap();
    let mut store = Store::new(dir, id, 4);
    store.trusted = source
        .verify(&registry, "handle", id, 2, 4)
        .into_iter()
        .flatten()
        .collect();
    store
}

#[test]
fn verified_answers_require_native_turn_and_live_matching_evidence() {
    let id = identity(PDF_HASH);
    let (mut registry, raw) = registry(&id);
    let verify = |raw: Value, registry: &crate::EvidenceRegistry| {
        let source: Source = serde_json::from_value(raw).unwrap();
        source.verify(registry, "handle", &id, 2, 4).remove(0)
    };
    assert_eq!(
        json!(verify(raw.clone(), &registry).unwrap()),
        example(&id)["annotations"][3]["anchors"][0]
    );
    for (path, value) in [
        ("/messageId", json!("other")),
        ("/citations/0/startByte", json!(3)),
        ("/citations/0/quote", json!("tes")),
        ("/citations/0/evidenceId", json!("different")),
        ("/citations/0/snapshot/pageIndex", json!(1)),
        ("/citations/0/snapshot/anchorId", json!("other")),
        ("/citations/0/snapshot/quote", json!("tes")),
        (
            "/citations/0/snapshot/textFingerprint",
            json!("b".repeat(64)),
        ),
        ("/citations/0/snapshot/bbox", json!([0.2, 0.3, 0.4, 0.5])),
        (
            "/citations/0/snapshot/docId",
            json!(identity(&"a".repeat(64))),
        ),
    ] {
        let mut tampered = raw.clone();
        *tampered.pointer_mut(path).unwrap() = value;
        assert!(verify(tampered, &registry).is_none(), "{path}");
    }
    let source: Source = serde_json::from_value(raw.clone()).unwrap();
    assert!(source.verify(&registry, "other", &id, 2, 4)[0].is_none());
    assert!(source.verify(&registry, "handle", &id, 3, 4)[0].is_none());
    assert!(source.verify(&registry, "handle", &identity(&"b".repeat(64)), 2, 4)[0].is_none());
    let record = registry.records.get_mut("e1").unwrap();
    record.kind = crate::EvidenceKind::Text {
        text: "changed".into(),
        digest: sha256(b"changed"),
    };
    assert!(verify(raw.clone(), &registry).is_none());
    registry.records.clear();
    assert!(verify(raw, &registry).is_none());

    let tmp = Scratch::new();
    let store = Store::new(&tmp.0, &id, 4);
    assert_eq!(store.access(Some(example(&id))), Err(ErrorCode::BadInput));
    let authorized = authorized_store(&tmp.0, &id);
    for raw_marker in [
        "ctx_p3",
        "【ctx_home】",
        "[p9_b4]",
        "[[cite:/Users/me/private.pdf]]",
    ] {
        let mut unsafe_body = example(&id);
        unsafe_body["annotations"][3]["body"] = json!(format!("Proof {raw_marker}"));
        assert_eq!(
            authorized.access(Some(unsafe_body)),
            Err(ErrorCode::BadInput)
        );
        assert!(!authorized.primary.exists());
    }
    let mut forged = example(&id);
    forged["annotations"][3]["anchors"][0]["pageIndex"] = json!(1);
    assert_eq!(authorized.access(Some(forged)), Err(ErrorCode::BadInput));
    let mut saved = authorized.access(Some(example(&id))).unwrap()["data"].clone();
    let body = fs::read_to_string(&store.primary).unwrap();
    assert!(body.contains("See [P4]") && !body.contains("[[cite:"));
    saved["annotations"][3]["body"] = json!("Edited");
    store.access(Some(saved)).unwrap();
}

#[test]
fn manual_answer_requires_explicit_flag_and_remains_manual_on_reopen() {
    let id = identity(PDF_HASH);
    let tmp = Scratch::new();
    let store = Store::new(&tmp.0, &id, 4);
    let mut raw = example(&id);
    raw["annotations"][3]["anchors"] = raw["annotations"][2]["anchors"].clone();
    assert_eq!(store.access(Some(raw.clone())), Err(ErrorCode::BadInput));
    raw["annotations"][3]["manual"] = json!(true);
    let saved = store.access(Some(raw)).unwrap();
    assert_eq!(store.access(None).unwrap(), saved);
    let file: Value = serde_json::from_slice(&fs::read(&store.primary).unwrap()).unwrap();
    assert_eq!(file["annotations"][3]["manual"], true);
    assert!(file["anchors"][3].get("citation").is_none());
    let mut forged = example(&id);
    forged["annotations"][3]["manual"] = json!(true);
    assert!(Snapshot::from_ipc(forged, &id, 4).is_err());
}

#[test]
fn invalid_quads_rejected_on_write_archived_and_recovered_on_read() {
    let tmp = Scratch::new();
    let id = identity(PDF_HASH);
    let store = authorized_store(&tmp.0, &id);
    let saved = store.access(Some(example(&id))).unwrap();
    for quad in [
        json!([[0.1, 0.2], [0.1, 0.2], [0.6, 0.3], [0.1, 0.3]]),
        json!([[0.1, 0.2], [0.2, 0.2], [0.3, 0.2], [0.4, 0.2]]),
        json!([[0.1, 0.2], [0.2, 0.2], [0.3, 0.2], [0.1, 0.3]]),
        json!([[0.1, 0.2], [0.6, 0.3], [0.6, 0.2], [0.1, 0.3]]),
        json!([[0.1, 0.2], [0.6, 0.2], [0.2, 0.23], [0.1, 0.3]]),
    ] {
        let mut bad = saved["data"].clone();
        bad["annotations"][0]["anchors"][0]["quads"][0] = quad.clone();
        assert_eq!(store.access(Some(bad)), Err(ErrorCode::BadInput));
        let mut file: Value = serde_json::from_slice(&fs::read(&store.primary).unwrap()).unwrap();
        file["anchors"][0]["rects"][0]["quads"][0] = quad;
        let bytes = serde_json::to_vec(&file).unwrap();
        fs::write(&store.primary, &bytes).unwrap();
        let restored = store.access(None).unwrap();
        assert_eq!(restored["recovered"], true);
        assert_eq!(restored["data"], saved["data"]);
        assert!(
            fs::read_dir(&tmp.0).unwrap().flatten().any(|e| e
                .file_name()
                .to_string_lossy()
                .contains(".corrupt.")
                && fs::read(e.path()).unwrap() == bytes)
        );
    }
}

#[test]
fn context_alias_requires_the_original_turn_and_accepts_json_integer_coordinates() {
    let id = identity(PDF_HASH);
    let mut registry = crate::EvidenceRegistry::default();
    let context = registry
        .register_context("handle", id.as_str(), 2, 2, "evidence", "m", vec![])
        .unwrap();
    let evidence =
        std::collections::BTreeMap::from([(context.evidence_id.clone(), context.clone())]);
    let parsed =
        crate::grounding::parse_grounding_answer("[[cite:ctx_p3]]", &evidence, id.as_str(), 2);
    let mut wire = json!({"messageId":"m","citations":parsed.citations});
    wire["citations"][0]["snapshot"]["bbox"] = json!([0, 0, 1, 1]);
    let source: Source = serde_json::from_value(wire).unwrap();
    let mutex = std::sync::Mutex::new(registry);
    remember(Some(&mutex), "m", &parsed.citations).unwrap();
    let mut registry = mutex.into_inner().unwrap();
    let verify = |registry: &crate::EvidenceRegistry| {
        source.verify(registry, "handle", &id, 2, 4)[0].is_some()
    };
    assert!(verify(&registry));
    registry
        .records
        .get_mut(&context.anchor_id)
        .unwrap()
        .turn_id = Some("other".into());
    assert!(!verify(&registry));
}

#[test]
fn changed_image_payload_cannot_reuse_a_citation_with_empty_text() {
    let id = identity(PDF_HASH);
    let mut registry = crate::EvidenceRegistry::default();
    registry
        .register_tool(
            "crop_id",
            "handle",
            id.as_str(),
            2,
            0,
            [0., 0., 1., 1.],
            crate::EvidenceKind::Image {
                digest: sha256(b"png"),
            },
            "m",
            vec![],
        )
        .unwrap();
    let evidence = registry.grounding_evidence("crop_id").unwrap();
    let parsed = crate::grounding::parse_grounding_answer(
        "[[cite:crop_id]]",
        &std::collections::BTreeMap::from([("crop_id".into(), evidence)]),
        id.as_str(),
        2,
    );
    let mutex = std::sync::Mutex::new(registry);
    remember(Some(&mutex), "m", &parsed.citations).unwrap();
    let mut registry = mutex.into_inner().unwrap();
    let source: Source =
        serde_json::from_value(json!({"messageId":"m","citations":parsed.citations})).unwrap();
    assert!(source.verify(&registry, "handle", &id, 2, 4)[0].is_some());
    registry.records.get_mut("crop_id").unwrap().kind = crate::EvidenceKind::Image {
        digest: sha256(b"replacement"),
    };
    assert!(source.verify(&registry, "handle", &id, 2, 4)[0].is_none());
}
