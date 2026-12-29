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
    ![
        "file:",
        "/users/",
        "/home/",
        "/private/",
        "/var/",
        "/tmp/",
        "/volumes/",
        "/mnt/",
        "/documents/",
        "/root/",
        "/opt/",
        "/etc/",
        "/storage/",
        "/applications/",
        "/library/",
        "%2f",
        "%5c",
        ":\\",
        "\\\\",
    ]
    .iter()
    .any(|p| lower.contains(p))
        && !s
            .split(|c: char| c.is_whitespace() || "([{\"'=<>,;|‘’“”【】：".contains(c))
            .any(|word| {
                (word.len() > 1 && word.starts_with('/'))
                    || (word.as_bytes().get(1..3) == Some(b":/"))
                    || (word.contains(":/") && !word.contains("://"))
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
        for (field, dedicated) in info.venues {
            result.publication(&field, dedicated, 3);
            result.set_year(copyright_year(&field), 4);
        }
        result.set_year(info.issued, 6);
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

    fn absorb_line(&mut self, line: &str, edge: bool) -> bool {
        if !safe(line) {
            return false;
        }
        if let Some((label, encoded, date)) = arxiv_line(line) {
            if self.venue_rank < 1 {
                self.venue = Some(label);
                self.venue_rank = 1;
            }
            self.set_year(date, 3);
            self.set_year(Some(encoded), 2);
            return true;
        }
        if edge {
            self.set_year(arxiv_id(line), 2);
            self.set_year(copyright_year(line), 4);
            if self.publication(line, false, 2) {
                return true;
            }
        }
        false
    }

    pub fn with_page(mut self, page: &PageText) -> Self {
        if page.page_index != 0 || page.validate(0).is_err() {
            return self;
        }
        // Work only with surviving, validated glyphs. Logical text restores
        // layout spaces. Running heads can be absent from the searchable body.
        let mut lines = Vec::new();
        let mut references = false;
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
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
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
            let edge = first.turn != 0
                || !(0.22..0.78).contains(&top)
                || lower.starts_with("published ")
                || lower.starts_with("accepted at ")
                || lower.starts_with("©")
                || lower.starts_with("copyright ");
            if self.absorb_line(&text, edge)
                || first.turn != 0
                || l.role != Role::Body
                || top > 0.55
            {
                continue;
            }
            lines.push((top, first.bbox[0], first.em, text));
        }
        lines.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Letter ascenders vary within one baseline. Read across a byline
        // before considering the next visual row.
        for row in lines.chunk_by_mut(|a, b| (b.0 - a.0).abs() < 0.003) {
            row.sort_by(|a, b| a.1.total_cmp(&b.1));
        }
        if self.author.is_none()
            && let Some(a) = page_author(&lines)
        {
            self.author = Some(a);
            self.author_rank = 1
        }
        self
    }
}

fn page_author(lines: &[(f64, f64, f64, String)]) -> Option<String> {
    let mut candidates = lines.iter().take(35).take_while(|l| {
        let s = l.3.to_ascii_lowercase();
        ![
            "abstract",
            "introduction",
            "1 introduction",
            "1. introduction",
            "references",
            "摘要",
            "引言",
        ]
        .iter()
        .any(|p| s.starts_with(p))
    });
    let title = candidates
        .clone()
        .filter(|l| l.0 < 0.36 && l.3.len() >= 5 && !super::is_noise(&l.3))
        .max_by(|a, b| a.2.total_cmp(&b.2).then(b.0.total_cmp(&a.0)))?;
    for line in candidates
        .by_ref()
        .filter(|l| l.0 > title.0 + 0.003)
        .take(10)
    {
        if line.0 - title.0 > 0.22 {
            break;
        }
        let s = &line.3;
        if line.2 >= title.2 * 0.94 && !s.contains(['†', '*', '‡', ';']) && !s.contains("Team:")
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
