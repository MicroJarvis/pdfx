use super::*;
use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::Instant,
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        Self::allocate(&std::env::temp_dir().canonicalize().unwrap(), &NEXT)
    }

    fn allocate(parent: &Path, next: &AtomicUsize) -> Self {
        loop {
            let id = next.fetch_add(1, Ordering::Relaxed);
            let root = parent.join(format!("pdfx-z7-{}-{id}", std::process::id()));
            match fs::create_dir(&root) {
                Ok(()) => {
                    let owned = Self(root);
                    fs::create_dir_all(owned.0.join("storage/FILE0001")).unwrap();
                    return owned;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("cannot create Zotero fixture: {e}"),
            }
        }
    }

    fn storage(&self) -> Storage {
        Storage::grant(&self.0.join("storage")).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.0) {
            if thread::panicking() {
                eprintln!("Zotero fixture cleanup failed during unwind: {e}");
            } else {
                panic!("Zotero fixture cleanup failed: {e}");
            }
        }
    }
}

#[test]
fn fixtures_own_distinct_roots_and_retry_existing_directories() {
    let parent = Fixture::new();
    let existing = parent.0.join(format!("pdfx-z7-{}-0", std::process::id()));
    fs::create_dir(&existing).unwrap();
    fs::write(existing.join("keep"), b"sentinel").unwrap();
    let next = AtomicUsize::new(0);
    let mut fixtures = thread::scope(|scope| {
        let jobs: Vec<_> = (0..16)
            .map(|_| scope.spawn(|| Fixture::allocate(&parent.0, &next)))
            .collect();
        jobs.into_iter()
            .map(|job| job.join().unwrap())
            .collect::<Vec<_>>()
    });
    let roots: std::collections::HashSet<_> = fixtures.iter().map(|f| f.0.clone()).collect();
    assert_eq!(roots.len(), 16);
    let first = fixtures.pop().unwrap();
    let removed = first.0.clone();
    drop(first);
    assert!(!removed.exists());
    assert!(
        fixtures
            .iter()
            .all(|f| f.0.join("storage/FILE0001").is_dir())
    );
    drop(fixtures);
    assert!(roots.iter().all(|root| !root.exists()));
    assert_eq!(fs::read(existing.join("keep")).unwrap(), b"sentinel");
}

// Close-delimited HTTP/1.0 like Zotero 7.0.15. Record every request line.
struct Mock {
    port: u16,
    thread: thread::JoinHandle<Vec<String>>,
}
impl Mock {
    fn serve(responses: Vec<String>) -> Self {
        let listener = TcpListener::bind((api::HOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let thread = thread::spawn(move || {
            let mut requests = vec![];
            'serve: for response in responses {
                let until = Instant::now() + Duration::from_secs(3);
                let (mut stream, peer) = loop {
                    if let Ok(pair) = listener.accept() {
                        break pair;
                    }
                    assert!(Instant::now() < until, "missing request after {requests:?}");
                    thread::sleep(Duration::from_millis(1));
                };
                // macOS can inherit the listener's nonblocking mode on accept.
                let timeout = Some(Duration::from_secs(2));
                if let Err(err) = stream
                    .set_nonblocking(false)
                    .and_then(|()| stream.set_read_timeout(timeout))
                    .and_then(|()| stream.set_write_timeout(timeout))
                {
                    eprintln!("mock socket setup failed: {err}");
                    break;
                }
                assert!(peer.ip().is_loopback());
                let mut lines = BufReader::new(&stream).lines();
                let mut next_line = || match lines.next() {
                    Some(Ok(line)) => Some(line),
                    Some(Err(err)) => {
                        eprintln!("mock request read failed: {err}");
                        None
                    }
                    None => {
                        eprintln!("mock request ended before the header terminator");
                        None
                    }
                };
                let Some(request) = next_line() else { break };
                assert!(request.starts_with("GET /api/"));
                let mut headers = Vec::new();
                loop {
                    let Some(line) = next_line() else {
                        break 'serve;
                    };
                    if line.is_empty() {
                        break;
                    }
                    headers.push(line);
                }
                let headers = headers.join(" ");
                assert!(headers.contains("Zotero-API-Version: 3"));
                assert!(!headers.contains("Authorization"));
                if response.is_empty() {
                    thread::sleep(Duration::from_millis(150));
                } else if let Err(err) =
                    stream.write_all(response.replace("{port}", &port.to_string()).as_bytes())
                {
                    eprintln!("mock response failed for {request}: {err}");
                    break;
                }
                // An incomplete exchange must fail finish()'s request count.
                requests.push(request);
            }
            requests
        });
        Self { port, thread }
    }
    fn api(&self) -> Result<Client> {
        Client::connect(api::HOST, self.port, Duration::from_secs(3))
    }
    fn finish(self, count: usize) -> Vec<String> {
        let requests = self.thread.join().unwrap();
        assert_eq!(requests.len(), count);
        println!("{} requests {requests:?}", requests.len());
        requests
    }
}
fn reply(kind: &str, extra: &str, body: &str) -> String {
    format!("HTTP/1.0 200 OK\r\nZotero-API-Version: 3\r\nContent-Type: {kind}\r\n{extra}\r\n{body}")
}
fn root() -> String {
    reply("text/plain", "", "Nothing to see here.")
}
fn rows(headers: &str, values: Value) -> String {
    reply(
        "application/json; charset=utf-8",
        headers,
        &values.to_string(),
    )
}

#[test]
fn loopback_get_catalog_pagination_children_and_redaction() {
    let fixture = Fixture::new();
    let path = fixture.0.join("storage/FILE0001/Local PDF.pdf");
    let bytes = b"%PDF-1.7\n%%EOF\ntrail";
    fs::write(&path, bytes).unwrap();
    let next = "Total-Results: 2\r\nLink: <http://127.0.0.1:{port}/api/users/0/items?start=1&limit=100>; rel=\"next\", <https://example.invalid/>; rel=\"alternate\"\r\n";
    let mock = Mock::serve(vec![
        root(),
        rows("", json!([{"key":"COLL0001","data":{"name":"Math"}}])),
        rows(
            next,
            json!([{"key":"PAPER001","meta":{"parsedDate":"2021-02-10"},"data":{"itemType":"preprint","title":"Study","DOI":"10.1234/ABC","archive":"arXiv","archiveID":"2101.12345v2","creators":[{"firstName":"Ada","lastName":"Doe"},{"name":"Lab"}],"tags":[{"tag":"tag"}],"collections":["COLL0001"],"path":path}}]),
        ),
        rows(
            "Total-Results: 2\r\n",
            json!([{"key":"PAPER002","data":{"itemType":"book","title":path,"extra":"arXiv: 2101.12345v3"}}]),
        ),
        root(),
        rows(
            "",
            json!([{"key":"FILE0001","data":{"parentItem":"PAPER001","itemType":"attachment","filename":"Local PDF.pdf","contentType":"application/pdf","linkMode":"imported_file","path":path}}]),
        ),
        reply(
            "text/plain",
            "",
            tauri::Url::from_file_path(&path).unwrap().as_str(),
        ),
    ]);
    let mut session = Session {
        storage: Some(fixture.storage()),
        ..Default::default()
    };
    let catalog = session.refresh(mock.api().unwrap()).unwrap();
    assert_eq!(catalog.collections[0].name, "Math");
    let item = &catalog.items[0];
    assert_eq!(item.year, "2021");
    assert_eq!(item.authors, ["Ada Doe", "Lab"]);
    assert_eq!(item.tags, ["tag"]);
    assert_eq!(item.arxiv, "2101.12345v2");
    assert_eq!(item.doi, "10.1234/ABC");
    assert_eq!(item.collections, ["COLL0001"]);
    let files = session.files(mock.api().unwrap(), "PAPER001").unwrap();
    assert_eq!(
        files[0].doc_id,
        Some(format!("sha256:{}", pdfx_pdf_worker::sha256(bytes)))
    );
    let wire = json!([catalog, files]).to_string();
    assert!(
        !wire.contains("file:")
            && !wire.contains("storage/")
            && !wire.contains(fixture.0.to_str().unwrap())
    );
    let requests = mock.finish(7);
    assert!(requests[3].contains("items?start=1&limit=100"));
    assert!(requests[5].contains("PAPER001/children"));
    assert!(requests[6].contains("FILE0001/file/view/url"));
}

#[test]
fn refused_disabled_timeouts_redirects_and_limits() {
    let port = TcpListener::bind((api::HOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    assert_eq!(
        Client::connect("localhost", port, Duration::from_secs(1)).err(),
        Some(Error::Offline)
    );
    for (status, expected) in [
        (302, Error::Redirect),
        (307, Error::Redirect),
        (400, Error::Request),
        (403, Error::Disabled),
        (404, Error::Request),
        (412, Error::Changed),
        (429, Error::Request),
        (500, Error::Server),
        (503, Error::Server),
    ] {
        let mock = Mock::serve(vec![format!(
            "HTTP/1.0 {status} Error\r\nLocation: https://example.invalid/\r\n\r\n"
        )]);
        assert_eq!(mock.api().err(), Some(expected));
        mock.finish(1);
    }
    for (response, error) in [
        (root().replace("Version: 3", "Version: 2"), Error::Protocol),
        (
            reply("text/plain", "Content-Length: 999999999\r\n", ""),
            Error::Limit,
        ),
        (reply("text/plain", "", &"x".repeat(8193)), Error::Limit),
    ] {
        let mock = Mock::serve(vec![response]);
        assert_eq!(mock.api().err(), Some(error));
        mock.finish(1);
    }
    let mock = Mock::serve(vec![String::new()]);
    assert_eq!(
        Client::connect(api::HOST, mock.port, Duration::from_millis(50)).err(),
        Some(Error::Timeout)
    );
    mock.finish(1);
}

#[test]
fn rejects_non_literal_targets_and_foreign_next_before_connect() {
    for bad in [
        "127.0.0.2",
        "127.1",
        "2130706433",
        "127.0.0.1.",
        "localhost.",
        "localhost@127.0.0.1",
        "localhost.example",
        "::1",
        "[::ffff:127.0.0.1]",
        "[::]",
        "0.0.0.0",
        "192.0.2.1",
        "https://localhost",
    ] {
        assert_eq!(
            Client::connect(bad, 23119, Duration::from_secs(1)).err(),
            Some(Error::Unsafe)
        );
    }
    let trap = TcpListener::bind((api::HOST, 0)).unwrap();
    trap.set_nonblocking(true).unwrap();
    let port = trap.local_addr().unwrap().port();
    for target in [
        format!("http://127.0.0.1:{port}/api/users/0/items?start=1&limit=100"),
        "http://example.invalid/".into(),
        "http://127.0.0.1:{port}/api/users/0/items/FILE0001/file".into(),
    ] {
        let mock = Mock::serve(vec![
            root(),
            rows(
                &format!("Link: <{target}>; rel=\"next\"\r\n"),
                json!([{"key":"BOOK0001","data":{}}]),
            ),
        ]);
        assert_eq!(mock.api().unwrap().pages("items"), Err(Error::Unsafe));
        mock.finish(2);
    }
    for target in [
        format!("http://127.0.0.1:{port}/"),
        "file:///unknown.pdf".into(),
    ] {
        let mock = Mock::serve(vec![
            root(),
            format!("HTTP/1.0 302 Found\r\nLocation: {target}\r\n\r\n"),
        ]);
        assert_eq!(
            mock.api().unwrap().file_url("FILE0001"),
            Err(Error::Redirect)
        );
        mock.finish(2);
    }
    assert_eq!(
        trap.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn incomplete_duplicate_and_oversize_pages_fail_closed() {
    let entry = json!({"key":"BOOK0001","data":{}});
    for (values, headers, error) in [
        (json!([]), "Total-Results: 1\r\n", Error::Changed),
        (json!([entry, entry]), "", Error::Changed),
        (json!([]), "Total-Results: 10001\r\n", Error::Limit),
        (json!([{"key":"../other","data":{}}]), "", Error::Protocol),
    ] {
        let mock = Mock::serve(vec![root(), rows(headers, values)]);
        assert_eq!(mock.api().unwrap().pages("collections"), Err(error));
        mock.finish(2);
    }
}

#[test]
fn storage_rejects_escapes_missing_fake_and_oversize_before_hashing() {
    let fixture = Fixture::new();
    let storage = fixture.storage();
    let file = Attachment {
        key: "FILE0001".into(),
        name: "Paper.PDF".into(),
    };
    let path = fixture.0.join("storage/FILE0001/Paper.PDF");
    assert_eq!(storage.read(&file, None), Err(Error::Missing));
    for name in [
        "../bad.pdf",
        "a/b.pdf",
        "bad.pdf.zip",
        "other.db",
        "file:evil.pdf",
        "\\share.pdf",
    ] {
        assert!(!valid_name(name));
    }
    for url in [
        "https://example.invalid/a.pdf",
        "file://host/a.pdf",
        "file:///other.pdf",
        "file:////network/a.pdf",
    ] {
        assert_eq!(storage.read(&file, Some(url)), Err(Error::Unsafe));
    }
    fs::write(&path, b"junk%PDF-").unwrap();
    assert_eq!(storage.read(&file, None), Err(Error::InvalidPdf));
    fs::File::create(&path)
        .unwrap()
        .set_len(256 * 1024 * 1024 + 1)
        .unwrap();
    assert_eq!(storage.read(&file, None), Err(Error::Size));
    #[cfg(unix)]
    {
        let outside = fixture.0.join("outside.pdf");
        fs::write(&outside, b"%PDF-").unwrap();
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&outside, &path).unwrap();
        assert_eq!(storage.read(&file, None), Err(Error::Unsafe));
        fs::remove_file(&path).unwrap();
        fs::hard_link(&outside, &path).unwrap();
        assert_eq!(storage.read(&file, None), Err(Error::Unsafe));
    }
}

#[test]
fn api_rejects_bad_route_instance_change_and_missing_attachment() {
    let mock = Mock::serve(vec![root(), rows("Zotero-Server-ID: other\r\n", json!([]))]);
    let mut api = mock.api().unwrap();
    assert_eq!(api.pages("items/../../file"), Err(Error::Unsafe));
    assert_eq!(api.file_url("KEY\r\n"), Err(Error::Unsafe));
    assert_eq!(api.pages("items"), Err(Error::Changed));
    mock.finish(2);
    let mock = Mock::serve(vec![root(), rows("", json!([]))]);
    let fixture = Fixture::new();
    let mut session = Session {
        storage: Some(fixture.storage()),
        ..Default::default()
    };
    session.items.insert("BOOK0001".into(), None);
    assert_eq!(
        session.files(mock.api().unwrap(), "BOOK0001").err(),
        Some(Error::Missing)
    );
    mock.finish(2);
}

#[test]
fn attachment_requires_same_verified_bytes_on_reopen() {
    let fixture = Fixture::new();
    let path = fixture.0.join("storage/FILE0001/copy.pdf");
    let bytes = b"%PDF-1.7\n%%EOF\n";
    fs::write(&path, bytes).unwrap();
    let id = format!("sha256:{}", pdfx_pdf_worker::sha256(bytes));
    let source = Source::default();
    {
        let mut session = source.0.lock().unwrap();
        session.storage = Some(fixture.storage());
        session.grants.insert(
            "FILE0001".into(),
            (
                id.clone(),
                Attachment {
                    key: "FILE0001".into(),
                    name: "copy.pdf".into(),
                },
            ),
        );
    }
    let read =
        || tauri::async_runtime::block_on(source.snapshot(id.clone(), Some("FILE0001".into())));
    assert_eq!(read().unwrap().unwrap().1, bytes);
    fs::write(&path, b"%PDF-1.7\n%%EOF!\n").unwrap();
    assert_eq!(read(), Err(ErrorCode::DocChanged));
    assert!(read().unwrap().is_none());
}

#[test]
fn venue_precedence_and_digest_bound_metadata() {
    let fixture = Fixture::new();
    let store = PaperLibrary::new(fixture.0.join("test.sqlite"));
    let local = Metadata::pdf(b"/Author (Local Person) /Subject (CVPR 2024)", "local.pdf");
    let mut session = Session::default();
    for id in ["one", "two"] {
        store.record_attachment(id, "demo.pdf", 4, "Title").unwrap();
        store.apply_metadata(id, &local, false).unwrap();
    }
    session.grants.insert(
        "FILE0001".into(),
        (
            "one".into(),
            Attachment {
                key: "FILE0001".into(),
                name: "demo.pdf".into(),
            },
        ),
    );
    session.parent.insert("FILE0001".into(), "PAPER001".into());
    for (journal, proceedings, expected) in [
        ("Journal of Optics", "SPIE", "Journal of Optics"),
        ("", "SPIE", "SPIE"),
        ("/Users/someone/paper", "", "Conference Name"),
    ] {
        let item=item(&json!({"key":"PAPER001","meta":{"parsedDate":"2100"},"data":{
            "itemType":"journalArticle","publicationTitle":journal,"proceedingsTitle":proceedings,"conferenceName":"Conference Name",
            "date":"30 July 2020","creators":[{"name":"Anonymous"},{"firstName":"Jian-Yuan","lastName":"Wang"},{"name":"Other Person"}]
        }})).unwrap();
        assert_eq!(item.first_author.as_deref(), Some("Jian-Yuan Wang"));
        assert_eq!(item.year, "2020");
        assert_eq!(item.venue, expected);
        assert!(!json!(item).to_string().contains("/Users"));
        session.metadata.insert(
            item.key,
            Metadata::zotero(item.first_author, &item.venue, &item.year),
        );
        session.enrich(&store, "one", Some("FILE0001")).unwrap();
        session.enrich(&store, "two", Some("FILE0001")).unwrap();
        store.apply_metadata("one", &local, true).unwrap();
        let row = store.get("one").unwrap().unwrap();
        assert_eq!(row.venue, expected);
        assert_eq!(row.author, "Jian-Yuan Wang");
        assert_eq!(row.published_year, Some(2020));
        assert_eq!(store.get("two").unwrap().unwrap().venue, "CVPR");
    }
    store
        .edit_metadata(
            "one",
            pdfx_library::MetadataEdit {
                venue: Some("".into()),
                author: Some("".into()),
                published_year: Some("".into()),
                ..Default::default()
            },
        )
        .unwrap();
    session.enrich(&store, "one", None).unwrap();
    let row = store.get("one").unwrap().unwrap();
    assert!(row.author.is_empty() && row.venue.is_empty() && row.published_year.is_none());
}
