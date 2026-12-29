use super::*;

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
        page_author(&[
            (0.10, 0.2, 18., "A Robust Method".into()),
            (0.13, 0.2, 18., "Visual Mapping".into()),
            (0.18, 0.1, 12., line.into()),
            (0.20, 0.1, 12., "Abstract".into()),
            (0.23, 0.1, 10., "John Doe".into()),
        ])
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
