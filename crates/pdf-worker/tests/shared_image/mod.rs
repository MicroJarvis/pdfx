//! Many pages share exactly one uncompressed image.
//! Keep the generated files under target so WKWebView opens these same bytes.
use super::*;
use pdfx_pdf_worker::wire::{self, Frame, Reply, Response};
use std::{io::Write, process::Stdio, time::Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const OPEN: Duration = Duration::from_secs(30);

fn generate(name: &str, count: usize, side: usize) -> PathBuf {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../target/reader-{name}.pdf"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    let mut object = |body: &[u8]| {
        offsets.push(pdf.len());
        writeln!(pdf, "{} 0 obj", offsets.len()).unwrap();
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    };
    object(b"<< /Type /Catalog /Pages 2 0 R >>");
    let kids = (0..count)
        .map(|i| format!("{} 0 R ", 5 + 2 * i))
        .collect::<String>();
    object(
        format!("<< /Type /Pages /Count {count} /Kids [{kids}] /MediaBox [0 0 612 792] >>")
            .as_bytes(),
    );
    object(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>");
    let mut image = format!(
        "<< /Type /XObject /Subtype /Image /Width {side} /Height {side} \
         /ColorSpace /DeviceGray /BitsPerComponent 8 /Length {} >>\nstream\n",
        side * side
    )
    .into_bytes();
    for i in 0..side * side {
        // A gray vertical stripe at the center remains visible between columns.
        let x = i % side;
        image.push(if x.abs_diff(side / 2) < side / 24 {
            94
        } else {
            210 + ((i / side + x) % 40) as u8
        });
    }
    image.extend_from_slice(b"\nendstream");
    object(&image);
    for i in 0..count {
        object(
            format!(
                "<< /Type /Page /Parent 2 0 R /Resources << /Font << /F 3 0 R >> \
             /XObject << /Im 4 0 R >> >> /Contents {} 0 R >>",
                6 + 2 * i
            )
            .as_bytes(),
        );
        let mut content = String::from("q 612 0 0 792 0 0 cm /Im Do Q\n");
        for x in [32, 334] {
            content.push_str(&format!("BT /F 10 Tf {x} 754 Td 16 TL\n"));
            for line in 1..=40 {
                content.push_str(&format!(
                    "(Page {:05} column {x} row {line:02}) Tj T*\n",
                    i + 1
                ));
            }
            content.push_str("ET\n");
        }
        let rgb = if i == 0 {
            "1 0 0"
        } else if i + 1 == count {
            "0 0 1"
        } else {
            "0 1 0"
        };
        content.push_str(&format!("{rgb} rg 260 0 20 792 re f\n"));
        object(
            format!(
                "<< /Length {} >>\nstream\n{content}endstream",
                content.len()
            )
            .as_bytes(),
        );
    }
    let size = offsets.len() + 1;
    let xref = pdf.len();
    write!(pdf, "xref\n0 {size}\n0000000000 65535 f\r\n").unwrap();
    for offset in offsets {
        write!(pdf, "{offset:010} 00000 n\r\n").unwrap();
    }
    writeln!(
        pdf,
        "trailer\n<< /Root 1 0 R /Size {size} >>\nstartxref\n{xref}\n%%EOF"
    )
    .unwrap();
    std::fs::write(&path, &pdf).unwrap();
    println!(
        "{name} {count} pages shared {side}x{side}, {} bytes SHA-256 {}",
        pdf.len(),
        sha256(&pdf)
    );
    path
}

fn check_pixels(rgba: &[u8], first: bool) {
    assert_eq!(rgba.len(), 612 * 792 * 4);
    let pixel = |x: usize| {
        let pos = (396 * 612 + x) * 4;
        &rgba[pos..pos + 4]
    };
    assert_eq!(pixel(306), [94, 94, 94, 255]);
    assert_eq!(
        pixel(270),
        if first {
            [255, 0, 0, 255]
        } else {
            [0, 0, 255, 255]
        }
    );
    // Both columns contain visible black glyphs.
    for x in [32, 334] {
        assert!((38..680).any(|y| {
            rgba[(y * 612 + x) * 4..(y * 612 + x + 180) * 4]
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0] < 64)
        }));
    }
}

// Measure the real child pipe separately from UI scheduling and the host.
async fn direct(name: &str, count: usize, side: usize) {
    let path = generate(name, count, side);
    let bytes = std::fs::read(&path).unwrap();
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_pdfx-pdf-worker"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    let start = Instant::now();
    for (id, page_index) in [None, Some(0), Some(count as u32 - 1)]
        .into_iter()
        .enumerate()
    {
        let envelope = key(1, id as u32);
        let body = match page_index {
            None => wire::Command::Open { size: bytes.len() },
            Some(page_index) => wire::Command::Render(Render {
                page_index,
                zoom: 0.75,
                dpr: 1.,
                tile_origin: [0, 0],
                view_rev: 1,
            }),
        };
        let request = serde_json::to_vec(&Frame {
            envelope: envelope.clone(),
            body,
        })
        .unwrap();
        input.write_u32(request.len() as u32).await.unwrap();
        input.write_all(&request).await.unwrap();
        if page_index.is_none() {
            input.write_all(&bytes).await.unwrap();
        }
        input.flush().await.unwrap();
        let size = output.read_u32().await.unwrap() as usize;
        assert!(size <= wire::HEADER_LIMIT);
        let mut buffer = vec![0; size];
        output.read_exact(&mut buffer).await.unwrap();
        let frame: Frame<Reply> = serde_json::from_slice(&buffer).unwrap();
        assert_eq!(frame.envelope, Envelope { seq: 1, ..envelope });
        match (page_index, frame.body.unwrap()) {
            (None, Response::Opened(pages)) => {
                assert_eq!(pages.len(), count);
                assert!(pages.iter().enumerate().all(
                    |(i, p)| p.page_index as usize == i && [p.width, p.height] == [612., 792.]
                ));
                println!("{name} direct page table {:.3?}", start.elapsed());
            }
            (Some(i), Response::Rendered(tile)) => {
                assert_eq!(tile.page_index, i);
                assert_eq!(tile.full_size, [612, 792]);
                let mut rgba = vec![0; 612 * 792 * 4];
                output.read_exact(&mut rgba).await.unwrap();
                check_pixels(&rgba, i == 0);
                println!(
                    "{name} direct through page {} {:.3?}",
                    i + 1,
                    start.elapsed()
                );
            }
            _ => panic!("unexpected response"),
        }
    }
    drop(input);
    assert!(child.wait().await.unwrap().success());
    assert_eq!(std::fs::read(path).unwrap(), bytes);
}

#[tokio::test]
async fn shared_images_do_not_scale_page_table_cost_by_raster_size() {
    for (name, count, side) in [("a1", 1000, 2048), ("a2", 10000, 768)] {
        tokio::time::timeout(OPEN, direct(name, count, side))
            .await
            .unwrap();
    }
}

async fn last_page(host: &Supervisor, doc: &Document, id: u32) {
    let start = Instant::now();
    let done = host
        .execute(key(1, id), render(doc, 9999, 1), BUDGET)
        .await
        .unwrap();
    let elapsed = start.elapsed();
    assert!(elapsed < BUDGET);
    assert_eq!(done.terminal.state(), State::Completed);
    assert_eq!(
        done.envelope,
        Envelope {
            seq: 1,
            ..key(1, id)
        }
    );
    let Output::Rendered(info, rgba) = done.result.unwrap() else {
        panic!()
    };
    assert_eq!(info.page_index, 9999);
    check_pixels(&rgba, false);
    println!("B r{id} p10000 {elapsed:.3?} gray 94 blue 0,0,255,255");
}

#[tokio::test]
async fn shared_image_cancel_and_recover_twice() {
    let path = generate("b", 10000, 448);
    let host = host();
    let start = Instant::now();
    let result = host
        .execute(key(1, 0), Action::Open(path.clone()), OPEN)
        .await
        .unwrap();
    println!("B open {:.3?}", start.elapsed());
    let Output::Opened(doc) = result.result.unwrap() else {
        panic!()
    };
    assert_eq!(doc.page_count, 10000);
    last_page(&host, &doc, 1).await;
    for id in [10, 20] {
        let old = pid(&host, 1, id).await;
        signal(old, "-STOP");
        let request = key(1, id + 1);
        let (cancelled, requested) = tokio::join!(biased;
            host.execute(request.clone(),render(&doc,9999,1),BUDGET),
            async {
                // First poll acquires the idle child's pipe. Hold PDFium
                // stopped until cancellation drops the in-flight exchange.
                tokio::time::sleep(Duration::from_millis(30)).await;
                let requested = Instant::now();
                assert!(host.cancel(&request));
                assert!(!host.cancel(&request));
                requested
            }
        );
        let latency = requested.elapsed();
        let done = cancelled.unwrap();
        assert_eq!(done.result.unwrap_err(), ErrorCode::Cancelled);
        assert_eq!(done.terminal.state(), State::Cancelled);
        assert_eq!(
            done.envelope,
            Envelope {
                seq: 1,
                ..request.clone()
            }
        );
        assert!(!host.cancel(&request));
        assert_eq!(
            host.execute(request, render(&doc, 9999, 1), BUDGET)
                .await
                .unwrap_err(),
            ErrorCode::Conflict
        );
        last_page(&host, &doc, id + 2).await;
        last_page(&host, &doc, id + 3).await;
        let new = pid(&host, 1, id + 4).await;
        assert_ne!(old, new);
        assert!(
            !Command::new("/bin/kill")
                .args(["-0", &old.to_string()])
                .stderr(Stdio::null())
                .status()
                .unwrap()
                .success()
        );
        println!(
            "B r{} cancelled once in {latency:.3?} PID {old} discarded -> {new}",
            id + 1
        );
    }
    assert_eq!(
        doc.doc_id.as_str(),
        format!("sha256:{}", sha256(&std::fs::read(path).unwrap()))
    );
}
