use super::*;
use serde_json::json;
use std::fs;

// Three independent hazards: an image XObject, a stroked polyline and a
// partially filled background. Every label is real, selectable PDF text.
fn mixed_pdf() -> Vec<u8> {
    let content = "BT /F 20 Tf 67 535 Td (Measuring model performance) Tj ET
BT /F 13 Tf 67 490 Td (We compare the results across three experiments.) Tj ET
q 360 0 0 90 60 355 cm /Plot Do Q
0.09 0.36 0.68 RG 3 w 65 290 m 145 324 l 240 299 l 407 343 l S
0.91 0.75 0.47 rg 60 175 136 84 re f
0 g
BT /F 14 Tf 118 396 Td (Average model accuracy) Tj ET
BT /F 14 Tf 115 308 Td (Validation loss by epoch) Tj ET
BT /F 14 Tf 116 215 Td (Training data distribution) Tj ET
BT /F 12 Tf 310 193 Td (83.5) Tj ET
BT /F 12 Tf 67 118 Td (Figure 1. Scores across the three experiments.) Tj ET\n";
    rotated_pdf(
        content,
        "/MediaBox [0 0 500 640] /CropBox [20 30 460 590] /UserUnit 1.25",
    )
}

fn two_column_pdf() -> Vec<u8> {
    let content = "BT /F 12 Tf 40 710 Td (3.1. Autoregressive diffusion) Tj ET
BT /F 10 Tf 40 680 Td (Diffusion. block x... z_t and details here) Tj ET
BT /F 10 Tf 405 680 Td (a noisy copy of the input image is sampled.) Tj ET
BT /F 10 Tf 40 660 Td (Diffusion. block x... z_t and details here) Tj ET
BT /F 10 Tf 405 660 Td (a noisy copy of the input image is sampled.) Tj ET
BT /F 10 Tf 40 640 Td (Diffusion. block x... z_t and details here) Tj ET
BT /F 10 Tf 405 640 Td (a noisy copy of the input image is sampled.) Tj ET
BT /F 10 Tf 40 620 Td (eq:factorization x = y) Tj ET\n";
    rotated_pdf(
        content,
        "/MediaBox [0 0 612 792] /CropBox [0 0 612 792] /UserUnit 1",
    )
}

fn rotated_pdf(content: &str, geometry: &str) -> Vec<u8> {
    let image =
        "E4ECE1 548EAE 94C2C8 D6E1EF 79BB9E C7EBCA 8BB4C3 5285AB 9BD8B2 DCEDD2 81C3A0 B4CADE>";
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [6 0 R 7 0 R 8 0 R 9 0 R] /Count 4 >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        format!(
            "<< /Type /XObject /Subtype /Image /Width 4 /Height 3 /BitsPerComponent 8 /ColorSpace /DeviceRGB /Filter /ASCIIHexDecode /Length {} >>\nstream\n{image}\nendstream",
            image.len()
        ),
        format!(
            "<< /Length {} >>\nstream\n{content}endstream",
            content.len()
        ),
    ];
    let math_font = if content.contains("/M ") {
        "/M << /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Oblique >> "
    } else {
        ""
    };
    for turn in [0, 90, 180, 270] {
        objects.push(format!("<< /Type /Page /Parent 2 0 R {geometry} /Rotate {turn} /Resources << /Font << /F 3 0 R {math_font}>> /XObject << /Plot 4 0 R >> >> /Contents 5 0 R >>"));
    }
    let mut pdf = String::from("%PDF-1.7\n");
    let n = objects.len() + 1;
    let mut table = format!("xref\n0 {n}\n0000000000 65535 f \n");
    for (i, object) in objects.iter().enumerate() {
        table.push_str(&format!("{:010} 00000 n \n", pdf.len()));
        pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let offset = pdf.len();
    pdf.push_str(&format!(
        "{table}trailer\n<< /Size {n} /Root 1 0 R >>\nstartxref\n{offset}\n%%EOF\n"
    ));
    pdf.into_bytes()
}

pub(super) async fn render_page(h: &Supervisor, doc: &Document, i: u32) -> ([u32; 2], Vec<u8>) {
    render_zoom(h, doc, i, 0.75).await
}

async fn render_zoom(h: &Supervisor, doc: &Document, i: u32, zoom: f64) -> ([u32; 2], Vec<u8>) {
    let args = Render {
        page_index: i,
        view_rev: 1,
        zoom,
        dpr: 1.,
        tile_origin: [0, 0],
    };
    let Output::Rendered(bitmap, rgba) = h
        .execute(
            key(h.epoch(), i + 1),
            Action::Render {
                doc_handle: doc.doc_handle.clone(),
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
    assert_eq!(bitmap.full_size, [bitmap.width, bitmap.height]);
    (bitmap.full_size, rgba)
}

#[tokio::test]
async fn mixed_page_graphics() {
    let (h, dir) = host();
    let export = std::env::var_os("PDFX_MIXED_DIR").map(PathBuf::from);
    let out = export
        .clone()
        .unwrap_or_else(|| dir.with_extension("mixed"));
    fs::create_dir_all(&out).unwrap();
    let path = out.join("mixed.pdf");
    let bytes = mixed_pdf();
    if path.exists() {
        assert_eq!(fs::read(&path).unwrap(), bytes);
    } else {
        fs::write(&path, &bytes).unwrap();
    }
    let _preserved = super::hard_pdf::Sample::capture(path.clone());
    let before = sha256(&bytes);
    let doc = open(&h, 1, path.clone()).await.unwrap();
    let mut violations = vec![];
    let mut cold_limits = Vec::new();
    for i in 0..4 {
        wait(&h, &doc, i + 1, i, true).await;
        let page = h.text_page(1, &doc.doc_handle, i).unwrap();
        let inner = [
            "Average model accuracy",
            "Validation loss by epoch",
            "Training data distribution",
            "83.5",
        ];
        for label in inner {
            assert!(page.text.contains(label), "{}", page.text);
        }
        let blocks = h
            .translation_blocks(1, &doc.doc_handle, doc.doc_id.as_str(), i)
            .unwrap();
        cold_limits.push(
            blocks
                .iter()
                .flat_map(|b| b.limits.iter().copied())
                .collect::<Vec<_>>(),
        );
        let info = &doc.pages[i as usize];
        let mut chart = [40. / 440., 145. / 560., 400. / 440., 415. / 560.];
        for _ in 0..i {
            let [l, t, r, b] = chart;
            chart = [1. - b, l, 1. - t, r];
        }
        let mask_count = blocks
            .iter()
            .flat_map(|b| &b.lines)
            .filter(|b| b[0] < chart[2] && b[2] > chart[0] && b[1] < chart[3] && b[3] > chart[1])
            .count();
        let sources = blocks.iter().map(|b| b.source.as_str()).collect::<Vec<_>>();
        println!(
            "rotation={} extracted={inner:?} chart_masks={mask_count} sources={sources:?}",
            info.pdf_rotate
        );
        for prefix in ["Measuring model", "We compare", "Figure 1."] {
            assert!(sources.iter().any(|s| s.starts_with(prefix)));
        }
        violations.push(mask_count);
        let (_, rgba) = render_page(&h, &doc, i).await;
        let count = |rgb: [u8; 3]| {
            rgba.as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| pixel[..3] == rgb)
                .count()
        };
        let image_pixels = count([0x54, 0x8e, 0xae]);
        let path_pixels = count([0x17, 0x5c, 0xad]);
        let fill_pixels = count([0xe8, 0xbf, 0x78]);
        println!("image={image_pixels} stroke={path_pixels} fill={fill_pixels}");
        assert!(image_pixels > 500 && path_pixels > 300 && fill_pixels > 5000);
        // Export the unfiltered native result and unmodified raster for Chrome.
        if export.is_some() {
            let data: Vec<_> = blocks
                .iter()
                .map(|b| {
                    json!({"source":b.source, "bbox":b.bbox, "lines":b.lines,"limits":b.limits,
                    "turn":b.turn, "heading":b.heading})
                })
                .collect();
            fs::write(
                out.join(format!("{i}.json")),
                json!({"page":info,"chart":chart,"blocks":data}).to_string(),
            )
            .unwrap();
            fs::write(out.join(format!("{i}.rgba")), rgba).unwrap();
        }
    }
    let warm = open(&h, 2, path.clone()).await.unwrap();
    for i in 0..4 {
        assert!(wait(&h, &warm, i + 1, i, true).await.cached);
        let blocks = h
            .translation_blocks(2, &warm.doc_handle, warm.doc_id.as_str(), i)
            .unwrap();
        assert_eq!(blocks.len(), 3);
        assert_eq!(
            blocks
                .iter()
                .flat_map(|b| b.limits.iter().copied())
                .collect::<Vec<_>>(),
            cold_limits[i as usize]
        );
        assert!(blocks.iter().all(|b| {
            ["Measuring model", "We compare", "Figure 1."]
                .iter()
                .any(|prefix| b.source.starts_with(prefix))
        }));
    }
    // Earlier generations may have incomplete table bounds or leaked review labels.
    let db = rusqlite::Connection::open(dir.join("cache.sqlite")).unwrap();
    for (epoch, old) in [
        (3, "/paper-4/mask-4/"),
        (4, "/paper-4/mask-1/"),
        (5, "/paper-4/mask-2/"),
        (6, "/paper-4/mask-3/"),
        (7, "/paper-5/mask-5/"),
        (8, "/paper-6/mask-6/"),
        (9, "/paper-6/mask-7/"),
        (10, "/paper-7/mask-7/"),
        (11, "/paper-12/mask-8/"),
        (12, "/paper-13/mask-9/"),
    ] {
        for table in ["text_page", "academic_index", "index_summary"] {
            let current = "/paper-22/mask-10/";
            let moved = db
                .execute(
                    &format!("UPDATE {table} SET cache_key=replace(cache_key,?1,?2) WHERE instr(cache_key,?1)>0"),
                    [current, old],
                )
                .unwrap();
            assert_eq!(moved, if table == "text_page" { 4 } else { 1 });
        }
        let reopened = open(&h, epoch, path.clone()).await.unwrap();
        let status = wait(&h, &reopened, 1, 0, true).await;
        assert!(!status.cached && status.batches > 0);
        println!("rebuilt from {old} pages={}", status.pages);
    }
    let rebuilt = open(&h, 13, path.clone()).await.unwrap();
    let hit = wait(&h, &rebuilt, 1, 0, true).await;
    assert!(hit.cached && hit.batches == 0);
    println!(
        "warm {} pages={}",
        pdfx_paper::TEXT_CACHE_VERSION,
        hit.pages
    );
    let after = sha256(&fs::read(path).unwrap());
    println!("mixed.pdf before={before} after={after}");
    assert_eq!(before, after);
    assert_eq!(violations, [0; 4]);
    h.reset();
}

const WIDE: &str = "These models use the same camera settings to compare the quality of the generated views across";

fn column_evidence(content: &mut String, count: usize) {
    for i in 0..count {
        for x in [55, 325] {
            content.push_str(&format!(
                "BT /F 10 Tf {x} {} Td (Each column has a separate paragraph of text.) Tj ET\n",
                80 + i * 12
            ));
        }
    }
}

fn browser_blocks(blocks: &[pdfx_paper::Paragraph]) -> Vec<serde_json::Value> {
    blocks
        .iter()
        .map(|b| {
            json!({
                "source":b.source, "bbox":b.bbox, "lines":b.lines, "limits":b.limits,
                "turn":b.turn, "heading":b.heading, "columnId":b.column_id,
                "columnInterval":b.column_interval,
            })
        })
        .collect()
}

#[tokio::test]
async fn spanning_tail_protected_pixels() {
    let (h, dir) = host();
    let export = std::env::var_os("PDFX_TAIL_DIR").map(PathBuf::from);
    let out = export.clone().unwrap_or_else(|| dir.with_extension("tail"));
    fs::create_dir_all(&out).unwrap();
    let mut content = String::new();
    // The second pair protects the *second* short row. Its right bound
    // must still come from the original span, not the preceding short row.
    for (i, y) in [674, 586, 484, 396].into_iter().enumerate() {
        let start = if i < 2 { y + 14 } else { y + 28 };
        content.push_str(&format!("BT /F 11 Tf 55 {start} Td ({WIDE}) Tj ET\n"));
        if i >= 2 {
            content.push_str(&format!(
                "BT /F 11 Tf 55 {} Td (several lighting conditions using) Tj ET\n",
                y + 14
            ));
        }
        content.push_str(&format!(
            "BT /F 11 Tf 55 {y} Td (independent generation.) Tj ET\n"
        ));
        if i % 2 == 0 {
            content.push_str(&format!("q 0 0 1 rg 380 {} 64 10 re f Q\n", y - 2));
        } else {
            content.push_str(&format!("BT /M 11 Tf 380 {y} Td (x=y) Tj ET\n"));
        }
    }
    column_evidence(&mut content, 4);
    let path = out.join("tail.pdf");
    fs::write(&path, rotated_pdf(&content, "/MediaBox [0 0 612 792]")).unwrap();
    let doc = open(&h, 1, path).await.unwrap();
    let mut observed = vec![];
    for i in 0..4 {
        wait(&h, &doc, i + 1, i, true).await;
        let page = h.text_page(1, &doc.doc_handle, i).unwrap();
        assert_eq!(page.diagnostic.corrupted.len(), 2);
        assert!(!page.text.contains("x=y"));
        let blocks = h
            .translation_blocks(1, &doc.doc_handle, doc.doc_id.as_str(), i)
            .unwrap();
        let tails = blocks
            .iter()
            .filter(|b| b.source.ends_with("independent generation."))
            .map(|b| (b.column_id, b.lines.len()))
            .collect::<Vec<_>>();
        println!("protected turn={i} {tails:?}");
        observed.push(tails);
        // Replay pre-fix column assignments. Segmentation must still reject
        // protected right-hand ink, including a gap past the first tail.
        let mut replay: pdfx_paper::PageText =
            pdfx_paper::decode(&pdfx_paper::encode(page.as_ref()).unwrap()).unwrap();
        for (n, text) in page.text.lines().enumerate() {
            if text == "independent generation." {
                assert_eq!(page.lines[n].column_id, 0);
                assert_eq!(page.lines[n - 1].column_id, 255);
                replay.lines[n].column_id = 255;
                replay.lines[n].column_interval = page.lines[n - 1].column_interval;
            }
        }
        let mut blue =
            [118., 308.].map(|y| [380. / 612., (y - 8.) / 792., 444. / 612., (y + 2.) / 792.]);
        for _ in 0..i {
            blue = blue.map(|[l, t, r, b]| [1. - b, l, 1. - t, r]);
        }
        let regrouped =
            replay.translation_blocks_with_graphics(doc.pages[i as usize].visual_points(), &blue);
        assert_eq!(
            regrouped
                .iter()
                .filter(|b| b.source == "independent generation.")
                .count(),
            4
        );
        if export.is_some() {
            let (raster, rgba) = render_page(&h, &doc, i).await;
            let data = browser_blocks(&blocks);
            fs::write(
                out.join(format!("{i}.json")),
                json!({"page":doc.pages[i as usize],"blocks":data,"raster":raster}).to_string(),
            )
            .unwrap();
            fs::write(out.join(format!("{i}.rgba")), rgba).unwrap();
        }
    }
    h.reset();
    assert_eq!(observed, vec![vec![(0, 1); 4]; 4]);
}

#[tokio::test]
async fn local_side_by_side_captions_keep_four_and_five_rows_across_rotations() {
    let (h, dir) = host();
    let path = dir.with_extension("local-captions.pdf");
    let mut content = String::new();
    content.push_str(
        "BT /F 11 Tf 55 700 Td (The full width introduction remains one paragraph above.) Tj ET\n",
    );
    for (left, right, y) in [
        (
            "Figure 2. Left caption line one",
            "Figure 3. Right caption line one",
            520,
        ),
        ("Left caption line two", "Right caption line two", 506),
        ("Left caption line three", "Right caption line three", 492),
        ("Left caption line four", "Right caption line four", 478),
    ] {
        content.push_str(&format!(
            "BT /F 10 Tf 55 {y} Td ({left}) Tj ET\nBT /F 10 Tf 325 {y} Td ({right}) Tj ET\n"
        ));
    }
    content.push_str("BT /F 10 Tf 325 464 Td (Right caption line five.) Tj ET\n");
    content.push_str(
        "BT /F 11 Tf 55 250 Td (The full width conclusion remains one paragraph below.) Tj ET\n",
    );
    fs::write(&path, rotated_pdf(&content, "/MediaBox [0 0 612 792]")).unwrap();
    let doc = open(&h, 1, path).await.unwrap();
    for turn in 0..4 {
        wait(&h, &doc, turn + 1, turn, true).await;
        let blocks = h
            .translation_blocks(1, &doc.doc_handle, doc.doc_id.as_str(), turn)
            .unwrap();
        let left = blocks
            .iter()
            .find(|block| block.source.starts_with("Figure 2."))
            .unwrap();
        let right = blocks
            .iter()
            .find(|block| block.source.starts_with("Figure 3."))
            .unwrap();
        assert_eq!(left.lines.len(), 4, "turn={turn} {left:?}");
        assert_eq!(right.lines.len(), 5, "turn={turn} {right:?}");
        assert_eq!(left.column_id, 0, "turn={turn}");
        assert_eq!(right.column_id, 1, "turn={turn}");
        assert!(left.column_interval[1] < 0.8, "turn={turn}");
        assert!(right.column_interval[0] > 0.2, "turn={turn}");
        assert!(!left.source.contains("Figure 3."), "turn={turn}");
        assert!(!right.source.contains("Figure 2."), "turn={turn}");
        for block in blocks.iter().filter(|block| {
            block.source.starts_with("The full width introduction")
                || block.source.starts_with("The full width conclusion")
        }) {
            assert_eq!(block.column_id, 0, "turn={turn}");
            assert_eq!(block.column_interval, [0., 1.], "turn={turn}");
        }
    }
    h.reset();
}

#[tokio::test]
async fn elon_row_mask_pdfium_samples_keep_right_rows_independent() {
    for (sample, right, text) in [
        ("340", 340., "RIGHT SIDE STARTS HERE"),
        ("343", 343., "I see more new scenes."),
    ] {
        let (h, dir) = host();
        let path = dir.with_extension(format!("elon-{sample}.pdf"));
        let mut content = format!(
            "BT /F 11 Tf 55 550 Td (A COMMON LONG UPPER ROW ACROSS THE PAGE) Tj ET\n\
BT /F 11 Tf 55 538 Td (WITH EXTRA DATA) Tj ET\n\
BT /F 11 Tf {right:.2} 542.95 Td ({text}) Tj ET\n0 g\n"
        );
        for i in 0..10 {
            let y = 400 - i * 12;
            content.push_str(&format!(
                "BT /F 10 Tf 55 {y} Td (LEFT COLUMN EVIDENCE TEXT) Tj ET\n"
            ));
            content.push_str(&format!(
                "BT /F 10 Tf 340 {y} Td (RIGHT COLUMN EVIDENCE TEXT) Tj ET\n"
            ));
        }
        fs::write(&path, rotated_pdf(&content, "/MediaBox [0 0 612 792]")).unwrap();
        let doc = open(&h, 1, path).await.unwrap();
        assert_eq!(doc.page_count, 4);
        for turn in 0..4 {
            wait(&h, &doc, turn + 1, turn, true).await;
            let blocks = h
                .translation_blocks(1, &doc.doc_handle, doc.doc_id.as_str(), turn)
                .unwrap();
            let right_block = blocks.iter().find(|b| b.source == text).unwrap();
            let left = blocks
                .iter()
                .find(|b| b.source.starts_with("A COMMON LONG"))
                .unwrap();
            assert_ne!(right_block.bbox, left.bbox, "sample={sample} turn={turn}");
            let tail = blocks
                .iter()
                .find(|b| b.source == "WITH EXTRA DATA")
                .unwrap();
            assert!(!left.lines.is_empty());
            assert_ne!(left.column_id, 1, "sample={sample} turn={turn}");
            assert_ne!(tail.column_id, 1, "sample={sample} turn={turn}");
            assert_ne!(left.source, right_block.source);
            assert_ne!(tail.source, right_block.source);
            println!(
                "elon sample={sample} turn={turn} left={} right={} rows={}",
                left.column_id,
                right_block.column_id,
                left.lines.len() + tail.lines.len() + right_block.lines.len()
            );
        }
        h.reset();
    }
}

// Distinct ink colors let the browser identify every antialiased source
// pixel without trusting the paragraph geometry under test.
#[tokio::test]
async fn pending_right_peer_limits() {
    let export = std::env::var_os("PDFX_PEER_DIR").map(PathBuf::from);
    let offsets: [f64; 9] = [-4.94, -4.95, -4.95002, -5., 4.94, 4.95, 4.95002, 5., -5.];
    for (case, offset) in offsets.into_iter().enumerate() {
        let (h, dir) = host();
        let out = export.clone().unwrap_or_else(|| dir.with_extension("peer"));
        fs::create_dir_all(&out).unwrap();
        let path = out.join(format!("{case}.pdf"));
        let top = if case == 8 { 240 } else { 242 };
        let mut content = format!(
            "BT /F 11 Tf 55 {} Td (A COMMON, TEST ACROSS SEVERAL SCENES CAN TEST A COMMON RESULT) Tj ET
1 0 0 rg BT /F 11 Tf 55 246 Td (new scene.) Tj ET
0 0 1 rg BT /F 11 Tf 340 {:.5} Td ({} more scenes.) Tj ET\n0 g\n",
            500 - top,
            246. - offset,
            if case == 8 { "Some" } else { "some" }
        );
        column_evidence(&mut content, 4);
        fs::write(&path, rotated_pdf(&content, "/MediaBox [0 0 500 500]")).unwrap();
        let doc = open(&h, 1, path).await.unwrap();
        for i in 0..4 {
            wait(&h, &doc, i + 1, i, true).await;
            let blocks = h
                .translation_blocks(1, &doc.doc_handle, doc.doc_id.as_str(), i)
                .unwrap();
            let upper = blocks
                .iter()
                .find(|b| b.source.starts_with("A COMMON"))
                .unwrap();
            let tail = blocks
                .iter()
                .find(|b| b.source.ends_with("new scene."))
                .unwrap();
            let peer = blocks
                .iter()
                .find(|b| b.source.ends_with("more scenes."))
                .unwrap();
            assert_eq!((upper.column_id, peer.column_id), (255, 1));
            assert_eq!(tail.column_id, if offset.abs() < 5. { 0 } else { 255 });
            // Check the shared vertical limit in both directions when
            // these two ink boxes are separated. Negative offsets overlap
            // the comma on the far left and need a split mask in Chrome.
            let local_y = |[l, t, r, b]: [f64; 4]| {
                [[t, b], [1. - r, 1. - l], [1. - b, 1. - t], [l, r]][i as usize]
            };
            let bottom = local_y(upper.lines[0])[1];
            let start = local_y(peer.lines[0])[0];
            if offset > 0. {
                assert!(bottom < start);
                let midpoint = (bottom + start) / 2.;
                let below = local_y(upper.limits[0])[1];
                let above = local_y(peer.limits[0])[0];
                assert!(below >= bottom && below <= midpoint + 1e-9);
                assert!(above <= start && above >= midpoint - 1e-9);
            } else {
                assert!(start < bottom);
            }
            if export.is_some() {
                let (raster, rgba) = render_zoom(&h, &doc, i, 1.5).await;
                let data = browser_blocks(&blocks);
                fs::write(
                    out.join(format!("{case}-{i}.json")),
                    json!({"blocks":data,"raster":raster}).to_string(),
                )
                .unwrap();
                fs::write(out.join(format!("{case}-{i}.rgba")), rgba).unwrap();
            }
        }
        h.reset();
    }
}

#[tokio::test]
async fn spanning_tail_peer_threshold_and_local_pitch() {
    let (h, dir) = host();
    let path = dir.with_extension("pdf");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut content = String::new();
    let offsets = [4.94, 4.95, 4.95002, 5.0, -4.94, -4.95, -4.95002, -5.0];
    for (i, delta) in offsets.into_iter().enumerate() {
        let y = 702 - 40 * i;
        content.push_str(&format!(
            "BT /F 11 Tf 55 {} Td ({WIDE}) Tj ET
BT /F 11 Tf 55 {y} Td (Left tail {i}.) Tj ET
BT /F 11 Tf 325 {:.5} Td (Right peer {i}.) Tj ET\n",
            y + 14,
            y as f64 + delta
        ));
    }
    content.push_str(
        "BT /F 8 Tf 55 370 Td (a common measure across several scenes can assess success on a common) Tj ET
BT /F 8 Tf 55 364 Td (new scene.) Tj ET\n",
    );
    column_evidence(&mut content, 20);
    fs::write(&path, rotated_pdf(&content, "/MediaBox [0 0 612 792]")).unwrap();
    let doc = open(&h, 1, path).await.unwrap();
    let mut cases = vec![];
    let mut pitches = vec![];
    for i in 0..4 {
        wait(&h, &doc, i + 1, i, true).await;
        let page = h.text_page(1, &doc.doc_handle, i).unwrap();
        let blocks = h
            .translation_blocks(1, &doc.doc_handle, doc.doc_id.as_str(), i)
            .unwrap();
        let line = |text: &str| {
            let (line, _) = page.locate(page.text.find(text).unwrap()).unwrap();
            let row = &page.lines[line];
            assert_eq!(page.glyphs[row.glyphs.start as usize].em, 11.);
            (
                row.column_id,
                page.glyphs[row.glyphs.start as usize].baseline,
            )
        };
        let mut sizes: Vec<_> = page.glyphs.iter().map(|g| g.em).collect();
        let mid = sizes.len() / 2;
        assert_eq!(*sizes.select_nth_unstable_by(mid, f64::total_cmp).1, 10.);
        let (first, _) = page
            .locate(page.text.find("a common measure").unwrap())
            .unwrap();
        let row = |n: usize| &page.glyphs[page.lines[n].glyphs.start as usize];
        assert_eq!(
            (
                row(first).em,
                row(first + 1).em,
                row(first + 1).baseline - row(first).baseline
            ),
            (8., 8., 6.)
        );
        let mut ids = vec![];
        for (n, delta) in offsets.iter().enumerate() {
            let l = format!("Left tail {n}.");
            let r = format!("Right peer {n}.");
            let (id, y) = line(&l);
            let (peer, v) = line(&r);
            println!("peer turn={i} case={n} delta={:.8} id={id}", v - y);
            assert!((v - y + delta).abs() < 0.001);
            assert_eq!(peer, 1);
            let left = blocks.iter().find(|b| b.source.contains(&l)).unwrap();
            let right = blocks.iter().find(|b| b.source.contains(&r)).unwrap();
            assert_eq!((left.column_id, right.column_id), (id, 1));
            assert_ne!(left.source, right.source);
            let axis = i as usize % 2;
            let tail = left.lines.last().unwrap();
            assert!(tail[axis + 2] < right.bbox[axis] || right.bbox[axis + 2] < tail[axis]);
            ids.push(id);
        }
        cases.push(ids);
        let short = blocks
            .iter()
            .find(|b| b.source.ends_with("new scene."))
            .unwrap();
        println!(
            "pitch turn={i} id={} lines={}",
            short.column_id,
            short.lines.len()
        );
        pitches.push((short.column_id, short.lines.len()));
    }
    h.reset();
    assert_eq!(cases, vec![vec![0, 0, 0, 255, 0, 0, 0, 255]; 4]);
    assert_eq!(pitches, vec![(255, 2); 4]);
}

#[tokio::test]
async fn paper_15_spanning_tail_is_reindexed_and_reused_as_one_caption() {
    let (h, dir) = host();
    let path = dir.with_extension("pdf");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut content = String::new();
    for (i, line) in [
        "Figure 5. We compare many independent generations under the same conditions for all views and input images.",
        "Top: We compare many independent generations under the same conditions for all views and input images.",
        "Middle: We compare many independent generations under the same conditions for all views and input images.",
        "Bottom: We compare many independent generations under the same conditions for all views and input images.",
        "Our model can process multiple views at the same time and all other methods require a separate round of",
        "independent generation.",
    ].iter().enumerate() {
        content.push_str(&format!("BT /F 9 Tf 55 {} Td ({line}) Tj ET\n", 670 - i * 11));
    }
    for y in [560, 548, 536] {
        for x in [55, 325] {
            content.push_str(&format!(
                "BT /F 10 Tf {x} {y} Td (A separate column of prose appears here.) Tj ET\n"
            ));
        }
    }
    fs::write(&path, rotated_pdf(&content, "/MediaBox [0 0 612 792]")).unwrap();
    let initial = open(&h, 1, path.clone()).await.unwrap();
    assert!(!wait(&h, &initial, 1, 0, true).await.cached);
    // Persist the split tail in a complete paper-15 cache. Recompute the
    // digests too: rejection must be due to the version, not corrupt data.
    use sha2::{Digest, Sha256};
    let db = rusqlite::Connection::open(dir.join("cache.sqlite")).unwrap();
    let current: String = db
        .query_row("SELECT cache_key FROM index_summary", [], |r| r.get(0))
        .unwrap();
    assert!(current.contains("/paper-22/"));
    let old = current.replace("/paper-22/", "/paper-15/");
    for turn in 0_u32..4 {
        let blob: Vec<u8> = db
            .query_row(
                "SELECT body FROM text_page WHERE page_index=?1",
                [turn],
                |r| r.get(0),
            )
            .unwrap();
        let raw = lz4_flex::decompress_size_prepended(&blob).unwrap();
        let (mut page, graphics): (pdfx_paper::PageText, Vec<[f64; 4]>) =
            pdfx_paper::decode(&raw).unwrap();
        page.lines[5].column_id = 0;
        page.lines[5].column_interval = page.lines[6].column_interval;
        page.validate(turn).unwrap();
        let split = page.translation_blocks(initial.pages[turn as usize].visual_points());
        assert_eq!(split[0].lines.len(), 5);
        assert_eq!(split[1].source, "independent generation.");
        let raw = pdfx_paper::encode(&(page, graphics)).unwrap();
        let body = lz4_flex::compress_prepend_size(&raw);
        let digest = Sha256::new()
            .chain_update(&old)
            .chain_update(turn.to_be_bytes())
            .chain_update(&body)
            .finalize();
        db.execute(
            "UPDATE text_page SET cache_key=?1,body=?2,digest=?3 WHERE page_index=?4",
            rusqlite::params![old, body, digest.as_slice(), turn],
        )
        .unwrap();
    }
    let index: Vec<u8> = db
        .query_row("SELECT body FROM academic_index", [], |r| r.get(0))
        .unwrap();
    let digest = Sha256::new()
        .chain_update(&old)
        .chain_update(index)
        .finalize();
    db.execute(
        "UPDATE academic_index SET cache_key=?1,digest=?2",
        rusqlite::params![old, digest.as_slice()],
    )
    .unwrap();
    db.execute("UPDATE index_summary SET cache_key=?1", [old])
        .unwrap();
    for epoch in [2, 3] {
        let doc = open(&h, epoch, path.clone()).await.unwrap();
        let status = wait(&h, &doc, 1, 0, true).await;
        assert_eq!(status.cached, epoch == 3);
        assert_eq!(status.batches == 0, epoch == 3);
        for turn in 0..4 {
            wait(&h, &doc, 2 + turn, turn, true).await;
            let blocks = h
                .translation_blocks(epoch, &doc.doc_handle, doc.doc_id.as_str(), turn)
                .unwrap();
            assert_eq!(blocks.len(), 3);
            let figure = &blocks[0];
            assert_eq!(figure.turn, turn as u8);
            assert_eq!(figure.lines.len(), 6);
            assert_eq!(figure.column_id, 255);
            assert!(!figure.heading);
            assert!(
                figure.source.starts_with("Figure 5.")
                    && figure.source.ends_with("independent generation.")
            );
            assert_eq!([blocks[1].column_id, blocks[2].column_id], [0, 1]);
        }
    }
    h.reset();
}

#[tokio::test]
async fn synthetic_two_column_pdfium_layout_isolated_by_column() {
    let (h, dir) = host();
    let out = dir.with_extension("columns");
    let path = out.join("two-column.pdf");
    let bytes = two_column_pdf();
    fs::create_dir_all(&out).unwrap();
    fs::write(&path, &bytes).unwrap();
    let before = sha256(&bytes);
    let doc = open(&h, 1, path.clone()).await.unwrap();
    wait(&h, &doc, 1, 0, true).await;
    let page = h.text_page(1, &doc.doc_handle, 0).unwrap();
    page.validate(0).unwrap();
    assert!(page.text.contains("3.1. Autoregressive diffusion"));
    assert!(page.text.contains("Diffusion. block x... z_t"));
    assert!(page.text.contains("a noisy copy of the input image"));

    let ids: std::collections::BTreeSet<_> = page
        .lines
        .iter()
        .filter(|line| line.role == Role::Body)
        .map(|line| line.column_id)
        .collect();
    assert!(ids.contains(&0) && ids.contains(&1), "column ids={ids:?}");
    for line in &page.lines {
        if line.role == Role::Body && line.column_id == 0 {
            assert!(line.column_interval[1] <= 0.52, "{line:?}");
        }
        if line.role == Role::Body && line.column_id == 1 {
            assert!(line.column_interval[0] >= 0.48, "{line:?}");
        }
    }

    let blocks = h
        .translation_blocks(1, &doc.doc_handle, doc.doc_id.as_str(), 0)
        .unwrap();
    assert!(
        blocks
            .iter()
            .any(|block| block.heading && block.source.starts_with("3.1."))
    );
    assert!(
        blocks
            .iter()
            .any(|block| block.source.contains("Diffusion."))
    );
    assert!(
        blocks
            .iter()
            .any(|block| block.source.contains("a noisy copy"))
    );
    for block in &blocks {
        assert!(block.bbox[2] <= 0.52 || block.bbox[0] >= 0.48, "{block:?}");
        assert!(!(block.source.contains("Diffusion.") && block.source.contains("a noisy copy")));
    }
    assert_eq!(before, sha256(&fs::read(path).unwrap()));
    h.reset();
}

// Inputs are isolated pages named <paper>-<page>-<turn>.pdf. Repeating a
// page in one document would flag its footnotes as running headers.
// No translation service, JS-side layout or filtering of native candidates.
#[tokio::test]
#[ignore = "requires PDFX_ROTATED_PAGES and PDFX_RASTER_DIR"]
async fn export_rotated_papers() {
    let input = PathBuf::from(std::env::var_os("PDFX_ROTATED_PAGES").unwrap());
    let output = PathBuf::from(std::env::var_os("PDFX_RASTER_DIR").unwrap());
    for file in fs::read_dir(input).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "pdf") {
            continue;
        }
        let (sample, turn) = path
            .file_stem()
            .unwrap()
            .to_str()
            .unwrap()
            .rsplit_once('-')
            .unwrap();
        let out = output.join(sample);
        fs::create_dir_all(&out).unwrap();
        let (h, _) = host();
        let doc = open(&h, 1, path.clone()).await.unwrap();
        assert_eq!(doc.page_count, 1);
        let i = 0;
        assert_eq!(doc.pages[0].pdf_rotate, turn.parse::<u16>().unwrap() * 90);
        {
            wait(&h, &doc, i + 1, i, true).await;
            let page = h.text_page(1, &doc.doc_handle, i).unwrap();
            page.validate(i).unwrap();
            let blocks = h
                .translation_blocks(1, &doc.doc_handle, doc.doc_id.as_str(), i)
                .unwrap();
            let data: Vec<_> = blocks.iter().map(|b| json!({"source":b.source,"bbox":b.bbox,"lines":b.lines,"limits":b.limits,"turn":b.turn,"heading":b.heading})).collect();
            let (raster, rgba) = render_page(&h, &doc, i).await;
            fs::write(
                out.join(format!("{turn}.json")),
                json!({"page":doc.pages[i as usize],"blocks":data,"raster":raster}).to_string(),
            )
            .unwrap();
            fs::write(
                out.join(format!("{turn}.raw.json")),
                serde_json::to_vec(&*page).unwrap(),
            )
            .unwrap();
            fs::write(out.join(format!("{turn}.rgba")), rgba).unwrap();
        }
        let warm = open(&h, 2, path.clone()).await.unwrap();
        {
            assert!(wait(&h, &warm, i + 1, i, true).await.cached);
            let page = h.text_page(2, &warm.doc_handle, i).unwrap();
            assert_eq!(
                serde_json::to_vec(&*page).unwrap(),
                fs::read(out.join(format!("{turn}.raw.json"))).unwrap()
            );
        }
        h.reset();
    }
}

// A full-width booktabs table between two columns of prose. PDFium must
// expose all ten cell labels even though none may enter a translation plan.
#[tokio::test]
async fn booktabs_graphics() {
    booktabs("booktabs", 542, 399, 350, [580, 552, 512, 468, 424]).await;
}

#[tokio::test]
async fn tall_booktabs_graphics() {
    booktabs("tall", 540, 320, 270, [580, 552, 505, 435, 365]).await;
}

#[tokio::test]
async fn sparse_booktabs_graphics() {
    sparse_table("sparse", 70).await;
}

#[tokio::test]
async fn sparse_span_71() {
    sparse_table("span71", 71).await;
}

#[tokio::test]
async fn sparse_span_72() {
    sparse_table("span72", 72).await;
}

#[tokio::test]
async fn sparse_span_73() {
    sparse_table("span73", 73).await;
}

// Move only the last row across the former one-third coverage cutoff.
async fn sparse_table(name: &str, span: u32) {
    let mut content = String::from(
        "BT /F 11 Tf 80 660 Td (We evaluate language models.) Tj ET
BT /F 11 Tf 325 270 Td (Both models improve accuracy.) Tj ET
",
    );
    append_table(&mut content, 540, 320, [580, 550, 500, 465, 500 - span]);
    check_ruled_page(name, &content, &LABELS, &["We evaluate", "Both models"]).await;
}

async fn booktabs(name: &str, mid: u32, bottom: u32, below: u32, rows: [u32; 5]) {
    let mut content = format!(
        "BT /F 11 Tf 80 660 Td (We evaluate language models.) Tj ET
BT /F 11 Tf 325 660 Td (The scores are shown below.) Tj ET
BT /F 11 Tf 80 {below} Td (We repeat each experiment.) Tj ET
BT /F 11 Tf 325 {below} Td (Both models improve accuracy.) Tj ET
",
    );
    append_table(&mut content, mid, bottom, rows);
    check_ruled_page(
        name,
        &content,
        &LABELS,
        &["We evaluate", "The scores", "We repeat", "Both models"],
    )
    .await;
}

const LABELS: [[&str; 2]; 5] = [
    ["Model family", "Evaluation tasks"],
    ["Language model", "Task group"],
    ["Base LM", "Word prediction"],
    ["Large LM", "Text completion"],
    ["Fine tuning", "Question answering"],
];

fn append_table(content: &mut String, mid: u32, bottom: u32, rows: [u32; 5]) {
    content.push_str(&format!(
        "1 w 80 600 m 532 600 l S
0.5 w 280 570 m 532 570 l S
0.7 w 80 {mid} m 532 {mid} l S
1 w 80 {bottom} m 532 {bottom} l S
",
    ));
    for (row, y) in LABELS.iter().zip(rows) {
        for (label, x) in row.iter().zip([92, 325]) {
            content.push_str(&format!("BT /F 12 Tf {x} {y} Td ({label}) Tj ET\n"));
        }
    }
}

// Page furniture with an extra short header rule, a compact double header
// and aligned prose in two columns must not become a page-sized table.
#[tokio::test]
async fn separators_graphics() {
    let content = "1 w 80 750 m 532 750 l S
0.5 w 280 728 m 532 728 l S
0.7 w 80 705 m 532 705 l S
1 w 80 42 m 532 42 l S
BT /F 11 Tf 80 650 Td (We evaluate language models.) Tj ET
BT /F 11 Tf 325 650 Td (The scores are shown below.) Tj ET
BT /F 11 Tf 80 420 Td (We repeat each experiment.) Tj ET
BT /F 11 Tf 325 420 Td (Both models improve accuracy.) Tj ET
BT /F 11 Tf 80 130 Td (The final comparison is consistent.) Tj ET
BT /F 11 Tf 325 130 Td (All settings use the same corpus.) Tj ET\n";
    check_ruled_page(
        "separators",
        content,
        &[],
        &[
            "We evaluate",
            "The scores",
            "We repeat",
            "Both models",
            "The final",
            "All settings",
        ],
    )
    .await;
}

async fn check_ruled_page(name: &str, content: &str, labels: &[[&str; 2]], prose: &[&str]) {
    let (h, dir) = host();
    let out = std::env::var_os(format!("PDFX_{}_DIR", name.to_uppercase()))
        .map(PathBuf::from)
        .unwrap_or_else(|| dir.with_extension(name));
    fs::create_dir_all(&out).unwrap();
    let path = out.join(format!("{name}.pdf"));
    let bytes = rotated_pdf(content, "/MediaBox [0 0 612 792]");
    if path.exists() {
        assert_eq!(fs::read(&path).unwrap(), bytes);
    } else {
        fs::write(&path, &bytes).unwrap();
    }
    let _preserved = super::hard_pdf::Sample::capture(path.clone());
    let doc = open(&h, 1, path.clone()).await.unwrap();
    let mut violations = vec![];
    for i in 0..4 {
        wait(&h, &doc, i + 1, i, true).await;
        let page = h.text_page(1, &doc.doc_handle, i).unwrap();
        page.validate(i).unwrap();
        for label in labels.iter().flatten() {
            assert!(
                page.text.contains(label),
                "missing {label} in {}",
                page.text
            );
        }
        let blocks = h
            .translation_blocks(1, &doc.doc_handle, doc.doc_id.as_str(), i)
            .unwrap();
        let sources: Vec<_> = blocks.iter().map(|b| b.source.as_str()).collect();
        for &prefix in prose {
            assert!(sources.iter().any(|s| s.starts_with(prefix)), "{sources:?}");
        }
        println!(
            "{name} turn={i} labels={} sources={sources:?}",
            labels.len() * 2
        );
        violations.push(
            labels
                .iter()
                .flatten()
                .filter(|label| sources.iter().any(|s| s.contains(**label)))
                .count(),
        );
        let (raster, rgba) = render_page(&h, &doc, i).await;
        let data: Vec<_> = blocks.iter().map(|b| json!({"source":b.source,"bbox":b.bbox,"lines":b.lines,"limits":b.limits,"turn":b.turn,"heading":b.heading})).collect();
        fs::write(
            out.join(format!("{i}.json")),
            json!({"page":doc.pages[i as usize],"blocks":data,"raster":raster}).to_string(),
        )
        .unwrap();
        fs::write(out.join(format!("{i}.rgba")), rgba).unwrap();
    }
    let warm = open(&h, 2, path.clone()).await.unwrap();
    for i in 0..4 {
        assert!(wait(&h, &warm, i + 1, i, true).await.cached);
        let page = h.text_page(2, &warm.doc_handle, i).unwrap();
        assert_eq!(
            page.lines
                .iter()
                .filter(|line| line.overlaps_graphic)
                .count(),
            labels.len() * 2
        );
        for label in labels.iter().flatten() {
            assert!(page.text.contains(label));
        }
        let blocks = h
            .translation_blocks(2, &warm.doc_handle, warm.doc_id.as_str(), i)
            .unwrap();
        assert_eq!(blocks.len(), prose.len());
    }
    h.reset();
    assert_eq!(fs::read(path).unwrap(), bytes);
    assert_eq!(violations, [0; 4]);
}
