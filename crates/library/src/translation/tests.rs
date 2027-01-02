use super::*;
use std::{fs, path::PathBuf};

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "pdfx-{name}-{}-{}",
            std::process::id(),
            now_millis()
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn library(&self) -> PaperLibrary {
        PaperLibrary::new(self.0.join("papers.sqlite"))
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn rule(s: &str, t: &str) -> Rule {
    Rule {
        source_term: s.into(),
        target_term: t.into(),
        case_sensitive: false,
        whole_word: true,
    }
}
fn edit(version: i64, previous: Option<&str>, replacement: Option<Rule>) -> Option<Edit> {
    Some(Edit {
        expected_version: version,
        previous: previous.map(String::from),
        replacement,
        visible_block: Some("a".into()),
    })
}
fn block(hash: &str, source: &str) -> Block<'static> {
    Block {
        doc: "first",
        target: "zh",
        model_key: "translation/model".into(),
        hash: hash.into(),
        source: normalize(source),
    }
}
fn save(lib: &PaperLibrary, b: &Block<'_>) {
    let query = lib.lookup(b, false).unwrap();
    lib.store_translation(b, &query, "译文").unwrap();
}
fn hit(lib: &PaperLibrary, b: &Block<'_>) -> bool {
    lib.lookup(b, false).unwrap().cached.as_deref() == Some("译文")
}

#[test]
fn edits_are_atomic_persistent_and_scan_old_and_new_matches_only() {
    let f = Fixture::new("glossary-crud");
    let lib = f.library();
    let a = block("a", "A   CAT.");
    let b = block("b", "category and cat_food");
    let c = block("c", "new dog");
    for row in [&a, &b, &c] {
        save(&lib, row);
    }
    let initial = lib.glossary("first", None).unwrap();
    assert_eq!(initial.glossary_version, 0);
    assert!(
        initial
            .terms
            .iter()
            .all(|term| term.origin == "builtin" && term.updated_at > 0)
    );
    let add = lib
        .glossary("first", edit(0, None, Some(rule("cat", "猫"))))
        .unwrap();
    assert_eq!(
        (
            add.glossary_version,
            add.invalidated,
            add.visible_invalidated
        ),
        (1, 1, true)
    );
    assert!(!hit(&lib, &a) && hit(&lib, &b) && hit(&lib, &c));
    save(&lib, &a);
    for invalid in [
        edit(0, Some("cat"), None),
        edit(1, Some("cat"), Some(rule("Baseline", "基础"))),
    ] {
        assert_eq!(
            lib.glossary("first", invalid).unwrap_err(),
            ErrorCode::Conflict
        );
    }
    assert_eq!(
        lib.glossary("first", edit(1, None, Some(rule(" ", "x"))))
            .unwrap_err(),
        ErrorCode::BadInput
    );
    assert!(hit(&lib, &a));
    let rename = f
        .library()
        .glossary("first", edit(1, Some("cat"), Some(rule("dog", "狗"))))
        .unwrap();
    assert_eq!((rename.glossary_version, rename.invalidated), (2, 2));
    assert!(!hit(&lib, &a) && hit(&lib, &b) && !hit(&lib, &c));
    assert_eq!(rename.terms[0].origin, "user");
    let log: (String, String) = lib
        .connection()
        .unwrap()
        .query_row(
            "SELECT old_source,new_source FROM glossary_changes
         WHERE doc_sha256='first' AND glossary_version=2",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(log, ("cat".into(), "dog".into()));
    save(&lib, &c);
    let translate = lib
        .glossary("first", edit(2, Some("dog"), Some(rule("dog", "犬"))))
        .unwrap();
    assert_eq!(translate.invalidated, 1);
    assert!(!translate.visible_invalidated);
    assert_eq!(
        lib.lookup(&c, false).unwrap().terms,
        [("dog".into(), "犬".into())]
    );
    save(&lib, &c);
    let delete = lib.glossary("first", edit(3, Some("dog"), None)).unwrap();
    assert_eq!((delete.glossary_version, delete.invalidated), (4, 1));
    assert!(hit(&lib, &b) && !hit(&lib, &c));
    lib.glossary("first", edit(4, Some("baseline"), None))
        .unwrap();
    assert!(
        f.library()
            .glossary("first", None)
            .unwrap()
            .matching("baseline")
            .is_empty()
    );
    assert_eq!(
        lib.glossary("other", None).unwrap().matching("baseline"),
        [("baseline", "基线")]
    );
}

#[test]
fn scoped_cache_guards_racing_streams_and_replaces_only_successful_results() {
    let f = Fixture::new("glossary-scope");
    let lib = f.library();
    let mut b = block("a", "Test");
    let original = lib.lookup(&b, false).unwrap();
    save(&lib, &b);
    b.doc = "other";
    assert!(!hit(&lib, &b));
    save(&lib, &b);
    b.doc = "first";
    b.target = "en";
    assert!(!hit(&lib, &b));
    b.target = "zh";
    b.model_key = "primary/model".into();
    assert!(hit(&lib, &b));
    b.model_key = "translation/model".into();
    assert!(lib.lookup(&b, true).unwrap().cached.is_none());
    assert!(hit(&lib, &b));
    lib.glossary("first", edit(0, None, Some(rule("test", "测试"))))
        .unwrap();
    assert_eq!(
        lib.store_translation(&b, &original, "old"),
        Err(ErrorCode::Conflict)
    );
    assert!(!hit(&lib, &b));
    b.doc = "other";
    assert!(hit(&lib, &b));
    b.doc = "first";
    let valid = lib.lookup(&b, false).unwrap();
    lib.glossary("first", edit(1, None, Some(rule("unrelated", "无关"))))
        .unwrap();
    lib.store_translation(&b, &valid, "译文").unwrap();
    assert!(hit(&lib, &b));
}

#[test]
fn cache_falls_back_across_model_and_protocol_route_changes() {
    let f = Fixture::new("route-fallback");
    let lib = f.library();
    let mut b = block("stable-hash", "A paragraph with a formula E=mc^2.");
    save(&lib, &b);
    b.model_key = r#"["translation-v3",{"slot":"translation","modelId":"new","protocol":"open-ai-responses"}]"#.into();
    assert!(hit(&lib, &b));
    b.model_key = String::new();
    assert!(hit(&lib, &b));
    assert!(lib.lookup(&b, true).unwrap().cached.is_none());
}

#[test]
fn contaminated_legacy_markup_cache_is_invalidated_and_new_markup_is_canonical() {
    let f = Fixture::new("markup-cache");
    let lib = f.library();
    let b = block("markup-hash", "A styled paragraph.");
    let lookup = lib.lookup(&b, false).unwrap();
    lib.store_translation(&b, &lookup, "[[PDFX_BOLD_OPEN]]粗[[PDFX_BOLD_CLOSE]]")
        .unwrap();
    rusqlite::Connection::open(f.0.join("papers.sqlite"))
        .unwrap()
        .execute(
            "UPDATE translations SET translation='[[PDFX_BOLD_OPEN]]旧污染[[PDFX_BOLD_CLOSE]]'",
            [],
        )
        .unwrap();
    let fresh = lib.lookup(&b, false).unwrap();
    assert_eq!(fresh.cached.as_deref(), Some("<strong>旧污染</strong>"));
    lib.store_translation(&b, &fresh, "[[PDF_BOLD_OPEN]]粗[[PDF_BOLD_CLOSE]]")
        .unwrap();
    let canonical = lib.lookup(&b, false).unwrap().cached.unwrap();
    assert_eq!(canonical, "<strong>粗</strong>");
    assert!(!canonical.contains("PDFX_BOLD"));
}

#[test]
fn flow_markup_accepts_inline_math_rejects_layout_and_balances_html() {
    assert!(!invalid_flow_translation(
        "<b>粗</b> <i>斜</i> x < y, 0 < t < 1 \\(\\frac{S}{T}\\)"
    ));
    assert!(!invalid_flow_translation(
        "\\(\\sum_i x_i\\) \\(\\prod_j y_j\\) \\(\\left|x\\right|\\)"
    ));
    assert!(invalid_flow_translation("<strong>漏闭"));
    assert!(invalid_flow_translation("<strong><em>交叉</strong></em>"));
    assert!(invalid_flow_translation("<script>alert(1)</script>"));
    assert!(invalid_flow_translation("\\vspace{1em}"));
    assert_eq!(
        sanitize_translation_markup("<b>粗</b><i>斜</i> [[PDFX_BOLD_OPEN]]旧[[PDFX_BOLD_CLOSE]]"),
        "<strong>粗</strong><em>斜</em> <strong>旧</strong>"
    );
}

#[test]
fn style_signature_rejects_lost_source_emphasis_and_normalizes_tags() {
    let source = "<b>Bold</b> and <i>italic</i>";
    assert_eq!(
        style_signature(source),
        vec![(1, true), (1, false), (2, true), (2, false)]
    );
    assert_eq!(
        style_signature("<strong>粗</strong> and <em>斜</em>"),
        style_signature(source)
    );
    let f = Fixture::new("style-signature");
    let mut b = block("styled", source);
    b.model_key = r#"["translation-v8-flow",{"modelId":"new"}]"#.into();
    let lookup = lib_lookup(&f, &b);
    assert_eq!(
        f.library().store_translation(&b, &lookup, "粗和斜"),
        Err(ErrorCode::ProtocolError)
    );
    f.library()
        .store_translation(&b, &lookup, "<b>粗</b>和<i>斜</i>")
        .unwrap();
    assert_eq!(
        f.library().lookup(&b, false).unwrap().cached.as_deref(),
        Some("<strong>粗</strong>和<em>斜</em>")
    );
}

#[test]
fn style_validation_allows_reordered_merged_split_and_nested_emphasis() {
    let source = "<b>Bold result</b> with <i>italic context</i>";
    assert!(preserves_source_style(
        source,
        "<em>斜译</em>，<strong>粗译</strong>结果"
    ));
    assert!(preserves_source_style(
        source,
        "<strong>粗</strong><strong>译文</strong>和<em>斜</em>语境"
    ));
    assert!(preserves_source_style(
        "<b><i>vector</i></b>",
        "<em><strong>向量</strong></em>"
    ));
    assert!(!preserves_source_style(source, "粗译结果和斜译语境"));
    assert!(!preserves_source_style(
        source,
        "<strong>粗译</strong>和<em>斜译</em><u>额外</u>"
    ));
}

#[test]
fn chinese_style_validation_allows_missing_italics_but_keeps_bold_and_html_guards() {
    assert!(preserves_source_style_for_target(
        "<b>粗体</b> 与 <i>斜体</i>",
        "<strong>粗体</strong> 与 斜体",
        "zh"
    ));
    assert!(!preserves_source_style_for_target(
        "<b>粗体</b> 与 <i>斜体</i>",
        "粗体 与 斜体",
        "zh"
    ));
    for invalid in [
        "<strong>未闭合",
        "<strong><em>交叉</strong></em>",
        "<script>alert(1)</script>",
    ] {
        assert!(!preserves_source_style_for_target(
            "<b>粗体</b>",
            invalid,
            "zh"
        ));
    }
}

#[test]
fn isolated_math_emphasis_does_not_require_tag_order_or_count() {
    let source = "<b>p</b>/<b>d</b>/<b>q</b> and <i>S</i> in arg min [83]";
    assert!(preserves_source_style(source, "p/d/q 与 S 的 arg min [83]"));
    assert!(preserves_source_style(
        "<b>Bold result</b> with <i>S</i> in arg min [83]",
        "<strong>粗译结果</strong>，S 的 arg min [83]"
    ));
}

fn lib_lookup(f: &Fixture, b: &Block<'_>) -> Lookup {
    f.library().lookup(b, false).unwrap()
}

#[test]
fn flow_v8_rejects_pollution_and_never_falls_back_to_legacy() {
    let f = Fixture::new("flow-v5-validation");
    let lib = f.library();
    let mut current = block("flow-hash", "A stable paragraph.");
    current.model_key = r#"["translation-v8-flow",{"modelId":"new"}]"#.into();
    let lookup = lib.lookup(&current, false).unwrap();
    lib.store_translation(&current, &lookup, "旧有效译文")
        .unwrap();
    assert_eq!(
        lib.lookup(&current, false).unwrap().cached.as_deref(),
        Some("旧有效译文")
    );
    let invalid_lookup = lib.lookup(&current, false).unwrap();
    assert_eq!(
        lib.store_translation(&current, &invalid_lookup, "[[[105]]]"),
        Err(ErrorCode::ProtocolError)
    );
    assert_eq!(
        lib.store_translation(&current, &invalid_lookup, "译文 ⟦PX0⟧"),
        Err(ErrorCode::ProtocolError)
    );
    assert_eq!(
        lib.lookup(&current, false).unwrap().cached.as_deref(),
        Some("旧有效译文")
    );
    let mut legacy = block("legacy-flow-hash", "A stable paragraph.");
    legacy.model_key = r#"["translation-v8-flow",{"modelId":"new"}]"#.into();
    let mut old = block("legacy-flow-hash", "A stable paragraph.");
    old.model_key = r#"["translation-v5-flow",{"modelId":"old"}]"#.into();
    let old_lookup = lib.lookup(&old, false).unwrap();
    lib.store_translation(&old, &old_lookup, "旧译文").unwrap();
    let fresh = lib.lookup(&legacy, false).unwrap();
    assert!(fresh.cached.is_none());
}

#[test]
fn matching_respects_case_boundaries_and_prompt_budget() {
    let mut book = Glossary {
        glossary_version: 0,
        terms: vec![],
        invalidated: 0,
        visible_invalidated: false,
    };
    let mut rule = rule("X", "变量");
    rule.case_sensitive = true;
    assert!(!rule.matches("x X1 _X", ""));
    assert!(rule.matches("(X)", ""));
    rule.whole_word = false;
    assert!(rule.matches("XX", ""));
    let mut source = String::new();
    for i in 0..32 {
        rule.source_term = format!("X{i}");
        source.push_str(&format!(" X{i} "));
        book.terms.push(Term {
            rule: rule.clone(),
            origin: "user".into(),
            updated_at: 1,
        });
    }
    assert_eq!(book.matching(&source).len(), 16);
    for t in &mut book.terms {
        t.rule.target_term = "字".repeat(50);
    }
    assert!(summary(&book.matching(&source)).len() <= 1024);
}

#[test]
fn corrupt_cache_is_backed_up_and_original_pdf_bytes_never_change() {
    let f = Fixture::new("glossary-recovery");
    let pdf = f.0.join("paper.pdf");
    let bytes = include_bytes!("../../../../tests/rotations.pdf");
    fs::write(&pdf, bytes).unwrap();
    let before = fs::metadata(&pdf).unwrap().modified().unwrap();
    let lib = f.library();
    lib.upsert_open("first", &pdf, 4, "Title").unwrap();
    let a = block("a", "baseline");
    save(&lib, &a);
    assert!(hit(&lib, &a));
    lib.glossary("first", edit(0, Some("baseline"), None))
        .unwrap();
    let db = f.0.join("papers.sqlite");
    fs::write(&db, b"invalid sqlite").unwrap();
    assert!(!hit(&f.library(), &a));
    assert_eq!(
        fs::read(db.with_extension("corrupt")).unwrap(),
        b"invalid sqlite"
    );
    assert_eq!(lib.glossary("first", None).unwrap().glossary_version, 0);
    assert_eq!(fs::read(&pdf).unwrap(), bytes);
    assert_eq!(fs::metadata(&pdf).unwrap().modified().unwrap(), before);
}

#[test]
fn simultaneous_writers_cannot_overwrite_a_newer_glossary() {
    let f = Fixture::new("glossary-race");
    let lib = f.library();
    let b = block("a", "baseline");
    save(&lib, &b);
    let start = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let writes = ["甲", "乙"].map(|target| {
            let start = &start;
            let lib = &lib;
            scope.spawn(move || {
                start.wait();
                lib.glossary(
                    "first",
                    edit(0, Some("baseline"), Some(rule("baseline", target))),
                )
            })
        });
        let results = writes.map(|write| write.join().unwrap());
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
        assert_eq!(
            results
                .iter()
                .filter(|r| matches!(r, Err(ErrorCode::Conflict)))
                .count(),
            1
        );
    });
    assert_eq!(lib.glossary("first", None).unwrap().glossary_version, 1);
    assert!(!hit(&lib, &b));
}
