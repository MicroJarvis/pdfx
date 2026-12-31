use pdfx_contracts::{
    ErrorCode, TextSelectionInput,
    stream::{Envelope, State},
};
use pdfx_paper::Role;
use pdfx_pdf_worker::{Action, Document, IndexStatus, Output, Supervisor, sha256, wire::Render};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const HASH: &str = "6fc8d666de4f9bdb0461154b7d3b780465d845519f2de178df603d15b9c0909f";
fn paper() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/paper.pdf")
}
fn host() -> (Supervisor, PathBuf) {
    let dir = paper()
        .parent()
        .unwrap()
        .join("../target/s3")
        .join(uuid::Uuid::new_v4().to_string());
    (
        Supervisor::new(env!("CARGO_BIN_EXE_pdfx-pdf-worker").into()).with_cache(dir.clone()),
        dir,
    )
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
async fn open(h: &Supervisor, epoch: u32, path: PathBuf) -> Result<Document, ErrorCode> {
    let o = h
        .execute(key(epoch, 0), Action::Open(path), Duration::from_secs(30))
        .await?;
    let Output::Opened(d) = o.result? else {
        panic!()
    };
    Ok(d)
}
async fn wait(h: &Supervisor, d: &Document, rev: u32, page: u32, complete: bool) -> IndexStatus {
    let start = Instant::now();
    loop {
        let status = h
            .viewport(h.epoch(), &d.doc_handle, rev, page, page)
            .unwrap();
        assert!(
            status.error.is_none() && start.elapsed() < Duration::from_secs(20),
            "{status:?}"
        );
        if status.ready && (!complete || status.pages == d.page_count) {
            return status;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

fn expected() -> String {
    let mut lines = vec!["Learning representations for synthetic scientific documents".to_owned()];
    for band in 0..2 {
        if band == 1 {
            lines
                .push("Table 1. Summary of the two experimental conditions across cohorts.".into());
        }
        lines.push("We start this comparison with self-attention in the first experiment.".into());
        for j in 3..=17 {
            lines.push(format!("Left {band}.{j:02} in the original experiment."));
        }
        lines.push("The method yields a compact representation with a smaller error.".into());
        for j in 2..=18 {
            lines.push(format!("Right {band}.{j:02} reports the standard error."));
        }
    }
    lines.join("\n")
}

#[tokio::test]
async fn paper_order_location_and_reopen() {
    let (h, dir) = host();
    h.prepare().await.unwrap();
    let before = std::fs::read(paper()).unwrap();
    assert_eq!(sha256(&before), HASH);
    let d = open(&h, 1, paper()).await.unwrap();
    let s = wait(&h, &d, 0, 0, true).await;
    println!("cold {s:?} dir={}", dir.display());
    let expected = expected();
    let mut chars = 0;
    for i in 0..15 {
        wait(&h, &d, i + 1, i, true).await;
        let p = h.text_page(1, &d.doc_handle, i).unwrap();
        p.validate(i).unwrap();
        assert_eq!(p.text, expected);
        let blocks = h
            .translation_blocks(1, &d.doc_handle, d.doc_id.as_str(), i)
            .unwrap();
        assert_eq!(blocks[0].source, expected.lines().next().unwrap());
        assert!(
            blocks[1]
                .source
                .starts_with("We start this comparison with self-attention")
        );
        // The hyphenated carry is deliberately kept within its source
        // column. It must not be reconstructed by joining the next column.
        assert!(blocks.iter().any(|b| b.source.contains("compact repre")));
        assert!(blocks.iter().any(|b| b.source.contains("sentation with")));
        assert!(
            !blocks
                .iter()
                .any(|b| b.source.contains("compact representation"))
        );
        for b in &blocks {
            assert_eq!(b.turn, (i % 4) as u8);
            pdfx_contracts::Rect::try_from(b.bbox).unwrap();
            assert!(!b.lines.is_empty());
            for line in &b.lines {
                pdfx_contracts::Rect::try_from(*line).unwrap();
                assert!(
                    line[0] >= b.bbox[0]
                        && line[1] >= b.bbox[1]
                        && line[2] <= b.bbox[2]
                        && line[3] <= b.bbox[3]
                );
            }
        }
        if i == 0 {
            println!(
                "translation layout: {:?}",
                blocks
                    .iter()
                    .map(|b| (b.bbox, b.lines.len()))
                    .collect::<Vec<_>>()
            );
        }
        chars += p.source.len();
        let margins = p
            .lines
            .iter()
            .filter(|l| l.role == Role::MarginArtifact)
            .collect::<Vec<_>>();
        assert_eq!(margins.len(), 38);
        let label = format!("{:03}", 36 * i + 1);
        assert!(margins.iter().any(|l| {
            l.glyphs
                .clone()
                .map(|i| p.glyphs[i as usize].ch)
                .collect::<String>()
                == label
        }));
        let offset = expected.find("representation with").unwrap();
        let (left, g) = p.locate(offset + 4).unwrap();
        let (right, next) = p.locate(offset + 5).unwrap();
        assert_eq!(left + 1, right);
        assert_eq!(g.ch, 'e');
        assert_eq!(next.ch, 's');
        assert_eq!(p.offsets(g.raw).next().unwrap(), offset + 4);
        assert!(
            p.glyphs
                .iter()
                .any(|g| g.ch == '-' && p.offsets(g.raw).next().is_none())
        );
        // Independent glyph origin for right column initial s at (304,680).
        // Compare against actual ink in the corresponding worker raster.
        let [x, y] = [324. / 600., 110. / 800.];
        let [u, v] = [[x, y], [1. - y, x], [1. - x, 1. - y], [y, 1. - x]][i as usize % 4];
        let [l, t, r, b] = next.bbox;
        assert!(
            ((l + r) * 0.5 - u).abs() < 0.01 && ((t + b) * 0.5 - v).abs() < 0.012,
            "{next:?}"
        );
        assert_eq!(next.turn, i as u8 % 4);
        if i < 4 {
            let args = Render {
                page_index: i,
                view_rev: 1,
                zoom: 0.75,
                dpr: 1.,
                tile_origin: [0, 0],
            };
            let Output::Rendered(info, rgba) = h
                .execute(
                    key(1, i + 1),
                    Action::Render {
                        doc_handle: d.doc_handle.clone(),
                        args,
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
            let (w, h) = (info.width as f64, info.height as f64);
            let ink = ((t * h).floor() as usize..(b * h).ceil() as usize).any(|y| {
                ((l * w).floor() as usize..(r * w).ceil() as usize)
                    .any(|x| rgba[4 * (y * w as usize + x)] < 150)
            });
            assert!(ink);
            println!("page={i} s={:?} origin={u},{v} ink={ink}", next.bbox);
        }
    }
    println!("chars={chars}, text/page={}", expected.chars().count());
    let d2 = open(&h, 2, paper()).await.unwrap();
    let status = wait(&h, &d2, 0, 0, true).await;
    println!("warm {status:?}");
    assert!(status.cached);
    assert_eq!(
        h.text_page(1, &d.doc_handle, 0).unwrap_err(),
        ErrorCode::StaleHandle
    );
    assert_eq!(h.text_page(2, &d2.doc_handle, 0).unwrap().text, expected);
    assert_eq!(
        h.translation_blocks(1, &d.doc_handle, d.doc_id.as_str(), 0)
            .unwrap_err(),
        ErrorCode::StaleHandle
    );
    assert_eq!(
        h.translation_blocks(2, &d2.doc_handle, "unrelated", 0)
            .unwrap_err(),
        ErrorCode::StaleHandle
    );
    assert_eq!(sha256(&std::fs::read(paper()).unwrap()), HASH);
    assert_eq!(before, std::fs::read(paper()).unwrap());
    h.reset();
}

#[tokio::test]
async fn viewport_priority_switch_reset_and_access_revocation() {
    let (h, dir) = host();
    let first = open(&h, 1, paper()).await.unwrap();
    let status = wait(&h, &first, 2, 9, false).await;
    assert_eq!(status.pages, 0, "foreground must publish before commit");
    for i in 7..=11 {
        // Text pages may be visible, but translation waits for Tier 1 to
        // publish its complete eligibility index before planning anything.
        let blocks = h.translation_blocks(1, &first.doc_handle, first.doc_id.as_str(), i);
        assert_eq!(blocks.unwrap_err(), ErrorCode::Busy);
        assert_eq!(
            h.text_page(1, &first.doc_handle, i).unwrap().text,
            expected()
        );
    }
    assert_eq!(
        h.text_page(1, &first.doc_handle, 0).unwrap_err(),
        ErrorCode::Busy
    );
    assert_eq!(
        h.viewport(1, &first.doc_handle, 1, 2, 2).unwrap_err(),
        ErrorCode::StaleHandle
    );
    assert_eq!(
        h.viewport(1, &first.doc_handle, 3, 0, 15).unwrap_err(),
        ErrorCode::BadInput
    );
    let second = open(&h, 2, paper().with_file_name("units.pdf"))
        .await
        .unwrap();
    assert_eq!(
        h.text_page(1, &first.doc_handle, 9).unwrap_err(),
        ErrorCode::StaleHandle
    );
    wait(&h, &second, 1, 1, true).await;
    assert!(
        h.text_page(2, &second.doc_handle, 1)
            .unwrap()
            .text
            .is_empty()
    );
    let locked = paper()
        .with_file_name("access")
        .join("quartz-empty-allow.pdf");
    assert_eq!(open(&h, 3, locked).await.unwrap_err(), ErrorCode::PdfLocked);
    assert_eq!(
        h.text_page(2, &second.doc_handle, 1).unwrap_err(),
        ErrorCode::StaleHandle
    );
    let d = open(&h, 4, paper()).await.unwrap();
    h.reset();
    assert_eq!(
        h.text_page(4, &d.doc_handle, 0).unwrap_err(),
        ErrorCode::StaleHandle
    );
    let db = rusqlite::Connection::open(dir.join("cache.sqlite")).unwrap();
    let (rows, docs): (usize, usize) = db
        .query_row(
            "SELECT count(*),count(DISTINCT cache_key) FROM text_page",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((rows, docs), (3, 1));
    println!(
        "foreground 7..11 before background, switch to scans, reject locked, reset: rows={rows} docs={docs}"
    );
}

#[tokio::test]
async fn failed_cache_never_reports_ready_or_returns_unchecked_text() {
    let (h, dir) = host();
    let d = open(&h, 1, paper()).await.unwrap();
    wait(&h, &d, 0, 0, true).await;
    let db = rusqlite::Connection::open(dir.join("cache.sqlite")).unwrap();
    db.execute(
        "UPDATE text_page SET logical_text='tampered' WHERE page_index=0",
        [],
    )
    .unwrap();
    let d = open(&h, 2, paper()).await.unwrap();
    let start = Instant::now();
    loop {
        let status = h.viewport(2, &d.doc_handle, 0, 0, 0).unwrap();
        assert!(!status.ready && start.elapsed() < Duration::from_secs(5));
        if let Some(error) = status.error {
            assert_eq!(error, ErrorCode::IoFailed);
            assert_eq!(h.text_page(2, &d.doc_handle, 0).unwrap_err(), error);
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    db.execute("DELETE FROM text_page WHERE page_index=0", [])
        .unwrap();
    let recovered = open(&h, 3, paper()).await.unwrap();
    assert!(!wait(&h, &recovered, 0, 0, true).await.cached);
    assert_eq!(
        h.text_page(3, &recovered.doc_handle, 0).unwrap().text,
        expected()
    );
    h.reset();
}

#[tokio::test]
async fn missing_academic_cache_rebuilds_before_translation() {
    let (h, dir) = host();
    let d = open(&h, 1, paper()).await.unwrap();
    let cold = wait(&h, &d, 0, 0, true).await;
    assert!(!cold.cached);
    assert!(h.academic_index(1, &d.doc_handle).is_ok());
    h.reset();

    // Simulate a legacy complete text cache that has no structural index.
    let db = rusqlite::Connection::open(dir.join("cache.sqlite")).unwrap();
    db.execute(
        "DELETE FROM academic_index WHERE cache_key LIKE ?1",
        [format!("sha256:{}/%/%", HASH)],
    )
    .unwrap();
    db.execute(
        "UPDATE index_summary SET academic=0 WHERE cache_key LIKE ?1",
        [format!("sha256:{}/%/%", HASH)],
    )
    .unwrap();
    drop(db);

    let h = Supervisor::new(env!("CARGO_BIN_EXE_pdfx-pdf-worker").into()).with_cache(dir);
    let epoch = h.epoch() + 1;
    let d = open(&h, epoch, paper()).await.unwrap();
    let rebuilt = wait(&h, &d, 0, 0, true).await;
    assert!(
        !rebuilt.cached,
        "legacy text cache must rebuild eligibility"
    );
    assert!(rebuilt.tier1_us.is_some_and(|us| us > 0));
    assert!(h.academic_index(epoch, &d.doc_handle).is_ok());
    assert!(
        !h.translation_blocks(epoch, &d.doc_handle, d.doc_id.as_str(), 0)
            .unwrap()
            .is_empty()
    );
    h.reset();
}

#[tokio::test]
#[ignore = "run with node tests/index-bench.mjs for fresh host processes"]
async fn sample() {
    let (h, dir) = host();
    if std::env::var_os("PDFX_PREPARE").is_some() {
        h.prepare().await.unwrap();
    }
    let mut timings = Vec::new();
    for epoch in 1..=2 {
        let started = Instant::now();
        let d = open(&h, epoch, paper()).await.unwrap();
        let opened_us = started.elapsed().as_micros();
        let status = wait(&h, &d, 0, 0, true).await;
        assert_eq!(status.cached, epoch == 2);
        assert_eq!(
            h.text_page(epoch, &d.doc_handle, 0).unwrap().text,
            expected()
        );
        assert_eq!(d.doc_id.as_str(), format!("sha256:{HASH}"));
        timings.push(serde_json::json!({"openUs":opened_us,"status":status}));
    }
    let db = rusqlite::Connection::open(dir.join("cache.sqlite")).unwrap();
    let (pages,chars):(usize,usize)=db.query_row("SELECT count(*),sum(length(logical_text)) FROM text_page WHERE geometry_version='visual-normalized-v1'",[],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();
    assert_eq!((pages, chars), (15, 15 * expected().len()));
    println!(
        "sample {}",
        serde_json::json!({"pages":pages,"chars":chars,"timings":timings,"dir":dir})
    );
    h.reset();
}

#[tokio::test]
async fn inherited_crops_and_proportional_font() {
    let (h, _) = host();
    let d = open(&h, 1, paper().with_file_name("rotations.pdf"))
        .await
        .unwrap();
    wait(&h, &d, 1, 1, true).await;
    for page in 0..4 {
        let p = h.text_page(1, &d.doc_handle, page).unwrap();
        let mut lines = vec!["PDFX / Fig. 1"];
        if page == 0 {
            lines.extend(["Original typesetting, one column."; 12]);
        } else {
            lines.extend(["First column"; 12]);
            lines.extend(["Second column"; 12]);
        }
        assert_eq!(p.text, lines.join("\n"));
    }
    h.reset();
}

#[tokio::test]
async fn selection_is_contiguous_across_pages_and_uses_one_terminal_envelope() {
    let (h, _) = host();
    let d = open(&h, 1, paper()).await.unwrap();
    let started = Instant::now();
    loop {
        let status = h.viewport(1, &d.doc_handle, 1, 0, 1).unwrap();
        assert!(status.error.is_none() && started.elapsed() < Duration::from_secs(20));
        if status.ready {
            break;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let first = h.text_page(1, &d.doc_handle, 0).unwrap();
    let last = h.text_page(1, &d.doc_handle, 1).unwrap();
    let first_glyph = first
        .lines
        .iter()
        .find(|line| line.role == Role::Body)
        .and_then(|line| line.glyphs.clone().next())
        .map(|index| first.glyphs[index as usize].bbox)
        .unwrap();
    let last_glyph = last
        .lines
        .iter()
        .rev()
        .find(|line| line.role == Role::Body)
        .and_then(|line| line.glyphs.clone().next_back())
        .map(|index| last.glyphs[index as usize].bbox)
        .unwrap();
    let center =
        |[left, top, right, bottom]: [f64; 4]| [(left + right) * 0.5, (top + bottom) * 0.5];
    let request = key(1, 200);
    let done = h
        .execute(
            request.clone(),
            Action::SelectText {
                doc_handle: d.doc_handle.clone(),
                input: TextSelectionInput {
                    start_page: 0,
                    start_uv: center(first_glyph),
                    end_page: 1,
                    end_uv: center(last_glyph),
                },
            },
            Duration::from_secs(5),
        )
        .await
        .unwrap();
    assert_eq!(
        done.envelope,
        Envelope {
            seq: 1,
            ..request.clone()
        }
    );
    assert_eq!(done.terminal.state(), State::Completed);
    let Output::Selected(selection) = done.result.unwrap() else {
        panic!()
    };
    assert_eq!(selection.evidence.len(), 2);
    assert_eq!(selection.evidence[0].ordinal, 0);
    assert_eq!(selection.evidence[1].ordinal, 1);
    assert_eq!(selection.evidence[0].page_index.get(), 0);
    assert_eq!(selection.evidence[1].page_index.get(), 1);
    assert!(
        selection
            .evidence
            .iter()
            .all(|e| !e.text.is_empty() && !e.quads.is_empty())
    );
    assert!(
        selection.evidence[0]
            .anchor_id
            .contains(&selection.group_id)
    );
    assert!(
        selection.evidence[1]
            .anchor_id
            .contains(&selection.group_id)
    );
    assert_eq!(
        h.execute(
            request,
            Action::SelectText {
                doc_handle: d.doc_handle.clone(),
                input: TextSelectionInput {
                    start_page: 0,
                    start_uv: center(first_glyph),
                    end_page: 1,
                    end_uv: center(last_glyph),
                },
            },
            Duration::from_secs(5),
        )
        .await
        .unwrap_err(),
        ErrorCode::Conflict
    );
    assert_eq!(
        h.execute(
            key(0, 201),
            Action::SelectText {
                doc_handle: d.doc_handle,
                input: TextSelectionInput {
                    start_page: 0,
                    start_uv: center(first_glyph),
                    end_page: 1,
                    end_uv: center(last_glyph),
                },
            },
            Duration::from_secs(5),
        )
        .await
        .unwrap_err(),
        ErrorCode::StaleHandle
    );
    h.reset();
}

#[tokio::test]
async fn selection_uses_reading_order_across_two_columns() {
    let (h, _) = host();
    let d = open(&h, 1, paper()).await.unwrap();
    let started = Instant::now();
    loop {
        let status = h.viewport(1, &d.doc_handle, 1, 0, 0).unwrap();
        assert!(status.error.is_none() && started.elapsed() < Duration::from_secs(20));
        if status.ready {
            break;
        }
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let page = h.text_page(1, &d.doc_handle, 0).unwrap();
    let first = page
        .lines
        .iter()
        .find(|line| line.role == Role::Body)
        .and_then(|line| line.glyphs.clone().next())
        .map(|index| page.glyphs[index as usize].bbox)
        .unwrap();
    let last = page
        .lines
        .iter()
        .rev()
        .find(|line| line.role == Role::Body)
        .and_then(|line| line.glyphs.clone().next_back())
        .map(|index| page.glyphs[index as usize].bbox)
        .unwrap();
    let center =
        |[left, top, right, bottom]: [f64; 4]| [(left + right) * 0.5, (top + bottom) * 0.5];
    let Output::Selected(selection) = h
        .execute(
            key(1, 250),
            Action::SelectText {
                doc_handle: d.doc_handle,
                input: TextSelectionInput {
                    start_page: 0,
                    start_uv: center(first),
                    end_page: 0,
                    end_uv: center(last),
                },
            },
            Duration::from_secs(5),
        )
        .await
        .unwrap()
        .result
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(selection.evidence.len(), 1);
    let excerpt = &selection.evidence[0].text;
    assert!(excerpt.contains("Left 0.03"), "{excerpt}");
    assert!(excerpt.contains("Right 0.18"), "{excerpt}");
    assert_eq!(selection.evidence[0].ordinal, 0);
    h.reset();
}

#[tokio::test]
async fn translation_text_and_rectangle_share_index_context_and_never_write_pdf() {
    let (host, _) = host();
    let path = paper();
    let before = std::fs::metadata(&path).unwrap().modified().unwrap();
    let doc = open(&host, 1, path.clone()).await.unwrap();
    wait(&host, &doc, 1, 0, false).await;
    let page = host.text_page(1, &doc.doc_handle, 0).unwrap();
    let start = page.text.find("Right 0.11 reports").unwrap() + "Right 0.11 ".len();
    let center = |offset| {
        let [x, y, r, b] = page.locate(offset).unwrap().1.bbox;
        [(x + r) / 2., (y + b) / 2.]
    };
    let selection = host
        .select_text(
            1,
            &doc.doc_handle,
            TextSelectionInput {
                start_page: 0,
                end_page: 0,
                start_uv: center(start),
                end_uv: center(start + 6),
            },
        )
        .unwrap();
    let picked = &selection.evidence[0];
    assert_eq!(picked.text, "reports");
    for text in [Some(picked.text.as_str()), None] {
        assert_eq!(
            page.translation_excerpt(picked.bbox.bounds(), text),
            (
                "reports".into(),
                "Right 0.11 reports the standard error.".into()
            )
        );
    }
    assert_eq!(
        page.translation_excerpt([0., 0., 0.001, 0.001], None),
        Default::default()
    );
    host.reset();
    assert!(matches!(
        host.text_page(1, &doc.doc_handle, 0),
        Err(ErrorCode::StaleHandle)
    ));
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        before
    );
    assert_eq!(sha256(&std::fs::read(path).unwrap()), HASH);
}

#[tokio::test]
async fn selection_reports_busy_until_index_job_exists() {
    let h = Supervisor::new(env!("CARGO_BIN_EXE_pdfx-pdf-worker").into());
    let d = open(&h, 1, paper()).await.unwrap();
    let outcome = h
        .execute(
            key(1, 300),
            Action::SelectText {
                doc_handle: d.doc_handle,
                input: TextSelectionInput {
                    start_page: 0,
                    start_uv: [0.5, 0.5],
                    end_page: 0,
                    end_uv: [0.5, 0.5],
                },
            },
            Duration::from_secs(5),
        )
        .await
        .unwrap();
    assert_eq!(outcome.terminal.state(), State::Failed);
    assert_eq!(outcome.result.unwrap_err(), ErrorCode::Busy);
    h.reset();
}

#[tokio::test]
async fn killed_index_worker_fails_once_and_reopens_cleanly() {
    let (h, dir) = host();
    h.reset();
    let Output::Ready(pid) = h
        .execute(key(1, 0), Action::Health, Duration::from_secs(10))
        .await
        .unwrap()
        .result
        .unwrap()
    else {
        panic!()
    };
    let d = open(&h, 2, paper()).await.unwrap();
    assert!(
        std::process::Command::new("/bin/kill")
            .arg("-KILL")
            .arg(pid.to_string())
            .status()
            .unwrap()
            .success()
    );
    let start = Instant::now();
    loop {
        let state = h.viewport(2, &d.doc_handle, 0, 0, 0).unwrap();
        assert_eq!(state.pages, 0);
        if let Some(error) = state.error {
            assert_eq!(error, ErrorCode::StreamBroken);
            assert_eq!(h.text_page(2, &d.doc_handle, 0).unwrap_err(), error);
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10));
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    assert!(
        !dir.join("cache.sqlite").exists(),
        "failed extraction must not create a database"
    );
    let d = open(&h, 3, paper()).await.unwrap();
    assert!(!wait(&h, &d, 0, 0, true).await.cached);
    assert_eq!(h.text_page(3, &d.doc_handle, 0).unwrap().text, expected());
    println!("SIGKILL {pid} during indexing, STREAM_BROKEN, 0 rows, explicit reopen 15 pages");
    h.reset();
}

// Synthetic Courier pages drawn in reverse order (abstracts), or with the
// review numbers in their own text objects. Never derive the oracle from PDFium.
fn layout_gold(name: &str) -> String {
    match name {
        "compact" => "Abstract. Two methods are evaluated on ten different examples.\nThe results agree across all settings.\nL1\nL2\nR1\nR2".into(),
        "adjacent" | "spaced" => (1..=5).map(|i| format!("Text line {i}")).collect::<Vec<_>>().join("\n"),
        "abstract" | "control" => {
            let mut lines = vec![
                "Abstract. We compare several techniques for solving sparse systems.".to_owned(),
                "The proposed method is evaluated in a series of controlled trials.".into(),
                if name == "abstract" {
                    "We report our results in the next section."
                } else {
                    "We report our results in the next section of this research paper."
                }.into(),
            ];
            for side in ["Left", "Right"] {
                lines.extend((1..=5).map(|i| format!("{side} {i}. The result is significant.")));
            }
            lines.join("\n")
        }
        _ => unreachable!(),
    }
}

fn check_layout(p: &pdfx_paper::PageText, name: &str, i: u32) {
    p.validate(i).unwrap();
    assert_eq!(p.text, layout_gold(name), "{name} page {i}");
    for (j, ch) in p.text.chars().enumerate() {
        if ch == '\n' {
            assert!(p.locate(j).is_none());
        } else {
            let (line, g) = p.locate(j).unwrap();
            assert_eq!(p.lines[line].role, Role::Body);
            assert_eq!(g.ch, ch);
            assert_eq!(p.offsets(g.raw).collect::<Vec<_>>(), [j]);
        }
    }
    assert!(p.glyphs.iter().all(|g| g.turn == i as u8));
    let mut numbers = 0;
    for line in p.lines.iter().filter(|l| l.role == Role::MarginArtifact) {
        let digits = &p.glyphs[line.glyphs.start as usize..line.glyphs.end as usize];
        let label: String = digits.iter().map(|g| g.ch).collect();
        assert_eq!(label, format!("{:03}", i * 5 + numbers + 1));
        // The label starts at (-17, 650 - 16*row) before crop and rotation.
        let x = 13. / 600.;
        let y = (120. + 16. * numbers as f64) / 800.;
        let [u, v] = [[x, y], [1. - y, x], [1. - x, 1. - y], [y, 1. - x]][i as usize];
        let [a, b] = digits[0].quad()[3];
        assert!((a - u).abs() < 0.004 && (b - v).abs() < 0.004);
        for digit in digits {
            assert!(p.offsets(digit.raw).next().is_none());
        }
        numbers += 1;
    }
    assert_eq!(
        numbers,
        if matches!(name, "adjacent" | "spaced") {
            5
        } else {
            0
        }
    );
}

#[tokio::test]
async fn spanning_abstract_and_review_numbers_at_every_publication() {
    let (h, dir) = host();
    let seed = open(&h, 1, paper().with_file_name("units.pdf"))
        .await
        .unwrap();
    wait(&h, &seed, 0, 0, true).await;
    let db = rusqlite::Connection::open(dir.join("cache.sqlite")).unwrap();
    for name in ["compact", "abstract", "control", "adjacent", "spaced"] {
        let path = paper().with_file_name(format!("{name}.pdf"));
        let before = std::fs::read(&path).unwrap();
        // Hold the writer until the first window (page 1 ±2) has published.
        // Release it before doing any costly assertions.
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        let d = open(&h, h.epoch() + 1, path.clone()).await.unwrap();
        let first = wait(&h, &d, 1, 1, false).await;
        assert_eq!(first.pages, 0);
        assert!(!first.cached);
        let early: Vec<_> = (0..4)
            .map(|i| h.text_page(h.epoch(), &d.doc_handle, i).unwrap())
            .collect();
        db.execute_batch("COMMIT").unwrap();
        let full = wait(&h, &d, 1, 1, true).await;
        assert_eq!(full.pages, 4);
        assert!(!full.cached);
        let mut encoded = Vec::new();
        for (i, p) in early.iter().enumerate() {
            let i = i as u32;
            check_layout(p, name, i);
            let final_page = h.text_page(h.epoch(), &d.doc_handle, i).unwrap();
            let bytes = pdfx_paper::encode(&**p).unwrap();
            assert_eq!(bytes, pdfx_paper::encode(&*final_page).unwrap());
            let sql: String = db
                .query_row(
                    "SELECT logical_text FROM text_page WHERE cache_key LIKE ?1 AND page_index=?2",
                    rusqlite::params![format!("{}/%", d.doc_id.as_str()), i],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(sql, p.text);
            encoded.push(bytes);
        }
        let d = open(&h, h.epoch() + 1, path.clone()).await.unwrap();
        assert!(wait(&h, &d, 1, 1, true).await.cached);
        for (i, bytes) in encoded.into_iter().enumerate() {
            let page = h.text_page(h.epoch(), &d.doc_handle, i as u32).unwrap();
            assert_eq!(bytes, pdfx_paper::encode(&*page).unwrap());
        }
        assert_eq!(before, std::fs::read(path).unwrap());
        println!("{name}: four orientations identical at viewport, commit and cache hit");
    }
    h.reset();
}

#[path = "index/margins.rs"]
mod margins;

#[path = "index/hard.rs"]
mod hard;
#[path = "../../../tests/hard_pdf.rs"]
mod hard_pdf;
#[path = "index/mixed.rs"]
mod mixed;

#[tokio::test]
#[ignore = "requires external public paper PDFs, see docs/07-academic-benchmark.md"]
async fn academic_papers() {
    let root = PathBuf::from(std::env::var_os("PDFX_PAPERS").expect("PDFX_PAPERS"));
    for name in [
        "1706.03762",
        "alexnet",
        "1512.03385",
        "1409.0473",
        "1006.1024",
    ] {
        let file = root.join(format!("{name}.pdf"));
        let hash = sha256(&std::fs::read(&file).unwrap());
        let (h, _dir) = host();
        h.prepare().await.unwrap();
        for epoch in 1..=2 {
            let d = open(&h, epoch, file.clone()).await.unwrap();
            let s = wait(&h, &d, 0, 0, true).await;
            let a = h.academic_index(epoch, &d.doc_handle).unwrap();
            println!(
                "{name} {hash} {s:?} sections={} entities={} refs={} mentions={} direct={}",
                a.sections.len(),
                a.entities.len(),
                a.references.len(),
                a.mentions.len(),
                a.mentions
                    .iter()
                    .filter(|m| m.method == "pdf-link-goto")
                    .count()
            );
            if epoch == 1 {
                std::fs::write(
                    root.join(format!("{name}.json")),
                    serde_json::to_vec_pretty(&*a).unwrap(),
                )
                .unwrap();
                for page in 0..d.page_count as u32 {
                    wait(&h, &d, page + 1, page, true).await;
                    let p = h.text_page(epoch, &d.doc_handle, page).unwrap();
                    std::fs::write(root.join(format!("{name}.{page}.txt")), &p.text).unwrap();
                }
            } else {
                assert!(s.cached);
            }
        }
        assert_eq!(hash, sha256(&std::fs::read(&file).unwrap()));
        h.reset();
    }
}

#[tokio::test]
#[ignore = "requires the private PDFX_PAPERS sample directory"]
async fn academic_cache_corruption_rebuilds_without_writing_pdf() {
    let root = PathBuf::from(std::env::var_os("PDFX_PAPERS").expect("PDFX_PAPERS"));
    let file = root.join("1409.0473.pdf");
    let before = std::fs::read(&file).unwrap();
    let before_hash = sha256(&before);
    let (cache_dir, first) = {
        let (h, dir) = host();
        h.prepare().await.unwrap();
        let d = open(&h, 1, file.clone()).await.unwrap();
        let cold = wait(&h, &d, 0, 0, true).await;
        assert!(!cold.cached);
        assert!(cold.tier1_us.is_some_and(|us| us > 0));
        let index = h.academic_index(1, &d.doc_handle).unwrap();
        assert!(!index.sections.is_empty());
        assert!(!index.entities.is_empty());
        assert!(dir.join("cache.sqlite").exists());
        h.reset();
        (dir, cold)
    };
    let db = rusqlite::Connection::open(cache_dir.join("cache.sqlite")).unwrap();
    assert_eq!(
        db.execute("UPDATE academic_index SET body=zeroblob(3)", [])
            .unwrap(),
        1
    );
    drop(db);

    let h =
        Supervisor::new(env!("CARGO_BIN_EXE_pdfx-pdf-worker").into()).with_cache(cache_dir.clone());
    h.prepare().await.unwrap();
    let epoch = h.epoch() + 1;
    let d = open(&h, epoch, file.clone()).await.unwrap();
    let rebuilt = wait(&h, &d, 0, 0, true).await;
    let index = h.academic_index(epoch, &d.doc_handle).unwrap();
    assert!(!rebuilt.cached, "corrupt academic row must force a rebuild");
    assert!(rebuilt.tier1_us.is_some_and(|us| us > 0));
    assert!(!index.sections.is_empty());
    assert!(!index.entities.is_empty());
    assert_eq!(before_hash, sha256(&std::fs::read(&file).unwrap()));
    println!(
        "academic cache recovery cold={first:?} rebuilt={rebuilt:?} dir={}",
        cache_dir.display()
    );
}
