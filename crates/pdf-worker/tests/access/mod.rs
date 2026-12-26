use super::*;
use pdfx_pdf_worker::wire::{self, Access, Response};
use std::process::Stdio;

const LOCKS: [&str; 4] = ["empty-allow", "empty-deny", "user-allow", "user-deny"];

fn file(generator: &str, kind: &str) -> PathBuf {
    fixture()
        .with_file_name("access")
        .join(format!("{generator}-{kind}.pdf"))
}

#[test]
fn require_independent_unprotected_signals() {
    let plain = Access {
        encrypted: false,
        allows_copying: true,
        revision: -1,
        permissions: u32::MAX,
        user_permissions: u32::MAX,
    };
    plain.check().unwrap();
    for flags in [
        Access {
            encrypted: true,
            ..plain
        },
        Access {
            revision: 2,
            ..plain
        },
        Access {
            revision: 6,
            ..plain
        },
        Access {
            revision: 0,
            ..plain
        },
    ] {
        assert_eq!(flags.check(), Err(ErrorCode::PdfLocked));
    }
    for flags in [
        Access {
            allows_copying: false,
            ..plain
        },
        Access {
            permissions: u32::MAX ^ 16,
            ..plain
        },
        Access {
            user_permissions: u32::MAX ^ 16,
            ..plain
        },
        Access {
            permissions: 0,
            ..plain
        },
    ] {
        assert_eq!(flags.check(), Err(ErrorCode::Denied));
    }
    assert!(serde_json::from_str::<Response>(r#"{"Opened":{"pages":[]}}"#).is_err());
}

#[tokio::test]
async fn direct_worker_clears_document_on_rejection() {
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_pdfx-pdf-worker"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    let mut epoch = 0;
    for generator in ["quartz", "reportlab"] {
        for kind in LOCKS {
            epoch += 1;
            // Use the same epoch for both direct opens to ensure even a previously
            // valid document is cleared on error, independent of epoch filtering.
            for (id, name) in [(0, "plain"), (1, kind)] {
                let bytes = std::fs::read(file(generator, name)).unwrap();
                let open = wire::Command::Open { size: bytes.len() };
                let reply = tokio::time::timeout(
                    BUDGET,
                    exchange(&mut input, &mut output, key(epoch, id), open, &bytes),
                )
                .await
                .unwrap();
                if id == 0 {
                    let Response::Opened { access, pages } = reply.unwrap() else {
                        panic!()
                    };
                    access.check().unwrap();
                    assert_eq!(pages.len(), 1);
                } else {
                    assert_eq!(reply.unwrap_err(), ErrorCode::PdfLocked);
                }
            }
            let render = wire::Command::Render(Render {
                page_index: 0,
                view_rev: 1,
                zoom: 1.,
                dpr: 1.,
                tile_origin: [0, 0],
            });
            let reply = tokio::time::timeout(
                BUDGET,
                exchange(&mut input, &mut output, key(epoch, 2), render, &[]),
            )
            .await
            .unwrap();
            assert_eq!(reply.unwrap_err(), ErrorCode::StaleHandle);
            let extract = wire::Command::Extract { page_index: 0 };
            let reply = tokio::time::timeout(
                BUDGET,
                exchange(&mut input, &mut output, key(epoch, 3), extract, &[]),
            )
            .await
            .unwrap();
            assert_eq!(reply.unwrap_err(), ErrorCode::StaleHandle);
            println!(
                "{generator}-{kind} worker PDF_LOCKED then STALE_HANDLE for render and extract"
            );
        }
    }
    drop(input);
    assert!(child.wait().await.unwrap().success());
}

#[tokio::test]
async fn protected_documents_never_publish_and_plain_reopens() {
    let host = host();
    let mut old = open(&host, 1).await;
    for (generator, color) in [("quartz", [0, 0, 0, 255]), ("reportlab", [0, 0, 255, 255])] {
        let plain = file(generator, "plain");
        let plain_hash = sha256(&std::fs::read(&plain).unwrap());
        for kind in LOCKS {
            let path = file(generator, kind);
            let before = sha256(&std::fs::read(&path).unwrap());
            let epoch = host.epoch() + 1;
            let request = key(epoch, 0);
            let done = host
                .execute(request.clone(), Action::Open(path.clone()), BUDGET)
                .await
                .unwrap();
            assert_eq!(
                done.envelope,
                Envelope {
                    seq: 1,
                    ..request.clone()
                }
            );
            assert_eq!(done.result.unwrap_err(), ErrorCode::PdfLocked);
            assert_eq!(
                serde_json::json!(done.terminal),
                serde_json::json!({"state":"failed","code":"PDF_LOCKED","partial":false})
            );
            assert!(!host.cancel(&request));
            assert_eq!(
                host.execute(request, Action::Open(path.clone()), BUDGET)
                    .await
                    .unwrap_err(),
                ErrorCode::StaleHandle
            );
            assert_eq!(
                host.execute(key(epoch, 1), render(&old, 0, 1), BUDGET)
                    .await
                    .unwrap_err(),
                ErrorCode::StaleHandle
            );

            let done = host
                .execute(key(epoch + 1, 0), Action::Open(plain.clone()), BUDGET)
                .await
                .unwrap();
            assert_eq!(done.terminal.state(), State::Completed);
            let Output::Opened(doc) = done.result.unwrap() else {
                panic!()
            };
            assert_ne!(doc.doc_handle, old.doc_handle);
            assert_eq!(doc.doc_id.as_str(), format!("sha256:{plain_hash}"));
            doc.check_access().unwrap();
            let done = host
                .execute(key(epoch + 1, 1), render(&doc, 0, 1), BUDGET)
                .await
                .unwrap();
            let Output::Rendered(tile, pixels) = done.result.unwrap() else {
                panic!()
            };
            assert_eq!(tile.full_size, [400, 300]);
            let offset = 4 * (150 * 400 + 200);
            assert_eq!(pixels[offset..offset + 4], color);
            assert_eq!(sha256(&std::fs::read(&path).unwrap()), before);
            assert_eq!(sha256(&std::fs::read(&plain).unwrap()), plain_hash);
            println!(
                "{generator}-{kind} {before} failed PDF_LOCKED once, no handle, reopened {plain_hash} RGBA {color:?}"
            );
            old = doc;
        }
    }
}
