use super::safe;
use pdfx_paper::Glyph;

/// PDFium can coalesce consecutive blanks into one glyph, or generate a
/// logical space with no glyph for a TJ offset. Compare with the measured
/// space advance or ink height, not a fixed page-coordinate distance.
pub(super) fn column_gap(prev: &Glyph, next: &Glyph) -> bool {
    let gap = next.bbox[0] - prev.bbox[2];
    if prev.ch.is_whitespace() {
        gap > (prev.bbox[2] - prev.bbox[0]) * 0.7
    } else {
        gap > (next.bbox[3] - next.bbox[1]).max(prev.bbox[3] - prev.bbox[1])
    }
}

fn particle(s: &str) -> bool {
    matches!(
        s.to_lowercase().as_str(),
        "van"
            | "von"
            | "der"
            | "de"
            | "den"
            | "del"
            | "da"
            | "di"
            | "dos"
            | "du"
            | "la"
            | "le"
            | "al"
            | "bin"
            | "ten"
            | "ter"
    )
}

fn noise(s: &str) -> bool {
    const STOP: &[&str] = &[
        "anonymous",
        "anon",
        "unknown",
        "unspecified",
        "none",
        "unavailable",
        "null",
        "latex",
        "pdflatex",
        "tex",
        "microsoft",
        "word",
        "user",
        "admin",
        "administrator",
        "dell",
        "default",
        "untitled",
        "author",
        "authors",
        "abstract",
        "introduction",
        "references",
        "copyright",
        "preprint",
        "arxiv",
        "page",
        "figure",
        "supplementary",
        "proceedings",
        "paper",
        "journal",
        "conference",
        "ieee",
        "acm",
        "computer",
        "vision",
        "learning",
        "model",
        "models",
        "neural",
        "networks",
        "analysis",
        "study",
        "survey",
        "title",
        "the",
        "this",
        "we",
        "with",
        "for",
        "from",
        "using",
        "of",
        "on",
        "in",
        "and",
        "team",
        "group",
        "research",
        "university",
        "institute",
        "school",
        "department",
        "college",
        "academy",
        "faculty",
        "laboratory",
        "laboratories",
        "labs",
        "technologies",
        "technology",
        "science",
        "sciences",
        "center",
        "centre",
        "google",
        "meta",
        "nvidia",
        "adobe",
        "intelligence",
        "inc",
        "ltd",
    ];
    s.split(|c: char| !c.is_alphabetic())
        .any(|w| STOP.contains(&w.to_ascii_lowercase().as_str()))
        || ["大学", "研究所", "匿名", "未知", "学院", "实验室", "公司"]
            .iter()
            .any(|word| s.contains(word))
}

fn marker(c: char) -> bool {
    c.is_numeric() || "†*§°‡∗◦⁎⋆✉⁺♠♣♦♥".contains(c)
}

/// Only invert a comma pair when the left side is a single surname (possibly
/// with particles). Two complete names separated by a comma are a list.
pub fn first_author(input: &str) -> Option<String> {
    let mut line = input.lines().find(|s| !s.trim().is_empty())?.trim();
    if let Some((prefix, rest)) = line.split_once(':') {
        let prefix = prefix.to_ascii_lowercase();
        if [
            "team",
            "group",
            "consortium",
            "collaboration",
            "authors",
            "author",
        ]
        .iter()
        .any(|p| prefix.ends_with(p))
        {
            line = rest.trim()
        }
    }
    if !safe(line) || line.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    // Only end a column after a plausible complete name. Extra spacing
    // inside a name or after a surname particle is not a list delimiter.
    for (i, _) in line.match_indices(['\t', ' ']) {
        let (left, right) = line.split_at(i);
        if (right.starts_with('\t') || right.starts_with("  "))
            && left
                .split_whitespace()
                .filter(|w| !particle(w))
                .take(2)
                .count()
                == 2
            && !left.split_whitespace().next_back().is_some_and(particle)
            && right.split_whitespace().take(2).count() == 2
        {
            line = left.trim_end();
            break;
        }
    }
    // A group credit may precede the byline in the Info author list.
    let line = line
        .split([';', '；', '&'])
        .find(|part| {
            let lower = part.trim().to_ascii_lowercase();
            !matches!(lower.as_str(), "" | "anonymous" | "unknown" | "latex")
                && ![
                    " team",
                    " group",
                    " consortium",
                    " collaboration",
                    " intelligence",
                ]
                .iter()
                .any(|w| lower.ends_with(w))
        })?
        .trim();
    let mut names = line.split(['，', ',', '、']);
    let clean = |value: &str| {
        let mut words = vec![];
        for word in value.split_whitespace() {
            if word.eq_ignore_ascii_case("and")
                || word.contains('@')
                || word.starts_with('<')
                || matches!(
                    word,
                    "MD" | "PhD" | "DDS" | "Ph.D." | "et" | "a" | "b" | "c"
                )
            {
                break;
            }
            if !words.is_empty()
                && (noise(word) || word == "Lab" || (word.starts_with('(') && words.len() >= 2))
            {
                break;
            }
            let token = word.split(marker).next().unwrap_or("");
            if !token.is_empty() {
                words.push(token)
            }
            if token != word {
                break;
            }
        }
        words.join(" ")
    };
    let left = names.next()?;
    let lower = left.to_ascii_lowercase();
    let left = lower.find(" and ").map_or(left, |end| &left[..end]);
    let left = left
        .split_once(" (")
        .filter(|(name, _)| name.split_whitespace().count() >= 2)
        .map_or(left, |(name, _)| name);
    if noise(left) && !left.contains('@') {
        return None;
    }
    let mut name = clean(left);
    let count = name.split_whitespace().filter(|w| !particle(w)).count();
    if count == 1
        && let Some(next) = names.next()
    {
        let given = clean(next);
        if !given.is_empty()
            && !noise(&given)
            && given.split_whitespace().count() <= 2
            && !name.chars().any(|c| c >= '\u{3400}')
        {
            name = format!("{given} {name}")
        }
    }
    if name.is_empty()
        || name.len() > 512
        || noise(&name)
        || name.chars().filter(|c| c.is_alphabetic()).count() < 2
        || !name.chars().all(|c| {
            c.is_alphabetic()
                || matches!(
                    c,
                    ' ' | '\''
                        | '-'
                        | '.'
                        | '’'
                        | '‐'
                        | '‑'
                        | '·'
                        | '´'
                        | '¨'
                        | '('
                        | ')'
                        | '\u{0300}'..='\u{036f}'
                )
        })
    {
        return None;
    }
    let words = name
        .split_whitespace()
        .filter(|s| !particle(s))
        .collect::<Vec<_>>();
    if words.len() > 4
        || words.is_empty()
        || (words.len() == 1 && name.chars().all(|c| c.is_ascii_lowercase()))
    {
        return None;
    }
    Some(name)
}

pub(super) fn byline(line: &str) -> Option<String> {
    let author = first_author(line)?;
    let words = author
        .split_whitespace()
        .filter(|s| !particle(s))
        .collect::<Vec<_>>();
    if words.len() == 1
        && author
            .chars()
            .all(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
        && (2..=4).contains(&author.chars().count())
    {
        return Some(author);
    }
    if !(2..=4).contains(&words.len())
        || words.iter().any(|s| !s.starts_with(char::is_uppercase))
        || (words.len() == 4
            && words
                .iter()
                .all(|s| s.chars().count() >= 2 && !s.ends_with('.')))
        || author.contains(['(', ')'])
    {
        return None;
    }
    Some(author)
}
