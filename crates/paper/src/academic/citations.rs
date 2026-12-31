use super::*;
use std::collections::HashMap;

fn year(s: &str) -> Option<(usize, &str)> {
    s.char_indices().find_map(|(i, c)| {
        if !matches!(c, '1' | '2') || s[..i].ends_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        let y = s.get(i..i + 4)?;
        if !(1800..=2099).contains(&y.parse::<u16>().ok()?)
            || s[i + 4..].starts_with(|c: char| c.is_ascii_digit())
        {
            return None;
        }
        let suffix = usize::from(s[i + 4..].starts_with(|c: char| c.is_ascii_lowercase()));
        Some((i, &s[i..i + 4 + suffix]))
    })
}
fn surname(s: &str) -> String {
    s.split_whitespace()
        .map(|part| part.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’'))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .replace('’', "'")
        .replace(['ü', 'ú', 'ù'], "u")
        .replace(['é', 'è', 'ë'], "e")
        .replace(['á', 'ä', 'à'], "a")
        .replace(['ö', 'ó'], "o")
}

const SURNAME_PARTICLES: &[&str] = &[
    "van", "der", "den", "von", "de", "la", "del", "della", "di", "du", "le", "da", "dos", "das",
    "ter", "ten",
];

fn token(s: &str) -> &str {
    s.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’' && c != '-')
}

fn is_initial(s: &str) -> bool {
    let s = token(s).trim_end_matches('.');
    s.chars().filter(|c| c.is_alphabetic()).count() == 1
}

fn is_particle(s: &str) -> bool {
    SURNAME_PARTICLES.contains(&surname(token(s)).as_str())
}

fn is_capitalized_word(s: &str) -> bool {
    let s = token(s);
    s.chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(char::is_uppercase)
        && s.chars().filter(|c| c.is_alphabetic()).count() > 1
}

fn surname_from_segment(segment: &str) -> Option<String> {
    let words = segment
        .split_whitespace()
        .map(token)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>();
    let core = words
        .iter()
        .rposition(|word| !is_initial(word) && !is_particle(word) && is_capitalized_word(word))?;
    let mut start = core;
    while start > 0 && is_particle(words[start - 1]) {
        start -= 1;
    }
    Some(surname(&words[start..=core].join(" "))).filter(|name| !name.is_empty())
}

fn first_author_segment(s: &str) -> &str {
    let mut end = s.len();
    for delimiter in [",", ";", " &", "&", " and ", " et al"] {
        if let Some(index) = s.find(delimiter) {
            end = end.min(index);
        }
    }
    &s[..end]
}

fn simple_author_phrase(s: &str) -> bool {
    let words = s
        .split_whitespace()
        .map(token)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>();
    words
        .iter()
        .filter(|word| !is_initial(word) && !is_particle(word))
        .count()
        == 1
        && words
            .iter()
            .all(|word| is_initial(word) || is_particle(word) || is_capitalized_word(word))
}

fn narrative_author(prefix: &str) -> Option<String> {
    let prefix = prefix.trim_end();
    let candidate = prefix
        .rsplit_once(" by ")
        .or_else(|| prefix.rsplit_once(" By "))
        .or_else(|| prefix.rsplit_once(" according to "))
        .map_or(prefix, |(_, suffix)| suffix);
    let segment = first_author_segment(candidate).trim();
    (simple_author_phrase(segment) || segment.ends_with("et al.") || segment.ends_with("et al"))
        .then(|| surname_from_segment(segment))
        .flatten()
}

fn first_author(text: &str) -> Option<String> {
    let text = text.trim_start_matches(|c: char| c.is_ascii_digit() || "[].) ".contains(c));
    let end = year(text).map_or(text.len(), |(index, _)| index);
    let author = first_author_segment(&text[..end]);
    // An initial ends in a period too. Only stop after the surname,
    // before the following title can contribute a capitalized word.
    for (i, _) in author.match_indices(". ") {
        let segment = &author[..i];
        // A bibliography can include full given names, unlike a narrative
        // citation. Require a surname at the boundary, not just initials.
        if segment.split_whitespace().next_back().is_some_and(|word| {
            is_capitalized_word(word)
                && !word
                    .split(['.', '-'])
                    .filter(|part| !part.is_empty())
                    .all(is_initial)
        }) && segment
            .split_whitespace()
            .all(|word| is_initial(word) || is_particle(word) || is_capitalized_word(word))
        {
            return surname_from_segment(segment);
        }
    }
    surname_from_segment(author)
}
fn numeric_label(s: &str) -> Option<&str> {
    let t = s.trim_start_matches('[');
    let len = t.bytes().take_while(u8::is_ascii_digit).count();
    if len == 0 || len > 4 {
        return None;
    }
    let end = &t[len..];
    if if s.starts_with('[') {
        end.starts_with(']')
    } else {
        end.starts_with(['.', ')', ' ']) && len <= 3
    } {
        Some(&t[..len])
    } else {
        None
    }
}
fn entries(lines: &[LineInfo]) -> Vec<ReferenceEntry> {
    let mut refs: Vec<ReferenceEntry> = vec![];
    let mut counts = HashMap::<String, usize>::new();
    let numeric = lines
        .iter()
        .take(5)
        .any(|l| numeric_label(&l.text).is_some());
    for l in lines {
        let s = &l.text;
        if matches!(
            normalize(s).as_str(),
            "appendix" | "supplementary material" | "a. proofs"
        ) || s.starts_with("Appendix ")
        {
            break;
        }
        let label = numeric_label(s);
        let starts_with_particle = s.split_whitespace().next().is_some_and(is_particle);
        let mut words = s.split_whitespace();
        let starts_with_initial_particle = words.next().is_some_and(|initial| {
            words
                .next()
                .is_some_and(|particle| is_initial(initial) && is_particle(particle))
        });
        let author = !numeric
            && (s.starts_with(char::is_uppercase) || starts_with_particle)
            && (s.contains(',') || s.contains("et al.") || starts_with_initial_particle)
            && year(s).is_some_and(|(i, _)| i < 200)
            && first_author(s).is_some();
        if label.is_some() || author {
            if refs.len() >= MAX_REFERENCES {
                break;
            }
            let label = label
                .map(str::to_owned)
                .unwrap_or_else(|| format!("ay{}", refs.len() + 1));
            let count = counts.entry(label.clone()).or_default();
            *count += 1;
            let id = if *count == 1 {
                format!("ref_{label}")
            } else {
                format!("ref_{label}_{}", *count)
            };
            refs.push(ReferenceEntry {
                id,
                label,
                text: s.clone(),
                page_index: l.page_index,
                bbox: l.bbox,
                authors: vec![],
                year: None,
                mentions: vec![],
                confidence: 0.96,
            });
        } else if let Some(r) = refs.last_mut()
            && r.text.len() + s.len() < 8192
        {
            r.text.push(' ');
            r.text.push_str(s);
        }
    }
    for r in &mut refs {
        r.year = year(&r.text).and_then(|(_, y)| y[..4].parse().ok());
        if let Some(name) = first_author(&r.text) {
            r.authors.push(name)
        }
        if !r.label.starts_with("ay") && counts[&r.label] > 1 {
            r.confidence = 0.6;
        }
    }
    refs
}

fn heading_title(text: &str) -> String {
    let mut words = text.split_whitespace();
    let Some(first) = words.next() else {
        return String::new();
    };
    let marker = first.trim_end_matches(['.', ')']);
    let numbered = !marker.is_empty()
        && (marker.chars().all(|c| c.is_ascii_digit())
            || marker
                .chars()
                .all(|c| "ivx".contains(c.to_ascii_lowercase()))
            || marker == "a");
    if numbered {
        words.collect::<Vec<_>>().join(" ")
    } else {
        text.to_owned()
    }
}

fn reference_heading(line: &LineInfo, em: f64) -> bool {
    let Some((_, title)) = super::heading(line, em) else {
        return false;
    };
    matches!(
        normalize(&heading_title(&title)).as_str(),
        "references" | "bibliography" | "works cited" | "literature cited" | "参考文献"
    )
}

fn appendix_heading(line: &LineInfo, em: f64) -> bool {
    let Some((_, title)) = super::heading(line, em) else {
        return false;
    };
    let normalized = normalize(&heading_title(&title));
    normalized == "appendix"
        || normalized.starts_with("appendix ")
        || normalized == "supplementary"
        || normalized.starts_with("supplementary ")
        || normalized == "supporting information"
        || normalized.starts_with("supporting information ")
        || (title
            .trim_start()
            .strip_prefix('A')
            .is_some_and(|rest| rest.starts_with(['.', ' ']))
            && title.split_whitespace().count() >= 2)
}

fn large_top_level_heading(line: &LineInfo, em: f64) -> bool {
    let Some((level, _)) = super::heading(line, em) else {
        return false;
    };
    level == 1 && (line.bold || line.em >= em * 1.18)
}

fn reference_item_signal(line: &LineInfo) -> bool {
    numeric_label(&line.text).is_some()
        || (year(&line.text).is_some() && (line.text.contains(',') || line.text.contains('.')))
}

/// Locate the complete reference span in reading order. The returned range
/// includes the section heading and all entries, while the first appendix or
/// independent top-level section after it is left translatable.
pub(super) fn reference_span(lines: &[LineInfo], em: f64) -> Option<std::ops::Range<usize>> {
    let start = lines.iter().position(|line| reference_heading(line, em))?;
    let end = lines
        .iter()
        .enumerate()
        .skip(start + 1)
        .find_map(|(index, line)| {
            if appendix_heading(line, em) {
                return Some(index);
            }
            if large_top_level_heading(line, em)
                && lines
                    .get(index + 1)
                    .is_some_and(|next| !reference_item_signal(next))
            {
                return Some(index);
            }
            None
        })
        .unwrap_or(lines.len());
    (end > start + 1).then_some(start..end)
}
fn labels(s: &str) -> Option<Vec<String>> {
    let mut result = vec![];
    for part in s.split(',') {
        let (lo, hi) = part
            .split_once(['-', '–', '—', '−'])
            .unwrap_or((part, part));
        let lo = lo.trim().parse::<u16>().ok()?;
        let hi = hi.trim().parse::<u16>().ok()?;
        if lo > hi || hi - lo > 64 || result.len() + usize::from(hi - lo) >= 128 {
            return None;
        }
        result.extend((lo..=hi).map(|n| n.to_string()));
    }
    Some(result)
}
fn author_keys(prefix: &str, inside: &str) -> Option<Vec<String>> {
    let mut keys = vec![];
    for part in inside.split(';') {
        let (i, y) = year(part)?;
        let before = part[..i].trim_matches([' ', ',']);
        let name = if before.is_empty() {
            narrative_author(prefix.trim_end().trim_end_matches(['.', ',']))?
        } else {
            surname_from_segment(first_author_segment(before.trim()))?
        };
        keys.push(format!("{name}:{y}"));
        for next in part[i + y.len()..].split(',').skip(1).map(str::trim) {
            if next.len() == 1 && next.starts_with(|c: char| c.is_ascii_lowercase()) {
                keys.push(format!("{name}:{}{next}", &y[..4]));
            } else if let Some((0, next)) = year(next) {
                keys.push(format!("{name}:{next}"));
            } else {
                return None;
            }
        }
    }
    Some(keys)
}

// A page-only destination or two equally plausible lines provide no precise edge.
fn nearest(t: Target, refs: &[ReferenceEntry], turn: u8) -> Option<usize> {
    let [x, y] = t.point?;
    let [x, y, ..] = local([x, y, x, y], turn);
    let mut candidates = refs
        .iter()
        .enumerate()
        .filter(|(_, r)| r.page_index == t.page)
        .filter_map(|(i, r)| {
            let [left, top, right, bottom] = local(r.bbox, turn);
            let h = bottom - top;
            let d = (top - y).abs();
            (d <= 1.5 * h && (!t.has_x || (left - 0.045..=right + 0.01).contains(&x)))
                .then_some((i, d, h))
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|a, b| a.1.total_cmp(&b.1));
    let &(i, d, h) = candidates.first()?;
    candidates
        .get(1)
        .is_none_or(|next| next.1 - d > h * 0.25)
        .then_some(i)
}
struct Marker {
    text: String,
    bbox: Bounds,
    keys: Vec<String>,
    method: &'static str,
}
fn markers(line: &LineInfo) -> Vec<Marker> {
    let mut out = vec![];
    for (open, close) in [('[', ']'), ('(', ')')] {
        let mut s = line.text.as_str();
        while let Some((_, rest)) = s.split_once(open) {
            let Some((inner, after)) = rest.split_once(close) else {
                break;
            };
            let start = line.text.len() - rest.len() - 1;
            s = after;
            if inner.len() > 256 {
                continue;
            }
            let (method, keys) = if open == '['
                && inner.chars().any(|c| c.is_ascii_digit())
                && inner
                    .chars()
                    .all(|c| c.is_ascii_digit() || " ,–—−-".contains(c))
            {
                ("numeric-rule", labels(inner).unwrap_or_default())
            } else if let Some(keys) = author_keys(&line.text[..start], inner) {
                ("author-year-rule", keys)
            } else {
                continue;
            };
            out.push(Marker {
                text: format!("{open}{inner}{close}"),
                bbox: line.span(start, start + inner.len() + 2),
                keys,
                method,
            });
        }
    }
    out
}
fn raised(l: &LineInfo, lines: &[LineInfo], em: f64) -> bool {
    if l.em >= 0.78 * em || l.math || l.art || l.text.len() > 32 || labels(&l.text).is_none() {
        return false;
    }
    let [x, ..] = l.local();
    lines.iter().any(|b| {
        let gap = x - b.local()[2];
        let prev = b
            .text
            .trim_end_matches(['.', ','])
            .split_whitespace()
            .last()
            .unwrap_or("");
        b.page_index == l.page_index
            && b.turn == l.turn
            && !b.math
            && b.em > l.em / 0.78
            && (-0.003..0.01).contains(&gap)
            && (0.15 * em..0.85 * em).contains(&(b.baseline - l.baseline))
            && prev.chars().rev().take_while(|c| c.is_alphabetic()).count() > 1
    })
}
fn confirmed(confidence: f32, ids: &[String]) -> bool {
    confidence >= CONFIRMED && !ids.is_empty()
}
pub(super) fn bind<'a>(
    lines: &'a [LineInfo],
    features: &BTreeMap<u32, Features>,
    em: f64,
) -> (Vec<ReferenceEntry>, Vec<CitationMention>, &'a [LineInfo]) {
    let span = reference_span(lines, em);
    let start = span.as_ref().map_or(lines.len(), |span| span.start);
    let body = &lines[..start];
    let mut refs = span
        .as_ref()
        .map_or_else(Vec::new, |span| entries(&lines[span.start + 1..span.end]));
    let mut lookup = HashMap::<String, Vec<usize>>::new();
    let mut turns = HashMap::new();
    for l in span
        .as_ref()
        .map_or(&[] as &[LineInfo], |span| &lines[span.start..span.end])
    {
        turns.entry(l.page_index).or_insert(l.turn);
    }
    for (i, r) in refs.iter().enumerate() {
        lookup.entry(r.label.clone()).or_default().push(i);
        if let (Some(name), Some((_, y))) = (r.authors.first(), year(&r.text)) {
            lookup.entry(format!("{name}:{y}")).or_default().push(i);
            if y.len() > 4 {
                lookup
                    .entry(format!("{name}:{}", &y[..4]))
                    .or_default()
                    .push(i);
            }
        }
    }
    let mut mentions = vec![];
    for (offset, l) in body.iter().enumerate() {
        let links = &features[&l.page_index].links;
        let mut found = markers(l);
        if raised(
            l,
            &body[offset.saturating_sub(48)..(offset + 49).min(body.len())],
            em,
        ) {
            found.push(Marker {
                text: l.text.clone(),
                bbox: l.bbox,
                keys: labels(&l.text).unwrap_or_default(),
                method: "superscript",
            });
        }
        for m in found {
            if mentions.len() >= MAX_MENTIONS {
                break;
            }
            let mut direct = vec![];
            for link in links.iter().filter(|link| overlap(link.bbox, m.bbox)) {
                if let Some(&turn) = turns.get(&link.target.page)
                    && let Some(i) = nearest(link.target, &refs, turn)
                    && !direct.contains(&i)
                {
                    direct.push(i);
                }
            }
            let mut matched = vec![];
            for key in &m.keys {
                let candidates = lookup.get(key).map(Vec::as_slice).unwrap_or(&[]);
                let exact = candidates
                    .iter()
                    .filter(|i| direct.contains(i))
                    .copied()
                    .collect::<Vec<_>>();
                if let [i] = if exact.is_empty() { candidates } else { &exact } {
                    matched.push(*i);
                }
            }
            let complete = !m.keys.is_empty()
                && matched.len() == m.keys.len()
                && direct.iter().all(|i| matched.contains(i));
            let direct_complete = !direct.is_empty()
                && (direct.len() == m.keys.len() || (m.keys.len() == 1 && direct.len() == 1));
            let confirmed_ids = if direct_complete { &direct } else { &matched };
            let confidence = if !complete && !direct_complete {
                0.55
            } else if !direct.is_empty() {
                0.99
            } else {
                0.86
            };
            let id = format!("mention-{}", mentions.len() + 1);
            let mut ids = vec![];
            if complete || direct_complete {
                for &i in confirmed_ids {
                    if !ids.contains(&refs[i].id) {
                        ids.push(refs[i].id.clone());
                        refs[i].mentions.push(id.clone());
                    }
                }
            }
            mentions.push(CitationMention {
                id,
                page_index: l.page_index,
                text: m.text,
                bbox: m.bbox,
                confirmed: confirmed(confidence, &ids),
                reference_ids: ids,
                confidence,
                method: if !direct.is_empty() {
                    "pdf-link-goto"
                } else {
                    m.method
                }
                .into(),
            });
        }
    }
    (refs, mentions, body)
}
#[cfg(test)]
mod tests {
    use super::*;

    fn line(page_index: u32, ordinal: usize, text: &str, top: f64) -> LineInfo {
        let width = 0.8 / text.chars().count().max(1) as f64;
        LineInfo {
            page_index,
            ordinal,
            text: text.into(),
            bbox: [0.1, top, 0.9, top + 0.02],
            em: 0.01,
            turn: 0,
            bold: false,
            math: false,
            baseline: top + 0.01,
            art: false,
            ink: text
                .chars()
                .enumerate()
                .map(|(i, _)| {
                    let left = 0.1 + width * i as f64;
                    (i, [left, top, left + width, top + 0.02])
                })
                .collect(),
        }
    }
    #[test]
    fn continued_table_has_a_distinct_target_without_an_ambiguous_jump() {
        let mut entities = Vec::new();
        for page in 0..2 {
            let rows = [line(page, 0, "Table 1. Counts.", 0.2)];
            super::super::entities::detect(&rows, &Features::default(), &mut entities);
        }
        assert_eq!(entities.len(), 2);
        assert_ne!(entities[0].id, entities[1].id);
        super::super::entities::bind(&mut entities, &[line(3, 0, "Table 1 shows counts.", 0.3)]);
        assert!(entities.iter().all(|e| e.mentions.is_empty()));
    }

    #[test]
    fn boundary() {
        let ids = ["ref_1".into()];
        assert!(!confirmed(0.74999, &ids));
        assert!(confirmed(0.75, &ids));
        assert!(!confirmed(0.99, &[]));
    }

    #[test]
    fn reference_span_accepts_numbered_and_literature_cited_titles() {
        let numbered = vec![
            line(0, 0, "The results appear in the References section.", 0.1),
            line(2, 0, "6. References", 0.1),
            line(2, 1, "[1] Ada Lovelace. Analytical engines. 1843.", 0.2),
            line(3, 0, "[2] Grace Hopper. Compilers. 1952.", 0.2),
            line(4, 0, "A. Implementation Details", 0.1),
            line(4, 1, "The appendix restores translation.", 0.2),
        ];
        assert_eq!(reference_span(&numbered, 0.01), Some(1..4));

        let literature = vec![
            line(0, 0, "Literature Cited", 0.1),
            line(0, 1, "Smith, A. A study. 2020.", 0.2),
            line(1, 0, "Supplementary Material", 0.1),
            line(1, 1, "Additional translated prose.", 0.2),
        ];
        assert_eq!(reference_span(&literature, 0.01), Some(0..2));
    }

    #[test]
    fn reference_span_keeps_cross_page_entries_and_stops_at_top_level_resume() {
        let lines = vec![
            line(1, 0, "REFERENCES", 0.1),
            line(1, 1, "[1] Ada Lovelace. Analytical engines. 1843.", 0.2),
            line(2, 0, "continuation of the first reference.", 0.2),
            line(2, 1, "[2] Grace Hopper. Compilers. 1952.", 0.3),
            line(3, 0, "SUPPORTING INFORMATION", 0.1),
            line(3, 1, "The translated supplement begins here.", 0.2),
        ];
        assert_eq!(reference_span(&lines, 0.01), Some(0..4));
    }

    #[test]
    fn ordinary_references_sentence_does_not_start_a_span() {
        let lines = vec![
            line(
                0,
                0,
                "We compare the method in the references section.",
                0.1,
            ),
            line(0, 1, "Conclusion", 0.2),
            line(0, 2, "The conclusion remains translatable.", 0.3),
        ];
        assert_eq!(reference_span(&lines, 0.01), None);
    }
    #[test]
    fn grammar() {
        assert_eq!(labels("1–3, 5").unwrap(), ["1", "2", "3", "5"]);
        assert!(labels("1, 4-2").is_none());
        assert_eq!(
            author_keys("He et al. ", "2016a, b").unwrap(),
            ["he:2016a", "he:2016b"]
        );
        assert_eq!(
            author_keys("", "Müller et al., 2017; He, 2016").unwrap(),
            ["muller:2017", "he:2016"]
        );
        assert_eq!(author_keys("Cho et al. ", "2014").unwrap(), ["cho:2014"]);
        assert_eq!(
            author_keys(
                "Neural machine translation was proposed by Kalchbrenner and Blunsom ",
                "2013"
            )
            .unwrap(),
            ["kalchbrenner:2013"]
        );
        assert!(author_keys("the result ", "2013").is_none());
        assert_eq!(
            first_author("Hermann and Blunsom, 2014"),
            Some("hermann".into())
        );
    }

    #[test]
    fn reference_title_does_not_replace_surname() {
        assert_eq!(
            first_author("[1] A. Stone. Notes on vision. 2015.").as_deref(),
            Some("stone")
        );
        assert_eq!(
            first_author("[2] J. P. de Vries. Studies. 2020.").as_deref(),
            Some("de vries")
        );
    }

    #[test]
    fn bibliography_names_stop_before_titles_and_bind_only_the_right_year_and_author() {
        for (author, expected) in [
            ("Alice Stone", "stone"),
            ("Alice M. Stone", "stone"),
            ("Alice van der Maaten", "van der maaten"),
            ("Alice Stone and Bob Bell", "stone"),
            ("Alice Stone, Ben Hall & Dan Brown", "stone"),
            ("Stone, A.", "stone"),
            ("van der Maaten, L.", "van der maaten"),
            ("J. P. de Vries", "de vries"),
            ("J.P. Stone", "stone"),
            ("J.-P. Stone", "stone"),
        ] {
            let entry = format!(
                "[1] {}. Fresh Perspectives. 2015.",
                author.trim_end_matches('.')
            );
            assert_eq!(first_author(&entry).as_deref(), Some(expected), "{entry}");
        }
        let lines = [
            line(0, 0, "(Stone, 2015)", 0.1),
            line(0, 1, "(Notes, 2015)", 0.2),
            line(0, 2, "(Stone, 2016)", 0.3),
            line(1, 0, "References", 0.1),
            line(1, 1, "[1] Alice", 0.2),
            line(1, 2, "Stone. Notes on shapes.", 0.3),
            line(1, 3, "2015.", 0.4),
        ];
        let (refs, mentions, _) = bind(&lines, &BTreeMap::from([(0, Features::default())]), 0.01);
        assert_eq!(refs.len(), 1);
        assert_eq!(refs[0].authors, ["stone"]);
        assert_eq!(refs[0].year, Some(2015));
        assert_eq!(mentions.len(), 3);
        assert!(mentions[0].confirmed);
        assert_eq!(mentions[0].reference_ids, [refs[0].id.clone()]);
        assert_eq!(refs[0].mentions, [mentions[0].id.clone()]);
        assert!(
            mentions[1..]
                .iter()
                .all(|m| !m.confirmed && m.reference_ids.is_empty())
        );
    }

    #[test]
    fn compound_surname_author_year_regression() {
        assert_eq!(
            author_keys("", "van der Maaten & Hinton, 2008").unwrap(),
            ["van der maaten:2008"]
        );
        assert_eq!(
            author_keys("van der Maaten et al. ", "2013").unwrap(),
            ["van der maaten:2013"]
        );
        assert_eq!(
            author_keys("", "de la Torre, 2012").unwrap(),
            ["de la torre:2012"]
        );
        assert_eq!(
            first_author("van der Maaten, L. ... 2013"),
            Some("van der maaten".into())
        );
        assert_eq!(
            first_author("L. van der Maaten ... 2013"),
            Some("van der maaten".into())
        );
        assert_eq!(
            first_author("P. van Rossum, 1995"),
            Some("van rossum".into())
        );
        assert_eq!(
            first_author("de la Torre, 2012"),
            Some("de la torre".into())
        );
        assert_eq!(
            first_author("O’Neill, S. and Sanchez-Matas, J., 2020"),
            Some("o'neill".into())
        );
        assert_eq!(
            author_keys("", "O'Neill & Sanchez-Matas, 2020").unwrap(),
            ["o'neill:2020"]
        );
        assert_eq!(
            author_keys("", "O’Neill & Sanchez-Matas, 2020").unwrap(),
            ["o'neill:2020"]
        );
        for author in [
            "van Neumann",
            "van der Neumann",
            "van den Neumann",
            "von Neumann",
            "de Neumann",
            "de la Torre",
            "del Toro",
            "della Torre",
            "di Marco",
            "du Pont",
            "la Torre",
            "le Blanc",
            "da Silva",
            "dos Santos",
            "das Neves",
            "ter Braak",
            "ten Cate",
        ] {
            let expected = format!("{}:2020", surname(author));
            assert_eq!(
                author_keys("", &format!("{author}, 2020")).unwrap(),
                [expected]
            );
        }
        assert!(author_keys("J. ", "2013").is_none());
    }

    #[test]
    fn compound_surname_mentions_bind_and_reverse_link_without_pdf_links() {
        let lines = vec![
            line(0, 0, "(van der Maaten & Hinton, 2008)", 0.1),
            line(0, 1, "van der Maaten et al. (2013)", 0.2),
            line(0, 2, "(de la Torre, 2012)", 0.3),
            line(1, 0, "References", 0.1),
            line(
                1,
                1,
                "van der Maaten, L. and Hinton, G. (2008). Learning.",
                0.2,
            ),
            line(1, 2, "L. van der Maaten and H. Zhang (2013). Scaling.", 0.3),
            line(1, 3, "de la Torre, J. (2012). Faces.", 0.4),
        ];
        let mut features = BTreeMap::new();
        features.insert(0, Features::default());
        features.insert(1, Features::default());
        let (refs, mentions, _) = bind(&lines, &features, 0.01);

        assert_eq!(
            refs.iter()
                .map(|reference| reference.authors[0].as_str())
                .collect::<Vec<_>>(),
            ["van der maaten", "van der maaten", "de la torre"]
        );
        assert_eq!(mentions.len(), 3);
        assert!(mentions.iter().all(|mention| mention.confirmed));
        assert!(mentions.iter().all(|mention| mention.confidence >= 0.86));
        assert_eq!(refs[0].mentions, ["mention-1"]);
        assert_eq!(refs[1].mentions, ["mention-2"]);
        assert_eq!(refs[2].mentions, ["mention-3"]);
        assert_eq!(mentions[0].reference_ids, [refs[0].id.clone()]);
        assert_eq!(mentions[1].reference_ids, [refs[1].id.clone()]);
        assert_eq!(mentions[2].reference_ids, [refs[2].id.clone()]);
    }

    #[test]
    fn same_year_same_final_word_does_not_cross_bind_and_duplicate_is_low_confidence() {
        let lines = vec![
            line(0, 0, "(van Rossum, 2013)", 0.1),
            line(0, 1, "(Maaten, 2013)", 0.2),
            line(0, 2, "(van Rossum, 2014)", 0.3),
            line(1, 0, "References", 0.1),
            line(1, 1, "van Rossum, G. (2013). Python.", 0.2),
            line(1, 2, "Maaten, L. (2013). Other.", 0.3),
            line(1, 3, "van Rossum, G. (2013). Duplicate.", 0.4),
            line(1, 4, "van Rossum, G. (2014). Later.", 0.5),
        ];
        let mut features = BTreeMap::new();
        features.insert(0, Features::default());
        features.insert(1, Features::default());
        let (refs, mentions, _) = bind(&lines, &features, 0.01);

        assert_eq!(refs[0].authors, ["van rossum"]);
        assert_eq!(refs[1].authors, ["maaten"]);
        assert_eq!(refs[2].authors, ["van rossum"]);
        assert_eq!(refs[3].authors, ["van rossum"]);
        assert!(!mentions[0].confirmed);
        assert!(mentions[0].reference_ids.is_empty());
        assert_eq!(mentions[0].confidence, 0.55);
        assert!(mentions[1].confirmed);
        assert_eq!(mentions[1].reference_ids, [refs[1].id.clone()]);
        assert_eq!(mentions[1].confidence, 0.86);
        assert!(mentions[2].confirmed);
        assert_eq!(mentions[2].reference_ids, [refs[3].id.clone()]);
        assert!(refs[0].mentions.is_empty());
        assert!(refs[2].mentions.is_empty());
        assert_eq!(refs[1].mentions, ["mention-2"]);
        assert_eq!(refs[3].mentions, ["mention-3"]);
    }

    #[test]
    fn unique_goto_overrides_narrative_author_year_parse() {
        let body = LineInfo {
            page_index: 0,
            ordinal: 0,
            text: "Kalchbrenner and Blunsom (2013)".into(),
            bbox: [0.1, 0.1, 0.8, 0.12],
            em: 0.01,
            turn: 0,
            bold: false,
            math: false,
            baseline: 0.11,
            art: false,
            ink: (0..34)
                .map(|i| {
                    (
                        i,
                        [
                            0.1 + i as f64 * 0.02,
                            0.1,
                            0.1 + (i + 1) as f64 * 0.02,
                            0.12,
                        ],
                    )
                })
                .collect(),
        };
        let references = LineInfo {
            page_index: 1,
            ordinal: 0,
            text:
                "Kalchbrenner, N. and Blunsom, P. (2013). Recurrent continuous translation models."
                    .into(),
            bbox: [0.1, 0.5, 0.9, 0.52],
            em: 0.01,
            turn: 0,
            bold: false,
            math: false,
            baseline: 0.51,
            art: false,
            ink: vec![(0, [0.1, 0.5, 0.9, 0.52])],
        };
        let heading = LineInfo {
            page_index: 1,
            ordinal: 0,
            text: "References".into(),
            bbox: [0.1, 0.4, 0.2, 0.42],
            em: 0.01,
            turn: 0,
            bold: true,
            math: false,
            baseline: 0.41,
            art: false,
            ink: vec![(0, [0.1, 0.4, 0.2, 0.42])],
        };
        let links = vec![Link {
            bbox: [0.6, 0.1, 0.8, 0.12],
            target: Target {
                page: 1,
                point: Some([0.5, 0.51]),
                has_x: true,
            },
        }];
        let mut features = BTreeMap::new();
        features.insert(
            0,
            Features {
                links,
                ..Features::default()
            },
        );
        features.insert(1, Features::default());
        let (refs, mentions, _) = bind(&[body, heading, references], &features, 0.01);
        assert_eq!(refs[0].mentions, ["mention-1"]);
        assert_eq!(mentions[0].reference_ids, [refs[0].id.clone()]);
        assert_eq!(mentions[0].confidence, 0.99);
        assert!(mentions[0].confirmed);
    }
}
