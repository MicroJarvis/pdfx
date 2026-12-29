//! End-to-end measurements. The Python driver owns all fixtures and scoring.
use super::*;
use pdfx_pdf_worker::{Document, sha256};
use std::{fs, path::Path, time::Instant};

fn key(id: &str) -> Envelope {
    Envelope {
        v: 1,
        request_id: id.into(),
        stream_id: id.into(),
        epoch: 1,
        seq: 0,
    }
}

async fn execute(host: &Supervisor, id: &str, action: Action) -> Output {
    host.execute(key(id), action, Duration::from_secs(30))
        .await
        .unwrap()
        .result
        .unwrap()
}

fn visual([x, y]: [f64; 2], angle: u16) -> [f64; 2] {
    // PDF user space, independent of the renderer. Page 2 has a 540x720 crop.
    let (u, v) = ((x - 30.) / 540., (y - 36.) / 720.);
    match angle {
        0 => [u, 1. - v],
        90 => [v, u],
        180 => [1. - u, v],
        270 => [1. - v, 1. - u],
        _ => panic!(),
    }
}

// Each test uses a fresh supervisor and opens its document at epoch 1.
fn check_epoch(epoch: &Value) {
    assert_eq!(epoch, &json!(1), "snapshot epoch");
}

#[test]
#[ignore = "python3 tests/acceptance/run.py"]
fn replay_snapshot_epochs() {
    let path = std::env::var("PDFX_GOLDEN_ROOT").unwrap();
    for i in 1..=10 {
        let bytes = fs::read(Path::new(&path).join(format!("{i}.json"))).unwrap();
        let sample: Value = serde_json::from_slice(&bytes).unwrap();
        let anchors = sample["targets"]["anchors"].as_array().unwrap();
        assert_eq!(anchors.len(), 2);
        for anchor in anchors {
            check_epoch(&anchor["epoch"]);
        }
    }
}

async fn targets(host: &Supervisor, doc: &Document, root: &Path, number: usize) -> Value {
    let handle = &doc.doc_handle;
    let id = doc.doc_id.as_str();
    let angle = doc.pages[1].pdf_rotate;
    let selection = host
        .select_text(
            1,
            handle,
            TextSelectionInput {
                start_page: 1,
                end_page: 1,
                start_uv: visual([96., 642.], angle),
                end_uv: visual([156., 642.], angle),
            },
        )
        .unwrap();
    assert_eq!(selection.evidence.len(), 1);
    let text = &selection.evidence[0];
    assert_eq!(text.text, format!("DATA{number:02}"));
    let [x, y] = visual([105., 465.], angle);
    let [r, b] = visual([225., 555.], angle);
    let bbox = [x.min(r), y.min(b), x.max(r), y.max(b)];
    let Output::Cropped(crop, png) = execute(
        host,
        "patch",
        Action::Crop {
            doc_handle: handle.clone(),
            input: CropInput {
                page_index: 1,
                geometry_version: GeometryVersion::VisualNormalizedV1,
                bbox,
                dpi: 288,
            },
        },
    )
    .await
    else {
        panic!()
    };
    fs::write(root.join(format!("{number}.png")), &png).unwrap();
    let rt = GatewayRuntime::default();
    let mut registry = rt.evidence_registry.lock().unwrap();
    registry
        .register_selection(handle, id, 1, &selection)
        .unwrap();
    registry
        .register_crop(handle, id, 1, "patch", &crop, &png)
        .unwrap();
    let mut snapshots = vec![];
    for (anchor, expected) in [
        (text.anchor_id.as_str(), text.bbox.bounds()),
        ("crop_patch", bbox),
    ] {
        let turn = format!("answer-{number}-{anchor}");
        let evidence = BTreeMap::from([(
            anchor.to_string(),
            registry.grounding_evidence(anchor).unwrap(),
        )]);
        let parsed = grounding::parse_grounding_answer(
            &format!("[[cite:{anchor}]] [[cite:unknown]]"),
            &evidence,
            id,
            1,
        );
        assert_eq!(parsed.citations.len(), 2);
        assert!(parsed.citations[1].snapshot.is_none());
        let hit = parsed.citations[0].snapshot.as_ref().unwrap();
        check_epoch(&json!(hit.epoch));
        assert_eq!(hit.anchor_id, anchor);
        assert_eq!(hit.page_index, 1);
        assert_eq!(hit.bbox, expected);
        let events = [
            json!({"type":"accepted","data":{"turnId":turn}}),
            json!({"type":"grounding","data":{"citations":parsed.citations}}),
        ];
        record_backlinks(&rt, id, "wrong", &events).unwrap();
        let links = rt.grounding_backlinks.lock().unwrap();
        assert_eq!(links.len(), 1);
        assert!(links[&(id.to_owned(), 1)].contains(&turn));
        let resolved = resolve_registered_anchor(&registry, handle, id, 1, anchor).unwrap();
        assert_eq!(resolved["state"], "valid");
        check_epoch(&resolved["snapshot"]["epoch"]);
        assert_eq!(resolved["snapshot"]["bbox"], json!(expected));
        assert_eq!(resolved["snapshot"]["pageIndex"], 1);
        assert_eq!(
            resolve_registered_anchor(&registry, handle, id, 2, anchor).unwrap()["state"],
            "stale"
        );
        assert!(resolve_registered_anchor(&registry, handle, id, 1, "unknown").is_err());
        snapshots.push(json!(hit));
    }
    assert_eq!(
        rt.grounding_backlinks.lock().unwrap()[&(id.to_owned(), 1)].len(),
        2
    );
    json!({"anchors":snapshots,"crop":crop})
}

#[tokio::test]
#[ignore = "python3 tests/acceptance/run.py"]
async fn golden_corpus() {
    let path = std::env::var("PDFX_GOLDEN_ROOT").unwrap();
    let root = Path::new(&path);
    let manifest: Vec<Value> =
        serde_json::from_str(include_str!("../../../tests/acceptance/gold.json")).unwrap();
    assert_eq!(manifest.len(), 24);
    measure(root, &manifest, 1).await;
}

#[tokio::test]
#[ignore = "python3 tests/acceptance/run.py"]
async fn golden_variants() {
    let root = std::env::var("PDFX_GOLDEN_ROOT").unwrap();
    let root = Path::new(&root);
    let manifest: Vec<Value> =
        serde_json::from_slice(&fs::read(root.join("variants.json")).unwrap()).unwrap();
    assert_eq!(manifest.len(), 8);
    measure(root, &manifest, 25).await;
}

async fn measure(root: &Path, manifest: &[Value], start_number: usize) {
    for (i, label) in manifest.iter().enumerate() {
        let number = i + start_number;
        println!("indexing {number} {}", label["field"]);
        let file = root.join(format!("{number:02}.pdf"));
        let bytes = fs::read(&file).unwrap();
        assert_eq!(sha256(&bytes), label["sha256"]);
        let host = Supervisor::new(
            std::env::var_os("PDFX_SECURITY_TEST_WORKER")
                .unwrap()
                .into(),
        )
        .with_cache(root.join("index"));
        let Output::Opened(doc) = execute(&host, "open", Action::Open(file)).await else {
            panic!()
        };
        let handle = &doc.doc_handle;
        assert_eq!(doc.doc_id.as_str(), format!("sha256:{}", sha256(&bytes)));
        assert_eq!(doc.page_count, label["pages"]);
        if doc.page_count > 1 {
            assert_eq!(doc.pages[1].user_unit, label["unit"].as_f64().unwrap());
        }
        let last = (doc.page_count.min(4) - 1) as u32;
        let start = Instant::now();
        loop {
            let status = host.viewport(1, handle, 1, 0, last).unwrap();
            assert!(
                start.elapsed() < Duration::from_secs(60) && status.error.is_none(),
                "{status:?}"
            );
            if status.ready && status.pages == doc.page_count {
                break;
            }
            tokio::time::sleep(Duration::from_millis(4)).await;
        }
        let page = host.text_page(1, handle, 0).unwrap();
        let meta = Metadata::pdf(&bytes, &doc.name).with_page(&page);
        let pages: Vec<_> = (0..=last)
            .map(|p| host.text_page(1, handle, p).unwrap().text.clone())
            .collect();
        let index = host.academic_index(1, handle);
        if doc.page_count > 100 {
            assert_eq!(index.unwrap_err(), ErrorCode::Limit);
            let measurement = json!({"metadata":[meta.author,meta.venue,meta.published_year],
              "rotation":doc.pages.iter().take(4).map(|p|p.pdf_rotate).collect::<Vec<_>>(),"text":pages,"limit":true});
            fs::write(root.join(format!("{number}.json")), measurement.to_string()).unwrap();
            host.reset();
            continue;
        }
        let index = index.unwrap();
        for entity in &index.entities {
            assert_eq!(index.entity(&entity.id), Some(entity));
        }
        let mut measurement = json!({
            "metadata":[meta.author,meta.venue,meta.published_year],
            "kind":format!("{:?}",page.diagnostic.kind),"text":pages,
            "rotation":doc.pages.iter().take(4).map(|p|p.pdf_rotate).collect::<Vec<_>>(),
            "space":index.geometry_version,"sections":index.sections,"entities":index.entities,
            "references":index.references,"mentions":index.mentions
        });
        if number <= 10 {
            measurement["targets"] = targets(&host, &doc, root, number).await
        }
        if number <= 8 {
            let selected = host
                .select_text(
                    1,
                    handle,
                    TextSelectionInput {
                        start_page: 0,
                        end_page: 0,
                        start_uv: [62. / 600., 220. / 792.],
                        end_uv: [208. / 600., 262. / 792.],
                    },
                )
                .unwrap();
            assert_eq!(selected.evidence.len(), 1);
            assert_eq!(
                selected.evidence[0].text,
                format!(
                    "Sample 0 recorded 3 events.\nSample 1 recorded {} events.\nSample 2 recorded {} events.",
                    number + 3,
                    2 * number + 3
                )
            );
        }
        if matches!(number, 1 | 3 | 11) {
            let page_index = if number == 1 { 0 } else { 2 };
            let Output::Rendered(bitmap, rgba) = execute(
                &host,
                "reference",
                Action::Render {
                    doc_handle: handle.clone(),
                    args: Render {
                        page_index,
                        view_rev: 2,
                        zoom: 0.75,
                        dpr: 1.,
                        tile_origin: [0, 0],
                    },
                },
            )
            .await
            else {
                panic!()
            };
            assert_eq!(bitmap.full_size, [600, 792]);
            fs::write(root.join(format!("{number}.rgba")), rgba).unwrap();
            let Output::Cropped(_, png) = execute(
                &host,
                "retina",
                Action::Crop {
                    doc_handle: handle.clone(),
                    input: CropInput {
                        page_index,
                        geometry_version: GeometryVersion::VisualNormalizedV1,
                        bbox: [0., 0., 1., 1.],
                        dpi: 144,
                    },
                },
            )
            .await
            else {
                panic!()
            };
            fs::write(root.join(format!("{number}-2x.png")), png).unwrap();
        }
        if number == 3 {
            for zoom in [0.75, 2.] {
                let scale = zoom * 96. / 72.;
                let bbox = [84., 534., 144., 579.].map(|pt| pt * scale);
                let bbox = [
                    bbox[0] / (600. * scale),
                    bbox[1] / (792. * scale),
                    bbox[2] / (600. * scale),
                    bbox[3] / (792. * scale),
                ];
                let Output::Cropped(crop, png) = execute(
                    &host,
                    if zoom < 1. {
                        "formula-small"
                    } else {
                        "formula-large"
                    },
                    Action::Crop {
                        doc_handle: handle.clone(),
                        input: CropInput {
                            page_index: 2,
                            geometry_version: GeometryVersion::VisualNormalizedV1,
                            bbox,
                            dpi: 288,
                        },
                    },
                )
                .await
                else {
                    panic!()
                };
                assert_eq!(crop.pixel_rect, [336, 2136, 576, 2316]);
                fs::write(root.join(format!("formula-{zoom}.png")), png).unwrap();
            }
        }
        if number == 1 {
            let Output::Cropped(_, png) = execute(
                &host,
                "live",
                Action::Crop {
                    doc_handle: handle.clone(),
                    input: CropInput {
                        page_index: 0,
                        geometry_version: GeometryVersion::VisualNormalizedV1,
                        bbox: [0.09, 0.23, 0.53, 0.27],
                        dpi: 288,
                    },
                },
            )
            .await
            else {
                panic!()
            };
            fs::write(root.join("vision.png"), png).unwrap();
        }
        if last == 0 {
            let Output::Cropped(_, png) = execute(
                &host,
                "manual",
                Action::Crop {
                    doc_handle: handle.clone(),
                    input: CropInput {
                        page_index: 0,
                        geometry_version: GeometryVersion::VisualNormalizedV1,
                        bbox: [0.05, 0.1, 0.4, 0.3],
                        dpi: 144,
                    },
                },
            )
            .await
            else {
                panic!()
            };
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        }
        fs::write(root.join(format!("{number}.json")), measurement.to_string()).unwrap();
        host.reset();
    }
}
