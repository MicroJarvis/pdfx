use super::*;
use rusqlite::Connection;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, UNIX_EPOCH};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "pdfx-r2-{}-{}-{}",
            std::process::id(),
            now_millis(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        fs::create_dir_all(path.join("a")).unwrap();
        fs::create_dir_all(path.join("b")).unwrap();
        Self(path.canonicalize().unwrap())
    }

    fn library(&self) -> PaperLibrary {
        PaperLibrary::new(self.0.join("library.sqlite"))
    }

    fn watch(&self) -> PaperLibrary {
        let library = self.library();
        for name in ["a", "b"] {
            library.add_directory(&self.0.join(name)).unwrap();
        }
        library
    }

    fn pdf(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, b"%PDF-1.7\n/Author (Ada Lovelace)\n%%EOF").unwrap();
        path
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn restart_move_offline_and_cross_root_rebind_preserve_history_hash_and_mtime() {
    let f = Fixture::new();
    let original = f.pdf("a/first.pdf");
    let sha = sha256(&fs::read(&original).unwrap());
    let modified = original.metadata().unwrap().modified().unwrap();
    let id = format!("sha256:{sha}");
    let library = f.watch();
    assert_eq!(
        library.scan_watched().unwrap().added,
        std::slice::from_ref(&id)
    );
    assert_eq!(library.load_reopen_snapshot(&id).unwrap(), None);
    assert_eq!(library.load_reopen_snapshot("unknown").unwrap(), None);
    library
        .upsert_open(&id, &original, 9, "Extracted title")
        .unwrap();
    library.set_title(&id, "Custom title").unwrap();
    library.set_author(&id, "Manual author").unwrap();
    library
        .set_tags(&id, &["red,green".into(), r#"a"b\c"#.into()])
        .unwrap();
    library.update_progress(&id, 4).unwrap();
    let state = r#"{"version":1,"point":{"index":4,"x":0,"y":0.5},"manual":1.7,"zoomMode":"custom","portal":{"pageIndex":2,"bbox":[0.2,0.3,0.6,0.9],"title":"Table"}}"#;
    library.save_reopen_snapshot(&id, state).unwrap();
    library.set_index_text(&id, "persistent body").unwrap();
    let outside = f.0.join("away.pdf");
    fs::rename(original, &outside).unwrap();
    assert_eq!(
        library.scan_watched().unwrap().removed,
        std::slice::from_ref(&id)
    );
    assert!(library.scan_changed().unwrap().is_none());
    assert!(!library.search("persistent").unwrap()[0].path_exists);
    assert!(library.authorized_path(&id).unwrap().is_none());
    drop(library);
    let library = f.library();
    assert_eq!(library.watched_directories().unwrap().len(), 2);
    fs::create_dir_all(f.0.join("b/nested")).unwrap();
    let moved = f.0.join("b/nested/rebound.PDF");
    fs::rename(outside, &moved).unwrap();
    assert_eq!(
        library.scan_watched().unwrap().added,
        std::slice::from_ref(&id)
    );
    assert_eq!(library.authorized_path(&id).unwrap(), Some(moved.clone()));
    let record = library.upsert_open(&id, &moved, 9, "New title").unwrap();
    assert!(record.path_exists && record.has_custom_title);
    assert_eq!(record.page_index, 4);
    assert_eq!(record.tags, ["red,green", r#"a"b\c"#]);
    assert_eq!(
        library.load_reopen_snapshot(&id).unwrap().as_deref(),
        Some(state)
    );
    for (query, source) in [
        ("CUSTOM", "title"),
        ("rebound", "filename"),
        ("manual", "author"),
        ("red,green", "tag"),
        ("persistent", "body"),
    ] {
        let hits = library.search(query).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].match_source.as_deref(), Some(source));
    }
    assert_eq!(modified, moved.metadata().unwrap().modified().unwrap());
    assert_eq!(sha, sha256(&fs::read(&moved).unwrap()));
}

#[test]
fn literal_hex_author_and_explicit_clear_survive_extraction_and_reimport() {
    assert_eq!(
        extract_metadata_author(br"/Author (Jo \(Lab\))").as_deref(),
        Some("Jo (Lab)")
    );
    assert_eq!(
        extract_metadata_author(b"/Author <FEFF004100640061>").as_deref(),
        Some("Ada")
    );
    let f = Fixture::new();
    let path = f.pdf("a/example.pdf");
    let library = f.watch();
    let id = library.scan_watched().unwrap().added.remove(0);
    assert_eq!(library.get(&id).unwrap().unwrap().author, "Ada Lovelace");
    library.set_author(&id, "Editor").unwrap();
    library.set_auto_author(&id, "Original").unwrap();
    assert_eq!(library.get(&id).unwrap().unwrap().author, "Editor");
    library.set_author(&id, "").unwrap();
    fs::rename(path, f.0.join("b/again.pdf")).unwrap();
    let reopened = f.library();
    reopened.scan_watched().unwrap();
    reopened.set_auto_author(&id, "Ada").unwrap();
    assert_eq!(reopened.get(&id).unwrap().unwrap().author, "");
}

#[test]
fn stable_polls_and_restart_do_no_pdf_reads_hashes_or_sqlite_writes() {
    let f = Fixture::new();
    let path = f.pdf("a/example.pdf");
    let file = fs::File::options().write(true).open(&path).unwrap();
    let start = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    file.set_modified(start).unwrap();
    f.pdf("b/duplicate.pdf");
    let library = f.watch();
    assert_eq!(library.scan_watched().unwrap().added.len(), 1);
    let db = library.connection().unwrap();
    let version = || {
        db.query_row("PRAGMA data_version", [], |row| row.get::<_, i64>(0))
            .unwrap()
    };
    let before = version();
    assert_eq!((READS.get(), HASHES.get()), (2, 2));
    for store in [library, f.library()] {
        assert!(store.scan_changed().unwrap().is_none());
        assert_eq!((READS.get(), HASHES.get()), (2, 2));
        assert_eq!(version(), before);
    }
    file.set_modified(start + Duration::from_nanos(234_500))
        .unwrap();
    assert!(f.library().scan_changed().unwrap().is_none());
    assert_eq!((READS.get(), HASHES.get()), (3, 3));
    assert_ne!(version(), before);
}

#[test]
fn fake_oversize_missing_root_and_dangling_link_are_isolated_before_hashing() {
    let f = Fixture::new();
    let library = f.watch();
    fs::remove_dir(f.0.join("a")).unwrap();
    let oversized = f.0.join("b/large.pdf");
    fs::File::create(&oversized)
        .unwrap()
        .set_len(MAX_PDF_BYTES + 1)
        .unwrap();
    assert!(library.import_pdf(&oversized).is_err());
    fs::write(f.0.join("b/fake.pdf"), b"text %PDF-").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("absent", f.0.join("b/broken.pdf")).unwrap();
    f.pdf("b/ignored.txt");
    f.pdf("b/valid.pdf");
    assert_eq!(library.scan_watched().unwrap().added.len(), 1);
    assert!(library.scan_changed().unwrap().is_none());
    assert_eq!((READS.get(), HASHES.get()), (2, 1));
    assert_eq!(library.list().unwrap()[0].file_name, "valid.pdf");
}

#[cfg(unix)]
#[test]
fn replaced_root_symlinks_and_removed_authorization_fail_closed_on_scan_and_open() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let a = f.0.join("a");
    let other = f.0.join("other");
    f.pdf("a/example.pdf");
    let id = f.watch().scan_watched().unwrap().added.remove(0);
    let library = f.library();
    fs::rename(&a, &other).unwrap();
    symlink(&other, &a).unwrap();
    assert!(library.add_directory(&a).is_err());
    assert!(library.authorized_path(&id).unwrap().is_none());
    assert_eq!(
        library.scan_watched().unwrap().removed,
        std::slice::from_ref(&id)
    );
    fs::remove_file(&a).unwrap();
    fs::create_dir(&a).unwrap();
    f.pdf("a/example.pdf");
    assert!(library.scan_changed().unwrap().is_none());
    assert!(library.authorized_path(&id).unwrap().is_none());
    let root = library.add_directory(&a).unwrap();
    assert_eq!(library.scan_watched().unwrap().added.len(), 1);
    fs::remove_file(a.join("example.pdf")).unwrap();
    symlink(other.join("example.pdf"), a.join("example.pdf")).unwrap();
    assert!(library.authorized_path(&id).unwrap().is_none());
    library.remove_directory(root.id).unwrap();
    assert_eq!(library.scan_watched().unwrap().removed, [id]);
    assert_eq!(f.library().watched_directories().unwrap().len(), 1);
}

#[test]
fn depth_and_file_limits_are_deterministic() {
    let f = Fixture::new();
    let root = f.0.join("a");
    let deep = root.join("sub/".repeat(MAX_DEPTH));
    fs::create_dir_all(deep.join("extra")).unwrap();
    fs::write(deep.join("extra/too-deep.pdf"), b"%PDF-1.7").unwrap();
    fs::write(deep.join("allowed.pdf"), b"%PDF-1.7").unwrap();
    f.pdf("a/first.pdf");
    let root = Root {
        identity: root_identity(&root).unwrap(),
        path: root,
    };
    let mut paths = Vec::new();
    walk(&root, &root.path, 0, &mut paths);
    assert_eq!(paths.len(), 2);
    assert!(paths[1].ends_with("allowed.pdf"));
    let mut limited = vec![PathBuf::new(); MAX_FILES - 1];
    walk(&root, &root.path, 0, &mut limited);
    assert_eq!(limited.len(), MAX_FILES);
    assert!(limited.last().unwrap().ends_with("first.pdf"));
}

#[test]
fn migrates_legacy_metadata_and_nullable_state_without_overwriting_authors() {
    let f = Fixture::new();
    let library = f.library();
    let db = Connection::open(&*library.path).unwrap();
    db.execute_batch(
        "CREATE TABLE papers(doc_id TEXT PRIMARY KEY,path TEXT,title TEXT,user_title TEXT,
        page_index INTEGER,page_count INTEGER,first_opened INTEGER,last_opened INTEGER,author TEXT);
        INSERT INTO papers VALUES('old','old.pdf','Legacy',NULL,2,3,1,2,'Existing');",
    )
    .unwrap();
    library.set_auto_author("old", "New").unwrap();
    let record = library.get("old").unwrap().unwrap();
    assert_eq!(record.author, "Existing");
    assert_eq!(record.page_index, 2);
    assert!(record.tags.is_empty());
    assert!(library.load_reopen_snapshot("old").unwrap().is_none());
}

#[test]
fn persisted_multi_page_cache_search_uses_late_snippet_and_utf8_cap() {
    let f = Fixture::new();
    let library = f.library();
    library
        .upsert_open("book", Path::new("paper.pdf"), 3, "Book title")
        .unwrap();
    let cache = f.0.join("cache.sqlite");
    let db = Connection::open(&cache).unwrap();
    db.execute_batch("CREATE TABLE text_page(cache_key TEXT,geometry_version TEXT,page_index INTEGER,logical_text TEXT)").unwrap();
    for (i, page) in [
        "intro ".repeat(500),
        "chapter two".into(),
        format!(
            "第三页 LaterNeedle {} out-of-bounds",
            "读".repeat(1_400_000)
        ),
    ]
    .iter()
    .enumerate()
    {
        db.execute(
            "INSERT INTO text_page VALUES(?1,'visual-normalized-v1',?2,?3)",
            params![
                format!("book/{}/3", pdfx_paper::TEXT_CACHE_VERSION),
                i,
                page
            ],
        )
        .unwrap();
    }
    library.backfill_text(&cache, "book", 3).unwrap();
    let reopened = f.library();
    let hits = reopened.search("laterneedle").unwrap();
    assert_eq!(hits[0].match_source.as_deref(), Some("body"));
    let summary = hits[0].match_summary.as_ref().unwrap();
    assert!(summary.contains("第三页 LaterNeedle") && summary.chars().count() <= 160);
    assert!(reopened.search("out-of-bounds").unwrap().is_empty());
}

#[test]
fn real_pdf_full_digest_matches_pdfium_fixture_without_changing_original_or_copy() {
    let f = Fixture::new();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/paper.pdf");
    let destination = f.0.join("a/paper.pdf");
    let digest = "6fc8d666de4f9bdb0461154b7d3b780465d845519f2de178df603d15b9c0909f";
    let before = source.metadata().unwrap().modified().unwrap();
    fs::copy(&source, &destination).unwrap();
    let copy_before = destination.metadata().unwrap().modified().unwrap();
    let library = f.watch();
    assert_eq!(
        library.scan_watched().unwrap().added,
        [format!("sha256:{digest}")]
    );
    assert!(library.scan_changed().unwrap().is_none());
    for (file, modified) in [(source, before), (destination, copy_before)] {
        assert_eq!(file.metadata().unwrap().modified().unwrap(), modified);
        assert_eq!(sha256(&fs::read(file).unwrap()), digest);
    }
}

#[test]
fn attachment_keeps_local_grant_user_fields_and_indexed_identifier_hints() {
    let f = Fixture::new();
    let store = f.library();
    let path = f.0.join("origin.pdf");
    fs::write(&path, b"%PDF-1.7\n%%EOF").unwrap();
    let id = store.import_pdf(&path).unwrap().doc_id;
    store.set_title(&id, "My paper").unwrap();
    store.set_author(&id, "Custom").unwrap();
    store.set_tags(&id, &["edited".into()]).unwrap();
    store
        .set_index_text(&id, "DOI: 10.1234/Test arXiv: 2103.12345v2 Title")
        .unwrap();
    let row = store.upsert_open(&id, &path, 3, "New title").unwrap();
    assert_eq!(row.title, "My paper");
    assert_eq!(row.author, "Custom");
    assert_eq!(row.tags, ["edited"]);
    assert!(row.identifiers.iter().any(|id| id == "arXiv:2103.12345v2"));
    assert_eq!(
        store.search("10.1234/test").unwrap()[0]
            .match_source
            .as_deref(),
        Some("identifier")
    );
    assert_eq!(
        store.authorized_path(&id).unwrap(),
        Some(path.canonicalize().unwrap())
    );
    store
        .upsert_open("other", &f.0.join("copy.pdf"), 3, "New title")
        .unwrap();
    assert!(f.library().authorized_path("other").unwrap().is_none());
}

#[test]
fn managed_archive_is_atomic_deduplicated_and_safe_to_remove() {
    let f = Fixture::new();
    let archive = f.0.join("app-support/library");
    let store = PaperLibrary::with_archive(f.0.join("app-support/papers.sqlite"), archive.clone());
    let first = f.pdf("first.pdf");
    let second = f.pdf("second.pdf");
    fs::write(&second, fs::read(&first).unwrap()).unwrap();
    let before = fs::read(&first).unwrap();
    let mtime = fs::symlink_metadata(&first).unwrap().modified().unwrap();
    let imported = store.import_pdf(&first).unwrap();
    let expected = archive.canonicalize().unwrap().join(format!(
        "{}.pdf",
        imported.doc_id.trim_start_matches("sha256:")
    ));
    assert_eq!(imported.path, expected);
    assert_eq!(fs::read(&first).unwrap(), before);
    assert_eq!(
        fs::symlink_metadata(&first).unwrap().modified().unwrap(),
        mtime
    );
    assert_eq!(store.import_pdf(&second).unwrap().path, expected);
    assert!(expected.is_file());
    let row = store.get(&imported.doc_id).unwrap().unwrap();
    assert!(row.path_exists);
    store.remove(&imported.doc_id).unwrap();
    assert!(!expected.exists());
    assert!(first.exists());
    assert!(second.exists());
}

#[cfg(unix)]
#[test]
fn managed_remove_rejects_symlink_and_outside_archive() {
    use std::os::unix::fs::symlink;
    let f = Fixture::new();
    let archive = f.0.join("app-support/library");
    let store = PaperLibrary::with_archive(f.0.join("app-support/papers.sqlite"), archive.clone());
    let source = f.pdf("source.pdf");
    let imported = store.import_pdf(&source).unwrap();
    let destination = imported.path.clone();
    let outside = f.0.join("outside.pdf");
    fs::rename(&destination, &outside).unwrap();
    symlink(&outside, &destination).unwrap();
    assert!(store.remove(&imported.doc_id).is_err());
    assert!(outside.exists());
    assert!(source.exists());
}

#[test]
fn watched_external_pdf_stays_readable_from_archive_after_source_is_removed() {
    let f = Fixture::new();
    let archive = f.0.join("app-support/library");
    let store = PaperLibrary::with_archive(f.0.join("app-support/papers.sqlite"), archive);
    let source = f.pdf("a/watched.pdf");
    store.add_directory(&f.0.join("a")).unwrap();
    let id = store.scan_watched().unwrap().added.remove(0);
    let archived = store.authorized_path(&id).unwrap().unwrap();
    assert!(archived.ends_with(format!("{}.pdf", id.trim_start_matches("sha256:"))));
    fs::remove_file(source).unwrap();
    assert!(store.scan_watched().unwrap().removed.is_empty());
    drop(store);
    let reopened = PaperLibrary::with_archive(
        f.0.join("app-support/papers.sqlite"),
        f.0.join("app-support/library"),
    );
    assert_eq!(reopened.authorized_path(&id).unwrap(), Some(archived));
}

#[test]
fn migration_discards_old_derived_text_and_keeps_user_metadata() {
    let f = Fixture::new();
    let library = f.library();
    library
        .upsert_open("book", &f.0.join("sample.pdf"), 1, "Original title")
        .unwrap();
    library.set_title("book", "Custom title").unwrap();
    let db = Connection::open(f.0.join("library.sqlite")).unwrap();
    for version in [2, 3, 4] {
        library
            .set_index_text("book", "013 old-decode-marker")
            .unwrap();
        db.pragma_update(None, "user_version", version).unwrap();
        let reopened = f.library();
        assert!(reopened.search("old-decode-marker").unwrap().is_empty());
        assert_eq!(reopened.get("book").unwrap().unwrap().title, "Custom title");
    }
}

#[test]
fn v5_preserves_text_and_custom_flags_across_reopen_and_late_sources() {
    use crate::{Metadata, MetadataEdit};
    let f = Fixture::new();
    let db = Connection::open(f.0.join("library.sqlite")).unwrap();
    db.execute_batch(r#"CREATE TABLE papers(doc_id TEXT PRIMARY KEY,path TEXT,title TEXT,user_title TEXT,
      page_index INTEGER,page_count INTEGER,first_opened INTEGER,last_opened INTEGER,
      author TEXT,author_custom INTEGER,tags TEXT,body_text TEXT,body_excerpt TEXT,reading_state TEXT,managed INTEGER,offline INTEGER);
      INSERT INTO papers VALUES('one','old.pdf','Old title',NULL,2,12,1,2,
        'Jane Doe; Old Name',0,'["red,green"]','Old indexed quasar',NULL,'{}',0,0);
      INSERT INTO papers VALUES('two','other.pdf','Changed','Manual title',0,3,4,5,
        '',1,'[]',NULL,NULL,NULL,0,0);
      PRAGMA user_version=5;"#).unwrap();
    let store = f.library();
    assert_eq!(store.pending_metadata().unwrap(), ["two", "one"]);
    assert_eq!(store.search("quasar").unwrap()[0].author, "Jane Doe");
    assert_eq!(store.get("one").unwrap().unwrap().tags, ["red,green"]);
    let pdf = Metadata::pdf(
        b"/Author (John Smith; Mary Lee) /Subject (CVPR 2024)",
        "x.pdf",
    );
    store.apply_metadata("two", &pdf, true).unwrap();
    assert_eq!(store.get("two").unwrap().unwrap().author, "");
    assert_eq!(store.get("two").unwrap().unwrap().title, "Manual title");
    store
        .edit_metadata(
            "one",
            MetadataEdit {
                venue: Some("Local venue".into()),
                ..Default::default()
            },
        )
        .unwrap();
    store.apply_metadata("one", &pdf, true).unwrap();
    let row = store.get("one").unwrap().unwrap();
    assert!(!row.has_custom_title);
    assert_eq!(row.author, "John Smith");
    assert_eq!(row.published_year, Some(2024));
    assert_eq!(row.venue, "Local venue");
    assert!(store.pending_metadata().unwrap().is_empty());
    assert_eq!(
        store.search("Local venue").unwrap()[0]
            .match_source
            .as_deref(),
        Some("venue")
    );
    assert_eq!(
        store.search("2024").unwrap()[0].match_source.as_deref(),
        Some("year")
    );
    for bad in [
        "1899",
        "2100",
        "202",
        "02020",
        "20000",
        "-999",
        "19x9",
        "2020 ",
        "２０２２",
    ] {
        assert!(
            store
                .edit_metadata(
                    "one",
                    MetadataEdit {
                        title: Some("Lost edit".into()),
                        published_year: Some(bad.into()),
                        ..Default::default()
                    }
                )
                .is_err()
        );
        assert_eq!(store.get("one").unwrap().unwrap().title, "Old title");
    }
    for value in ["Manual", ""] {
        let date = if value.is_empty() { "" } else { "1900" };
        store
            .edit_metadata(
                "one",
                MetadataEdit {
                    title: Some(value.into()),
                    author: Some(value.into()),
                    venue: Some(value.into()),
                    published_year: Some(date.into()),
                    tags: Some(vec![]),
                },
            )
            .unwrap();
        let again = f.library();
        again
            .upsert_open("one", &f.0.join("different.pdf"), 12, "New paper")
            .unwrap();
        again.set_auto_title("one", "Reindexed title").unwrap();
        again.apply_metadata("one", &pdf, true).unwrap();
        let row = again.get("one").unwrap().unwrap();
        assert!(row.has_custom_title && row.tags.is_empty());
        assert_eq!(
            (row.title.as_str(), row.author.as_str(), row.venue.as_str()),
            (value, value, value)
        );
        assert_eq!(row.published_year, date.parse().ok());
        assert_eq!(row.page_index, 2);
        assert_eq!(row.first_opened, 1);
        assert_eq!(again.search("quasar").unwrap().len(), 1);
    }
}

#[test]
fn legacy_paths_and_body_snippets_are_redacted() {
    let f = Fixture::new();
    let store = f.library();
    store
        .upsert_open("one", &f.0.join("paper.pdf"), 1, "Safe")
        .unwrap();
    let db = store.connection().unwrap();
    db.execute_batch(
        r#"UPDATE papers SET title='/home/user/title',author='C:\Users\hidden',author_custom=1,
        venue='file:///tmp/item',tags='["a,b","/Users/private/tag"]'"#,
    )
    .unwrap();
    let path = format!("file:///Users/private/{}hidden.pdf", "x".repeat(300));
    store
        .set_index_text("one", &format!("arXiv:/Users/private/person {path}"))
        .unwrap();
    let hit = store.search("hidden").unwrap().remove(0);
    assert!(
        hit.author.is_empty()
            && hit.title.is_empty()
            && hit.venue.is_empty()
            && hit.identifiers.is_empty()
    );
    assert_eq!(hit.tags, ["a,b"]);
    assert!(!hit.match_summary.unwrap().contains("hidden"));
    assert!(store.set_title("one", "/private/path").is_err());
    let privacy_paths = [
        "Note `/usr/local/share/demo/secret.pdf`",
        "路径为/data/demo/secret.pdf",
        "路径→/data/demo/secret.pdf",
        "**/usr/local/share/demo/secret.pdf**",
        "https://example.org/docs→C:/demo/secret.pdf",
        r"→D:\demo\secret.pdf",
        "https://example.org/a/-/b→/data/demo/secret.pdf",
        "https://example.org/a/-/b **/usr/local/share/demo/secret.pdf**",
        "https://example.org/a/-/b**/data/demo/secret.pdf**",
        "https://example.org/a/-/b中文/data/demo/secret.pdf",
        "https://example.org/a/-/b\"/data/demo/secret.pdf\"",
        "https://example.org/a/-/b'/data/demo/secret.pdf'",
        "https://example.org/a/-/b`/data/demo/secret.pdf`",
        "https://example.org/a/-/b→C:/demo/secret.pdf",
        r"https://example.org/a/-/b**D:\demo\secret.pdf**",
        "https://example.org/@alice/library/paper.pdf→/data/demo/secret.pdf",
        "https://example.org/a;b/home/doc**/usr/demo/secret.pdf**",
        "https://example.org/Foo_(bar)/home中文/data/demo/secret.pdf",
        "https://example.org/a+b:c/data\"/data/demo/secret.pdf\"",
        "https://example.org/a!$b/library/a'/data/demo/secret.pdf'",
        "https://example.org/v[2]/library/a`/data/demo/secret.pdf`",
        "https://example.org/x,y/home/doc*C:/demo/secret.pdf",
        r"https://example.org/a;b/home/doc→D:\demo\secret.pdf",
        "https://example.org/@alice/library/paper.pdf /data/demo/secret.pdf",
        "https://example.org/docs→/data/demo/secret.pdf",
        "https://example.org/a/b→C:/demo/secret.pdf",
        "https://example.org/a/-/b**/usr/local/share/demo/secret.pdf**",
        "http://example.org/a/-/b→/data/demo/secret.pdf",
        "https://gitlab.example.org/g/p/-/blob/main/paper.pdf**/usr/local/share/demo/secret.pdf**",
        "https://example.org/_/demo路径为/data/demo/secret.pdf",
        "https://example.org/~/papers`/usr/local/share/demo/secret.pdf`",
        "https://example.org/_/demo **/usr/local/share/demo/secret.pdf**",
        "https://example.org/a;b/home/doc*/data/demo/secret.pdf*",
        "https://example.org/Foo_(bar)/home\"/data/demo/secret.pdf\"",
        "https://example.org/Foo_(bar)/home'/data/demo/secret.pdf'",
        "https://example.org/a+b:c/data`/data/demo/secret.pdf`",
        "https://example.org/a;b/home/doc中文/data/demo/secret.pdf",
        "https://example.org/a**/data/secret.pdf**",
    ];
    let mut intercepted = 0;
    for bad in privacy_paths {
        assert!(
            !crate::metadata::safe(bad),
            "private path was not intercepted: {bad}"
        );
        intercepted += 1;
    }
    assert_eq!(intercepted, 38);
    println!("managed library private paths {intercepted}/38");
    for bad in [
        "Note `/usr/local/share/demo/secret.pdf`",
        "路径为/data/demo/secret.pdf",
        "路径→/data/demo/secret.pdf",
        "**/usr/local/share/demo/secret.pdf**",
        "https://example.org/help→/data/demo/secret.pdf",
        "https://example.org/help**C:/demo/secret.pdf**",
        r"See →D:\demo\secret.pdf",
        "中文「/任意/目录/secret.pdf」",
        "“/unlisted/secret.pdf”",
        "'/custom/secret.pdf'",
    ] {
        assert!(store.set_title("one", bad).is_err());
        assert!(store.set_tags("one", &[bad.into()]).is_err());
        db.execute("UPDATE papers SET user_title=?1,author=?1,venue=?1,tags=json_array(?1,'a,b','IEEE/ACM')", [bad]).unwrap();
        let text = format!("doi:10.1234/demo arXiv:1706.03762 redtest {bad}");
        store.set_index_text("one", &text).unwrap();
        let hit = store.search("redtest").unwrap().remove(0);
        assert!(hit.title.is_empty() && hit.author.is_empty() && hit.venue.is_empty());
        assert_eq!(hit.tags, ["a,b", "IEEE/ACM"]);
        assert_eq!(hit.match_summary.as_deref(), Some("正文匹配（已隐藏路径）"));
        for term in ["10.1234/demo", "1706.03762"] {
            assert_eq!(
                store.search(term).unwrap()[0].match_source.as_deref(),
                Some("identifier")
            );
        }
    }
    for (term, text) in [
        ("quasar", "quasar 路径→/data/demo/secret.pdf"),
        ("redtest", "redtest **/usr/local/share/demo/secret.pdf**"),
    ] {
        store.set_index_text("one", text).unwrap();
        let hit = store.search(term).unwrap().remove(0);
        assert_eq!(hit.match_source.as_deref(), Some("body"));
        assert_eq!(hit.match_summary.as_deref(), Some("正文匹配（已隐藏路径）"));
    }
    let normal = "期刊/会议 IEEE/ACM https://doi.org/10.5555/demo https://arxiv.org/abs/1706.03762 http://example.org/home/docs";
    store.set_index_text("one", normal).unwrap();
    assert_eq!(
        store.search("期刊").unwrap()[0].match_summary.as_deref(),
        Some(normal)
    );
}
