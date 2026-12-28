use super::PageText;

impl PageText {
    /// Reuse the index's reading order, dehyphenation and synthetic spaces.
    /// A rectangle can intersect disjoint runs. Never fill the gaps with unrelated ink.
    pub fn translation_excerpt(
        &self,
        bounds: [f64; 4],
        selection: Option<&str>,
    ) -> (String, String) {
        let [left, top, right, bottom] = bounds;
        let inside = |offset| {
            self.locate(offset).is_some_and(|(_, glyph)| {
                let [x, y, r, b] = glyph.bbox;
                (left..=right).contains(&((x + r) / 2.)) && (top..=bottom).contains(&((y + b) / 2.))
            })
        };
        let mut first = None;
        let mut last = 0;
        let mut text = String::new();
        if let Some(selected) = selection {
            // The same word can occur many times on one page.
            let mut matches = self.text.match_indices(selected).peekable();
            for (offset, (byte, _)) in self.text.char_indices().enumerate() {
                if matches.peek().is_some_and(|(at, _)| *at == byte) {
                    matches.next();
                    if inside(offset) {
                        first = Some(byte);
                        last = byte + selected.len();
                        break;
                    }
                }
            }
            text.push_str(selected);
        } else {
            for (offset, (byte, c)) in self.text.char_indices().enumerate() {
                if !inside(offset) {
                    continue;
                }
                if first.is_some() {
                    let gap = &self.text[last..byte];
                    if gap.chars().all(char::is_whitespace) {
                        text.push_str(gap);
                    } else {
                        text.push('\n');
                    }
                }
                first.get_or_insert(byte);
                last = byte + c.len_utf8();
                text.push(c);
            }
        }
        let text = text.trim().to_owned();
        let context = first
            .map(|start| sentences(&self.text, start, last))
            .filter(|s| !text.is_empty() && s.len() <= 4096 && *s != text)
            .unwrap_or_default();
        (text, context.to_owned())
    }
}

pub(super) fn sentences(page: &str, first: usize, last: usize) -> &str {
    let mut start = 0;
    for (byte, c) in page.char_indices() {
        let end = byte + c.len_utf8();
        if c == '.' {
            if page[end..].starts_with(|ch: char| !ch.is_whitespace() && !"\")]”".contains(ch)) {
                continue;
            }
            // Leading parentheses and quotes are not part of an abbreviation.
            // A lone capital can be a sentence-final variable ("compute A.").
            let word = page[..byte]
                .rsplit(|ch: char| !ch.is_ascii_alphabetic() && ch != '.')
                .next()
                .unwrap_or("");
            if [
                "Fig", "Figs", "Eq", "Eqs", "Ref", "Sec", "Dr", "Prof", "e.g", "i.e", "al", "vs",
            ]
            .iter()
            .any(|a| word.eq_ignore_ascii_case(a))
            {
                continue;
            }
        } else if !"!?。！？".contains(c) {
            continue;
        }
        let boundary = page.len()
            - page[end..]
                .trim_start_matches(['"', ')', ']', '”', '’'])
                .len();
        if boundary <= first {
            start = boundary;
        } else if boundary >= last {
            return page[start..boundary].trim();
        }
    }
    page[start..].trim()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bracketed_references_and_final_variables() {
        for (page, selection, expected) in [
            (
                "The result (Fig. 1) shows growth. Next.",
                "growth",
                "The result (Fig. 1) shows growth.",
            ),
            (
                "Prior. By [Eq. (3)] we obtain X. Next.",
                "obtain",
                "By [Eq. (3)] we obtain X.",
            ),
            ("We compute A. Next result.", "Next", "Next result."),
            ("We estimate I. Then repeat.", "I", "We estimate I."),
        ] {
            let start = page.find(selection).unwrap();
            assert_eq!(sentences(page, start, start + selection.len()), expected);
        }
    }

    #[test]
    fn whole_sentences_across_lines_and_unicode_boundaries() {
        let page = "前文。As shown in Fig. 1, Smith et al. found\n3.14 units. Next result! 后文。";
        let start = page.find("found").unwrap();
        assert_eq!(
            sentences(page, start, start + 2),
            "As shown in Fig. 1, Smith et al. found\n3.14 units."
        );
        assert_eq!(
            sentences(page, start, page.find("result").unwrap() + 1),
            "As shown in Fig. 1, Smith et al. found\n3.14 units. Next result!"
        );
    }
}
