use super::*;

#[test]
fn resource_headers_are_not_publication_evidence() {
    for label in [
        "ICRA 2024 dataset",
        "ICDAR 2019 dataset",
        "ICRA 2024 dataset description",
        "ICRA 2024: DATASET.",
        "ICDAR 2019 (datasets)",
        "ICRA2024-benchmark",
        "ICRA 2024 benchmarks, results",
        "ICDAR 2019 Challenge!",
        "ICRA 2024 code repository",
        "ICRA 2024 source-code",
        "ICRA 2024 repo",
        "2024 ICRA dataset",
    ] {
        let mut data = Metadata::default();
        assert!(!data.absorb_line(label, true), "{label}");
        assert_eq!((data.venue, data.published_year), (None, None), "{label}");
    }
    for (label, name, year) in [
        ("Published in ICRA 2024", "ICRA", 2024),
        ("Proceedings of ICDAR 2019", "ICDAR", 2019),
        ("ICRA 2024", "ICRA", 2024),
        ("ICDAR 2019", "ICDAR", 2019),
        ("ICRA 2024, Codec Systems", "ICRA", 2024),
        ("ICRA 2024 Datasetology", "ICRA", 2024),
    ] {
        let mut data = Metadata::default();
        assert!(data.absorb_line(label, true), "{label}");
        assert_eq!(
            (data.venue.as_deref(), data.published_year),
            (Some(name), Some(year)),
            "{label}"
        );
    }
}

#[test]
fn bylines_and_encoding() {
    for (line, expected) in [
        (
            "Atlas Team: Keunhong Park†, Justin Johnson†, Others",
            "Keunhong Park",
        ),
        ("Atlas Team; Keunhong Park; Justin Johnson", "Keunhong Park"),
        ("Jian-Yuan Wang¹* and Ada Doe", "Jian-Yuan Wang"),
        (
            "van der Maaten, Laurens; Other, Name",
            "Laurens van der Maaten",
        ),
        (
            "Laurens van der Maaten‡ & Jane Doe",
            "Laurens van der Maaten",
        ),
        ("Ada Lovelace1,2 Grace Hopper", "Ada Lovelace"),
        ("John Doe john@domain.org\nJane Doe", "John Doe"),
        ("Ada Lovelace §°\nGrace Hopper", "Ada Lovelace"),
        ("Ada Lovelace, Example University", "Ada Lovelace"),
        ("李明，王芳", "李明"),
    ] {
        assert_eq!(first_author(line).as_deref(), Some(expected), "{line}")
    }
    for bad in [
        "Anonymous",
        "LaTeX",
        "Unknown",
        "Stanford University",
        "Institute of Science",
        "Abstract",
        "Machine Learning for Vision",
        "/hidden/secret.pdf",
        "file:///home/name/paper",
    ] {
        assert_eq!(first_author(bad), None, "{bad}")
    }
    for (raw,name) in [
        (&br"/Author (Andr\351 Dubois; Other)"[..],"André Dubois"),
        (b"/Author (\\376\\377\\000J\\000o\\000e)","Joe"),
        (b"/Author <fffe410064006100>","Ada"),
        (b"/Author <FEFF004A0061006E006500200044006F0065>","Jane Doe"),
        (b"/Author (Jane \\\r\nDoe\\nMary Kong)","Jane Doe"),
        (b"1 0 obj\n/Author (Other Person)\nendobj\n2 0 obj\n/Author (Jane Doe)\nendobj\ntrailer << /Info 2 0 R >>","Jane Doe")
    ]{assert_eq!(extract_metadata_author(raw).as_deref(),Some(name))}
}

#[test]
fn publication_context_and_year_sources() {
    for venue_name in [
        "CVPR",
        "ICCV",
        "ECCV",
        "NeurIPS",
        "NIPS",
        "ICML",
        "ICLR",
        "ICRA",
        "ICDAR",
        "SIGGRAPH",
        "SIGGRAPH Asia",
        "AAAI",
        "IJCAI",
        "ACL",
        "EMNLP",
        "NAACL",
        "KDD",
        "WWW",
        "OSDI",
        "SOSP",
        "IEEE TPAMI",
        "ACM TOG",
        "IJCV",
        "Nature",
        "Science",
        "JMLR",
        "TMLR",
        "Proceedings of Example Symposium",
        "Journal of Spectroscopy",
        "Transactions on Example Methods",
    ] {
        let mut data = Metadata::default();
        assert!(
            data.absorb_line(&format!("{venue_name} 2023"), true),
            "{venue_name}"
        );
        assert_eq!(data.venue.as_deref(), Some(venue_name));
        assert_eq!(data.published_year, Some(2023));
    }
    for bad in [
        "www.cvpr.org/2024",
        "https://neurips.cc/2026",
        "[7] CVPR 2021",
        "References: Nature 2021",
        "Science is fun in 2025",
        "We presented results at CVPR 2024.",
        "Under review at ICLR 2025",
        "convolution and attention 2026",
        "2020 samples",
        "Computer Science",
        "Journal of LATEX Class Files, 2021",
    ] {
        let mut data = Metadata::default();
        data.absorb_line(bad, true);
        assert_eq!(data, Metadata::default(), "{bad}");
    }
    let mut data = Metadata::pdf(
        b"/CreationDate (D:19991231) /ModDate (D:2020)",
        "1706.03762.pdf",
    );
    assert_eq!(data.published_year, Some(2017));
    data.absorb_line("arXiv:2612.12474v1 [cs.CV] 8 Dec 2026", true);
    assert_eq!(data.venue.as_deref(), Some("arXiv (cs.CV)"));
    assert_eq!(data.published_year, Some(2026));
    data.absorb_line("© 2020 Authors", true);
    assert_eq!(data.published_year, Some(2020));
    data.absorb_line("Proceedings of CVPR 2021", true);
    assert_eq!(data.venue.as_deref(), Some("CVPR"));
    assert_eq!(data.published_year, Some(2021));
    for file in [
        "2024.pdf",
        "0001.01234",
        "2613.12345",
        "2612.1234",
        "2612.12474v0.pdf",
        "2612.12474x.pdf",
        "1706.03762v+1",
    ] {
        assert_eq!(Metadata::pdf(b"", file).published_year, None, "{file}");
    }
    assert_eq!(
        Metadata::pdf(b"", "2612.12474v1.pdf").published_year,
        Some(2026)
    );
    assert_eq!(Metadata::pdf(b"", "1706.03762").published_year, Some(2017));
    assert_eq!(
        Metadata::pdf(b"/CreationDate (D:20051012) /ModDate (D:2020)", "").published_year,
        Some(2005)
    );
    let mut xmp=Metadata::pdf(b"stream\n<prism:publicationName>Journal of X</prism:publicationName>\n<prism:coverDate>2018-01-04</prism:coverDate>\nendstream","");
    xmp.absorb_line("CVPR 2019", true);
    assert_eq!(xmp.venue.as_deref(), Some("Journal of X"));
    assert_eq!(xmp.published_year, Some(2018));
}

#[test]
fn byline_window_rejects_titles_institutions_and_prose() {
    let detect = |line: &str| {
        let page = page_fragments(&[
            ("A Robust Method", 0.2, 0.10, 90., 18.),
            ("Visual Mapping", 0.2, 0.13, 110., 18.),
            (line, 0.1, 0.18, 150., 12.),
            ("Abstract", 0.1, 0.20, 165., 12.),
            ("John Doe", 0.1, 0.23, 190., 10.),
        ]);
        Metadata::default().with_page(&page).author
    };
    assert_eq!(
        detect("Atlas Team: Keunhong Park†, Justin Johnson†").as_deref(),
        Some("Keunhong Park")
    );
    for bad in [
        "Institute of Robotics",
        "Unknown",
        "University of California",
        "Deep Learning",
        "Abstract",
        "Introduction",
        "We present a new method.",
        "Jane@university.edu",
    ] {
        assert_eq!(detect(bad), None, "{bad}")
    }
}

#[test]
fn paths_are_never_bibliographic_fields() {
    for path in [
        "/Users/someone/private.pdf",
        "source=/custom/name/report.pdf",
        "file:///tmp/p.pdf",
        r"C:\Users\name\Downloads",
        r"\\share\private",
        "C:/temp/private",
        "(/mnt/data/report)",
    ] {
        let path = path.replace('\\', "\\\\");
        let info = Metadata::pdf(
            format!("/Title ({path}) /Author ({path}) /Journal ({path})").as_bytes(),
            "",
        );
        assert!(
            info.author.is_none() && info.title.is_none() && info.venue.is_none(),
            "{path}"
        );
    }
}

#[test]
fn glued_imprints_and_publication_date_precedence() {
    for (line, expected, year) in [
        (
            "Proceedings ofNAACL-HLT2019, pages 4171–4186",
            "NAACL-HLT",
            2019,
        ),
        ("Proceedings of NAACL-HLT 2019", "NAACL-HLT", 2019),
        ("ofNAACL-HLT2019", "NAACL-HLT", 2019),
        ("CVPR2024", "CVPR", 2024),
        ("ICML-2020", "ICML", 2020),
        ("NeurIPS2022", "NeurIPS", 2022),
    ] {
        let mut data = Metadata::default();
        assert!(data.absorb_line(line, true), "{line}");
        assert_eq!(data.venue.as_deref(), Some(expected));
        assert_eq!(data.published_year, Some(year));
    }
    for bad in [
        "Science2020",
        "offCVPR2024",
        "CVPR20240",
        "CVPR2024data",
        "ICML2100",
        "https://site/CVPR2024",
    ] {
        let mut data = Metadata::default();
        assert!(!data.absorb_line(bad, true), "{bad}");
        assert_eq!(data, Metadata::default());
    }
    for (fields, expected) in [
        ("/Published (2012)", 2012),
        ("/Date (2011)", 2011),
        ("/Published (2012) /Date (2011)", 2012),
        ("/Date (2011) /Published (2012)", 2012),
        ("/Published (2100) /Date (D:20110101)", 2011),
        ("/Published (20123) /Date (1899)", 2018),
    ] {
        let raw = format!(
            "7 0 obj\n<< /Book (Advances in Neural Information Processing Systems 25)
          /Subject (Neural Information Processing Systems http://nips.cc/) {fields}
          /CreationDate (D:20180101) /ModDate (D:20140423) >>\nendobj\ntrailer << /Info 7 0 R >>"
        );
        let data = Metadata::pdf(raw.as_bytes(), "plain.pdf");
        assert_eq!(data.venue.as_deref(), Some("NeurIPS"));
        assert_eq!(data.published_year, Some(expected), "{fields}");
    }
}

#[test]
fn info_arxiv_is_evidence_at_the_same_rank_as_a_margin_id() {
    for (value, label, expected) in [
        ("arXiv:1706.03762 [cs.CL]", Some("arXiv (cs.CL)"), 2017),
        (
            "arXiv:1706.03762v2 [cs.CL] 8 Dec 2026",
            Some("arXiv (cs.CL)"),
            2026,
        ),
        ("2612.12474", None, 2026),
        ("arXiv:2613.12474", None, 2024),
        ("arXiv:2612.12474v0", None, 2024),
        ("2612.12474v", None, 2024),
    ] {
        for key in ["Subject", "Keywords"] {
            let raw = format!("/{key} ({value}) /CreationDate (D:20240101)");
            let mut data = Metadata::pdf(raw.as_bytes(), "plain.pdf");
            assert_eq!(data.venue.as_deref(), label);
            assert_eq!(data.published_year, Some(expected), "{value}");
            data.absorb_line("© 2021 IEEE", true);
            assert_eq!(data.published_year, Some(2021));
            data.absorb_line("CVPR2020", true);
            assert_eq!(data.venue.as_deref(), label.or(Some("CVPR")));
            assert_eq!(data.published_year, Some(2020));
        }
    }
}

fn front_page(title: &str, author: &str, body: &str) -> PageText {
    page_fragments(&[
        (title, 0.1, 0.09, 0.09 * 792., 21.),
        (author, 0.1, 0.16, 0.16 * 792., 14.),
        ("Abstract", 0.1, 0.29, 0.29 * 792., 15.),
        (body, 0.1, 0.47, 0.47 * 792., 11.),
    ])
}

fn page_fragments(fragments: &[(&str, f64, f64, f64, f64)]) -> PageText {
    use pdfx_paper::{Glyph, Line};
    let mut page = PageText {
        diagnostic: Default::default(),
        page_index: 0,
        glyphs: vec![],
        lines: vec![],
        text: String::new(),
        source: vec![],
    };
    for &(text, left, top, baseline, em) in fragments {
        let start = page.glyphs.len() as u32;
        for (i, ch) in text.chars().enumerate() {
            let x = left + 0.01 * i as f64;
            let raw = page.glyphs.len() as u32;
            page.glyphs.push(Glyph {
                raw,
                ch,
                bbox: [x, top, x + 0.01, top + 0.015],
                turn: 0,
                baseline,
                em,
                bold: false,
                italic: false,
                math: false,
            });
            page.source.push(Some(raw));
            page.text.push(ch);
        }
        page.lines.push(Line {
            column_id: 0,
            column_interval: [0., 1.],
            heading: false,
            overlaps_graphic: false,
            role: Role::Body,
            glyphs: start..page.glyphs.len() as u32,
        });
        page.source.push(None);
        page.text.push('\n');
    }
    page
}

#[test]
fn title_and_abstract_are_not_publication_evidence() {
    for title in [
        "CVPR 2021 Revisited",
        "CVPR2024 Highlights",
        "Science 2020 Challenge",
    ] {
        let page = front_page(title, "Ada Lovelace, Alan Turing", "arXiv:1706.03762");
        let data = Metadata::default().with_page(&page);
        assert_eq!(data.author.as_deref(), Some("Ada Lovelace"));
        assert_eq!((data.venue, data.published_year), (None, None));
    }
}

#[test]
fn byline_separators_survive_logical_space_normalization() {
    for (byline, expected) in [
        ("Alice Li  Bob Jones", Some("Alice Li")),
        ("Alice Smith  Bob Jones", Some("Alice Smith")),
        ("Alice Li Bob Jones", None),
        ("Jian-Yuan Wang  Alice Li", Some("Jian-Yuan Wang")),
        ("Laurens van der  Maaten", Some("Laurens van der Maaten")),
    ] {
        let page = front_page("Learning Under Shifts", byline, "Example");
        assert_eq!(
            Metadata::default().with_page(&page).author.as_deref(),
            expected
        );
    }
    // A single space in both streams, but a second blank's worth of advance
    // before the next author, as observed in the PDFium glyphs.
    let mut page = front_page("Learning Under Shifts", "Alice Li Bob Jones", "Example");
    let range = page.lines[1].glyphs.clone();
    for g in &mut page.glyphs[range.start as usize + 9..range.end as usize] {
        g.bbox[0] += 0.01;
        g.bbox[2] += 0.01;
    }
    assert_eq!(
        Metadata::default().with_page(&page).author.as_deref(),
        Some("Alice Li")
    );
}

#[test]
fn first_author_follows_visual_rows_not_glyph_tops_or_stream_order() {
    let title = ("Improving Large Language Models", 0.1, 0.10, 95., 22.);
    // Measured with PDFium on Helvetica at y=630 on a 612 x 792 page.
    // The v is 0.0034823 page heights below the J on the same baseline.
    let left = ("van der Maaten, Laurens", 0.1048725, 0.1953712, 162., 14.);
    let detect = |fragments: &[_]| {
        Metadata::default()
            .with_page(&page_fragments(fragments))
            .author
    };
    // Independent columns at x=64 and x=330, then TJ -1800, -3000 and -7000.
    for x in [0.5398333, 0.4006797, 0.4281307, 0.5196340] {
        let right = ("Jones, Bob", x, 0.1918889, 162., 14.);
        for (name, expected) in [
            (left.0, "Laurens van der Maaten"),
            ("de la Torre, Fernando", "Fernando de la Torre"),
            ("Alice Li", "Alice Li"),
        ] {
            let first = (name, left.1, left.2, left.3, left.4);
            for pair in [[first, right], [right, first]] {
                assert_eq!(
                    detect(&[title, pair[0], pair[1]]).as_deref(),
                    Some(expected)
                );
            }
        }
    }
    let right = ("Jones, Bob", 0.54, 0.1717, 146., 14.);
    assert_eq!(detect(&[title, left, right]).as_deref(), Some("Bob Jones"));
    // A succession of 2 pt steps must not join a third fragment 4 pt away.
    let page = [
        title,
        ("Alice Li", 0.62, 0.1919, 162., 14.),
        ("Bob Jones", 0.33, 0.1944, 164., 14.),
        ("Ada Lovelace", 0.10, 0.1969, 166., 14.),
    ];
    assert_eq!(detect(&page).as_deref(), Some("Bob Jones"));
}

#[test]
fn local_paths_after_symbols_are_private_even_alongside_web_addresses() {
    for boundary in (0..=127u8)
        .map(char::from)
        .filter(char::is_ascii_punctuation)
        .chain("→路径é›☀️。".chars())
    {
        for path in [
            "/data/demo/secret.pdf",
            "/目录/文档",
            "C:/demo/secret.pdf",
            r"D:\demo\secret.pdf",
        ] {
            for prefix in ["quasar 路径", "redtest **", "https://example.org/home/docs"] {
                // URL punctuation followed by another path component belongs
                // to the same web address. A drive separator still ends it.
                let in_url = prefix.starts_with("https:")
                    && "-._~/?#&=+@;,!$)]".contains(boundary)
                    && path.starts_with('/');
                let text = format!("{prefix}{boundary}{path}");
                assert_eq!(safe(&text), in_url, "{text}");
            }
        }
    }
    for text in [
        "IEEE/ACM 期刊/会议 1/2 and/or",
        "doi:10.5555/demo arXiv:1706.03762",
        "https://example.org/home/docs http://example.org/tmp/file.pdf",
        "见HTTPS://example.org/library/docs",
    ] {
        assert!(safe(text), "{text}");
    }
}

#[test]
fn web_links_end_before_adjacent_local_paths() {
    let links = [
        "http://example.org/a/-/b",
        "https://gitlab.example.org/g/p/-/blob/main/paper.pdf",
        "https://example.org/papers/foo_/bar.pdf",
        "https://example.org/~/papers",
        "https://example.org/_/demo",
        "https://example.org/p%20a/%2F?q=a%2Fb&x=1#sec/2",
        "HTTPS://example.org/a.b/?q=/a/b&v=2#part-1",
        "https://example.org/a/./b/%25?p=q#f",
        "https://example.org/@alice/library/paper.pdf",
        "https://example.org/a;b/home/doc",
        "https://example.org/Foo_(bar)/home",
        "https://example.org/10.1000/a+b:c/data",
        "https://example.org/O'Neil/library/paper.pdf",
        "https://example.org/a*b/home/doc",
        "https://example.org/a*b.c/library/doc",
        "https://example.org/a,b![c]$/library/doc",
        "https://example.org/?k=A;b@c:d+e,f=g!$&z=[q]/home/a",
        "HTTPS://example.org/#x@y;z:t+e,f=g!$&A(B)[C]/library/doc",
        "http://localhost:8080/abc?q=x+y&next=https://example.org/a/-/b",
        "https://example.org/x,y/library/report",
        "https://example.org/a!b$c/home/doc",
        "https://example.org/v[2]/library/a",
        "https://example.org/ab@/home/Doc",
        "https://example.org/a;/library/doc",
        "https://example.org/a%2Fb/%3A/-._~?x=1&k=Y#tag/home/doc",
        "https://example.org/O%27Neil/library/paper.pdf",
        "https://example.org/a%2Ab/home/doc",
        "https://example.org/a*b/data/doc",
        "https://example.org/a?name=O'Neil/library/doc",
        "http://example.org/a#b*c/home/doc",
        "https://example.org/a'*b/home/doc",
        "https://example.org/10.1000/a+b:c/data?next=/library/doc",
        "https://example.org/a;b/home/doc?x=1#library/doc",
        "https://example.org/a.b/library/doc",
    ];
    let mut preserved = 0;
    for link in links {
        assert!(safe(link), "{link}");
        preserved += 1;
        assert!(safe(&format!("见{link}，另见**https://example.org/~/x**")));
        for boundary in [
            " ", "\t", "\n", "→", "中文", "\"", "'", "‘", "”", "`", "**", "(", "[", "*",
        ] {
            for path in [
                "/data/demo/secret.pdf",
                "C:/demo/secret.pdf",
                r"D:\demo\secret.pdf",
                "%2fdata%2fsecret.pdf",
            ] {
                let text = format!("{link}{boundary}{path}");
                assert!(!safe(&text), "{text}");
                assert!(!safe(&format!("路径→{path} {link}")));
            }
        }
    }
    assert_eq!(preserved, 34);
    println!("managed library web URLs {preserved}/34");
    for bad in [
        "https:///data/demo/secret.pdf",
        "nothttp://example.org/a/-/b",
        "https://example.org/q?path=C:/demo/secret.pdf",
        "https://example.org/q?path=C:%2Fdemo%2Fsecret.pdf",
        "https://example.org/q?path=D:%5Cdemo%5Csecret.pdf",
        "https://example.org/a;b/home/doc[%5Cdemo%5Csecret.pdf]",
        "https://example.org/q?path=file:///data/demo/secret.pdf",
        "https://example.org/a/-/b **/usr/local/share/demo/secret.pdf**",
        "https://example.org/docs→/home/demo/secret.pdf https://example.org/_/b",
    ] {
        assert!(!safe(bad), "{bad}");
    }
}

#[test]
fn web_punctuation_before_common_local_roots() {
    for part in ["p/", "?q=", "#"] {
        for middle in [
            "AZ09", "@", ";", ":", "a:b", "+", ",", "=", "!", "$", "&", "%2F", "?", "#", "/", "-",
            ".", "_", "~", "(x)", "[y]",
        ] {
            for root in ["home", "library"] {
                let url = format!("https://example.org/{part}{middle}/{root}/paper.pdf");
                assert!(safe(&url), "{url}");
                for suffix in [
                    "**/usr/share/secret.pdf**",
                    "→C:/demo/secret.pdf",
                    "中文/data/demo/secret.pdf",
                ] {
                    assert!(!safe(&format!("{url}{suffix}")));
                }
            }
        }
    }
}

#[test]
fn web_apostrophes_and_stars_require_an_inline_continuation() {
    let base = "example.org/a";
    for mark in ["'", "*"] {
        for suffix in [
            "", "/", "\\", " ", "\t", "\n", "'", "\"", "`", "→", "中文", "c:/", r"d:\", "%2f",
            "%5c",
        ] {
            let address = format!("{base}{mark}{suffix}");
            assert_eq!(web_token_len(&address), base.len(), "{address}");
        }
        for suffix in [
            "b/home/doc",
            "b.c/library/doc",
            "%41/home/doc",
            "0/library/doc",
        ] {
            let address = format!("{base}{mark}{suffix}");
            assert_eq!(web_token_len(&address), address.len(), "{address}");
        }
        for path in [
            "/data/secret.pdf",
            r"\\host\secret.pdf",
            "C:/demo/secret.pdf",
            "%5Cdemo%5Csecret.pdf",
        ] {
            let url = format!("https://{base}{mark}{path}");
            assert!(!safe(&url), "{url}");
        }
    }
    assert_eq!(web_token_len("example.org/a**b/home/doc"), base.len());
    for url in [
        "https://example.org/a?name=O'Neil/library/doc",
        "http://example.org/a#b*c/home/doc",
        "https://example.org/a'*b/home/doc",
    ] {
        assert!(safe(url), "{url}");
        assert!(!safe(&format!("{url}**/usr/local/share/demo/secret.pdf**")));
    }
}
