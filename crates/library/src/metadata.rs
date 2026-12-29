//! Bibliographic hints are independent. Higher ranks win even when a slow
//! page job finishes after a verified attachment or after a user edit.
mod author;
mod pdf;
mod store;
mod venue;
pub use author::first_author;
use pdfx_paper::{PageText, Role};
pub use store::MetadataEdit;
use venue::{arxiv_id, arxiv_line, copyright_year, find_year, venue};

pub fn safe(s: &str) -> bool {
    if !s.contains(['/', '\\', '%', ':']) {
        return true;
    }
    let lower = s.to_ascii_lowercase();
    !["file:", ":\\", "\\\\"].iter().any(|p| lower.contains(p))
        && !lower.split_whitespace().any(has_local_path)
}

// Only consume the ASCII web token. Quotes, Markdown stars and non-ASCII
// prose (even without whitespace) can introduce a separate local path.
fn web_token_len(address: &str) -> usize {
    let bytes = address.as_bytes();
    if !bytes.first().is_some_and(u8::is_ascii_alphanumeric) {
        return 0;
    }
    let mut end = 0;
    loop {
        end += match &bytes[end..] {
            [b'%', a, b, ..] if a.is_ascii_hexdigit() && b.is_ascii_hexdigit() => 3,
            // Keep drive separators and parenthesized local paths private.
            [b':', b'/', ..] if bytes[..end].last().is_some_and(u8::is_ascii_alphabetic) => break,
            [b'(' | b'[', b'/', ..]
            | [b'(' | b'[' | b':', b'%', b'2', b'f', ..]
            | [b'(' | b'[' | b':', b'%', b'5', b'c', ..] => break,
            [b'\'' | b'*', b'a'..=b'z' | b'A'..=b'Z', b':', ..] | [b'*', b'*', ..] => break,
            [b'\'' | b'*', b'%', b'2', b'f', ..] | [b'\'' | b'*', b'%', b'5', b'c', ..] => break,
            [b'\'' | b'*', b'/' | b'\\' | b'\'' | b'"' | b'`', ..] => break,
            [b'\'' | b'*', c, ..] if c.is_ascii() && !c.is_ascii_whitespace() => 1,
            [b, ..] if b.is_ascii_alphanumeric() || b"-._~/?#&=+@;:,!$()[]".contains(b) => 1,
            _ => break,
        };
    }
    end
}

fn has_local_path(word: &str) -> bool {
    let mut web_end = 0;
    word.match_indices(['/', '%']).any(|(i, delimiter)| {
        if i < web_end {
            return false;
        }
        let before = &word[..i];
        let after = &word[i + 1..];
        if delimiter == "%" {
            return after.starts_with("2f") || after.starts_with("5c");
        }
        if let Some(address) = after.strip_prefix('/')
            && let Some(prefix) = before
                .strip_suffix("https:")
                .or_else(|| before.strip_suffix("http:"))
            && !prefix.ends_with(|c: char| c.is_ascii_alphanumeric())
        {
            let len = web_token_len(address);
            if len > 0 {
                web_end = i + 2 + len;
                return false;
            }
        }
        match before.chars().next_back() {
            // Preserve ratios, DOI suffixes and ordinary text such as IEEE/ACM.
            Some(c) if c.is_ascii_alphanumeric() => [
                "users/",
                "home/",
                "private/",
                "var/",
                "tmp/",
                "volumes/",
                "mnt/",
                "documents/",
                "root/",
                "opt/",
                "etc/",
                "storage/",
                "applications/",
                "library/",
            ]
            .iter()
            .any(|root| after.starts_with(root)),
            // A single slash can also join words such as 期刊/会议.
            Some(c) if c.is_alphanumeric() => after.contains(['/', '.']),
            _ => !after.is_empty() || before.ends_with(':'),
        }
    })
}

pub fn year(value: &str) -> Option<u16> {
    (value.len() == 4 && value.bytes().all(|b| b.is_ascii_digit()))
        .then(|| value.parse().ok())
        .flatten()
        .filter(|n| (1900..=2099).contains(n))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Metadata {
    pub title: Option<String>,
    pub author: Option<String>,
    pub venue: Option<String>,
    pub published_year: Option<u16>,
    author_rank: u8,
    venue_rank: u8,
    year_rank: u8,
}

impl Metadata {
    fn set_year(&mut self, value: Option<u16>, rank: u8) {
        if value.is_some() && rank > self.year_rank {
            self.published_year = value;
            self.year_rank = rank
        }
    }

    fn publication(&mut self, line: &str, dedicated: bool, rank: u8) -> bool {
        if line.len() > 512 {
            return false;
        }
        let normalized = venue::publication_line(line);
        let line = normalized.as_ref();
        let Some(value) = venue(line, dedicated) else {
            return false;
        };
        if rank > self.venue_rank {
            self.venue = Some(value);
            self.venue_rank = rank;
        }
        self.set_year(find_year(line), if rank == 3 { 6 } else { 5 });
        true
    }

    pub fn zotero(author: Option<String>, venue: &str, date: &str) -> Self {
        Self {
            author: author.filter(|a| safe(a) && !a.is_empty()),
            venue: (!venue.is_empty() && safe(venue)).then(|| venue.to_owned()),
            published_year: year(date),
            author_rank: 3,
            venue_rank: 4,
            year_rank: 7,
            ..Self::default()
        }
    }

    pub fn pdf(bytes: &[u8], filename: &str) -> Self {
        let info = pdf::Info::read(bytes);
        let mut result = Self {
            title: info.title,
            author: info.author,
            author_rank: 2,
            ..Self::default()
        };
        // Explicit publication fields outrank generic dates, independent
        // of the order of keys in the Info dictionary.
        result.set_year(info.published, 6);
        for (field, dedicated) in info.venues {
            if result.arxiv(&field, 3) {
                continue;
            }
            result.publication(&field, dedicated, 3);
            result.set_year(copyright_year(&field), 4);
        }
        result.set_year(info.issued.or(info.date), 6);
        result.set_year(
            filename
                .split(|c: char| c.is_whitespace() || "_-()[]".contains(c))
                .find_map(arxiv_id),
            2,
        );
        // CVF downloads carry a conference/year pair in the basename, often
        // the only year available. Only accept it for the confirmed venue.
        if let Some(name) = &result.venue {
            let parts = filename.split(['_', '-', ' ', '.']).collect::<Vec<_>>();
            result.set_year(
                parts
                    .windows(2)
                    .find_map(|p| (p[0] == name).then(|| year(p[1])).flatten()),
                5,
            );
        }
        result.set_year(info.created.or(info.modified), 1);
        result
    }

    fn arxiv(&mut self, line: &str, venue_rank: u8) -> bool {
        if let Some((label, encoded, date)) = arxiv_line(line) {
            if self.venue_rank < venue_rank {
                self.venue = Some(label);
                self.venue_rank = venue_rank;
            }
            self.set_year(date, 3);
            self.set_year(Some(encoded), 2);
            return true;
        }
        let encoded = arxiv_id(line);
        self.set_year(encoded, 2);
        encoded.is_some()
    }

    fn absorb_line(&mut self, line: &str, edge: bool) -> bool {
        if !edge || !safe(line) {
            return false;
        }
        if self.arxiv(line, 1) {
            return true;
        }
        self.set_year(copyright_year(line), 4);
        self.publication(line, false, 2)
    }

    pub fn with_page(mut self, page: &PageText) -> Self {
        if page.page_index != 0 || page.validate(0).is_err() {
            return self;
        }
        // Work only with surviving, validated glyphs. Logical text restores
        // layout spaces. Running heads can be absent from the searchable body.
        let mut lines = Vec::new();
        // Classify the title before consuming publication candidates. A
        // venue-like title must remain the anchor for the author window.
        let title = page
            .lines
            .iter()
            .filter(|line| line.role == Role::Body)
            .map(|line| &page.glyphs[line.glyphs.start as usize..line.glyphs.end as usize])
            .filter(|row| row[0].turn == 0 && row[0].bbox[1] < 0.36 && row.len() >= 5)
            .filter(|row| !super::is_noise(&row.iter().map(|g| g.ch).collect::<String>()))
            .map(|row| &row[0])
            .max_by(|a, b| a.em.total_cmp(&b.em).then(b.bbox[1].total_cmp(&a.bbox[1])));
        let mut references = false;
        let mut body = false;
        let mut offsets = page.source.iter().zip(page.text.chars()).peekable();
        for l in &page.lines {
            let glyphs = &page.glyphs[l.glyphs.start as usize..l.glyphs.end as usize];
            let first = &glyphs[0];
            let mut text = String::new();
            if l.role == Role::Body {
                while let Some(&(idx, ch)) = offsets.peek() {
                    if idx.is_some_and(|n| n >= l.glyphs.end) {
                        break;
                    }
                    if idx.is_none_or(|n| n >= l.glyphs.start) {
                        if let Some(i) = *idx
                            && first.turn == 0
                            && first.bbox[1] < 0.55
                            && i > l.glyphs.start
                            && !ch.is_whitespace()
                            && author::column_gap(
                                &page.glyphs[i as usize - 1],
                                &page.glyphs[i as usize],
                            )
                        {
                            text.push('\t');
                        }
                        text.push(ch)
                    }
                    offsets.next();
                }
            } else {
                let mut last = first.bbox[0];
                for g in glyphs {
                    if g.bbox[0] - last > (g.bbox[3] - g.bbox[1]) * 0.32 {
                        text.push(' ')
                    }
                    text.push(g.ch);
                    last = g.bbox[2];
                }
            }
            let raw = text;
            let text = raw.split_whitespace().collect::<Vec<_>>().join(" ");
            if text.is_empty() {
                continue;
            }
            let top = first.bbox[1];
            let lower = text.to_ascii_lowercase();
            if matches!(lower.as_str(), "references" | "bibliography" | "参考文献") {
                references = true
            }
            if references && first.turn == 0 {
                continue;
            }
            let rotated = first.turn != 0;
            if !rotated && body_heading(&lower) {
                body = true;
            }
            let heading = title.is_some_and(|t| t.raw == first.raw);
            let header = !body && top < 0.22 && title.is_none_or(|t| top < t.bbox[1]);
            let footer = top >= 0.90 || l.role == Role::MarginArtifact;
            let imprint = lower.starts_with("published ")
                || lower.starts_with("accepted at ")
                || lower.starts_with('©')
                || lower.starts_with("copyright ");
            if self.absorb_line(&text, !heading && (rotated || header || footer || imprint))
                || rotated
                || l.role != Role::Body
                || top > 0.55
            {
                continue;
            }
            lines.push(FrontLine {
                top,
                left: first.bbox[0],
                baseline: first.baseline,
                em: first.em,
                text: raw.trim().to_owned(),
            });
        }
        if self.author.is_none()
            && let Some(a) = page_author(&mut lines)
        {
            self.author = Some(a);
            self.author_rank = 1
        }
        self
    }
}

fn body_heading(lower: &str) -> bool {
    [
        "abstract",
        "introduction",
        "1 introduction",
        "1. introduction",
        "references",
        "摘要",
        "引言",
    ]
    .iter()
    .any(|p| lower.starts_with(p))
}

struct FrontLine {
    top: f64,
    left: f64,
    baseline: f64,
    em: f64,
    text: String,
}

fn page_author(lines: &mut [FrontLine]) -> Option<String> {
    // Glyph tops vary with ascenders. Follow PDFium's baseline in points,
    // using the same 0.20 em row tolerance as the paper layout. Anchor each
    // group at its first baseline so successive small offsets cannot chain.
    lines.sort_by(|a, b| a.baseline.total_cmp(&b.baseline));
    let mut rest = &mut *lines;
    while let Some(first) = rest.first() {
        let anchor = first.baseline;
        let limit = anchor + first.em * 0.20;
        let count = rest.partition_point(|line| line.baseline <= limit);
        let (row, remaining) = rest.split_at_mut(count);
        row.sort_by(|a, b| a.left.total_cmp(&b.left));
        for fragment in row {
            fragment.baseline = anchor;
        }
        rest = remaining;
    }
    let candidates = lines
        .iter()
        .take(35)
        .take_while(|line| !body_heading(&line.text.to_ascii_lowercase()));
    let title = candidates
        .clone()
        .filter(|line| line.top < 0.36 && line.text.len() >= 5 && !super::is_noise(&line.text))
        .max_by(|a, b| {
            a.em.total_cmp(&b.em)
                .then(b.baseline.total_cmp(&a.baseline))
        })?;
    for (i, line) in candidates
        .enumerate()
        .filter(|(_, line)| line.baseline > title.baseline)
        .take(10)
    {
        if line.top - title.top > 0.22 {
            break;
        }
        let s = &line.text;
        let adjacent = lines.get(i + 1).is_some_and(|other| {
            other.baseline == line.baseline && author::byline(&other.text).is_some()
        });
        if line.em >= title.em * 0.94
            && !s.contains(['†', '*', '‡', ';', ',', '\t'])
            && !s.contains("Team:")
            && !s.contains("  ")
            && !adjacent
        {
            continue;
        }
        if let Some(name) = author::byline(s) {
            return Some(name);
        }
        if s.contains('@') || s.to_ascii_lowercase().contains("university") {
            break;
        }
    }
    None
}

pub fn extract_metadata_title(bytes: &[u8]) -> Option<String> {
    pdf::Info::read(bytes).title
}
pub fn extract_metadata_author(bytes: &[u8]) -> Option<String> {
    pdf::Info::read(bytes).author
}

#[cfg(test)]
mod tests;
