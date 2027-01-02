//! One glossary per immutable PDF. Only the main process supplies document IDs.
use super::{PaperLibrary, now_millis};
use pdfx_contracts::ErrorCode;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS document_glossaries(
  doc_sha256 TEXT PRIMARY KEY, glossary_version INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS glossary_terms(
  doc_sha256 TEXT NOT NULL, source_term TEXT NOT NULL, target_term TEXT NOT NULL,
  origin TEXT NOT NULL, case_sensitive INTEGER NOT NULL, whole_word INTEGER NOT NULL,
  updated_at INTEGER NOT NULL, PRIMARY KEY(doc_sha256,source_term)
);
CREATE TABLE IF NOT EXISTS glossary_changes(
  doc_sha256 TEXT NOT NULL, glossary_version INTEGER NOT NULL,
  old_source TEXT, new_source TEXT, invalidated INTEGER NOT NULL,
  PRIMARY KEY(doc_sha256,glossary_version)
);
CREATE TABLE IF NOT EXISTS translations(
  doc_sha256 TEXT NOT NULL, target_lang TEXT NOT NULL, model_key TEXT NOT NULL,
  block_hash TEXT NOT NULL, glossary_version INTEGER NOT NULL,
  normalized_source TEXT NOT NULL, matched_terms TEXT NOT NULL, translation TEXT NOT NULL,
  PRIMARY KEY(doc_sha256,target_lang,model_key,block_hash,glossary_version)
);
CREATE INDEX IF NOT EXISTS translations_fallback
  ON translations(doc_sha256,target_lang,block_hash,glossary_version DESC);";

const BUILTINS: &[(&str, &str)] = &[
    ("ablation study", "消融实验"),
    ("attention mechanism", "注意力机制"),
    ("baseline", "基线"),
    ("confidence interval", "置信区间"),
    ("gradient descent", "梯度下降"),
    ("large language model", "大语言模型"),
    ("loss function", "损失函数"),
    ("neural network", "神经网络"),
    ("overfitting", "过拟合"),
    ("regularization", "正则化"),
    ("standard deviation", "标准差"),
    ("training set", "训练集"),
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Rule {
    pub source_term: String,
    pub target_term: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Term {
    #[serde(flatten)]
    pub rule: Rule,
    pub origin: String,
    pub updated_at: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Edit {
    pub expected_version: i64,
    pub previous: Option<String>,
    pub replacement: Option<Rule>,
    pub visible_block: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Glossary {
    pub glossary_version: i64,
    pub terms: Vec<Term>,
    pub invalidated: usize,
    pub visible_invalidated: bool,
}

pub fn normalize(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

const INLINE_MARKERS: &[(&str, &str)] = &[
    ("[[PDFX_BOLD_OPEN]]", "<strong>"),
    ("[[PDFX_BOLD_CLOSE]]", "</strong>"),
    ("[[PDFX_ITALIC_OPEN]]", "<em>"),
    ("[[PDFX_ITALIC_CLOSE]]", "</em>"),
    ("[[PDF_BOLD_OPEN]]", "<strong>"),
    ("[[PDF_BOLD_CLOSE]]", "</strong>"),
    ("[[PDF_ITALIC_OPEN]]", "<em>"),
    ("[[PDF_ITALIC_CLOSE]]", "</em>"),
    ("PDFX_BOLD_OPEN", "<strong>"),
    ("PDFX_BOLD_CLOSE", "</strong>"),
    ("PDFX_ITALIC_OPEN", "<em>"),
    ("PDFX_ITALIC_CLOSE", "</em>"),
    ("PDF_BOLD_OPEN", "<strong>"),
    ("PDF_BOLD_CLOSE", "</strong>"),
    ("PDF_ITALIC_OPEN", "<em>"),
    ("PDF_ITALIC_CLOSE", "</em>"),
];

pub fn sanitize_translation_markup(text: &str) -> String {
    let mut output = text.to_owned();
    for &(marker, replacement) in INLINE_MARKERS {
        output = output.replace(marker, replacement);
        output = output.replace(&marker.to_ascii_lowercase(), replacement);
    }
    let mut canonical = String::with_capacity(output.len());
    let mut cursor = 0;
    while let Some(relative) = output[cursor..].find('<') {
        let start = cursor + relative;
        canonical.push_str(&output[cursor..start]);
        let Some(relative_end) = output[start..].find('>') else {
            canonical.push_str(&output[start..]);
            cursor = output.len();
            break;
        };
        let end = start + relative_end + 1;
        let tag = &output[start..end];
        let normalized = match tag.to_ascii_lowercase().as_str() {
            "<b>" => Some("<strong>"),
            "</b>" => Some("</strong>"),
            "<i>" => Some("<em>"),
            "</i>" => Some("</em>"),
            _ => None,
        };
        canonical.push_str(normalized.unwrap_or(tag));
        cursor = end;
    }
    if cursor < output.len() {
        canonical.push_str(&output[cursor..]);
    }
    canonical
}

/// Return the ordered inline style events after normalizing legacy b/i tags.
/// The sequence is stable across cache reads and lets the stream reject a
/// response that silently drops all source emphasis.
pub fn style_signature(text: &str) -> Vec<(u8, bool)> {
    let mut result = Vec::new();
    let mut cursor = 0;
    while let Some(relative) = text[cursor..].find('<') {
        let start = cursor + relative;
        let Some(relative_end) = text[start..].find('>') else {
            break;
        };
        let end = start + relative_end + 1;
        let tag = text[start..end].to_ascii_lowercase();
        let event = match tag.as_str() {
            "<b>" | "<strong>" => Some((1, true)),
            "</b>" | "</strong>" => Some((1, false)),
            "<i>" | "<em>" => Some((2, true)),
            "</i>" | "</em>" => Some((2, false)),
            _ => None,
        };
        if let Some(event) = event {
            result.push(event);
        }
        cursor = end;
    }
    result
}

fn style_mismatch(source: &str, translation: &str) -> bool {
    let expected = style_profile(source);
    let actual = style_profile(translation);
    (expected.bold || expected.italic) && expected != actual
}

fn style_mismatch_for_target(source: &str, translation: &str, target: &str) -> bool {
    let expected = style_profile(source);
    let actual = style_profile(translation);
    if target != "zh" {
        return (expected.bold || expected.italic) && expected != actual;
    }
    // Chinese output may omit source italics because many Chinese fonts have
    // no useful italic face. Bold remains a semantic requirement, and an
    // italic tag absent from the source is still forbidden.
    (expected.bold || expected.italic)
        && (actual.bold != expected.bold || (!expected.italic && actual.italic))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct StyleProfile {
    bold: bool,
    italic: bool,
}

impl StyleProfile {
    fn add(&mut self, kind: u8) {
        match kind {
            1 => self.bold = true,
            2 => self.italic = true,
            _ => {}
        }
    }
}

fn style_profile(text: &str) -> StyleProfile {
    let mut profile = StyleProfile::default();
    let mut stack = Vec::new();
    let mut cursor = 0;
    while let Some(relative) = text[cursor..].find('<') {
        let start = cursor + relative;
        if !stack.is_empty() && !isolated_math_fragment(text, cursor, start) {
            for &kind in &stack {
                profile.add(kind);
            }
        }
        let Some(relative_end) = text[start..].find('>') else {
            break;
        };
        let end = start + relative_end + 1;
        let tag = text[start..end].to_ascii_lowercase();
        match tag.as_str() {
            "<b>" | "<strong>" => stack.push(1),
            "<i>" | "<em>" => stack.push(2),
            "</b>" | "</strong>" => remove_style(&mut stack, 1),
            "</i>" | "</em>" => remove_style(&mut stack, 2),
            _ => {}
        }
        cursor = end;
    }
    if !stack.is_empty() && !isolated_math_fragment(text, cursor, text.len()) {
        for &kind in &stack {
            profile.add(kind);
        }
    }
    profile
}

fn remove_style(stack: &mut Vec<u8>, kind: u8) {
    if let Some(position) = stack.iter().rposition(|&value| value == kind) {
        stack.remove(position);
    }
}

// A one-letter style run surrounded by mathematical context is a notation
// atom. It must not make a translated paragraph fail merely because the model
// moved or combined emphasis tags around ordinary prose.
fn isolated_math_fragment(text: &str, start: usize, end: usize) -> bool {
    let fragment = text[start..end].trim();
    let count = fragment.chars().count();
    if !(1..=3).contains(&count)
        || !fragment
            .chars()
            .all(|ch| ch.is_alphanumeric() || "′'⊤⊥".contains(ch))
    {
        return false;
    }
    let context = strip_inline_tags(text).to_ascii_lowercase();
    context.contains("arg min")
        || context.contains("argmin")
        || context
            .chars()
            .any(|ch| "=+-*/^_[](){}∈≤≥±×÷·".contains(ch))
}

fn strip_inline_tags(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut in_tag = false;
    for ch in text.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => output.push(ch),
            _ => {}
        }
    }
    output
}

/// Preserve emphasis semantics while allowing a translation to reorder,
/// merge, split, or nest equivalent style fragments.
pub fn preserves_source_style(source: &str, translation: &str) -> bool {
    !invalid_flow_translation(translation) && !style_mismatch(source, translation)
}

pub fn preserves_source_style_for_target(source: &str, translation: &str, target: &str) -> bool {
    !invalid_flow_translation(translation)
        && !style_mismatch_for_target(source, translation, target)
}

fn has_inline_marker(text: &str) -> bool {
    let folded = text.to_ascii_uppercase();
    folded.contains("PDFX_BOLD")
        || folded.contains("PDF_BOLD")
        || folded.contains("PDFX_ITALIC")
        || folded.contains("PDF_ITALIC")
}

fn strict_flow_key(model_key: &str) -> bool {
    model_key.contains("translation-v8-flow")
}

fn has_raw_layout_command(text: &str) -> bool {
    [
        "\\vspace",
        "\\hspace",
        "\\label",
        "\\newpage",
        "\\pagebreak",
        "\\linebreak",
        "\\newline",
        "\\rule",
        "\\includegraphics",
    ]
    .iter()
    .any(|command| text.contains(command))
}

fn invalid_flow_translation(text: &str) -> bool {
    let text = sanitize_translation_markup(text);
    if text.trim().is_empty()
        || text.contains("[[[")
        || text.contains("]]]")
        || text.contains('⟦')
        || has_inline_marker(&text)
        || has_raw_layout_command(&text)
    {
        return true;
    }
    let mut stack = Vec::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find('<') {
        let after = &rest[start + 1..];
        let tag_start = after.strip_prefix('/').unwrap_or(after);
        if !tag_start
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_alphabetic())
        {
            rest = &rest[start + 1..];
            continue;
        }
        let Some(end) = rest[start..].find('>') else {
            return true;
        };
        let tag = &rest[start..start + end + 1];
        match tag {
            "<strong>" => stack.push(1),
            "</strong>" => {
                if stack.pop() != Some(1) {
                    return true;
                }
            }
            "<em>" => stack.push(2),
            "</em>" => {
                if stack.pop() != Some(2) {
                    return true;
                }
            }
            "<script>" | "</script>" | "<img>" | "</img>" | "<iframe>" | "</iframe>" | "<svg>"
            | "</svg>" => return true,
            _ => return true,
        }
        rest = &rest[start + end + 1..];
    }
    !stack.is_empty()
}

impl Rule {
    fn validated(mut self) -> Result<Self, ErrorCode> {
        for text in [&mut self.source_term, &mut self.target_term] {
            if text.len() > 160
                || text.trim().is_empty()
                || text.contains(['⟦', '⟧'])
                || text.chars().any(char::is_control)
            {
                return Err(ErrorCode::BadInput);
            }
            *text = normalize(text);
        }
        Ok(self)
    }

    fn matches(&self, text: &str, folded: &str) -> bool {
        let word = |ch: char| ch.is_alphanumeric() || ch == '_';
        let lower;
        let (haystack, needle) = if self.case_sensitive {
            (text, self.source_term.as_str())
        } else {
            lower = self.source_term.to_lowercase();
            (folded, lower.as_str())
        };
        haystack.match_indices(needle).any(|(start, found)| {
            !self.whole_word
                || (!haystack[..start].chars().next_back().is_some_and(word)
                    && !haystack[start + found.len()..]
                        .chars()
                        .next()
                        .is_some_and(word))
        })
    }
}

impl Glossary {
    // Prefer user decisions and longer phrases. Cap both count and UTF-8 payload.
    pub fn matching(&self, source: &str) -> Vec<(&str, &str)> {
        let folded = source.to_lowercase();
        let mut remaining = 1024;
        self.terms
            .iter()
            .filter_map(|term| {
                let rule = &term.rule;
                let json_len = |s: &str| s.len() + s.matches(['"', '\\']).count();
                let size = json_len(&rule.source_term) + json_len(&rule.target_term) + 9;
                if size > remaining || !rule.matches(source, &folded) {
                    return None;
                }
                remaining -= size;
                Some((rule.source_term.as_str(), rule.target_term.as_str()))
            })
            .take(16)
            .collect()
    }
}

fn io(_: rusqlite::Error) -> ErrorCode {
    ErrorCode::IoFailed
}

fn snapshot(db: &Connection, doc: &str) -> rusqlite::Result<Glossary> {
    if db.execute(
        "INSERT OR IGNORE INTO document_glossaries VALUES(?1,0)",
        [doc],
    )? == 1
    {
        let now = now_millis();
        for (source, target) in BUILTINS {
            db.execute(
                "INSERT INTO glossary_terms VALUES(?1,?2,?3,'builtin',0,1,?4)",
                params![doc, source, target, now],
            )?;
        }
    }
    let glossary_version = db.query_row(
        "SELECT glossary_version FROM document_glossaries WHERE doc_sha256=?1",
        [doc],
        |row| row.get(0),
    )?;
    let mut stmt = db.prepare("SELECT source_term,target_term,origin,case_sensitive,whole_word,updated_at
        FROM glossary_terms WHERE doc_sha256=?1 ORDER BY origin DESC,length(source_term) DESC,source_term")?;
    let terms = stmt
        .query_map([doc], |row| {
            Ok(Term {
                rule: Rule {
                    source_term: row.get(0)?,
                    target_term: row.get(1)?,
                    case_sensitive: row.get(3)?,
                    whole_word: row.get(4)?,
                },
                origin: row.get(2)?,
                updated_at: row.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Glossary {
        glossary_version,
        terms,
        invalidated: 0,
        visible_invalidated: false,
    })
}

impl PaperLibrary {
    fn translation_db(&self) -> Result<Connection, ErrorCode> {
        let db = self.connection().map_err(|_| ErrorCode::IoFailed)?;
        db.execute_batch(SCHEMA).map_err(io)?;
        Ok(db)
    }

    pub fn glossary(&self, doc: &str, edit: Option<Edit>) -> Result<Glossary, ErrorCode> {
        let mut db = self.translation_db()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(io)?;
        let mut book = snapshot(&tx, doc).map_err(io)?;
        if let Some(edit) = edit {
            if edit.expected_version != book.glossary_version {
                return Err(ErrorCode::Conflict);
            }
            let old = edit
                .previous
                .as_ref()
                .map(|key| {
                    book.terms
                        .iter()
                        .find(|t| &t.rule.source_term == key)
                        .map(|t| &t.rule)
                        .ok_or(ErrorCode::NotFound)
                })
                .transpose()?;
            let new = edit.replacement.map(Rule::validated).transpose()?;
            if old.is_none() && new.is_none() {
                return Err(ErrorCode::BadInput);
            }
            if old == new.as_ref() {
                tx.commit().map_err(io)?;
                return Ok(book);
            }
            if let Some(rule) = old {
                tx.execute(
                    "DELETE FROM glossary_terms WHERE doc_sha256=?1 AND source_term=?2",
                    params![doc, rule.source_term],
                )
                .map_err(io)?;
            }
            if let Some(rule) = &new {
                if old.is_none() && book.terms.len() >= 512 {
                    return Err(ErrorCode::Limit);
                }
                if book.terms.iter().any(|t| {
                    Some(&t.rule) != old
                        && (t.rule.source_term == rule.source_term
                            || ((!t.rule.case_sensitive || !rule.case_sensitive)
                                && t.rule.source_term.to_lowercase()
                                    == rule.source_term.to_lowercase()))
                }) {
                    return Err(ErrorCode::Conflict);
                }
                tx.execute(
                    "INSERT INTO glossary_terms VALUES(?1,?2,?3,'user',?4,?5,?6)",
                    params![
                        doc,
                        rule.source_term,
                        rule.target_term,
                        rule.case_sensitive,
                        rule.whole_word,
                        now_millis()
                    ],
                )
                .map_err(io)?;
            }

            let (invalidated, visible) =
                invalidate(&tx, doc, old, new.as_ref(), edit.visible_block.as_deref())
                    .map_err(io)?;
            tx.execute(
                "UPDATE document_glossaries SET glossary_version=glossary_version+1 WHERE doc_sha256=?1",
                [doc],
            ).map_err(io)?;
            tx.execute(
                "INSERT INTO glossary_changes VALUES(?1,?2,?3,?4,?5)",
                params![
                    doc,
                    book.glossary_version + 1,
                    edit.previous,
                    new.as_ref().map(|r| &r.source_term),
                    invalidated
                ],
            )
            .map_err(io)?;
            book = snapshot(&tx, doc).map_err(io)?;
            book.invalidated = invalidated;
            book.visible_invalidated = visible;
        }
        tx.commit().map_err(io)?;
        Ok(book)
    }
}

// A new term cannot be found in the cached match summary. Check the original
// against both rules, including changed word boundaries, before deleting rows.
fn invalidate(
    tx: &rusqlite::Transaction<'_>,
    doc: &str,
    old: Option<&Rule>,
    new: Option<&Rule>,
    visible_block: Option<&str>,
) -> rusqlite::Result<(usize, bool)> {
    let mut affected = Vec::new();
    let mut visible = false;
    let mut stmt = tx.prepare(
        "SELECT rowid,block_hash,normalized_source FROM translations WHERE doc_sha256=?1",
    )?;
    let mut rows = stmt.query([doc])?;
    while let Some(row) = rows.next()? {
        let source: String = row.get(2)?;
        let folded = source.to_lowercase();
        if old
            .into_iter()
            .chain(new)
            .any(|rule| rule.matches(&source, &folded))
        {
            affected.push(row.get::<_, i64>(0)?);
            let hash: String = row.get(1)?;
            visible |= visible_block == Some(hash.as_str());
        }
    }
    let mut remove = tx.prepare("DELETE FROM translations WHERE rowid=?1")?;
    for row in &affected {
        remove.execute([row])?;
    }
    Ok((affected.len(), visible))
}

pub struct Block<'a> {
    pub doc: &'a str,
    pub target: &'a str,
    pub model_key: String,
    pub hash: String,
    pub source: String,
}

pub struct Lookup {
    pub version: i64,
    pub terms: Vec<(String, String)>,
    pub cached: Option<String>,
}

impl PaperLibrary {
    pub fn lookup(&self, block: &Block<'_>, force: bool) -> Result<Lookup, ErrorCode> {
        self.lookup_many(block.doc, std::slice::from_ref(block), force)?
            .pop()
            .ok_or(ErrorCode::IoFailed)
    }

    /// Read a page against a single glossary snapshot and SQLite transaction.
    pub fn lookup_many(
        &self,
        doc: &str,
        blocks: &[Block<'_>],
        force: bool,
    ) -> Result<Vec<Lookup>, ErrorCode> {
        let mut db = self.translation_db()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(io)?;
        let book = snapshot(&tx, doc).map_err(io)?;
        let mut results = Vec::with_capacity(blocks.len());
        for block in blocks {
            if block.doc != doc {
                return Err(ErrorCode::Denied);
            }
            let terms = book.matching(&block.source);
            // An older version remains effective until a matching edit deletes the row.
            let cached = if force {
                None
            } else {
                let exact = tx
                    .query_row(
                        "SELECT translation FROM translations
                    WHERE doc_sha256=?1 AND target_lang=?2 AND model_key=?3 AND block_hash=?4
                    AND glossary_version<=?5 AND normalized_source=?6 AND matched_terms=?7
                    ORDER BY glossary_version DESC, rowid DESC LIMIT 1",
                        params![
                            block.doc,
                            block.target,
                            block.model_key,
                            block.hash,
                            book.glossary_version,
                            block.source,
                            summary(&terms)
                        ],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()
                    .map_err(io)?;
                let exact = exact.map(|text| sanitize_translation_markup(&text));
                if exact.as_deref().is_some_and(|text| {
                    style_mismatch_for_target(&block.source, text, block.target)
                        || strict_flow_key(block.model_key.as_str())
                            && invalid_flow_translation(text)
                        || !strict_flow_key(block.model_key.as_str()) && has_inline_marker(text)
                }) {
                    tx.execute(
                        "DELETE FROM translations WHERE doc_sha256=?1 AND target_lang=?2 AND model_key=?3 AND block_hash=?4",
                        params![block.doc, block.target, block.model_key, block.hash],
                    ).map_err(io)?;
                    None
                } else if exact.is_some() {
                    exact
                } else if strict_flow_key(block.model_key.as_str()) {
                    None
                } else {
                    let fallback = tx
                        .query_row(
                            "SELECT translation FROM translations
                    WHERE doc_sha256=?1 AND target_lang=?2 AND block_hash=?3
                    AND glossary_version<=?4 AND normalized_source=?5 AND matched_terms=?6
                    ORDER BY glossary_version DESC, rowid DESC LIMIT 1",
                            params![
                                block.doc,
                                block.target,
                                block.hash,
                                book.glossary_version,
                                block.source,
                                summary(&terms)
                            ],
                            |row| row.get::<_, String>(0),
                        )
                        .optional()
                        .map_err(io)?;
                    let fallback = fallback.map(|text| sanitize_translation_markup(&text));
                    if fallback.as_deref().is_some_and(|text| {
                        style_mismatch_for_target(&block.source, text, block.target)
                            || strict_flow_key(block.model_key.as_str())
                                && invalid_flow_translation(text)
                            || !strict_flow_key(block.model_key.as_str()) && has_inline_marker(text)
                    }) {
                        tx.execute(
                            "DELETE FROM translations WHERE doc_sha256=?1 AND target_lang=?2 AND block_hash=?3",
                            params![block.doc, block.target, block.hash],
                        ).map_err(io)?;
                        None
                    } else {
                        fallback
                    }
                }
            };
            results.push(Lookup {
                version: book.glossary_version,
                terms: terms
                    .into_iter()
                    .map(|(s, t)| (s.into(), t.into()))
                    .collect(),
                cached,
            });
        }
        tx.commit().map_err(io)?;
        Ok(results)
    }

    pub fn store_translation(
        &self,
        block: &Block<'_>,
        lookup: &Lookup,
        text: &str,
    ) -> Result<(), ErrorCode> {
        let mut db = self.translation_db()?;
        let tx = db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(io)?;
        let book = snapshot(&tx, block.doc).map_err(io)?;
        let terms = book.matching(&block.source);
        // An edit racing a stream may have changed the prompt while it was in flight.
        if book.glossary_version < lookup.version
            || !terms
                .iter()
                .copied()
                .eq(lookup.terms.iter().map(|(s, t)| (s.as_str(), t.as_str())))
        {
            return Err(ErrorCode::Conflict);
        }
        let text = sanitize_translation_markup(text);
        if style_mismatch_for_target(&block.source, &text, block.target)
            || strict_flow_key(block.model_key.as_str()) && invalid_flow_translation(&text)
        {
            return Err(ErrorCode::ProtocolError);
        }
        // Validate the incoming response before replacing the existing row.
        // A malformed stream must leave a previously valid offline result
        // available for lookup.
        tx.execute("DELETE FROM translations WHERE doc_sha256=?1 AND target_lang=?2 AND model_key=?3 AND block_hash=?4",
            params![block.doc,block.target,block.model_key,block.hash]).map_err(io)?;
        tx.execute(
            "INSERT INTO translations VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                block.doc,
                block.target,
                block.model_key,
                block.hash,
                book.glossary_version,
                block.source,
                summary(&terms),
                text
            ],
        )
        .map_err(io)?;
        tx.commit().map_err(io)
    }
}

// Control characters are forbidden in rules, so separators are unambiguous.
fn summary(terms: &[(&str, &str)]) -> String {
    terms.iter().map(|(s, t)| format!("{s}\t{t}\n")).collect()
}

#[cfg(test)]
mod tests;
