use super::{safe, year};

const ALIASES: &[(&str, &str)] = &[
    ("computer vision and pattern recognition", "CVPR"),
    ("international conference on computer vision", "ICCV"),
    ("european conference on computer vision", "ECCV"),
    ("neural information processing systems", "NeurIPS"),
    ("international conference on machine learning", "ICML"),
    (
        "international conference on learning representations",
        "ICLR",
    ),
    ("siggraph asia", "SIGGRAPH Asia"),
    (
        "international joint conference on artificial intelligence",
        "IJCAI",
    ),
    ("aaai conference on artificial intelligence", "AAAI"),
    (
        "north american chapter of the association for computational linguistics",
        "NAACL",
    ),
    ("empirical methods in natural language processing", "EMNLP"),
    ("association for computational linguistics", "ACL"),
    ("knowledge discovery and data mining", "KDD"),
    ("the web conference", "WWW"),
    ("operating systems design and implementation", "OSDI"),
    ("symposium on operating systems principles", "SOSP"),
    (
        "transactions on pattern analysis and machine intelligence",
        "IEEE TPAMI",
    ),
    ("transactions on graphics", "ACM TOG"),
    ("acm trans. graph", "ACM TOG"),
    ("international journal of computer vision", "IJCV"),
    ("journal of machine learning research", "JMLR"),
    ("transactions on machine learning research", "TMLR"),
    ("ieee tpami", "IEEE TPAMI"),
    ("acm tog", "ACM TOG"),
];

pub(super) fn find_year(line: &str) -> Option<u16> {
    line.split(|c: char| !c.is_ascii_alphanumeric())
        .find_map(year)
}

pub(super) fn arxiv_id(input: &str) -> Option<u16> {
    let base = input
        .strip_suffix(".pdf")
        .or_else(|| input.strip_suffix(".PDF"))
        .unwrap_or(input);
    let id = if let Some((id, v)) = base.split_once('v') {
        if !v.bytes().all(|b| b.is_ascii_digit())
            || v.starts_with('0')
            || v.parse::<u32>().ok()? == 0
        {
            return None;
        }
        id
    } else {
        base
    };
    let (ym, n) = id.split_once('.')?;
    if ym.len() != 4
        || !ym.bytes().chain(n.bytes()).all(|b| b.is_ascii_digit())
        || ym < "0704"
        || !(1..=12).contains(&ym[2..].parse::<u8>().ok()?)
        || n.len() != if ym < "1501" { 4 } else { 5 }
        || n.parse::<u32>().ok()? == 0
    {
        return None;
    }
    Some(2000 + ym[..2].parse::<u16>().ok()?)
}

pub(super) fn arxiv_line(line: &str) -> Option<(String, u16, Option<u16>)> {
    let (tag, rest) = line.split_once(':')?;
    if !tag.trim().eq_ignore_ascii_case("arxiv") {
        return None;
    }
    let mut parts = rest.split_whitespace();
    let encoded = arxiv_id(parts.next()?)?;
    let mut venue = "arXiv".to_string();
    let mut date = None;
    let mut month = false;
    for part in parts.take(5) {
        if let Some(category) = part.strip_prefix('[').and_then(|s| s.strip_suffix(']'))
            && category.len() <= 24
            && category.contains('.')
            && category
                .bytes()
                .all(|b| b.is_ascii_alphabetic() || b".-".contains(&b))
        {
            venue = format!("arXiv ({category})")
        }
        if month && let Some(y) = year(part) {
            date = Some(y)
        }
        month = matches!(
            part.get(..3),
            Some(
                "Jan"
                    | "Feb"
                    | "Mar"
                    | "Apr"
                    | "May"
                    | "Jun"
                    | "Jul"
                    | "Aug"
                    | "Sep"
                    | "Oct"
                    | "Nov"
                    | "Dec"
            )
        );
    }
    Some((venue, encoded, date))
}

pub(super) fn copyright_year(s: &str) -> Option<u16> {
    let lower = s.to_ascii_lowercase();
    let start = lower.find('©').or_else(|| lower.find("copyright"))?;
    find_year(&lower[start..].chars().take(42).collect::<String>())
}

fn canonical(line: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    if let Some((_, name)) = ALIASES.iter().find(|(key, _)| lower.contains(key)) {
        return Some((*name).to_owned());
    }
    line.split(|c: char| !c.is_alphanumeric() && c != '-')
        .find_map(|w| match w {
            "Nature" | "Science" | "WWW" => Some(w),
            _ => acronym(w).or_else(|| w.split('-').find_map(acronym)),
        })
        .map(str::to_owned)
}

fn acronym(word: &str) -> Option<&str> {
    match word {
        "CVPR" | "ICCV" | "ECCV" | "NeurIPS" | "NIPS" | "ICML" | "ICLR" | "ICRA" | "ICDAR"
        | "SIGGRAPH" | "AAAI" | "IJCAI" | "ACL" | "EMNLP" | "NAACL" | "NAACL-HLT" | "KDD"
        | "OSDI" | "SOSP" | "IJCV" | "JMLR" | "TMLR" => Some(word),
        "TPAMI" => Some("IEEE TPAMI"),
        "TOG" => Some("ACM TOG"),
        "NEURIPS" => Some("NeurIPS"),
        _ => None,
    }
}

/// PDFium may lose the spaces around an acronym. Only repair whole
/// recognized tokens, never ordinary words containing a venue or a year.
pub(super) fn publication_line(line: &str) -> std::borrow::Cow<'_, str> {
    let line = line.trim();
    let (prefix, rest) = match line
        .strip_prefix("Proceedings of")
        .or_else(|| line.strip_prefix("of"))
    {
        Some(value) => ("Proceedings of ", value.trim_start()),
        None => ("", line),
    };
    let token = rest
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .next()
        .unwrap_or_default();
    let name = token.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = &token[name.len()..];
    if acronym(name).is_none() {
        return line.into();
    }
    if year(digits).is_some() {
        return format!("{prefix}{name} {}", &rest[name.len()..]).into();
    }
    if digits.is_empty() && !prefix.is_empty() {
        return format!("{prefix}{rest}").into();
    }
    line.into()
}

/// A venue name in prose, a URL or a reference is not publication evidence.
/// Dedicated journal fields may supply a literal publication name.
pub(super) fn venue(line: &str, dedicated: bool) -> Option<String> {
    let line = line.trim();
    let lower = line.to_ascii_lowercase();
    if line.len() > 512
        || !safe(line)
        || lower.contains("://")
        || lower.contains("www.")
        || lower.contains("class files")
        || lower.contains("submitted")
        || lower.contains("under review")
        || lower.starts_with(['[', '('])
        || lower.starts_with("references")
    {
        return None;
    }
    let named = canonical(line);
    let publication = [
        "proceedings of ",
        "journal of ",
        "transactions on ",
        "ieee transactions on ",
        "acm transactions on ",
        "the journal of ",
        "international journal of ",
    ]
    .iter()
    .any(|s| lower.starts_with(s));
    let context = publication
        || lower.starts_with("published ")
        || lower.starts_with("accepted ")
        || lower.starts_with("presented ")
        || lower.starts_with("this cvpr paper is the open access")
        || lower.starts_with("this iccv paper is the open access")
        || lower.starts_with("this eccv paper is the open access")
        || lower.starts_with("appearing in ")
        || lower.starts_with("©")
        || lower.contains("conference on ")
            && (line.starts_with(|c: char| c.is_ascii_digit())
                || lower.starts_with("international ")
                || lower.starts_with("ieee")
                || lower.starts_with("european "))
        || lower.starts_with("advances in neural information processing systems");
    if let Some(name) = named {
        // A common word embedded in a longer title is not the journal.
        if matches!(name.as_str(), "Nature" | "Science" | "WWW") && publication && !dedicated {
            return generic(line);
        }
        let short = name.split_whitespace().last()?;
        let leading = line.starts_with(&name)
            || line.starts_with(short)
            || line.starts_with("NEURIPS")
            || line.split_whitespace().next().and_then(year).is_some()
                && line.split_whitespace().nth(1).is_some_and(|w| w == short);
        let standalone = line == name || line == short;
        let structured = leading
            && (find_year(line).is_some()
                || lower.contains("vol.")
                || lower.contains("conference papers")
                || lower.starts_with("acm trans. graph")
                || line.contains("’"));
        let structured = structured
            && !lower.split(|c: char| !c.is_alphanumeric()).any(|word| {
                matches!(
                    word,
                    "was"
                        | "were"
                        | "are"
                        | "is"
                        | "our"
                        | "method"
                        | "dataset"
                        | "datasets"
                        | "benchmark"
                        | "benchmarks"
                        | "challenge"
                        | "challenges"
                        | "code"
                        | "codebase"
                        | "repository"
                        | "repo"
                        | "github"
                )
            });
        if matches!(short, "Nature" | "Science" | "WWW")
            && !dedicated
            && !standalone
            && !context
            && !(structured
                && (line[short.len()..]
                    .trim_start()
                    .starts_with(|c: char| c.is_ascii_digit() || ",|(".contains(c))
                    || lower.contains("vol.")))
        {
            return None;
        }
        if dedicated
            || standalone
            || structured
            || context
            || ALIASES.iter().any(|(s, _)| lower == *s)
        {
            return Some(name);
        }
    }
    if publication
        || dedicated
        || lower
            .split_once(',')
            .is_some_and(|(name, _)| name.ends_with(" journal"))
    {
        return generic(line);
    }
    None
}

fn generic(line: &str) -> Option<String> {
    let name = line.split([',', ';', '(', '|', '·']).next()?.trim();
    let name = name.trim_end_matches(|c: char| c.is_ascii_digit() || c.is_whitespace());
    if name.len() >= 3
        && name.len() <= 200
        && !name.contains(['@', '/'])
        && !name.ends_with(" of")
        && !name.ends_with(" on")
        && !matches!(
            name.to_ascii_lowercase().as_str(),
            "unknown" | "none" | "anonymous"
        )
    {
        return Some(name.into());
    }
    None
}
