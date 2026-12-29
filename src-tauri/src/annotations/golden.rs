// Run in two independent test processes. Only durable one-based companions
// survive between them. Never re-register an old snapshot as a grant.
use super::*;
use pdfx_contracts::stream::Envelope;
use pdfx_pdf_worker::{Action, Output};
use std::time::Duration;

#[tokio::test]
#[ignore = "python3 tests/acceptance/run.py"]
async fn reopen_twenty() {
    let root = PathBuf::from(std::env::var_os("PDFX_GOLDEN_ROOT").unwrap());
    let phase = std::env::var("PDFX_GOLDEN_PHASE").unwrap();
    assert!(matches!(phase.as_str(), "write" | "read"));
    for i in 1..=10 {
        let result: Value =
            serde_json::from_slice(&fs::read(root.join(format!("{i}.json"))).unwrap()).unwrap();
        let host = Supervisor::new(
            std::env::var_os("PDFX_SECURITY_TEST_WORKER")
                .unwrap()
                .into(),
        );
        let key = Envelope {
            v: 1,
            epoch: 1,
            seq: 0,
            request_id: "open".into(),
            stream_id: "open".into(),
        };
        let action = Action::Open(root.join(format!("{i:02}.pdf")));
        let Output::Opened(doc) = host
            .execute(key, action, Duration::from_secs(10))
            .await
            .unwrap()
            .result
            .unwrap()
        else {
            panic!()
        };
        let dir = root.join("companions");
        let store = Store::new(&dir, &doc.doc_id, doc.page_count as u32);
        let anchors = result["targets"]["anchors"].as_array().unwrap();
        assert_eq!(anchors.len(), 2);
        let mut notes = vec![];
        for (index, a) in anchors.iter().enumerate() {
            assert_eq!(a["docId"], doc.doc_id.as_str());
            notes.push(json!({
                "id":a["anchorId"], "kind":if index==0{"highlight"}else{"region"},
                "color":"blue","body":format!("answer-{i}-{}",a["anchorId"].as_str().unwrap()),
                "excerpt":if index==0 {format!("DATA{i:02}")}else{String::new()},
                "anchors":[{"pageIndex":1,"bbox":a["bbox"],"quads":[]}]
            }));
        }
        let update = json!({"docId":doc.doc_id,"revision":0,"annotations":notes});
        let reply = store.access((phase == "write").then_some(update)).unwrap();
        assert_eq!(reply["data"]["revision"], 1);
        assert_eq!(reply["data"]["annotations"], json!(notes));
        assert_eq!(reply["recovered"], false);
        let raw: Value = serde_json::from_slice(&fs::read(&store.primary).unwrap()).unwrap();
        assert_eq!(raw["anchors"].as_array().unwrap().len(), 2);
        for a in raw["anchors"].as_array().unwrap() {
            assert_eq!(a["rects"][0]["page"], 2);
        }
        host.reset();
    }
    println!("companion {phase} 20/20");
}
