//! Zotero 7 Local API v3. No URL from a response ever becomes a request.
use super::{Error, Result};
use pdfx_assistant::{GatewayError, HttpResponse, StreamControl, read_http_response_stream};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    io::{self, Read, Write},
    net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream},
    time::{Duration, Instant},
};

pub(super) const HOST: &str = "127.0.0.1";
const PAGE: usize = 100;
const USER: &str = "/api/users/0/";

struct Reader(TcpStream, Instant);
impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let remaining = self.1.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.0.set_read_timeout(Some(remaining))?;
        self.0.read(buf)
    }
}

fn address(host: &str, port: u16) -> Result<SocketAddr> {
    match host {
        HOST | "localhost" => Ok((Ipv4Addr::LOCALHOST, port).into()),
        "[::1]" => Ok((Ipv6Addr::LOCALHOST, port).into()),
        _ => Err(Error::Unsafe),
    }
}

#[derive(Default, Clone, Debug, PartialEq)]
pub(super) struct Revision {
    pub server: Option<String>,
    version: Option<String>,
}

pub(super) struct Client {
    host: String,
    peer: SocketAddr,
    deadline: Instant,
    budget: usize,
    pub revision: Revision,
}

impl Client {
    pub fn connect(host: &str, port: u16, timeout: Duration) -> Result<Self> {
        let mut api = Self {
            host: format!("{host}:{port}"),
            peer: address(host, port)?,
            deadline: Instant::now() + timeout,
            budget: 32 * 1024 * 1024,
            revision: Revision::default(),
        };
        let root = api.get("/api/", 8192)?;
        api.revision.server = root.headers.get("zotero-server-id").cloned();
        Ok(api)
    }

    fn get(&mut self, path: &str, max: usize) -> Result<HttpResponse> {
        let deadline = self.deadline.min(Instant::now() + Duration::from_secs(4));
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Error::Timeout);
        }
        let mut stream =
            TcpStream::connect_timeout(&self.peer, left).map_err(|e| match e.kind() {
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => Error::Timeout,
                _ => Error::Offline,
            })?;
        if stream.peer_addr().ok() != Some(self.peer) || !self.peer.ip().is_loopback() {
            return Err(Error::Unsafe);
        }
        stream
            .set_write_timeout(Some(left))
            .map_err(|_| Error::Offline)?;
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: {}\r\nZotero-API-Version: 3\r\nConnection: close\r\n\r\n",
            self.host
        )
        .map_err(|_| Error::Offline)?;
        let response = read_http_response_stream(
            &mut Reader(stream, deadline),
            max.min(self.budget),
            &StreamControl::new(),
        )
        .map_err(|e| match e {
            GatewayError::Timeout => Error::Timeout,
            GatewayError::Limit => Error::Limit,
            _ => Error::Protocol,
        })?;
        self.budget -= response.body.len();
        match response.status {
            200 => {}
            300..=399 => return Err(Error::Redirect),
            401 | 403 => return Err(Error::Disabled),
            412 => return Err(Error::Changed),
            404 if path.ends_with("/file/view/url") => return Err(Error::Missing),
            400..=499 => return Err(Error::Request),
            500..=599 => return Err(Error::Server),
            _ => return Err(Error::Protocol),
        }
        if response
            .headers
            .get("zotero-api-version")
            .map(String::as_str)
            != Some("3")
        {
            return Err(Error::Protocol);
        }
        if path != "/api/"
            && response.headers.get("zotero-server-id") != self.revision.server.as_ref()
        {
            return Err(Error::Changed);
        }
        Ok(response)
    }

    pub fn file_url(&mut self, key: &str) -> Result<String> {
        if !valid_key(key) {
            return Err(Error::Unsafe);
        }
        let res = self.get(&format!("{USER}items/{key}/file/view/url"), 16384)?;
        if content_type(&res) != "text/plain" {
            return Err(Error::Protocol);
        }
        String::from_utf8(res.body).map_err(|_| Error::Protocol)
    }

    pub fn pages(&mut self, resource: &str) -> Result<Vec<Value>> {
        if !matches!(resource, "items" | "collections")
            && !resource
                .strip_prefix("items/")
                .and_then(|path| path.strip_suffix("/children"))
                .is_some_and(valid_key)
        {
            return Err(Error::Unsafe);
        }
        let mut rows = Vec::new();
        let mut keys = BTreeSet::new();
        let mut total = None;
        for page in 0..100 {
            let path = format!("{USER}{resource}");
            let response = self.get(
                &format!("{path}?start={}&limit={PAGE}", rows.len()),
                4 * 1024 * 1024,
            )?;
            if content_type(&response) != "application/json" {
                return Err(Error::Protocol);
            }
            let headers = &response.headers;
            if let Some(version) = headers.get("last-modified-version")
                && self.revision.version.get_or_insert_with(|| version.clone()) != version
            {
                return Err(Error::Changed);
            }
            let count = headers
                .get("total-results")
                .map(|s| s.parse::<usize>().map_err(|_| Error::Protocol))
                .transpose()?;
            if page > 0 && count != total {
                return Err(Error::Changed);
            }
            total = count;
            if count.is_some_and(|n| n > 100 * PAGE) {
                return Err(Error::Limit);
            }
            let values: Vec<Value> =
                serde_json::from_slice(&response.body).map_err(|_| Error::Protocol)?;
            let len = values.len();
            if len > PAGE {
                return Err(Error::Limit);
            }
            for value in values {
                let key = value["key"]
                    .as_str()
                    .filter(|s| valid_key(s))
                    .ok_or(Error::Protocol)?;
                if !value["data"].is_object()
                    || value["data"]["key"].as_str().is_some_and(|s| s != key)
                    || !keys.insert(key.to_owned())
                {
                    return Err(Error::Changed);
                }
                rows.push(value);
            }
            let mut next = false;
            // Zotero also includes an external rel="alternate". Ignore all
            // non-pagination relations and rebuild offsets locally.
            for link in headers.get("link").into_iter().flat_map(|s| s.split(',')) {
                let Some((url, rel)) = link.trim().split_once(';') else {
                    continue;
                };
                if matches!(rel.trim(), "rel=\"next\"" | "rel=next") {
                    let base = format!("<http://{}{path}?", self.host);
                    let start = rows.len();
                    if next
                        || (url != format!("{base}start={start}&limit={PAGE}>")
                            && url != format!("{base}limit={PAGE}&start={start}>"))
                    {
                        return Err(Error::Unsafe);
                    }
                    next = true;
                }
            }
            if let Some(n) = total {
                if rows.len() > n || (rows.len() == n && next) {
                    return Err(Error::Changed);
                }
                if rows.len() == n {
                    return Ok(rows);
                }
            } else if !next && len < PAGE {
                return Ok(rows);
            }
            if len == 0 {
                return Err(Error::Changed);
            }
        }
        Err(Error::Limit)
    }
}

fn content_type(res: &HttpResponse) -> &str {
    res.headers
        .get("content-type")
        .and_then(|s| s.split(';').next())
        .unwrap_or("")
        .trim()
}
pub fn valid_key(key: &str) -> bool {
    key.len() == 8
        && key
            .bytes()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}
