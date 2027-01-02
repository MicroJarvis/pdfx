//! Protect academic notation before it crosses the model boundary.
//! Tokens are consumed in order exactly once, even across SSE frame boundaries.
#[derive(Default)]
pub(super) struct Shield {
    pub masked: String,
    values: Vec<String>,
}

impl Shield {
    pub fn new(source: &str, prefix: &str) -> Self {
        let mut result = Self::default();
        let mut rest = source;
        while let Some(c) = rest.chars().next() {
            let preceding = &source[..source.len() - rest.len()];
            let previous = preceding.chars().next_back();
            let boundary = previous.is_none_or(|ch| !ch.is_ascii_alphanumeric());
            let inline_tag = inline_tag(rest);
            let protected = inline_tag
                .or_else(|| formula(rest))
                .or_else(|| latex_command(rest))
                .or_else(|| reference(rest, boundary))
                .or_else(|| expression(rest, boundary, preceding))
                .or_else(|| "⟦⟧".contains(c).then_some(c.len_utf8()));
            let length = if let Some(n) = protected {
                if inline_tag.is_some() {
                    // The source formatter emits live b/i tags. Copy each
                    // complete tag as one unit so the atom scanner cannot
                    // consume the tag name as a mathematical variable.
                    result.masked.push_str(&rest[..n]);
                } else {
                    result
                        .masked
                        .push_str(&format!("⟦{prefix}{}⟧", result.values.len()));
                    result.values.push(rest[..n].to_owned());
                }
                n
            } else {
                result.masked.push(c);
                c.len_utf8()
            };
            rest = &rest[length..];
        }
        result
    }

    // Whitespace between words is insignificant, but cached restored formulas
    // and references must match the original bytes exactly.
    pub fn block_hash(&self) -> String {
        let text = pdfx_library::translation::normalize(&self.masked);
        super::sha256(
            serde_json::json!([text, self.values])
                .to_string()
                .as_bytes(),
        )
    }

    pub fn decoder(&self) -> Decoder<'_> {
        Decoder {
            values: &self.values,
            seen: vec![false; self.values.len()],
            pending: String::new(),
            failed: false,
        }
    }
}

fn inline_tag(s: &str) -> Option<usize> {
    [
        "<b>",
        "</b>",
        "<i>",
        "</i>",
        "<strong>",
        "</strong>",
        "<em>",
        "</em>",
    ]
    .into_iter()
    .find_map(|tag| s.strip_prefix(tag).map(|_| tag.len()))
}

pub(super) struct Decoder<'a> {
    values: &'a [String],
    seen: Vec<bool>,
    pending: String,
    failed: bool,
}

impl Decoder<'_> {
    pub fn push(&mut self, delta: &str) -> Result<String, ()> {
        if self.failed {
            return Err(());
        }
        let mut output = String::new();
        for c in delta.chars() {
            if self.pending.is_empty() && c != '⟦' {
                if c == '⟧' {
                    self.failed = true;
                    return Err(());
                }
                output.push(c);
                continue;
            }
            self.pending.push(c);
            const PREFIX: &str = "⟦PX";
            if self.pending.len() <= PREFIX.len() && PREFIX.starts_with(&self.pending) {
                continue;
            }
            if !self.pending.starts_with(PREFIX) {
                self.failed = true;
                return Err(());
            }
            let digits = &self.pending[PREFIX.len()..];
            if let Some(number) = digits.strip_suffix('⟧') {
                if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
                    self.failed = true;
                    return Err(());
                }
                let Ok(index) = number.parse::<usize>() else {
                    self.failed = true;
                    return Err(());
                };
                let Some(value) = self.values.get(index) else {
                    self.failed = true;
                    return Err(());
                };
                let Some(seen) = self.seen.get_mut(index) else {
                    self.failed = true;
                    return Err(());
                };
                if *seen {
                    self.failed = true;
                    return Err(());
                }
                *seen = true;
                output.push_str(value);
                self.pending.clear();
            } else if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                self.failed = true;
                return Err(());
            }
        }
        Ok(output)
    }
    pub fn complete(&self) -> bool {
        !self.failed && self.pending.is_empty() && self.seen.iter().all(|seen| *seen)
    }
}

fn formula(s: &str) -> Option<usize> {
    if s.starts_with(r"\$") {
        return Some(2);
    }
    let (open, close) = [("$$", "$$"), ("$", "$"), (r"\(", r"\)"), (r"\[", r"\]")]
        .into_iter()
        .find(|(open, _)| s.starts_with(open))?;
    let tail = &s[open.len()..];
    for (i, _) in tail.match_indices(close) {
        if tail[..i].bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 0 {
            return Some(open.len() + i + close.len());
        }
    }
    None
}

fn latex_command(s: &str) -> Option<usize> {
    if !s.starts_with('\\') || s.starts_with(r"\(") || s.starts_with(r"\[") {
        return None;
    }
    let name = s[1..]
        .split(|ch: char| !ch.is_ascii_alphabetic())
        .next()
        .filter(|name| !name.is_empty())?;
    let is_layout = |name: &str| {
        [
            "vspace",
            "label",
            "prod",
            "sum",
            "frac",
            "mid",
            "vb",
            "mathbb",
            "mathit",
            "mathrm",
            "left",
            "right",
            "operatorname",
            "text",
            "substack",
        ]
        .contains(&name)
    };
    if !is_layout(name) {
        return None;
    }
    let consume = |input: &str, name: &str| {
        let mut length = 1 + name.len();
        for _ in 0..3 {
            let tail = input[length..].trim_start();
            let skipped = input[length..].len() - tail.len();
            let Some(n) = balanced(tail, '{', '}').or_else(|| balanced(tail, '[', ']')) else {
                break;
            };
            length += skipped + n;
        }
        length
    };
    let mut length = consume(s, name);
    for _ in 0..8 {
        let tail = s[length..].trim_start();
        let skipped = s[length..].len() - tail.len();
        if !tail.starts_with('\\') {
            break;
        }
        let Some(next_name) = tail[1..]
            .split(|ch: char| !ch.is_ascii_alphabetic())
            .next()
            .filter(|name| !name.is_empty())
        else {
            break;
        };
        if !is_layout(next_name) {
            break;
        }
        length += skipped + consume(tail, next_name);
    }
    Some(length)
}

fn balanced(s: &str, open: char, close: char) -> Option<usize> {
    if !s.starts_with(open) {
        return None;
    }
    let mut depth = 0;
    for (i, c) in s.char_indices().take(512) {
        if c == open {
            depth += 1;
        }
        if c == close {
            depth -= 1;
            if depth == 0 {
                return Some(i + c.len_utf8());
            }
        }
    }
    None
}

fn year(s: &str) -> bool {
    s.split(|c: char| !c.is_ascii_digit()).any(|digits| {
        digits.len() == 4
            && (digits.starts_with("19") || digits.starts_with("20") || digits.starts_with("18"))
    })
}

fn reference(s: &str, boundary: bool) -> Option<usize> {
    for (open, close) in [('[', ']'), ('(', ')')] {
        if let Some(n) = balanced(s, open, close) {
            let inner = &s[1..n - 1];
            if (open == '['
                && inner.contains(|c: char| c.is_ascii_digit())
                && inner
                    .chars()
                    .all(|c| c.is_ascii_digit() || c.is_whitespace() || ",.–—-;[]".contains(c)))
                || (year(inner) && inner.contains(char::is_alphabetic))
            {
                return Some(n);
            }
        }
    }
    if !boundary {
        return None;
    }
    for label in [
        "Figs.",
        "Fig.",
        "Figure",
        "Figures",
        "Tabs.",
        "Tab.",
        "Table",
        "Tables",
        "Eq.",
        "Eqs.",
        "Equation",
        "Equations",
        "图",
        "表",
        "式",
        "Sec.",
        "Section",
    ] {
        if let Some(tail) = s.strip_prefix(label) {
            let tail = tail.trim_start();
            let n = tail
                .strip_prefix('（')
                .and_then(|value| {
                    value
                        .find('）')
                        .map(|i| '（'.len_utf8() + i + '）'.len_utf8())
                })
                .or_else(|| balanced(tail, '(', ')'))
                .unwrap_or_else(|| {
                    tail.char_indices()
                        .take_while(|(_, c)| {
                            c.is_ascii_alphanumeric()
                                || *c == '.'
                                || matches!(
                                    *c,
                                    '一' | '二'
                                        | '三'
                                        | '四'
                                        | '五'
                                        | '六'
                                        | '七'
                                        | '八'
                                        | '九'
                                        | '十'
                                        | '百'
                                        | '千'
                                        | '万'
                                )
                        })
                        .last()
                        .map_or(0, |(i, _)| tail[..=i].trim_end_matches('.').len())
                });
            if tail[..n].contains(|c: char| {
                c.is_ascii_digit()
                    || matches!(
                        c,
                        '一' | '二'
                            | '三'
                            | '四'
                            | '五'
                            | '六'
                            | '七'
                            | '八'
                            | '九'
                            | '十'
                            | '百'
                            | '千'
                            | '万'
                    )
            }) {
                let suffix = balanced(&tail[n..], '(', ')').unwrap_or(0);
                return Some(s.len() - tail.len() + n + suffix);
            }
        }
    }
    // Narrative citations: Smith et al. (2020), Smith & Doe (2020a), Smith, 2020.
    if s.starts_with(char::is_uppercase) {
        let mut tail = s;
        for _ in 0..8 {
            let token = tail
                .split(|c: char| c.is_whitespace() || matches!(c, '(' | ','))
                .next()?;
            if token.is_empty()
                || matches!(token, "See" | "As" | "In" | "By" | "From" | "According")
                || !(token.starts_with(char::is_uppercase)
                    || ["et", "al.", "and", "&"].contains(&token))
            {
                break;
            }
            tail = tail[token.len()..].trim_start();
            if let Some(n) = balanced(tail, '(', ')')
                && year(&tail[..n])
            {
                return Some(s.len() - tail.len() + n);
            }
            if let Some(after) = tail.strip_prefix(',') {
                let after = after.trim_start();
                let digits = after.split(|c: char| !c.is_ascii_alphanumeric()).next()?;
                if year(digits) {
                    return Some(s.len() - after.len() + digits.len());
                }
            }
        }
    }
    None
}

fn operator(c: char) -> bool {
    matches!(c, '\u{2200}'..='\u{22ff}' | '\u{2190}'..='\u{21ff}') || "+-=*/<>±×÷·−".contains(c)
}

fn script(c: char) -> bool {
    matches!(c, '₀'..='₉'|'⁰'..='⁹'|'¹'|'²'|'³'|'′'|'″')
}

// An English contraction or possessive is ordinary prose. It must reach the
// model as complete source text, while f'(x) and x' remain mathematical atoms.
fn apostrophe_word(s: &str) -> bool {
    let mut chars = s.char_indices();
    let Some((_, first)) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    let mut end = first.len_utf8();
    let mut letters = 1;
    let mut apostrophe = false;
    while end < s.len() {
        let Some(ch) = s[end..].chars().next() else {
            break;
        };
        if ch.is_ascii_alphabetic() {
            letters += 1;
            end += ch.len_utf8();
            continue;
        }
        if matches!(ch, '\'' | '’') {
            apostrophe = true;
            end += ch.len_utf8();
            while end < s.len() {
                let Some(next) = s[end..].chars().next() else {
                    break;
                };
                if !next.is_ascii_alphabetic() {
                    break;
                }
                letters += 1;
                end += next.len_utf8();
            }
        }
        break;
    }
    apostrophe && letters > 1
}

fn atom(s: &str) -> Option<usize> {
    let c = s.chars().next()?;
    let mut len = c.len_utf8();
    if c.is_ascii_digit() {
        len = s.len()
            - s.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.')
                .len();
        len = s[..len].trim_end_matches('.').len();
    } else if c == '\\' {
        let name = s[1..].split(|ch: char| !ch.is_ascii_alphabetic()).next()?;
        if !matches!(
            name,
            "alpha"
                | "beta"
                | "gamma"
                | "delta"
                | "epsilon"
                | "theta"
                | "lambda"
                | "mu"
                | "pi"
                | "sigma"
                | "phi"
                | "omega"
                | "sum"
                | "int"
                | "infty"
                | "nabla"
                | "partial"
        ) {
            return None;
        }
        len += name.len();
    } else if c.is_ascii_alphabetic() {
        let word = s.split(|ch: char| !ch.is_ascii_alphabetic()).next()?;
        let suffix = &s[word.len()..];
        let prime = suffix.starts_with(['\'', '’']);
        if word.len() > 1
            && !prime
            && !suffix.starts_with(script)
            && !suffix.starts_with(['^', '_'])
            && !(matches!(word, "sin" | "cos" | "log" | "exp" | "max" | "min")
                && suffix.starts_with('('))
        {
            return None;
        }
        len = word.len();
    } else if !matches!(c,'α'..='ω' | 'Α'..='Ω' | '\u{1d400}'..='\u{1d7ff}' | 'ℂ' | 'ℝ' | 'ℕ' | 'ℤ' | 'ℓ' | 'ℏ' | '∇' | '∑' | '∫' | '∞')
    {
        return None;
    }
    loop {
        let tail = &s[len..];
        if let Some(after) = tail.strip_prefix(['_', '^']) {
            let n = balanced(after, '{', '}')
                .or_else(|| balanced(after, '(', ')'))
                .unwrap_or_else(|| {
                    after.len()
                        - after
                            .trim_start_matches(|c: char| c.is_ascii_alphanumeric())
                            .len()
                });
            if n == 0 {
                break;
            }
            len += 1 + n;
        } else if let Some(n) = balanced(tail, '(', ')') {
            len += n;
        } else if let Some(ch) = tail.chars().next().filter(|ch| matches!(ch, '\'' | '’')) {
            len += ch.len_utf8();
        } else if let Some(ch) = tail
            .chars()
            .next()
            .filter(|ch| script(*ch) || ch.is_ascii_digit())
        {
            len += ch.len_utf8();
        } else {
            break;
        }
    }
    Some(len)
}

// Ambiguous articles/pronouns are variables only in explicit mathematical
// declarations. Look across a short list, e.g. "Let A, B and I denote ...".
fn declared_variable(before: &str, after: &str) -> bool {
    let list = |s: &str| {
        s == "and" || s == "or" || s.chars().count() == 1 && s.starts_with(char::is_alphabetic)
    };
    let mut left = before
        .rsplit(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .take(10);
    let mut right = after
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .take(10);
    let intro = left.find(|s| !list(s)).unwrap_or("");
    let verb = right.find(|s| !list(s)).unwrap_or("");
    // "I denote ..." can be ordinary first-person prose. A singular
    // mathematical subject takes "denotes" unless introduced by "Let".
    matches!(verb, "denotes" | "represents")
        || (["let", "where", "suppose", "assume"]
            .iter()
            .any(|word| intro.eq_ignore_ascii_case(word))
            && matches!(
                verb,
                "be" | "is" | "are" | "vary" | "stand" | "satisfy" | "denote" | "represent"
            ))
}

fn expression(s: &str, boundary: bool, preceding: &str) -> Option<usize> {
    let c = s.chars().next()?;
    if !boundary && c.is_ascii_alphanumeric() {
        return None;
    }
    if apostrophe_word(s) {
        return None;
    }
    let Some(mut len) = atom(s) else {
        return (operator(c) && !"-/".contains(c)).then_some(c.len_utf8());
    };
    let initial = len;
    loop {
        let op = s[len..].trim_start();
        let Some(tail) = op.strip_prefix(operator) else {
            break;
        };
        let tail = tail.trim_start();
        let Some(n) = atom(tail) else {
            break;
        };
        len = s.len() - tail.len() + n;
    }
    if len == initial
        && (c.is_ascii_digit()
            || (matches!(&s[..len], "a" | "A" | "I") && !declared_variable(preceding, &s[len..])))
    {
        return None;
    }
    Some(len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shields_styled_letters_and_declared_variables_but_preserves_english() {
        let original =
            "Let A and I denote 𝑥 and 𝑦. I use a sample and an estimate. A test follows.";
        let shield = Shield::new(original, "PX");
        assert_eq!(shield.values, ["A", "I", "𝑥", "𝑦"]);
        assert_eq!(
            shield.masked,
            "Let ⟦PX0⟧ and ⟦PX1⟧ denote ⟦PX2⟧ and ⟦PX3⟧. I use a sample and an estimate. A test follows."
        );
        let mut decoder = shield.decoder();
        assert_eq!(decoder.push(&shield.masked).unwrap(), original);
        assert!(decoder.complete());
        assert_eq!(
            Shield::new("Let a, A and I be constants. 𝑥 + 𝑦 = 𝑧.", "PX").values,
            ["a", "A", "I", "𝑥 + 𝑦 = 𝑧"]
        );
        assert!(
            Shield::new("I denote a set by an arrow. I represent a group.", "PX")
                .values
                .is_empty()
        );
    }

    #[test]
    fn round_trip_academic_text_char_by_char() {
        let protected = [
            r"$E=mc^2$",
            "$$a\n+ b$$",
            r"\(x_i\)",
            r"\[z\]",
            "[1]",
            "[1, 2]",
            "[1–3]",
            "[1, [2, 3]]",
            "(Smith et al., 2020; Jones, 2019)",
            "Jones et al. (2024)",
            "Doe, 2021",
            "Fig. 1",
            "Fig. 2(a)",
            "Table 2",
            "Eq. (3)",
            "图 4",
            "表 5",
            "式（6）",
            "α_i ≤ x^2 + β",
            "E = mc²",
            r"\alpha_{ij} + \beta",
            r"\frac{a}{b} \label{eq:x} \vspace{1mm}",
            "log(n)",
            "f(x)",
            "∑",
            "x₁",
            "⟦PX1⟧",
        ];
        let original = protected.join(" and ");
        let shield = Shield::new(&original, "PX");
        for part in &protected[..protected.len() - 1] {
            assert!(
                shield.values.iter().any(|value| value == part),
                "{part}: {:?}",
                shield.values
            );
        }
        let mut decoder = shield.decoder();
        let restored: String = shield
            .masked
            .chars()
            .map(|c| decoder.push(&c.to_string()).unwrap())
            .collect();
        assert!(decoder.complete());
        assert_eq!(restored, original);
    }

    #[test]
    fn accepts_natural_placeholder_reordering_across_stream_slices() {
        let shield = Shield::new("$a$ [1] f(x)", "PX");
        assert_eq!(shield.values.len(), 3);
        let mut decoder = shield.decoder();
        assert_eq!(decoder.push("⟦PX2⟧ and ⟦P").unwrap(), "f(x) and ");
        assert_eq!(decoder.push("X0⟧ then ⟦PX1⟧").unwrap(), "$a$ then [1]");
        assert!(decoder.complete());
    }

    #[test]
    fn reject_missing_modified_duplicated_reordered_unknown_or_partial_tokens() {
        let shield = Shield::new("$a$ [1]", "PX");
        for invalid in [
            "⟦PX0⟧",
            "⟦Px0⟧⟦PX1⟧",
            "⟦PX0⟧⟦PX0⟧",
            "⟦PX0⟧⟦PX1⟧⟦PX2⟧",
            "⟦PX0⟧⟦PX1⟧⟦",
        ] {
            let mut decoder = shield.decoder();
            assert!(decoder.push(invalid).is_err() || !decoder.complete());
        }
        let mut decoder = shield.decoder();
        assert!(decoder.push("⟦PX").is_ok());
        assert!(!decoder.complete());
        assert!(decoder.push("0⟧").is_ok());
        assert!(!decoder.complete());
    }

    #[test]
    fn apostrophe_english_words_stay_plain_while_math_primes_are_shielded() {
        let source =
            "trunk's trunk’s models' models’ don't don’t doesn't we're they've James’s f'(x) x'";
        let shield = Shield::new(source, "PX");
        assert!(shield.values.iter().all(|value| {
            ![
                "trunk's",
                "trunk’s",
                "models'",
                "models’",
                "don't",
                "don’t",
                "doesn't",
                "we're",
                "they've",
                "James’s",
            ]
            .contains(&value.as_str())
        }));
        assert!(shield.values.iter().any(|value| value == "f'(x)"));
        assert!(shield.values.iter().any(|value| value == "x'"));
        let mut decoder = shield.decoder();
        assert_eq!(decoder.push(&shield.masked).unwrap(), source);
        assert!(decoder.complete());
    }

    #[test]
    fn inline_style_tags_are_copied_without_consuming_their_names() {
        let source = "<b><i>p</i></b> / <b>d</b> and <i>S</i>";
        let shield = Shield::new(source, "PX");
        assert!(shield.masked.starts_with("<b><i>⟦PX0⟧</i></b>"));
        assert!(shield.masked.contains("<b>⟦PX1⟧</b>"));
        assert!(shield.masked.contains("<i>⟦PX2⟧</i>"));
        let mut decoder = shield.decoder();
        assert_eq!(decoder.push(&shield.masked).unwrap(), source);
        assert!(decoder.complete());
    }
}
