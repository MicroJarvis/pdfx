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
    s.trim_matches(|c: char| !c.is_alphabetic())
        .to_lowercase()
        .replace(['ü', 'ú', 'ù'], "u")
        .replace(['é', 'è', 'ë'], "e")
        .replace(['á', 'ä', 'à'], "a")
        .replace(['ö', 'ó'], "o")
}

fn first_author(text: &str) -> Option<String> {
    let text = text.trim_start_matches(|c: char| c.is_ascii_digit() || "[].) ".contains(c));
    let end = year(text).map_or(text.len(), |(index, _)| index);
    let names = text[..end]
        .split([',', ';'])
        .next()
        .unwrap_or("")
        .split(" et al")
        .next()
        .unwrap_or("")
        .split(['&'])
        .next()
        .unwrap_or("")
        .split(" and ")
        .next()
        .unwrap_or("");
    names
        .split_whitespace()
        .rev()
        .find(|token| token.chars().any(char::is_alphabetic))
        .map(surname)
        .filter(|name| name.len() >= 2)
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
        let author = !numeric
            && s.starts_with(char::is_uppercase)
            && (s.contains(',') || s.contains("et al."))
            && year(s).is_some_and(|(i, _)| i < 200);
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
        let author = if before.is_empty() {
            let prefix = prefix.trim_end().trim_end_matches(['.', ',']);
            if let Some(author) = prefix.strip_suffix("et al") {
                author.split_whitespace().last()?
            } else if let Some((author, _)) = prefix.rsplit_once(" and ") {
                author.split_whitespace().last()?
            } else {
                prefix.split_whitespace().last()?
            }
        } else {
            before.split_whitespace().next()?
        };
        if before.is_empty() && author.is_empty() {
            return None;
        }
        if !author.starts_with(char::is_uppercase) || author.chars().count() < 2 {
            return None;
        }
        let name = surname(author);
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
    let start = lines
        .iter()
        .position(|l| {
            matches!(
                normalize(&l.text).as_str(),
                "references" | "bibliography" | "works cited" | "参考文献"
            )
        })
        .unwrap_or(lines.len());
    let body = &lines[..start];
    let mut refs = entries(lines.get(start + 1..).unwrap_or_default());
    let mut lookup = HashMap::<String, Vec<usize>>::new();
    let mut turns = HashMap::new();
    for l in &lines[start..] {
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
    #[test]
    fn boundary() {
        let ids = ["ref_1".into()];
        assert!(!confirmed(0.74999, &ids));
        assert!(confirmed(0.75, &ids));
        assert!(!confirmed(0.99, &[]));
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
