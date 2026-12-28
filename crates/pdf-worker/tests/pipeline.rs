use pdfx_contracts::{
    CropInput, ErrorCode, GeometryVersion,
    stream::{Envelope, State},
};
use pdfx_pdf_worker::{Action, Document, Output, Supervisor, sha256, wire::Render};
use std::{path::PathBuf, process::Command, time::Duration};

mod access;
mod shared_image;

async fn exchange(
    input: &mut tokio::process::ChildStdin,
    output: &mut tokio::process::ChildStdout,
    envelope: Envelope,
    body: pdfx_pdf_worker::wire::Command,
    bytes: &[u8],
) -> pdfx_pdf_worker::wire::Reply {
    use pdfx_pdf_worker::wire::{Frame, HEADER_LIMIT, Reply};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let request = serde_json::to_vec(&Frame {
        envelope: envelope.clone(),
        body,
    })
    .unwrap();
    input.write_u32(request.len() as u32).await.unwrap();
    input.write_all(&request).await.unwrap();
    input.write_all(bytes).await.unwrap();
    input.flush().await.unwrap();
    let size = output.read_u32().await.unwrap() as usize;
    assert!(size <= HEADER_LIMIT);
    let mut buffer = vec![0; size];
    output.read_exact(&mut buffer).await.unwrap();
    let frame: Frame<Reply> = serde_json::from_slice(&buffer).unwrap();
    assert_eq!(frame.envelope, Envelope { seq: 1, ..envelope });
    frame.body
}

const BUDGET: Duration = Duration::from_secs(10);
const HASH: &str = "426377988a1ac61fb58b5e0b323b22216f5853e0ccee2c9d6988a891fe286a2a";

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/rotations.pdf")
}
fn host() -> Supervisor {
    Supervisor::new(env!("CARGO_BIN_EXE_pdfx-pdf-worker").into())
}
fn key(epoch: u32, id: u32) -> Envelope {
    Envelope {
        v: 1,
        epoch,
        seq: 0,
        request_id: format!("r{id}"),
        stream_id: format!("s{id}"),
    }
}
fn render(doc: &Document, page_index: u32, view_rev: u32) -> Action {
    Action::Render {
        doc_handle: doc.doc_handle.clone(),
        args: Render {
            page_index,
            view_rev,
            zoom: 0.75,
            dpr: 1.,
            tile_origin: [0, 0],
        },
    }
}

async fn open(host: &Supervisor, epoch: u32) -> Document {
    let done = host
        .execute(key(epoch, 0), Action::Open(fixture()), BUDGET)
        .await
        .unwrap();
    assert_eq!(done.terminal.state(), State::Completed, "{done:?}");
    let Output::Opened(doc) = done.result.unwrap() else {
        panic!()
    };
    doc
}

#[tokio::test]
async fn library_release_invalidates_only_the_tab_that_owns_the_snapshot() {
    let host = host();
    let old = open(&host, 1).await;
    host.close_document(1, &old.doc_handle).unwrap();
    assert!(host.current_document(1, &old.doc_handle).is_err());
    let epoch = host.epoch() + 1;
    let fresh = open(&host, epoch).await;
    assert_eq!(old.doc_id, fresh.doc_id);
    assert_ne!(old.doc_handle, fresh.doc_handle);
    for stale in [1, epoch] {
        assert_eq!(
            host.close_document(stale, &old.doc_handle),
            Err(ErrorCode::StaleHandle)
        );
    }
    host.current_document(epoch, &fresh.doc_handle).unwrap();
}

async fn pid(host: &Supervisor, epoch: u32, id: u32) -> u32 {
    let Output::Ready(pid) = host
        .execute(key(epoch, id), Action::Health, BUDGET)
        .await
        .unwrap()
        .result
        .unwrap()
    else {
        panic!()
    };
    assert_ne!(pid, std::process::id());
    pid
}

fn signal(pid: u32, sig: &str) {
    assert!(
        Command::new("/bin/kill")
            .arg(sig)
            .arg(pid.to_string())
            .status()
            .unwrap()
            .success()
    );
}

#[tokio::test]
async fn real_rotations_pixels_retina_and_unchanged_original() {
    let host = host();
    let before = std::fs::read(fixture()).unwrap();
    assert_eq!(sha256(&before), HASH);
    let doc = open(&host, 1).await;
    assert_eq!(doc.doc_id.as_str(), format!("sha256:{HASH}"));
    assert_eq!(doc.page_count, 4);
    for (i, (x, y)) in [(38, 38), (202, 38), (142, 202), (38, 142)]
        .into_iter()
        .enumerate()
    {
        let page = &doc.pages[i];
        assert_eq!(page.page_index, i as u32);
        assert_eq!(page.pdf_rotate, i as u16 * 90);
        assert_eq!(page.media_box, [0., 0., 200., 280.]);
        assert_eq!(page.crop_box, [10., 20., 190., 260.]);
        let (w, h) = if i % 2 == 0 { (180, 240) } else { (240, 180) };
        assert_eq!((page.width, page.height), (w as f64, h as f64));
        let task = key(1, i as u32 + 1);
        let done = host
            .execute(task.clone(), render(&doc, i as u32, 1), BUDGET)
            .await
            .unwrap();
        assert_eq!(done.envelope, Envelope { seq: 1, ..task });
        let Output::Rendered(info, rgba) = done.result.unwrap() else {
            panic!()
        };
        assert_eq!(info.full_size, [w, h]);
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        let offset = ((y * w + x) * 4) as usize;
        assert_eq!(&rgba[offset..offset + 4], &[255, 0, 0, 255]);
        assert_eq!(rgba[..4], [255; 4]);
        let ink = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| **p != [255; 4])
            .count();
        assert!(ink > 1500);
        println!("page {i}: {w}x{h} {ink} nonwhite pixels");
    }
    let retina = Action::Render {
        doc_handle: doc.doc_handle.clone(),
        args: Render {
            page_index: 0,
            zoom: 2.25,
            dpr: 2.,
            view_rev: 2,
            tile_origin: [0, 1024],
        },
    };
    let Output::Rendered(tile, rgba) = host
        .execute(key(1, 9), retina, BUDGET)
        .await
        .unwrap()
        .result
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(tile.full_size, [1080, 1440]);
    assert_eq!((tile.width, tile.height), (1024, 416));
    assert!(rgba.as_chunks::<4>().0.iter().any(|p| p[0] < 128));
    assert_eq!(sha256(&std::fs::read(fixture()).unwrap()), HASH);
    println!("before/after {HASH}");
}

#[tokio::test]
async fn real_pdfium_crop_is_valid_png_and_preserves_original() {
    let host = host();
    let before = std::fs::read(fixture()).unwrap();
    let doc = open(&host, 1).await;
    let outcome = host
        .execute(
            key(1, 80),
            Action::Crop {
                doc_handle: doc.doc_handle.clone(),
                input: CropInput {
                    page_index: 0,
                    geometry_version: GeometryVersion::VisualNormalizedV1,
                    bbox: [0.1, 0.1, 0.6, 0.5],
                    dpi: 144,
                },
            },
            BUDGET,
        )
        .await
        .unwrap();
    let Output::Cropped(info, png) = outcome.result.unwrap() else {
        panic!()
    };
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let decoder = png::Decoder::new(std::io::Cursor::new(&png));
    let reader = decoder.read_info().unwrap();
    assert_eq!(
        (reader.info().width, reader.info().height),
        (info.width, info.height)
    );
    assert_eq!(png.len(), info.byte_length);
    assert_eq!(sha256(&before), HASH);
    assert_eq!(before, std::fs::read(fixture()).unwrap());
}

#[tokio::test]
async fn real_pdfium_crop_visual_normalized_all_rotations_preserves_markers() {
    let host = host();
    let before = std::fs::read(fixture()).unwrap();
    assert_eq!(sha256(&before), HASH);
    let doc = open(&host, 1).await;
    let cases = [
        (0, [0.10, 0.08, 0.35, 0.28]),
        (1, [0.72, 0.10, 0.95, 0.35]),
        (2, [0.68, 0.72, 0.95, 0.95]),
        (3, [0.05, 0.68, 0.30, 0.95]),
    ];
    for (page_index, bbox) in cases {
        let outcome = host
            .execute(
                key(1, 100 + page_index),
                Action::Crop {
                    doc_handle: doc.doc_handle.clone(),
                    input: CropInput {
                        page_index,
                        geometry_version: GeometryVersion::VisualNormalizedV1,
                        bbox,
                        dpi: 144,
                    },
                },
                BUDGET,
            )
            .await
            .unwrap();
        let Output::Cropped(info, png) = outcome.result.unwrap() else {
            panic!()
        };
        assert_eq!(info.page_index, page_index);
        assert_eq!(info.bbox, bbox);
        assert!(info.width > 0 && info.height > 0);
        assert_eq!(png.len(), info.byte_length);
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let decoder = png::Decoder::new(std::io::Cursor::new(&png));
        let mut reader = decoder.read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let frame = reader.next_frame(&mut pixels).unwrap();
        assert_eq!((frame.width, frame.height), (info.width, info.height));
        let red = match frame.color_type {
            png::ColorType::Rgba => pixels[..frame.buffer_size()]
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| pixel[0] > 200 && pixel[1] < 100 && pixel[2] < 100)
                .count(),
            png::ColorType::Rgb => pixels[..frame.buffer_size()]
                .as_chunks::<3>()
                .0
                .iter()
                .filter(|pixel| pixel[0] > 200 && pixel[1] < 100 && pixel[2] < 100)
                .count(),
            other => panic!("unexpected PNG color type {other:?}"),
        };
        assert!(red > 0, "rotation {page_index} crop lost red marker");
        println!(
            "rotation {page_index}: crop {}x{} px, red marker pixels {red}",
            info.width, info.height
        );
    }
    assert_eq!(sha256(&std::fs::read(fixture()).unwrap()), HASH);
    assert_eq!(before, std::fs::read(fixture()).unwrap());
}

#[tokio::test]
async fn kill_in_flight_isolated_then_fresh_worker_restores_snapshot() {
    let host = host();
    // The selected path disappears before the crash. Recovery must use
    // the exact bytes retained by the host, never reopen the original.
    let path = std::env::temp_dir().join(format!("pdfx-{}.pdf", uuid::Uuid::new_v4()));
    std::fs::copy(fixture(), &path).unwrap();
    let opened = host
        .execute(key(1, 0), Action::Open(path.clone()), BUDGET)
        .await
        .unwrap();
    std::fs::remove_file(path).unwrap();
    let Output::Opened(doc) = opened.result.unwrap() else {
        panic!()
    };
    let old = pid(&host, 1, 1).await;
    signal(old, "-STOP");
    let (failed, ()) = tokio::join!(biased;
        host.execute(key(1,2),render(&doc,0,1),BUDGET),
        async {tokio::task::yield_now().await;signal(old,"-KILL");});
    let failed = failed.unwrap();
    assert_eq!(failed.result.unwrap_err(), ErrorCode::StreamBroken);
    assert_eq!(failed.terminal.state(), State::Failed);
    assert!(!host.cancel(&key(1, 2)));
    let done = host
        .execute(key(1, 3), render(&doc, 1, 1), BUDGET)
        .await
        .unwrap();
    assert!(matches!(done.result, Ok(Output::Rendered(..))));
    let new = pid(&host, 1, 4).await;
    assert_ne!(new, old);
    println!("SIGKILL {old} -> STREAM_BROKEN -> {new}");
}

#[tokio::test]
async fn cancellation_timeout_and_epoch_have_one_owner() {
    let host = host();
    let doc = open(&host, 1).await;
    signal(pid(&host, 1, 1).await, "-STOP");
    let id = key(1, 2);
    let (done, (), duplicate) = tokio::join!(biased;
        host.execute(id.clone(),render(&doc,0,1),BUDGET),
        async {
            assert!(!host.cancel(&Envelope{stream_id:"wrong".into(),..id.clone()}));
            assert!(!host.cancel(&Envelope{seq:1,..id.clone()}));
            assert!(!host.cancel(&key(0,2)));
            assert!(host.cancel(&id));
            assert!(!host.cancel(&id));
        },
        host.execute(id.clone(),render(&doc,1,2),BUDGET));
    assert_eq!(duplicate.unwrap_err(), ErrorCode::Conflict);
    let done = done.unwrap();
    assert_eq!(done.terminal.state(), State::Cancelled);
    assert_eq!(done.result.unwrap_err(), ErrorCode::Cancelled);
    signal(pid(&host, 1, 3).await, "-STOP");
    let done = host
        .execute(key(1, 4), render(&doc, 0, 1), Duration::from_millis(50))
        .await
        .unwrap();
    assert_eq!(done.result.unwrap_err(), ErrorCode::Timeout);
    assert_eq!(done.terminal.state(), State::Failed);
    assert!(!host.cancel(&key(1, 4)));
    signal(pid(&host, 1, 5).await, "-STOP");
    let (old, new) = tokio::join!(biased;
        host.execute(key(1,6),render(&doc,1,1),BUDGET),
        open(&host,2));
    assert_eq!(old.unwrap().terminal.state(), State::Cancelled);
    assert_ne!(new.doc_handle, doc.doc_handle);
    assert_eq!(
        host.execute(key(1, 7), render(&doc, 0, 1), BUDGET)
            .await
            .unwrap_err(),
        ErrorCode::StaleHandle
    );
    assert_eq!(
        host.execute(key(2, 7), render(&doc, 0, 1), BUDGET)
            .await
            .unwrap_err(),
        ErrorCode::StaleHandle
    );
    let (a, b) = tokio::join!(biased;
        host.execute(key(2,7),render(&new,0,1),BUDGET),
        host.execute(key(2,8),render(&new,1,2),BUDGET));
    assert_eq!(a.unwrap().terminal.state(), State::Cancelled);
    assert_eq!(b.unwrap().terminal.state(), State::Completed);
    assert!(!host.cancel(&key(2, 8)));
    assert_eq!(
        host.execute(key(2, 9), render(&new, 0, 1), BUDGET)
            .await
            .unwrap_err(),
        ErrorCode::StaleHandle
    );
}

#[tokio::test]
async fn rejected_headers_do_not_consume_ids_or_advance_view() {
    let host = host();
    let doc = open(&host, 1).await;
    for bad in [
        Envelope {
            seq: 1,
            ..key(1, 1)
        },
        Envelope {
            stream_id: "s0".into(),
            ..key(1, 1)
        },
        key(0, 1),
    ] {
        assert!(
            host.execute(bad, render(&doc, 0, 99), BUDGET)
                .await
                .is_err()
        );
    }
    assert_eq!(
        host.execute(key(1, 1), render(&doc, 4, 99), BUDGET)
            .await
            .unwrap_err(),
        ErrorCode::BadInput
    );
    let ok = host
        .execute(key(1, 1), render(&doc, 0, 1), BUDGET)
        .await
        .unwrap();
    assert_eq!(ok.terminal.state(), State::Completed);
    assert_eq!(
        host.execute(key(1, 1), render(&doc, 0, 1), BUDGET)
            .await
            .unwrap_err(),
        ErrorCode::Conflict
    );
    host.reset();
    assert_eq!(
        host.execute(key(1, 2), render(&doc, 0, 1), BUDGET)
            .await
            .unwrap_err(),
        ErrorCode::StaleHandle
    );
}

#[tokio::test]
async fn cancellation_and_deadline_race_during_serial_work() {
    let host = host();
    let doc = open(&host, 1).await;
    let pid = pid(&host, 1, 1).await;
    signal(pid, "-STOP");
    let elapsed = Duration::from_millis(40);
    let (active, queued, won) = tokio::join!(biased;
        host.execute(key(1,2), render(&doc,0,1), BUDGET),
        host.execute(key(1,3), render(&doc,1,1), elapsed),
        async {
            tokio::time::sleep(elapsed).await;
            let won=host.cancel(&key(1,3));
            signal(pid,"-CONT");
            won
        }
    );
    assert_eq!(active.unwrap().terminal.state(), State::Completed);
    let queued = queued.unwrap();
    let expected = if won {
        (State::Cancelled, ErrorCode::Cancelled)
    } else {
        (State::Failed, ErrorCode::Timeout)
    };
    assert_eq!(
        (queued.terminal.state(), queued.result.unwrap_err()),
        expected
    );
    assert!(!host.cancel(&key(1, 3)));
    assert_eq!(
        host.execute(key(1, 3), render(&doc, 1, 1), BUDGET)
            .await
            .unwrap_err(),
        ErrorCode::Conflict
    );
}

#[tokio::test]
async fn replacing_only_the_last_byte_changes_identity() {
    let host = host();
    let path = std::env::temp_dir().join(format!("pdfx-{}.pdf", uuid::Uuid::new_v4()));
    let mut bytes = std::fs::read(fixture()).unwrap();
    let mut ids = Vec::new();
    for epoch in [1, 2] {
        std::fs::write(&path, &bytes).unwrap();
        let done = host
            .execute(key(epoch, 0), Action::Open(path.clone()), BUDGET)
            .await
            .unwrap();
        let Output::Opened(doc) = done.result.unwrap() else {
            panic!()
        };
        assert_eq!(doc.doc_id.as_str(), format!("sha256:{}", sha256(&bytes)));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        ids.push(doc.doc_id);
        *bytes.last_mut().unwrap() = b'!';
    }
    std::fs::remove_file(path).unwrap();
    assert_ne!(ids[0], ids[1]);
    println!("last byte: {} -> {}", ids[0].as_str(), ids[1].as_str());
}

#[tokio::test]
async fn unit_rotation_rounding_and_stitched_edges() {
    let host = host();
    let path = fixture().with_file_name("units.pdf");
    let done = host
        .execute(key(1, 0), Action::Open(path), BUDGET)
        .await
        .unwrap();
    let Output::Opened(doc) = done.result.unwrap() else {
        panic!()
    };
    assert_eq!(doc.pages[2].user_unit, 2.);
    assert_eq!(doc.pages[2].visual_points(), [800., 600.]);
    let vectors: serde_json::Value =
        serde_json::from_str(include_str!("../../../tests/contracts.json")).unwrap();
    let mut id = 0;
    for case in vectors["projections"].as_array().unwrap() {
        let page_index = case["page"].as_u64().unwrap() as u32;
        let page = &doc.pages[page_index as usize];
        assert_eq!(page.media_box, [0., 0., 340., 440.]);
        assert_eq!(page.crop_box, [10., 20., 310., 420.]);
        assert_eq!(page.pdf_rotate, 90);
        assert_eq!(page.user_unit, case["unit"].as_f64().unwrap());
        assert_eq!(
            [page.width, page.height],
            serde_json::from_value::<[f64; 2]>(case["pt"].clone()).unwrap()
        );
        let [w, h]: [u32; 2] = serde_json::from_value(case["px"].clone()).unwrap();
        let mut image = vec![[0; 4]; (w * h) as usize];
        let mut edge = [0; 2];
        for y in (0..h).step_by(1024) {
            for x in (0..w).step_by(1024) {
                id += 1;
                let args = Render {
                    page_index,
                    view_rev: id,
                    zoom: case["zoom"].as_f64().unwrap(),
                    dpr: case["dpr"].as_f64().unwrap(),
                    tile_origin: [x, y],
                };
                let action = Action::Render {
                    doc_handle: doc.doc_handle.clone(),
                    args,
                };
                let result = host
                    .execute(key(1, id), action, BUDGET)
                    .await
                    .unwrap()
                    .result
                    .unwrap();
                let Output::Rendered(tile, rgba) = result else {
                    panic!()
                };
                assert_eq!(tile.full_size, [w, h]);
                assert_eq!(tile.tile_origin, [x, y]);
                edge = [tile.width, tile.height];
                for (dy, row) in rgba
                    .as_chunks::<4>()
                    .0
                    .chunks_exact(tile.width as usize)
                    .enumerate()
                {
                    let start = ((y + dy as u32) * w + x) as usize;
                    image[start..start + row.len()].copy_from_slice(row);
                }
            }
        }
        assert_eq!(serde_json::json!(edge), case["edge"]);
        assert_eq!(image.last().unwrap(), &[0, 255, 0, 255]);
        let mut red = [w, h, 0, 0];
        for (i, pixel) in image.iter().enumerate() {
            assert_eq!(pixel[3], 255);
            if *pixel == [255, 0, 0, 255] {
                let [x, y] = [i as u32 % w, i as u32 / w];
                red = [
                    red[0].min(x),
                    red[1].min(y),
                    red[2].max(x + 1),
                    red[3].max(y + 1),
                ];
            }
        }
        println!("projection {case}, solid red {red:?}");
        let [wf, hf] = [w as f64, h as f64];
        for (actual, expected) in red
            .into_iter()
            .zip([wf * 0.55, hf * 0.2, wf * 0.75, hf * 0.4])
        {
            assert!((actual as f64 - expected).abs() <= 1.);
        }
        if w == 2400 {
            assert_eq!(red, [1320, 360, 1800, 720]);
            for y in 1022..1026 {
                for x in 1022..1026 {
                    assert_eq!(image[y * 2400 + x], [0, 0, 255, 255]);
                }
            }
        }
    }
}

#[tokio::test]
async fn malformed_geometry_fails_closed() {
    let source = std::fs::read_to_string(fixture().with_file_name("units.pdf")).unwrap();
    for (old, new) in [
        ("/UserUnit 2", "/UserUnit 0"),
        ("/UserUnit 7 0 R", "/UserUnit -1   "),
        ("/UserUnit 7 0 R", "/UserUnit 75001"),
        ("/UserUnit 7 0 R", "/UserUnit (2)  "),
        ("/UserUnit 7 0 R", "/UserUnit null "),
        ("/UserUnit 7 0 R", "/UserUnit 2 0 R"),
        ("/UserUnit 7 0 R", "/UserUnit 8 0 R"),
        ("/Rotate 90", "/Rotate 89"),
    ] {
        assert_eq!(old.len(), new.len());
        let path = std::env::temp_dir().join(format!("pdfx-{}.pdf", uuid::Uuid::new_v4()));
        std::fs::write(&path, source.replacen(old, new, 1)).unwrap();
        let done = host()
            .execute(key(1, 0), Action::Open(path.clone()), BUDGET)
            .await
            .unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(done.result.unwrap_err(), ErrorCode::GeometryUnsafe);
    }
}

#[tokio::test]
async fn decimal_units_in_object_streams_and_incremental_revisions() {
    let path = fixture().with_file_name("revisions.pdf");
    let before = std::fs::read(&path).unwrap();
    let host = host();
    let done = host
        .execute(key(1, 0), Action::Open(path.clone()), BUDGET)
        .await
        .unwrap();
    let Output::Opened(doc) = done.result.unwrap() else {
        panic!()
    };
    assert_eq!(doc.doc_id.as_str(), format!("sha256:{}", sha256(&before)));
    assert_eq!(doc.page_count, 3);
    for (index, unit) in [1.25, 1.5, 1.75].into_iter().enumerate() {
        let page = &doc.pages[index];
        assert_eq!(page.user_unit, unit);
        assert_eq!(page.pdf_rotate, 90);
        assert_eq!(page.crop_box, [10., 20., 310., 420.]);
        assert_eq!([page.width, page.height], [400. * unit, 300. * unit]);
        let done = host
            .execute(
                key(1, index as u32 + 1),
                render(&doc, index as u32, 1),
                BUDGET,
            )
            .await
            .unwrap();
        let Output::Rendered(info, rgba) = done.result.unwrap() else {
            panic!()
        };
        assert_eq!(info.full_size, [(400. * unit) as u32, (300. * unit) as u32]);
        let offset = 4 * ((90. * unit) as usize * info.width as usize + (260. * unit) as usize);
        assert_eq!(&rgba[offset..offset + 4], &[255, 0, 0, 255]);
        println!("decimal p{} U={unit} {:?} red", index + 1, info.full_size);
    }
    assert_eq!(std::fs::read(path).unwrap(), before);
}

#[tokio::test]
async fn cached_pixels_are_revision_local_and_close_reaps_the_engine() {
    let host = host();
    let original = open(&host, 1).await;
    let child = pid(&host, 1, 1).await;
    for rev in 1..=2 {
        let Output::Rendered(tile, pixels) = host
            .execute(key(1, rev + 1), render(&original, 0, rev), BUDGET)
            .await
            .unwrap()
            .result
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(tile.view_rev, rev);
        assert_eq!(pixels.as_chunks::<4>().0[38 * 180 + 38], [255, 0, 0, 255]);
    }
    // Same geometry and origin, different content in the new epoch.
    let mut bytes = std::fs::read(fixture()).unwrap();
    let start = bytes.windows(8).position(|s| s == b"1 0 0 rg").unwrap();
    bytes[start..start + 8].copy_from_slice(b"0 0 1 rg");
    let Output::Opened(next) = host
        .execute(
            key(2, 0),
            Action::OpenBytes("copy.pdf".into(), bytes),
            BUDGET,
        )
        .await
        .unwrap()
        .result
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(pid(&host, 2, 1).await, child);
    let Output::Rendered(_, pixels) = host
        .execute(key(2, 2), render(&next, 0, 1), BUDGET)
        .await
        .unwrap()
        .result
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(pixels.as_chunks::<4>().0[38 * 180 + 38], [0, 0, 255, 255]);
    host.close_document(2, &next.doc_handle).unwrap();
    assert_eq!(
        host.current_document(2, &next.doc_handle).unwrap_err(),
        ErrorCode::StaleHandle
    );
    tokio::time::timeout(Duration::from_secs(2), async {
        while Command::new("/bin/kill")
            .args(["-0", &child.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}
