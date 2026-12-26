use pdfx_contracts::{
    ErrorCode,
    stream::{Envelope, State},
};
use pdfx_pdf_worker::{Action, Document, Output, Supervisor, sha256, wire::Render};
use std::{path::PathBuf, process::Command, time::Duration};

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
    assert_eq!(doc.doc_id, HASH);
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
