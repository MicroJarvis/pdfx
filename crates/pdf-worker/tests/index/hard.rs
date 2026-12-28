use super::{
    hard_pdf::{Sample, pdf},
    *,
};
use pdfx_paper::PageKind::*;
use std::fs;
const SCAN: &str = "q 612 0 0 792 0 0 cm /I Do Q";
const MIXED: &str =
    "q 612 0 0 792 0 0 cm /I Do Q BT /F 12 Tf 60 550 Td (Visible research results.) Tj ET";

#[tokio::test]
async fn quality_cold_warm() {
    let (h, dir) = host();
    let root = dir.with_extension("quality");
    let pure = Sample::write(&root, "scan.pdf", &pdf(&[(90, SCAN), (270, SCAN)]));
    let corrupt = "BT /F 12 Tf 60 680 Td (We report useful results.) Tj ET
    BT /U 12 Tf 60 600 Td (ABABABAB) Tj ET
    BT /U 12 Tf 60 540 Td (CCC) Tj ET
    BT /U 12 Tf 60 470 Td (DEFG) Tj ET
    BT /F 7 Tf 60 50 Td (Footnote 42 is visible.) Tj ET
    q 1 g BT /F 12 Tf 60 300 Td (WHITE) Tj ET Q
    BT /F 1 Tf 60 260 Td (TINY) Tj ET
    BT /F 12 Tf 720 220 Td (OUTSIDE) Tj ET
    q BT /F 12 Tf 3 Tr 60 180 Td (INVISIBLE) Tj ET Q";
    let missing = "BT /M 12 Tf 60 640 Td <0001000200030004> Tj ET";
    let mixed = Sample::write(
        &root,
        "quality.pdf",
        &pdf(&[
            (0, SCAN),
            (90, ""),
            (180, MIXED),
            (270, corrupt),
            (0, missing),
            (0, "q 80 0 0 60 20 30 cm /I Do Q"),
            (0, "BT /F 11 Tf 60 410 Td (Good reading control.) Tj ET"),
        ]),
    );
    for epoch in 1..=4 {
        let scan = epoch <= 2;
        let path = if scan { &pure.path } else { &mixed.path };
        let d = open(&h, epoch, path.clone()).await.unwrap();
        let status = wait(&h, &d, 1, 0, true).await;
        assert_eq!(status.cached, epoch % 2 == 0);
        assert_eq!(status.scanned_pages, if scan { 2 } else { 1 });
        if scan {
            continue;
        }
        for (i, kind) in [Scan, Blank, Mixed, Corrupted, Corrupted, Graphic, Text]
            .into_iter()
            .enumerate()
        {
            let i = i as u32;
            let status = wait(&h, &d, i + 2, i, true).await;
            let p = h.text_page(epoch, &d.doc_handle, i).unwrap();
            println!(
                "epoch={epoch} page={i} {:?} {:?}",
                status.diagnostics, p.text
            );
            assert_eq!(p.diagnostic.kind, kind);
            if i == 3 {
                assert_eq!(p.diagnostic.corrupted.len(), 2);
                assert!(p.diagnostic.hidden >= 20);
                assert_eq!(
                    p.text,
                    "We report useful results.\n中文∑α\nFootnote 42 is visible."
                );
                let [l, t, r, b] = p.diagnostic.corrupted[0];
                let hit = [(l + r) / 2., (t + b) / 2.];
                let input = TextSelectionInput {
                    start_page: i,
                    start_uv: hit,
                    end_page: i,
                    end_uv: hit,
                };
                assert_eq!(
                    h.select_text(epoch, &d.doc_handle, input).unwrap_err(),
                    ErrorCode::Corrupt
                );
                let blocks = h
                    .translation_blocks(epoch, &d.doc_handle, d.doc_id.as_str(), i)
                    .unwrap();
                assert!(blocks.iter().any(|b| b.source.contains("useful results")));
                assert!(
                    blocks
                        .iter()
                        .all(|b| !b.source.contains(char::REPLACEMENT_CHARACTER))
                );
            }
            if i == 4 {
                assert!(p.text.is_empty());
            }
        }
    }
    h.reset();
}

#[tokio::test]
async fn review_tracks() {
    let (h, dir) = host();
    let mut single = String::new();
    let mut double = String::new();
    for i in 1..=50 {
        let y = 760 - i * 14;
        single.push_str(&format!("BT /F 8 Tf 50 {y} Td ({i:03}) Tj ET BT /F 11 Tf 78 {y} Td (We measured 75 points in trial {i}.) Tj ET\n"));
        if i <= 25 {
            double.push_str(&format!("BT /F 8 Tf 48 {y} Td ({i:03}) Tj ET BT /F 11 Tf 75 {y} Td (The result is 42 in group {i}.) Tj ET BT /F 8 Tf 293 {y} Td ({:03}) Tj ET BT /F 11 Tf 322 {y} Td (Control group {i} has 32 cases.) Tj ET\n",i+25));
        }
    }
    double.push_str("BT /F 12 Tf 75 250 Td (001. A numbered example.) Tj ET");
    let sample = Sample::write(
        &dir.with_extension("review"),
        "review.pdf",
        &pdf(&[(0, &single), (0, &double)]),
    );
    let d = open(&h, 1, sample.path.clone()).await.unwrap();
    for i in 0..2 {
        wait(&h, &d, i + 1, i, true).await;
        let p = h.text_page(1, &d.doc_handle, i).unwrap();
        assert_eq!(
            p.lines
                .iter()
                .filter(|l| l.role == Role::MarginArtifact)
                .count(),
            50,
            "{}",
            p.text
        );
        let blocks = h
            .translation_blocks(1, &d.doc_handle, d.doc_id.as_str(), i)
            .unwrap();
        let (excerpt, _) = p.translation_excerpt([0., 0., 1., 1.], None);
        assert!(!blocks.is_empty());
        for n in 1..=50 {
            let label = format!("{n:03}");
            assert!(!excerpt.split_whitespace().any(|w| w == label));
            assert!(
                !blocks
                    .iter()
                    .any(|b| b.source.split_whitespace().any(|w| w == label))
            );
        }
        if i == 1 {
            assert!(
                p.text.contains("001. A numbered example.")
                    && p.text.contains("42")
                    && p.text.contains("32")
            );
        }
    }
}

#[tokio::test]
async fn numeric_review_tracks() {
    let (h, dir) = host();
    const TITLE: &str = "2025 Research on Model Accuracy";
    const STUDY: &str = "42 subjects completed the study.";
    let mut pages = [String::new(), String::new(), String::new(), String::new()];
    for i in 1..=25 {
        let y = 760 - i * 14;
        for (index, page) in pages[..3].iter_mut().enumerate() {
            let body = format!("We measured response {index} in trial {i}.");
            let (em, text) = if index == 2 && i == 1 {
                (15, TITLE)
            } else if i == 13 {
                (11, STUDY)
            } else {
                (11, body.as_str())
            };
            page.push_str(&format!(
                "BT /F 8 Tf 50 {y} Td ({i:03}) Tj ET BT /F {em} Tf 78 {y} Td ({text}) Tj ET\n"
            ));
            if index == 1 {
                let right = if i == 13 {
                    STUDY
                } else {
                    "We repeated each trial."
                };
                page.push_str(&format!(
                    "BT /F 8 Tf 293 {y} Td ({:03}) Tj ET BT /F 11 Tf 322 {y} Td ({right}) Tj ET\n",
                    i + 25
                ));
            }
        }
        if i <= 8 {
            pages[3].push_str(&format!("BT /F 11 Tf 50 {y} Td ({i:03}. Numbered item.) Tj ET BT /F 11 Tf 293 {y} Td ({i:03}) Tj ET BT /F 11 Tf 322 {y} Td (42 + 5 = 47) Tj ET\n"));
        }
    }
    let sample = Sample::write(
        &dir.with_extension("numeric"),
        "numeric.pdf",
        &pdf(&pages.each_ref().map(|s| (0, s.as_str()))),
    );
    for epoch in 1..=2 {
        let doc = open(&h, epoch, sample.path.clone()).await.unwrap();
        for i in 0..4 {
            let status = wait(&h, &doc, i + 1, i, true).await;
            assert_eq!(status.cached, epoch == 2);
            let page = h.text_page(epoch, &doc.doc_handle, i).unwrap();
            let blocks = h
                .translation_blocks(epoch, &doc.doc_handle, doc.doc_id.as_str(), i)
                .unwrap();
            let (excerpt, _) = page.translation_excerpt([0., 0., 1., 1.], None);
            let sources = blocks
                .iter()
                .map(|b| b.source.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let marks = page
                .lines
                .iter()
                .filter(|l| l.role == Role::MarginArtifact)
                .count();
            let leaks = |s: &str| {
                s.split_whitespace()
                    .filter(|w| {
                        w.len() == 3 && w.starts_with('0') && w.bytes().all(|c| c.is_ascii_digit())
                    })
                    .collect::<Vec<_>>()
                    .join(",")
            };
            println!(
                "numeric epoch={epoch} page={i} marks={marks} body={} excerpt={} mask={} kept42={} kept2025={}",
                leaks(&page.text),
                leaks(&excerpt),
                leaks(&sources),
                sources.matches(STUDY).count(),
                sources.matches(TITLE).count()
            );
            if i == 3 {
                assert_eq!(marks, 0);
                for j in 1..=8 {
                    assert!(page.text.contains(&format!("{j:03}. Numbered item.")));
                }
                assert_eq!(page.text.matches("42 + 5 = 47").count(), 8);
                assert_eq!(leaks(&page.text), "001,002,003,004,005,006,007,008");
                continue;
            }
            let copies = if i == 1 { 2 } else { 1 };
            assert_eq!(marks, 25 * copies);
            for s in [&page.text, &excerpt, &sources] {
                assert!(leaks(s).is_empty(), "{s}");
                assert_eq!(s.matches(STUDY).count(), copies);
                if i == 2 {
                    assert!(s.contains(TITLE));
                }
            }
            // The physical review glyphs retain geometry but have no logical offsets or mask.
            for label in page.lines.iter().filter(|l| l.role == Role::MarginArtifact) {
                for g in &page.glyphs[label.glyphs.start as usize..label.glyphs.end as usize] {
                    let [l, t, r, b] = g.bbox;
                    assert!(page.offsets(g.raw).next().is_none());
                    assert!(
                        !blocks
                            .iter()
                            .flat_map(|block| &block.lines)
                            .any(|&[x, y, u, v]| l < u && r > x && t < v && b > y)
                    );
                }
            }
        }
    }
}

#[tokio::test]
async fn dense_limit_is_local() {
    let (h, dir) = host();
    let dense = (0..100)
        .map(|row| {
            format!(
                "BT /F 6 Tf 12 Tz 40 {} Td ({}) Tj ET\n",
                760 - row * 7,
                "ABCDEF0123".repeat(65)
            )
        })
        .collect::<String>();
    let sample = Sample::write(
        &dir.with_extension("dense"),
        "dense.pdf",
        &pdf(&[
            (0, &dense),
            (
                0,
                "BT /F 12 Tf 42 450 Td (Following page is readable.) Tj ET",
            ),
        ]),
    );
    let d = open(&h, 1, sample.path.clone()).await.unwrap();
    let status = wait(&h, &d, 1, 0, true).await;
    println!(
        "{status:?} glyphs={}",
        h.text_page(1, &d.doc_handle, 0).unwrap().glyphs.len()
    );
    assert_eq!(
        h.text_page(1, &d.doc_handle, 0).unwrap().diagnostic.kind,
        Limited
    );
    assert!(
        h.text_page(1, &d.doc_handle, 1)
            .unwrap()
            .text
            .contains("readable")
    );
    let (_, rgba) = super::mixed::render_page(&h, &d, 0).await;
    assert!(rgba.iter().any(|&c| c < 180));
    println!("dense 65000 {status:?} raster={}", rgba.len());
    assert!(
        wait(
            &h,
            &open(&h, 2, sample.path.clone()).await.unwrap(),
            1,
            0,
            true
        )
        .await
        .cached
    );
}

#[tokio::test]
#[ignore = "explicit 10k-page offline stress test"]
async fn ten_thousand() {
    let (h, dir) = host();
    let sample = Sample::write(
        &dir.with_extension("large"),
        "large.pdf",
        &pdf(&vec![
            (0, "BT /F 12 Tf 40 400 Td (Sample page text.) Tj ET");
            10_000
        ]),
    );
    let d = open(&h, 1, sample.path.clone()).await.unwrap();
    let first = wait(&h, &d, 1, 0, false).await;
    let clock = Instant::now();
    let (_, rgba) = super::mixed::render_page(&h, &d, 9999).await;
    let render = clock.elapsed();
    assert!(rgba.iter().any(|&c| c < 180));
    let mut status = wait(&h, &d, 2, 9999, false).await;
    assert!(status.pages < 10000);
    println!(
        "first={first:?} render={render:?} jump={:?}",
        clock.elapsed()
    );
    while status.pages < 10000 {
        assert!(clock.elapsed() < Duration::from_secs(150) && status.error.is_none());
        tokio::time::sleep(Duration::from_millis(20)).await;
        status = h.viewport(1, &d.doc_handle, 2, 9999, 9999).unwrap();
    }
    assert!(status.peak_pending_pages <= 39 && status.peak_batch_glyphs <= 320000);
    assert_eq!(status.batches, 313);
    let path = dir.join("cache.sqlite");
    let db = rusqlite::Connection::open(&path).unwrap();
    let count = || {
        db.query_row("SELECT count(*) FROM text_page", [], |row| {
            row.get::<_, usize>(0)
        })
        .unwrap()
    };
    assert_eq!(count(), 10000);
    println!(
        "complete {status:?} sqlite_bytes={}",
        fs::metadata(&path).unwrap().len()
    );
    let warm = open(&h, 2, sample.path.clone()).await.unwrap();
    let status = wait(&h, &warm, 1, 9999, true).await;
    assert!(status.cached);
    assert!(
        h.text_page(2, &warm.doc_handle, 9999)
            .unwrap()
            .text
            .contains("Sample")
    );
    println!("warm={status:?}");
    let oversized = Sample::write(
        &dir.with_extension("large"),
        "over-limit.pdf",
        &pdf(&vec![(0, ""); 10_001]),
    );
    assert!(matches!(
        open(&h, 3, oversized.path.clone()).await,
        Err(ErrorCode::Limit)
    ));
    let (other, cache) = host();
    let doc = open(&other, 1, sample.path.clone()).await.unwrap();
    wait(&other, &doc, 1, 0, false).await;
    let start = Instant::now();
    while other.viewport(1, &doc.doc_handle, 1, 0, 0).unwrap().pages < 32 {
        assert!(start.elapsed() < Duration::from_secs(20));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let db = rusqlite::Connection::open(cache.join("cache.sqlite")).unwrap();
    let rows = || {
        db.query_row("SELECT count(*) FROM text_page", [], |r| {
            r.get::<_, usize>(0)
        })
        .unwrap()
    };
    let clock = Instant::now();
    other.reset();
    let cancel = clock.elapsed();
    let committed = rows();
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(committed, rows());
    assert!(other.text_page(1, &doc.doc_handle, 0).is_err());
    println!("cancel={cancel:?} committed={committed}");
}

#[tokio::test]
async fn continued_tables() {
    let (h, dir) = host();
    let root = std::env::var_os("PDFX_CONTINUED_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| dir.with_extension("continued"));
    let opening = "BT /F 11 Tf 80 400 Td (We evaluate language models.) Tj ET
BT /F 11 Tf 325 400 Td (The scores are shown below.) Tj ET
1 w 80 300 m 532 300 l S
BT /F 12 Tf 92 265 Td (Language model) Tj ET BT /F 12 Tf 325 265 Td (Task group) Tj ET
BT /F 12 Tf 92 185 Td (Fine tuning) Tj ET BT /F 12 Tf 325 185 Td (Text completion) Tj ET
BT /F 12 Tf 92 88 Td (Large model) Tj ET BT /F 12 Tf 325 88 Td (81.5) Tj ET";
    let closing = "BT /F 12 Tf 80 762 Td (Table 7 continued) Tj ET
1 w 80 735 m 532 735 l S
BT /F 12 Tf 92 690 Td (Language model) Tj ET BT /F 12 Tf 325 690 Td (Task group) Tj ET
BT /F 12 Tf 92 610 Td (Fine tuning) Tj ET BT /F 12 Tf 325 610 Td (Text completion) Tj ET
BT /F 12 Tf 92 510 Td (Large model) Tj ET BT /F 12 Tf 325 510 Td (81.5) Tj ET
1 w 80 480 m 532 480 l S
BT /F 11 Tf 80 420 Td (We repeat each experiment.) Tj ET
BT /F 11 Tf 325 420 Td (Both models improve accuracy.) Tj ET";
    let long = opening.replace("1 w 80 300 m 532 300 l S", "1 w 80 370 m 532 370 l S");
    let pages = [0, 90, 180, 270]
        .into_iter()
        .flat_map(|a| [(a, opening), (a, closing), (a, long.as_str()), (a, closing)])
        .collect::<Vec<_>>();
    let sample = Sample::write(&root, "continued.pdf", &pdf(&pages));
    for epoch in 1..=2 {
        let doc = open(&h, epoch, sample.path.clone()).await.unwrap();
        for i in 0..16 {
            let status = wait(&h, &doc, i + 1, i, true).await;
            assert_eq!(status.cached, epoch == 2);
            let page = h.text_page(epoch, &doc.doc_handle, i).unwrap();
            let blocks = h
                .translation_blocks(epoch, &doc.doc_handle, doc.doc_id.as_str(), i)
                .unwrap();
            let sources = blocks.iter().map(|b| b.source.as_str()).collect::<Vec<_>>();
            let expected = if i % 2 == 0 {
                [
                    "We evaluate language models.",
                    "The scores are shown below.",
                ]
            } else {
                [
                    "We repeat each experiment.",
                    "Both models improve accuracy.",
                ]
            };
            assert_eq!(sources, expected, "page {i}");
            for label in [
                "Language model",
                "Task group",
                "Fine tuning",
                "Text completion",
                "Large model",
                "81.5",
            ] {
                assert!(page.text.contains(label));
            }
            // Both openings have the same closing page. Export it only once.
            if epoch == 1 && i % 4 != 3 {
                let (raster, rgba) = super::mixed::render_page(&h, &doc, i).await;
                let data:Vec<_>=blocks.iter().map(|b|serde_json::json!({"source":b.source,"bbox":b.bbox,"lines":b.lines,"limits":b.limits,"turn":b.turn,"heading":b.heading})).collect();
                let prefix = ["opening", "continued", "longOpening"][(i % 4) as usize];
                let file = root.join(format!("{prefix}-{}", i / 4));
                fs::write(
                    file.with_extension("json"),
                    serde_json::json!({"page":doc.pages[i as usize],"blocks":data,"raster":raster})
                        .to_string(),
                )
                .unwrap();
                fs::write(file.with_extension("rgba"), rgba).unwrap();
            }
        }
    }
}

#[tokio::test]
#[ignore = "explicit 360k-glyph budget test"]
async fn dense_batches() {
    let (h, dir) = host();
    let dense = (0..100)
        .map(|row| {
            format!(
                "BT /F 6 Tf 12 Tz 40 {} Td ({}) Tj ET\n",
                760 - row * 7,
                "ABCDEF0123".repeat(60)
            )
        })
        .collect::<String>();
    let sample = Sample::write(
        &dir.with_extension("budget"),
        "budget.pdf",
        &pdf(&[(0, dense.as_str()); 6]),
    );
    for epoch in 1..=2 {
        let d = open(&h, epoch, sample.path.clone()).await.unwrap();
        let clock = Instant::now();
        loop {
            let status = h.viewport(epoch, &d.doc_handle, 1, 0, 5).unwrap();
            assert!(
                status.error.is_none() && clock.elapsed() < Duration::from_secs(60),
                "{status:?}"
            );
            if status.ready && status.pages == 6 {
                assert_eq!(status.cached, epoch == 2);
                assert!(h.text_page(epoch, &d.doc_handle, 5).is_err());
                if epoch == 1 {
                    assert_eq!(status.batches, 2);
                    assert_eq!(status.peak_batch_glyphs, 300_000);
                }
                println!(
                    "360k epoch={epoch} batches={} peak={} elapsed={:?}",
                    status.batches,
                    status.peak_batch_glyphs,
                    clock.elapsed()
                );
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        wait(&h, &d, 2, 5, true).await;
        assert_eq!(
            h.text_page(epoch, &d.doc_handle, 5).unwrap().glyphs.len(),
            60_000
        );
    }
}

#[tokio::test]
async fn gutter_heading() {
    const TITLE: &str = "2025 Research on Model Accuracy";
    const STUDY: &str = "42 subjects completed the study.";
    let (h, dir) = host();
    let export = std::env::var_os("PDFX_GUTTER_DIR").map(PathBuf::from);
    let root = export
        .clone()
        .unwrap_or_else(|| dir.with_extension("gutter"));
    // Keep the Times-Roman outlines at 100%. Only the 30 inter-character gaps change.
    for (variant, spacing, expected_gap) in [("tight", 0., 3.773), ("wide", -0.44206667, 17.035)] {
        let mut page = String::new();
        for i in 1..=25 {
            let y = 740 - (i - 1) * 14;
            for (n, x, b) in [(i, 50, 78), (i + 25, 293, 322)] {
                let (size, tc, text) = if n == 1 {
                    (15, spacing, TITLE)
                } else if i == 13 {
                    (11, 0., STUDY)
                } else {
                    (11, 0., "We measured model performance.")
                };
                page.push_str(&format!("BT /F 8 Tf {x} {y} Td ({n:03}) Tj ET q BT /F {size} Tf {tc} Tc {b} {y} Td ({text}) Tj ET Q\n"));
            }
        }
        let sample = Sample::write(
            &root,
            &format!("{variant}.pdf"),
            &super::hard_pdf::pdf_with_font(&[(0, &page)], "Times-Roman"),
        );
        for pass in 0..2 {
            let epoch = if variant == "tight" {
                1 + pass
            } else {
                3 + pass
            };
            let doc = open(&h, epoch, sample.path.clone()).await.unwrap();
            let status = wait(&h, &doc, 1, 0, true).await;
            assert_eq!(status.cached, pass == 1);
            let p = h.text_page(epoch, &doc.doc_handle, 0).unwrap();
            let blocks = h
                .translation_blocks(epoch, &doc.doc_handle, doc.doc_id.as_str(), 0)
                .unwrap();
            let glyphs = &p.glyphs;
            let title_end = glyphs
                .iter()
                .filter(|g| g.em == 15.)
                .map(|g| g.bbox[2] * 612.)
                .fold(0., f64::max);
            let number_start = glyphs
                .iter()
                .filter(|g| g.em == 8. && g.bbox[0] > 0.4 && g.bbox[1] < 0.07)
                .map(|g| g.bbox[0] * 612.)
                .fold(612., f64::min);
            let mut labels: Vec<_> = p
                .lines
                .iter()
                .filter(|l| l.role == Role::MarginArtifact)
                .map(|l| {
                    glyphs[l.glyphs.start as usize..l.glyphs.end as usize]
                        .iter()
                        .map(|g| g.ch)
                        .collect::<String>()
                })
                .collect();
            let (excerpt, _) = p.translation_excerpt([0., 0., 1., 1.], None);
            let sources = blocks
                .iter()
                .map(|b| b.source.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            println!(
                "{variant} warm={} end={title_end:.6} start={number_start:.6} gap={:.6} marks={} glyphs={} body={:?} excerpt={:?} first={:?} study={} blocks={}",
                status.cached,
                number_start - title_end,
                labels.len(),
                labels.iter().map(|s| s.len()).sum::<usize>(),
                p.text.lines().next(),
                excerpt.lines().next(),
                blocks[0].source,
                sources.matches(STUDY).count(),
                blocks.len()
            );
            assert!((number_start - title_end - expected_gap).abs() < 0.001);
            labels.sort();
            assert_eq!(
                labels,
                (1..=50).map(|n| format!("{n:03}")).collect::<Vec<_>>()
            );
            // Inspect the original physical glyphs independently of the assigned roles.
            let numbers = glyphs.iter().filter(|g| g.em == 8.);
            assert_eq!(numbers.clone().count(), 150);
            for g in numbers {
                let [l, t, r, b] = g.bbox;
                assert!(p.offsets(g.raw).next().is_none());
                assert!(
                    !blocks
                        .iter()
                        .flat_map(|block| &block.lines)
                        .any(|&[x, y, u, v]| l < u && r > x && t < v && b > y)
                );
            }
            assert_eq!(blocks[0].source, TITLE);
            for s in [&p.text, &excerpt, &sources] {
                assert_eq!(s.lines().next(), Some(TITLE));
                assert_eq!(s.matches(STUDY).count(), 2);
                assert!(
                    !s.split(|c: char| !c.is_ascii_digit())
                        .any(|n| labels.iter().any(|label| label == n))
                );
            }
            if export.is_some() {
                let (raster, rgba) = super::mixed::render_page(&h, &doc, 0).await;
                let data:Vec<_>=blocks.iter().map(|b|serde_json::json!({"source":b.source,"bbox":b.bbox,"lines":b.lines,"limits":b.limits,"turn":b.turn,"heading":b.heading})).collect();
                fs::write(
                    root.join(format!("{variant}{pass}.json")),
                    serde_json::json!({"page":doc.pages[0],"blocks":data,"raster":raster})
                        .to_string(),
                )
                .unwrap();
                fs::write(root.join(format!("{variant}{pass}.rgba")), rgba).unwrap();
                // The library owns title selection and is not a worker dependency.
                fs::write(
                    root.join(format!("{variant}{pass}.bin")),
                    pdfx_paper::encode(&*p).unwrap(),
                )
                .unwrap();
            }
        }
    }
}
