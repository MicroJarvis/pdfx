use pdfx_contracts::{CropInput, GeometryVersion, stream::Envelope};
use pdfx_pdf_worker::{Action, Output, Supervisor, sha256, wire::Render};
use serde::Deserialize;
use std::{path::PathBuf, time::Duration};

const BUDGET: Duration = Duration::from_secs(10);

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoldenSet {
    coordinate_space: String,
    parser_version: String,
    samples: Vec<GoldenSample>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GoldenSample {
    name: String,
    file: String,
    sha256: String,
    rotations: Vec<u16>,
    target_page: u32,
    bbox: [f64; 4],
}

fn key(id: u32) -> Envelope {
    Envelope {
        v: 1,
        request_id: format!("golden-{id}"),
        stream_id: format!("golden-stream-{id}"),
        epoch: 1,
        seq: 0,
    }
}

fn worker() -> Supervisor {
    Supervisor::new(env!("CARGO_BIN_EXE_pdfx-pdf-worker").into())
}

fn golden_set() -> GoldenSet {
    serde_json::from_str(include_str!("../../../tests/golden-grounding.json")).unwrap()
}

#[tokio::test]
async fn renders_and_crops_every_m1_golden_sample_with_zero_pdf_writes() {
    let golden = golden_set();
    assert_eq!(golden.coordinate_space, "visual-normalized-v1");
    assert_eq!(golden.parser_version, "grounding-v1");
    assert_eq!(golden.samples.len(), 4);

    for (sample_id, sample) in golden.samples.iter().enumerate() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../")
            .join(&sample.file);
        let before = std::fs::read(&path).unwrap();
        assert_eq!(sha256(&before), sample.sha256, "{} hash", sample.name);
        let host = worker();
        let opened = host
            .execute(key(sample_id as u32), Action::Open(path.clone()), BUDGET)
            .await
            .unwrap();
        let Output::Opened(document) = opened.result.unwrap() else {
            panic!("{} did not open", sample.name);
        };
        assert_eq!(
            document.doc_id.as_str(),
            format!("sha256:{}", sample.sha256)
        );
        assert_eq!(document.pages.len(), 4, "{} page count", sample.name);
        assert_eq!(
            document
                .pages
                .iter()
                .map(|page| page.pdf_rotate)
                .collect::<Vec<_>>(),
            [0, 90, 180, 270],
            "{} rotations",
            sample.name
        );
        assert!(sample.rotations.iter().all(|rotation| {
            document
                .pages
                .iter()
                .any(|page| page.pdf_rotate == *rotation)
        }));
        assert!(sample.target_page < document.page_count as u32);
        assert!(sample.bbox.iter().all(|value| (0.0..=1.0).contains(value)));

        for page in &document.pages {
            assert_eq!(page.geometry_version, GeometryVersion::VisualNormalizedV1);
            let id = 100 + sample_id as u32 * 10 + page.page_index;
            let output = host
                .execute(
                    key(id),
                    Action::Render {
                        doc_handle: document.doc_handle.clone(),
                        args: Render {
                            page_index: page.page_index,
                            view_rev: id,
                            zoom: 0.25,
                            dpr: 1.0,
                            tile_origin: [0, 0],
                        },
                    },
                    BUDGET,
                )
                .await
                .unwrap();
            let Output::Rendered(bitmap, rgba) = output.result.unwrap() else {
                panic!("{} page {} did not render", sample.name, page.page_index);
            };
            assert_eq!(rgba.len(), (bitmap.width * bitmap.height * 4) as usize);
            assert!(rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));
        }

        let crop_id = 200 + sample_id as u32;
        let output = host
            .execute(
                key(crop_id),
                Action::Crop {
                    doc_handle: document.doc_handle.clone(),
                    input: CropInput {
                        page_index: sample.target_page,
                        geometry_version: GeometryVersion::VisualNormalizedV1,
                        bbox: sample.bbox,
                        dpi: 144,
                    },
                },
                BUDGET,
            )
            .await
            .unwrap();
        let Output::Cropped(crop, png) = output.result.unwrap() else {
            panic!("{} crop did not complete", sample.name);
        };
        assert_eq!(crop.page_index, sample.target_page);
        assert_eq!(crop.bbox, sample.bbox);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let decoder = png::Decoder::new(std::io::Cursor::new(&png));
        let reader = decoder.read_info().unwrap();
        assert_eq!(
            (reader.info().width, reader.info().height),
            (crop.width, crop.height)
        );
        assert_eq!(png.len(), crop.byte_length);

        assert_eq!(
            sha256(&std::fs::read(&path).unwrap()),
            sample.sha256,
            "{} unchanged",
            sample.name
        );
    }
}
