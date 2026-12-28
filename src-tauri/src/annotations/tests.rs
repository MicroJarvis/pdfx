use super::*;
use pdfx_contracts::stream::Envelope;
use pdfx_library::PaperLibrary;
use pdfx_pdf_worker::{Action, Output, sha256};
use std::time::Duration;

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("pdfx-annotations-{}", stamp()));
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
        {"id":"d","kind":"answer","color":"pink","body":"See [[cite:e1]]","excerpt":"",
         "anchors":[{"pageIndex":3,"bbox":[0.3,0.4,0.5,0.6],"quads":[],"citation":{
            "docId":id,"epoch":2,"evidenceId":"e1","anchorId":"anchor_1","parserVersion":"grounding-v1",
            "textFingerprint":sha256(b"test"),"quote":"test","tier":1,"startByte":4,"endByte":15}}]}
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
    let store = Store::new(&tmp.0, &id, 4);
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
    let id = reopen(&old).await;
    let library = PaperLibrary::new(db.clone());
    library
        .upsert_open(id.as_str(), &old, 4, "original")
        .unwrap();
    library.update_progress(id.as_str(), 2).unwrap();
    let store = Store::new(&dir, &id, 4);
    let saved = store.access(Some(example(&id))).unwrap();
    assert!(
        !fs::read_to_string(&store.primary)
            .unwrap()
            .contains(tmp.0.to_str().unwrap())
    );
    assert!(!saved.to_string().contains(tmp.0.to_str().unwrap()));
    fs::create_dir(new.parent().unwrap()).unwrap();
    fs::rename(old, &new).unwrap();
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
    assert_eq!(sha256(&fs::read(new).unwrap()), PDF_HASH);
}
