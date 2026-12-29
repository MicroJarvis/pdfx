//! Read bounded, uncompressed PDF strings. Never interpret page content as
//! dictionary entries, follow links, decompress streams or expand XML entities.
use super::{safe, year};

#[derive(Default)]
pub(super) struct Info {
    pub title: Option<String>,
    pub author: Option<String>,
    pub venues: Vec<(String, bool)>,
    pub created: Option<u16>,
    pub modified: Option<u16>,
    pub issued: Option<u16>,
    pub published: Option<u16>,
    pub date: Option<u16>,
}

fn decode(bytes: Vec<u8>) -> Option<String> {
    if bytes.starts_with(&[0xfe, 0xff]) || bytes.starts_with(&[0xff, 0xfe]) {
        let (pairs, tail) = bytes[2..].as_chunks::<2>();
        if !tail.is_empty() {
            return None;
        }
        let convert = if bytes[0] == 0xfe {
            u16::from_be_bytes
        } else {
            u16::from_le_bytes
        };
        return String::from_utf16(&pairs.iter().copied().map(convert).collect::<Vec<_>>()).ok();
    }
    if let Ok(s) = std::str::from_utf8(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes)) {
        return Some(s.to_owned());
    }
    // PDFDocEncoding differs from Latin-1 in the accent and punctuation slots.
    bytes
        .into_iter()
        .map(|b| match b {
            0x18..=0x1f => "˘ˇˆ˙˝˛˚˜".chars().nth((b - 0x18) as usize),
            0x80..=0x9e => "•†‡…—–ƒ⁄‹›−‰„“”‘’‚™ﬁﬂŁŒŠŸŽıłœšž"
                .chars()
                .nth((b - 0x80) as usize),
            0xa0 => Some('€'),
            0x7f | 0x9f | 0xad => None,
            _ => Some(char::from(b)),
        })
        .collect()
}

fn string(data: &[u8]) -> Option<String> {
    let mut out = Vec::new();
    let mut it = data.iter().copied().peekable();
    match it.next()? {
        b'(' => {
            let mut depth = 1;
            while let Some(b) = it.next() {
                match b {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            return decode(out);
                        }
                    }
                    b'\\' => {
                        let c = match it.next()? {
                            b'\r' => {
                                it.next_if_eq(&b'\n');
                                continue;
                            }
                            b'\n' => continue,
                            b'n' => b'\n',
                            b'r' => b'\r',
                            b't' => b'\t',
                            b'b' => 8,
                            b'f' => 12,
                            oct @ b'0'..=b'7' => {
                                let mut value = oct - b'0';
                                for _ in 0..2 {
                                    if let Some(d) = it.next_if(|c| matches!(c, b'0'..=b'7')) {
                                        value = (value << 3) + (d - b'0')
                                    } else {
                                        break;
                                    }
                                }
                                value
                            }
                            other => other,
                        };
                        out.push(c);
                        continue;
                    }
                    _ => {}
                }
                out.push(b);
            }
        }
        b'<' => {
            let mut hi = None;
            for b in it.filter(|b| !b.is_ascii_whitespace()) {
                if b == b'>' {
                    if let Some(h) = hi {
                        out.push(h << 4);
                    }
                    return decode(out);
                }
                let d = char::from(b).to_digit(16)? as u8;
                if let Some(h) = hi.take() {
                    out.push(h << 4 | d)
                } else {
                    hi = Some(d)
                }
            }
        }
        _ => {}
    }
    None
}

fn trim_space(mut input: &[u8]) -> &[u8] {
    loop {
        input = input.trim_ascii_start();
        let Some(ch) = input[..input.len().min(4)]
            .utf8_chunks()
            .next()
            .and_then(|chunk| chunk.valid().chars().next())
        else {
            return input;
        };
        if !ch.is_whitespace() {
            return input;
        }
        input = &input[ch.len_utf8()..];
    }
}

fn date(s: &str) -> Option<u16> {
    let d = s.strip_prefix("D:").unwrap_or(s);
    let digits = d.split(|c: char| !c.is_ascii_digit()).next()?;
    if !matches!(digits.len(), 4 | 6 | 8 | 10 | 12 | 14) {
        return None;
    }
    year(digits.get(..4)?)
}

impl Info {
    fn field(&mut self, name: &str, value: &str) {
        let s = value.trim();
        if s.is_empty() || !safe(s) {
            return;
        }
        match name {
            "Title" if self.title.is_none() => self.title = crate::clean_title(s),
            "dc:title" => self.title = crate::clean_title(s).or(self.title.take()),
            "Author" if self.author.is_none() => self.author = super::first_author(s),
            "Published" => self.published = date(s),
            "Date" => self.date = date(s),
            "CreationDate" => self.created = date(s),
            "ModDate" => self.modified = date(s),
            "prism:coverDate" | "prism:publicationDate" | "dc:date" => self.issued = date(s),
            "Book"
            | "Journal"
            | "JournalTitle"
            | "PublicationTitle"
            | "ConferenceName"
            | "ProceedingsTitle"
            | "prism:publicationName" => self.venues.insert(0, (s.to_owned(), true)),
            "Subject" | "Keywords" | "dc:source" | "dc:subject" | "dc:description"
            | "pdf:Keywords" | "pdf:Subject" => self.venues.push((s.to_owned(), false)),
            _ => {}
        }
    }

    fn xml(&mut self, part: &[u8]) {
        let Some(end) = part.iter().take(64).position(|b| matches!(b, b' ' | b'>')) else {
            return;
        };
        let Ok(tag) = std::str::from_utf8(&part[..end]) else {
            return;
        };
        let xml = String::from_utf8_lossy(&part[..part.len().min(4096)]);
        let Some((_, body)) = xml.split_once('>') else {
            return;
        };
        let value = if body.trim_start().starts_with("<rdf:")
            && let Some((_, li)) = body.split_once("<rdf:li")
        {
            li.split_once('>').map(|(_, s)| s).unwrap_or("")
        } else {
            body
        };
        let value = value
            .split('<')
            .next()
            .unwrap_or("")
            .replace("&amp;", "&")
            .replace("&apos;", "'")
            .replace("&quot;", "\"");
        self.field(tag, &value);
    }

    pub fn read(bytes: &[u8]) -> Self {
        // An embedded figure, bookmark or old revision can have its own
        // /Author or /Title. Prefer the trailer's document-level Info object.
        let tail = &bytes[bytes.len().saturating_sub(1024 * 1024)..];
        let object = tail.rsplit(|&b| b == b'/').find_map(|part| {
            let rest = part.strip_prefix(b"Info")?;
            let mut words = rest
                .split(u8::is_ascii_whitespace)
                .filter(|s| !s.is_empty());
            let id = std::str::from_utf8(words.next()?)
                .ok()?
                .parse::<u32>()
                .ok()?;
            let gen_no = std::str::from_utf8(words.next()?)
                .ok()?
                .parse::<u16>()
                .ok()?;
            words
                .next()?
                .starts_with(b"R")
                .then(|| format!("{id} {gen_no} obj"))
        });
        let mut inside = object.is_none();
        let mut info = Self::default();
        let mut offset = 0;
        let mut stream = false;
        let mut budget = 256;
        let mut xml_budget = 256;
        for line in bytes.split_inclusive(|b| matches!(b, b'\r' | b'\n')) {
            let start = offset;
            offset += line.len();
            let trimmed = line.trim_ascii();
            if stream {
                if trimmed.ends_with(b"endstream") {
                    stream = false
                }
                if !trimmed.starts_with(b"<") {
                    continue;
                }
            }
            if trimmed.ends_with(b"stream") && !trimmed.ends_with(b"endstream") {
                stream = true
            }
            if let Some(key) = &object {
                if trimmed.starts_with(key.as_bytes()) {
                    inside = true
                }
                if trimmed.starts_with(b"endobj") {
                    inside = false
                }
            }
            if !inside && !trimmed.starts_with(b"<") {
                continue;
            }
            if trimmed.starts_with(b"%") {
                continue;
            }
            for (i, &ch) in line.iter().enumerate() {
                if budget == 0 {
                    return info;
                }
                let rest = &bytes[start + i + 1..];
                if xml_budget > 0
                    && ch == b'<'
                    && (rest.starts_with(b"dc:")
                        || rest.starts_with(b"prism:")
                        || rest.starts_with(b"pdf:"))
                {
                    xml_budget -= 1;
                    info.xml(rest);
                } else if inside
                    && !stream
                    && ch == b'/'
                    && matches!(
                        rest.first(),
                        Some(b'B' | b'D' | b'A' | b'T' | b'S' | b'K' | b'J' | b'P' | b'C' | b'M')
                    )
                {
                    let n = rest
                        .iter()
                        .take(24)
                        .take_while(|b| b.is_ascii_alphabetic())
                        .count();
                    let Ok(name) = std::str::from_utf8(&rest[..n]) else {
                        continue;
                    };
                    if !matches!(
                        name,
                        "Author"
                            | "Title"
                            | "Subject"
                            | "Keywords"
                            | "Book"
                            | "Published"
                            | "Date"
                            | "Journal"
                            | "JournalTitle"
                            | "PublicationTitle"
                            | "ProceedingsTitle"
                            | "ConferenceName"
                            | "CreationDate"
                            | "ModDate"
                    ) {
                        continue;
                    }
                    let tail = trim_space(&rest[n..]);
                    if let Some(value) = string(&tail[..tail.len().min(16384)]) {
                        budget -= 1;
                        info.field(name, &value);
                    }
                }
            }
        }
        info
    }
}
