use super::*;
use pdfx_paper::{PageText, encode};
use std::collections::BTreeMap;

fn expected_marks(name: &str, i: u32) -> Vec<String> {
    match name {
        "small" => (1..=5).map(|k| format!("{:03}", 5 * i + k)).collect(),
        "footers" | "ref" => vec![format!("[{}]", i + 1)],
        "plain" => vec![(i + 1).to_string()],
        "cycle" if i % 2 == 1 => vec!["Authors and Coauthors".into()],
        "cycle" | "constant" => vec!["Journal of Data".into()],
        "odd" => {
            let title = if i.is_multiple_of(2) {
                "Review of graph models"
            } else {
                "Jones and Lee"
            };
            let mut labels = vec![title.to_owned(), (i + 1).to_string()];
            labels.extend((1..=36).map(|k| format!("{:03}", 36 * i + k)));
            labels
        }
        "margins-long" => {
            let title = if i.is_multiple_of(2) {
                "Journal"
            } else {
                "Authors"
            };
            vec![
                format!("{title} volume {}", ((i + 2) / 4).max(1)),
                format!("[{}]", i + 1),
            ]
        }
        _ => vec![],
    }
}

fn check_page(name: &str, i: u32, p: &PageText, gold: &str) {
    p.validate(i).unwrap();
    assert_eq!(p.text, gold, "{name} page {i}");
    let mut marks = Vec::new();
    for line in &p.lines {
        if line.role == Role::MarginArtifact {
            let mut label = String::new();
            for id in line.glyphs.clone() {
                let g = &p.glyphs[id as usize];
                assert!(p.offsets(g.raw).next().is_none());
                label.push(g.ch);
            }
            marks.push(label);
        }
    }
    let mut expected = expected_marks(name, i);
    expected.sort();
    marks.sort();
    assert_eq!(marks, expected, "{name} page {i}");
    assert!(p.glyphs.iter().all(|g| g.turn == (i % 4) as u8));
    for (offset, ch) in gold.chars().enumerate() {
        if !ch.is_whitespace() {
            let (line, g) = p.locate(offset).unwrap();
            assert_eq!(p.lines[line].role, Role::Body);
            assert_eq!(g.ch, ch);
            if ch.is_ascii_digit() {
                assert_eq!(p.offsets(g.raw).collect::<Vec<_>>(), [offset]);
            }
        }
    }
}

// The publication under test is a real single-page viewport with two
// neighbors each way. No unrequested evidence page should become readable.
async fn check_window(name: &str, gold: &[String], center: u32) {
    let path = paper().with_file_name(format!("{name}.pdf"));
    let before = std::fs::read(&path).unwrap();
    let (h, dir) = host();
    let seed = open(&h, 1, paper().with_file_name("units.pdf"))
        .await
        .unwrap();
    wait(&h, &seed, 0, 0, true).await;
    let db = rusqlite::Connection::open(dir.join("cache.sqlite")).unwrap();
    db.execute_batch("BEGIN IMMEDIATE").unwrap();
    let d = open(&h, 2, path.clone()).await.unwrap();
    assert_eq!(d.page_count, gold.len());
    let first = wait(&h, &d, 1, center, false).await;
    assert!(!first.cached && first.pages == 0);
    let mut early = BTreeMap::new();
    for i in 0..d.page_count as u32 {
        let page = h.text_page(2, &d.doc_handle, i);
        if i.abs_diff(center) <= 2 {
            early.insert(i, page.unwrap());
        } else {
            assert_eq!(page.unwrap_err(), ErrorCode::Busy);
        }
    }
    db.execute_batch("COMMIT").unwrap();
    let full = wait(&h, &d, 1, center, true).await;
    assert!(!full.cached);
    let mut pages = Vec::new();
    for (i, text) in gold.iter().enumerate() {
        let i = i as u32;
        wait(&h, &d, 2 + i, i, true).await;
        let p = h.text_page(2, &d.doc_handle, i).unwrap();
        check_page(name, i, &p, text);
        let bytes = encode(&*p).unwrap();
        if let Some(initial) = early.get(&i) {
            assert_eq!(
                encode(&**initial).unwrap(),
                bytes,
                "{name} first window page {i}"
            );
        }
        let sql: String = db
            .query_row(
                "SELECT logical_text FROM text_page WHERE cache_key=?1 AND page_index=?2",
                rusqlite::params![
                    format!(
                        "{}/{}/{}",
                        d.doc_id.as_str(),
                        pdfx_paper::TEXT_CACHE_VERSION,
                        d.page_count
                    ),
                    i
                ],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(sql, *text);
        pages.push(bytes);
    }
    let d = open(&h, 3, path.clone()).await.unwrap();
    for (i, bytes) in pages.into_iter().enumerate() {
        let i = i as u32;
        assert!(wait(&h, &d, i + 1, i, true).await.cached);
        let hit = h.text_page(3, &d.doc_handle, i).unwrap();
        assert_eq!(encode(&*hit).unwrap(), bytes, "{name} reopened page {i}");
    }
    h.reset();
    assert_eq!(before, std::fs::read(path).unwrap());
    println!(
        "{name} center={center} early={:?} committed/reopened={}",
        early.keys(),
        gold.len()
    );
}

#[tokio::test]
async fn numbered_paragraphs_running_heads_and_folios() {
    let samples: BTreeMap<String, Vec<String>> =
        serde_json::from_str(include_str!("../../../../tests/margin-gold.json")).unwrap();
    for (name, gold) in samples {
        check_window(&name, &gold, 0).await;
        if name == "cycle" || name == "odd" || name == "footers" {
            check_window(&name, &gold, gold.len() as u32 - 1).await;
        }
    }
}

#[tokio::test]
async fn alternating_pairs_across_batch_cuts() {
    // Each pair on pages 30/32 and 31/33 has no match inside its batch.
    // The nearby, numbered Observation line is unique even at the same Y.
    let gold: Vec<_> = (1..=106)
        .map(|i| format!("Observation {i}\nResult {i}."))
        .collect();
    check_window("margins-long", &gold, 32).await;
}
