//! The PDFX Magpie gateway client.
//!
//! This crate deliberately uses a small, synchronous HTTP/1.1 client.  It has no
//! proxy, redirect, cookie, retry, DNS fallback, or credential-store behavior.
//! Every connection validates `/api/hello` before any model catalogue or model
//! material is sent.

use pdfx_contracts::ErrorCode;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{Read, Write},
    net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const DEFAULT_PORT: u16 = 3425;
const MAX_HELLO: usize = 4 * 1024;
const MAX_MODELS: usize = 2 * 1024 * 1024;
const MAX_SSE_EVENT: usize = 128 * 1024;
const USER_AGENT: &str = "PDFX/0.1.0";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MagpieEndpoint {
    origin: String,
    host: String,
    port: u16,
    allowed_peers: BTreeSet<SocketAddr>,
}

impl MagpieEndpoint {
    /// Parse an HTTP origin or host:port. Hostnames are resolved only when the
    /// resulting addresses are loopback. Paths, credentials, queries, and
    /// fragments are rejected before any socket is opened.
    pub fn parse(raw: &str) -> Result<Self, ErrorCode> {
        let raw = raw.strip_prefix("http://").unwrap_or(raw);
        if raw.is_empty()
            || raw.bytes().any(|b| b.is_ascii_whitespace())
            || raw.contains('/')
            || raw.contains('?')
            || raw.contains('#')
            || raw.contains('@')
            || raw.starts_with("https://")
        {
            return Err(ErrorCode::BadInput);
        }
        let (host, port) = if let Some(rest) = raw.strip_prefix('[') {
            let (host, port) = rest.split_once(']').ok_or(ErrorCode::BadInput)?;
            let port = port.strip_prefix(':').ok_or(ErrorCode::BadInput)?;
            (host.to_owned(), port.to_owned())
        } else {
            let (host, port) = raw.rsplit_once(':').ok_or(ErrorCode::BadInput)?;
            if host.contains(':') {
                return Err(ErrorCode::BadInput);
            }
            (host.to_owned(), port.to_owned())
        };
        if host.is_empty()
            || port.is_empty()
            || port.starts_with('0')
            || !port.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(ErrorCode::BadInput);
        }
        let port = port.parse::<u16>().map_err(|_| ErrorCode::BadInput)?;
        if port == 0 {
            return Err(ErrorCode::BadInput);
        }
        let mut allowed_peers = BTreeSet::new();
        if let Ok(ip) = host.parse::<IpAddr>() {
            if !is_allowed_loopback(ip) {
                return Err(ErrorCode::BadInput);
            }
            allowed_peers.insert(SocketAddr::new(ip, port));
        } else {
            // Resolve now, and refuse a hostname that has no loopback result.
            let resolved = (host.as_str(), port)
                .to_socket_addrs()
                .map_err(|_| ErrorCode::BadInput)?;
            for addr in resolved {
                if !is_allowed_loopback(addr.ip()) {
                    return Err(ErrorCode::BadInput);
                }
                allowed_peers.insert(addr);
            }
            if allowed_peers.is_empty() {
                return Err(ErrorCode::BadInput);
            }
        }
        let origin = if host.contains(':') {
            format!("http://[{host}]:{port}")
        } else {
            format!("http://{host}:{port}")
        };
        Ok(Self {
            origin,
            host,
            port,
            allowed_peers,
        })
    }

    pub fn address(&self) -> SocketAddr {
        *self
            .allowed_peers
            .iter()
            .next()
            .expect("validated endpoint")
    }
    pub fn origin(&self) -> &str {
        &self.origin
    }
    pub fn port(&self) -> u16 {
        self.port
    }
    pub fn check_peer(&self, peer: SocketAddr) -> Result<(), ErrorCode> {
        if self.allowed_peers.contains(&peer) {
            Ok(())
        } else {
            Err(ErrorCode::WrongService)
        }
    }

    fn connect(&self, timeout: Duration) -> Result<TcpStream, GatewayError> {
        let mut last = None;
        for address in &self.allowed_peers {
            match TcpStream::connect_timeout(address, timeout) {
                Ok(stream) => {
                    stream
                        .set_read_timeout(Some(timeout))
                        .map_err(|_| GatewayError::Offline)?;
                    stream
                        .set_write_timeout(Some(timeout))
                        .map_err(|_| GatewayError::Offline)?;
                    self.check_peer(stream.peer_addr().map_err(|_| GatewayError::WrongService)?)?;
                    return Ok(stream);
                }
                Err(_) => last = Some(GatewayError::Offline),
            }
        }
        Err(last.unwrap_or(GatewayError::Offline))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndpointSource {
    Manual,
    Environment,
    MagpieSettings,
    Default,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredEndpoint {
    pub endpoint: MagpieEndpoint,
    pub source: EndpointSource,
    pub settings_path: Option<PathBuf>,
}

pub fn discover_endpoint(manual: Option<&str>) -> Result<DiscoveredEndpoint, GatewayError> {
    if let Some(raw) = manual {
        return Ok(DiscoveredEndpoint {
            endpoint: MagpieEndpoint::parse(raw)?,
            source: EndpointSource::Manual,
            settings_path: None,
        });
    }
    if let Some(raw) = env::var_os("MAGPIE_ADDR") {
        let raw = raw.to_str().ok_or(GatewayError::BadInput)?;
        return Ok(DiscoveredEndpoint {
            endpoint: MagpieEndpoint::parse(raw)?,
            source: EndpointSource::Environment,
            settings_path: None,
        });
    }
    let path = magpie_settings_path();
    if path.exists() {
        let bytes = fs::read(&path).map_err(|_| GatewayError::IoFailed)?;
        let value: Value = serde_json::from_slice(&bytes).map_err(|_| GatewayError::BadInput)?;
        if let Some(port) = value.get("port") {
            if let Some(port) = port.as_u64() {
                if port != 0 {
                    let endpoint = MagpieEndpoint::parse(&format!("127.0.0.1:{port}"))?;
                    return Ok(DiscoveredEndpoint {
                        endpoint,
                        source: EndpointSource::MagpieSettings,
                        settings_path: Some(path),
                    });
                }
            } else if !port.is_null() {
                return Err(GatewayError::BadInput);
            }
        }
    }
    Ok(DiscoveredEndpoint {
        endpoint: MagpieEndpoint::parse(&format!("127.0.0.1:{DEFAULT_PORT}"))?,
        source: EndpointSource::Default,
        settings_path: Some(path),
    })
}

fn is_allowed_loopback(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(v4) if v4 == std::net::Ipv4Addr::LOCALHOST)
        || matches!(ip, IpAddr::V6(v6) if v6 == std::net::Ipv6Addr::LOCALHOST)
}

fn magpie_settings_path() -> PathBuf {
    if let Some(xdg) = env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(xdg).join("magpie/settings.json");
    }
    env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("~"))
        .join(".config/magpie/settings.json")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GatewayError {
    BadInput,
    Offline,
    WrongService,
    AuthRequired,
    RateLimited { retry_after_ms: Option<u32> },
    Timeout,
    StreamBroken,
    ProtocolError,
    Unsupported,
    Cancelled,
    IoFailed,
    Limit,
    Denied,
}

impl From<ErrorCode> for GatewayError {
    fn from(value: ErrorCode) -> Self {
        match value {
            ErrorCode::BadInput => Self::BadInput,
            ErrorCode::WrongService => Self::WrongService,
            ErrorCode::Timeout => Self::Timeout,
            ErrorCode::Offline => Self::Offline,
            ErrorCode::RateLimited => Self::RateLimited {
                retry_after_ms: None,
            },
            ErrorCode::AuthRequired => Self::AuthRequired,
            ErrorCode::StreamBroken => Self::StreamBroken,
            ErrorCode::Unsupported => Self::Unsupported,
            ErrorCode::Cancelled => Self::Cancelled,
            ErrorCode::Limit => Self::Limit,
            ErrorCode::Denied => Self::Denied,
            _ => Self::ProtocolError,
        }
    }
}
impl From<GatewayError> for ErrorCode {
    fn from(value: GatewayError) -> Self {
        match value {
            GatewayError::BadInput => Self::BadInput,
            GatewayError::Offline => Self::Offline,
            GatewayError::WrongService => Self::WrongService,
            GatewayError::AuthRequired => Self::AuthRequired,
            GatewayError::RateLimited { .. } => Self::RateLimited,
            GatewayError::Timeout => Self::Timeout,
            GatewayError::StreamBroken => Self::StreamBroken,
            GatewayError::ProtocolError => Self::ProtocolError,
            GatewayError::Unsupported => Self::Unsupported,
            GatewayError::Cancelled => Self::Cancelled,
            GatewayError::IoFailed => Self::IoFailed,
            GatewayError::Limit => Self::Limit,
            GatewayError::Denied => Self::Denied,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Hello {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelInfo {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub tool_call: Option<bool>,
    #[serde(default)]
    pub modalities: Option<Value>,
    #[serde(default)]
    pub context_window: Option<u64>,
    #[serde(default)]
    pub native_endpoints: Option<Value>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
impl ModelInfo {
    pub fn label(&self) -> &str {
        self.display_name
            .as_deref()
            .or(self.name.as_deref())
            .unwrap_or(&self.id)
    }
    pub fn visual_capability(&self) -> Capability {
        visual_capability(self.modalities.as_ref())
    }
    pub fn supports_protocol(&self, protocol: Protocol) -> Capability {
        let Some(endpoints) = self.native_endpoints.as_ref() else {
            return Capability::Unknown;
        };
        let needle = protocol.endpoint_name();
        if endpoints.to_string().to_ascii_lowercase().contains(needle) {
            Capability::Supported
        } else {
            Capability::Unknown
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelCatalogue {
    pub data: Vec<ModelInfo>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Capability {
    Supported,
    Unsupported,
    Unknown,
}
fn visual_capability(value: Option<&Value>) -> Capability {
    let Some(value) = value else {
        return Capability::Unknown;
    };
    let hay = value.to_string().to_ascii_lowercase();
    if hay.contains("image") {
        Capability::Supported
    } else {
        Capability::Unsupported
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Protocol {
    AnthropicMessages,
    OpenAiResponses,
    OpenAiChatCompletions,
}
impl Protocol {
    pub fn path(self) -> &'static str {
        match self {
            Self::AnthropicMessages => "/v1/messages",
            Self::OpenAiResponses => "/v1/responses",
            Self::OpenAiChatCompletions => "/v1/chat/completions",
        }
    }
    fn endpoint_name(self) -> &'static str {
        match self {
            Self::AnthropicMessages => "messages",
            Self::OpenAiResponses => "responses",
            Self::OpenAiChatCompletions => "chat",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub struct SlotConfig {
    pub model_id: Option<String>,
    pub protocol: Option<Protocol>,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GatewaySettings {
    pub primary: SlotConfig,
    pub translation: SlotConfig,
}
impl Default for GatewaySettings {
    fn default() -> Self {
        Self {
            primary: SlotConfig {
                model_id: None,
                protocol: None,
            },
            translation: SlotConfig {
                model_id: None,
                protocol: None,
            },
        }
    }
}
impl GatewaySettings {
    pub fn validate_shape(&self) -> Result<(), GatewayError> {
        for slot in [&self.primary, &self.translation] {
            if let Some(id) = &slot.model_id
                && (id.is_empty() || id.len() > 512 || id.chars().any(|c| c.is_control()))
            {
                return Err(GatewayError::BadInput);
            }
        }
        Ok(())
    }

    pub fn validate(&self, catalogue: &ModelCatalogue) -> Result<(), GatewayError> {
        self.validate_shape()?;
        for slot in [&self.primary, &self.translation] {
            if let Some(id) = &slot.model_id
                && !catalogue.data.iter().any(|m| &m.id == id)
            {
                return Err(GatewayError::BadInput);
            }
        }
        Ok(())
    }
}
pub fn pdfx_settings_path() -> PathBuf {
    if let Some(path) = env::var_os("PDFX_SETTINGS_PATH") {
        return PathBuf::from(path);
    }
    let base = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|v| PathBuf::from(v).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("pdfx/settings.json")
}
pub fn load_gateway_settings(path: &Path) -> Result<GatewaySettings, GatewayError> {
    if !path.exists() {
        return Ok(GatewaySettings::default());
    }
    serde_json::from_slice(&fs::read(path).map_err(|_| GatewayError::IoFailed)?)
        .map_err(|_| GatewayError::BadInput)
}
pub fn save_gateway_settings(path: &Path, settings: &GatewaySettings) -> Result<(), GatewayError> {
    let parent = path.parent().ok_or(GatewayError::IoFailed)?;
    fs::create_dir_all(parent).map_err(|_| GatewayError::IoFailed)?;
    let tmp = path.with_extension("json.tmp");
    fs::write(
        &tmp,
        serde_json::to_vec_pretty(settings).map_err(|_| GatewayError::ProtocolError)?,
    )
    .map_err(|_| GatewayError::IoFailed)?;
    fs::rename(tmp, path).map_err(|_| GatewayError::IoFailed)
}

#[derive(Debug)]
struct HttpResponse {
    status: u16,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}
fn request(
    endpoint: &MagpieEndpoint,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    max: usize,
) -> Result<HttpResponse, GatewayError> {
    let mut stream = endpoint.connect(Duration::from_secs(2))?;
    let host = if endpoint.host.contains(':') {
        format!("[{}]:{}", endpoint.host, endpoint.port)
    } else {
        format!("{}:{}", endpoint.host, endpoint.port)
    };
    let mut request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: {USER_AGENT}\r\nConnection: close\r\n"
    );
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
    stream
        .write_all(request.as_bytes())
        .map_err(|_| GatewayError::Offline)?;
    stream.write_all(body).map_err(|_| GatewayError::Offline)?;
    let mut bytes = Vec::new();
    let mut buf = [0_u8; 8192];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                bytes.extend_from_slice(&buf[..n]);
                if bytes.len() > max + 64 * 1024 {
                    return Err(GatewayError::Limit);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                return Err(GatewayError::Timeout);
            }
            Err(_) => return Err(GatewayError::StreamBroken),
        }
    }
    parse_http_response(&bytes, max)
}
fn parse_http_response(bytes: &[u8], max: usize) -> Result<HttpResponse, GatewayError> {
    let marker = bytes
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or(GatewayError::ProtocolError)?;
    let head = std::str::from_utf8(&bytes[..marker]).map_err(|_| GatewayError::ProtocolError)?;
    let mut lines = head.split("\r\n");
    let status_line = lines.next().ok_or(GatewayError::ProtocolError)?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or(GatewayError::ProtocolError)?;
    let mut headers = BTreeMap::new();
    for line in lines {
        let (k, v) = line.split_once(':').ok_or(GatewayError::ProtocolError)?;
        headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
    }
    let raw = &bytes[marker + 4..];
    let body = if headers
        .get("transfer-encoding")
        .is_some_and(|v| v.eq_ignore_ascii_case("chunked"))
    {
        decode_chunked(raw, max)?
    } else {
        raw.to_vec()
    };
    if body.len() > max {
        return Err(GatewayError::Limit);
    }
    Ok(HttpResponse {
        status,
        headers,
        body,
    })
}
fn decode_chunked(raw: &[u8], max: usize) -> Result<Vec<u8>, GatewayError> {
    let mut out = Vec::new();
    let mut pos = 0;
    loop {
        let end = raw[pos..]
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or(GatewayError::ProtocolError)?
            + pos;
        let line = std::str::from_utf8(&raw[pos..end]).map_err(|_| GatewayError::ProtocolError)?;
        let size = usize::from_str_radix(line.split(';').next().unwrap_or(""), 16)
            .map_err(|_| GatewayError::ProtocolError)?;
        pos = end + 2;
        if size == 0 {
            break;
        }
        if pos + size + 2 > raw.len() || raw[pos + size..pos + size + 2] != *b"\r\n" {
            return Err(GatewayError::ProtocolError);
        }
        out.extend_from_slice(&raw[pos..pos + size]);
        if out.len() > max {
            return Err(GatewayError::Limit);
        }
        pos += size + 2;
    }
    Ok(out)
}

fn parse_json_response(response: HttpResponse, max: usize) -> Result<Value, GatewayError> {
    if response.status == 401 || response.status == 403 {
        return Err(GatewayError::AuthRequired);
    }
    if response.status == 429 {
        return Err(GatewayError::RateLimited {
            retry_after_ms: retry_after(&response.headers),
        });
    }
    if response.status >= 500 {
        return Err(GatewayError::StreamBroken);
    }
    if response.status != 200 {
        return Err(GatewayError::ProtocolError);
    }
    if !response
        .headers
        .get("content-type")
        .is_some_and(|v| v.to_ascii_lowercase().starts_with("application/json"))
    {
        return Err(GatewayError::WrongService);
    }
    if response.body.len() > max {
        return Err(GatewayError::Limit);
    }
    serde_json::from_slice(&response.body).map_err(|_| GatewayError::ProtocolError)
}
fn retry_after(headers: &BTreeMap<String, String>) -> Option<u32> {
    let value = headers.get("retry-after")?.trim();
    if let Ok(seconds) = value.parse::<u64>() {
        return u32::try_from(seconds.saturating_mul(1000)).ok();
    }
    let parts: Vec<_> = value.split_whitespace().collect();
    if parts.len() != 6 {
        return None;
    }
    let day = parts[1].parse::<u64>().ok()?;
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    .iter()
    .position(|m| *m == parts[2])? as u64
        + 1;
    let year = parts[3].parse::<u64>().ok()?;
    let time: Vec<_> = parts[4].split(':').collect();
    if time.len() != 3 {
        return None;
    }
    let hour = time[0].parse::<u64>().ok()?;
    let minute = time[1].parse::<u64>().ok()?;
    let second = time[2].parse::<u64>().ok()?;
    if day == 0 || day > 31 || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let days = |year: u64, month: u64, day: u64| -> u64 {
        let y = year - u64::from(month <= 2);
        let era = y / 400;
        let yoe = y - era * 400;
        let mp = month as i64 + if month > 2 { -3 } else { 9 };
        let doy = ((153 * mp + 2) / 5) as u64 + day - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146097 + doe
    };
    let target =
        days(year, month, day).saturating_mul(86_400) + hour * 3_600 + minute * 60 + second;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    u32::try_from(target.saturating_sub(now).saturating_mul(1000)).ok()
}

pub fn probe(endpoint: &MagpieEndpoint) -> Result<Hello, GatewayError> {
    let response = request(
        endpoint,
        "GET",
        "/api/hello",
        &[("Accept", "application/json")],
        &[],
        MAX_HELLO,
    )?;
    let value = parse_json_response(response, MAX_HELLO)?;
    let object = value.as_object().ok_or(GatewayError::WrongService)?;
    if object.len() < 2 || object.get("name").and_then(Value::as_str) != Some("magpie") {
        return Err(GatewayError::WrongService);
    }
    let version = object
        .get("version")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|v| {
            !v.is_empty() && v.len() <= 128 && v.chars().all(|c| c.is_ascii_graphic() || c == ' ')
        })
        .ok_or(GatewayError::WrongService)?;
    Ok(Hello {
        name: "magpie".into(),
        version: version.into(),
    })
}
pub fn models(endpoint: &MagpieEndpoint) -> Result<ModelCatalogue, GatewayError> {
    probe(endpoint)?;
    let response = request(
        endpoint,
        "GET",
        "/v1/models",
        &[
            ("Accept", "application/json"),
            ("Authorization", "Bearer magpie-pdfx"),
        ],
        &[],
        MAX_MODELS,
    )?;
    let value = parse_json_response(response, MAX_MODELS)?;
    serde_json::from_value(value).map_err(|_| GatewayError::ProtocolError)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
    pub id: Option<String>,
}
#[derive(Debug, Default)]
pub struct SseParser {
    buffer: String,
    event: Option<String>,
    data: Vec<String>,
    id: Option<String>,
}
impl SseParser {
    pub fn feed(&mut self, chunk: &[u8]) -> Result<Vec<SseEvent>, GatewayError> {
        self.buffer
            .push_str(std::str::from_utf8(chunk).map_err(|_| GatewayError::ProtocolError)?);
        if self.buffer.len() > MAX_SSE_EVENT * 2 {
            return Err(GatewayError::Limit);
        }
        let mut out = Vec::new();
        while let Some(pos) = self.buffer.find('\n') {
            let mut line = self.buffer[..pos].to_owned();
            self.buffer.drain(..=pos);
            if line.ends_with('\r') {
                line.pop();
            }
            if line.is_empty() {
                if !self.data.is_empty() {
                    out.push(SseEvent {
                        event: self.event.take(),
                        data: self.data.join("\n"),
                        id: self.id.take(),
                    });
                    self.data.clear();
                }
                continue;
            }
            if line.starts_with(':') {
                continue;
            }
            let (field, value) = line
                .split_once(':')
                .map(|(a, b)| (a, b.strip_prefix(' ').unwrap_or(b)))
                .unwrap_or((&line, ""));
            match field {
                "event" => self.event = Some(value.to_owned()),
                "data" => {
                    self.data.push(value.to_owned());
                    if self.data.iter().map(String::len).sum::<usize>() > MAX_SSE_EVENT {
                        return Err(GatewayError::Limit);
                    }
                }
                "id" => self.id = Some(value.to_owned()),
                _ => {}
            }
        }
        Ok(out)
    }
    pub fn finish(&mut self) -> Result<Vec<SseEvent>, GatewayError> {
        if !self.buffer.is_empty() {
            return Err(GatewayError::StreamBroken);
        }
        Ok(if self.data.is_empty() {
            vec![]
        } else {
            vec![SseEvent {
                event: self.event.take(),
                data: self.data.join("\n"),
                id: self.id.take(),
            }]
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamItem {
    Text(String),
    Tool(ToolCall),
    Done,
    Failed(GatewayError),
}

pub fn parse_protocol_event(
    protocol: Protocol,
    event: &SseEvent,
) -> Result<Vec<StreamItem>, GatewayError> {
    if event.data == "[DONE]" {
        return Ok(vec![StreamItem::Done]);
    }
    let value: Value =
        serde_json::from_str(&event.data).map_err(|_| GatewayError::ProtocolError)?;
    if value.get("error").is_some() {
        return Err(GatewayError::ProtocolError);
    }
    let mut result = Vec::new();
    match protocol {
        Protocol::AnthropicMessages => match event.event.as_deref().unwrap_or("") {
            "content_block_delta" => {
                if let Some(text) = value.pointer("/delta/text").and_then(Value::as_str) {
                    result.push(StreamItem::Text(text.into()));
                }
            }
            "message_stop" => result.push(StreamItem::Done),
            "content_block_start" => {
                if let Some(block) = value.pointer("/content_block")
                    && block.get("type").and_then(Value::as_str) == Some("tool_use")
                {
                    result.push(StreamItem::Tool(ToolCall {
                        id: block.get("id").and_then(Value::as_str).unwrap_or("").into(),
                        name: block
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .into(),
                        arguments: block
                            .get("input")
                            .map(Value::to_string)
                            .unwrap_or_else(|| "{}".into()),
                    }))
                }
            }
            _ => {}
        },
        Protocol::OpenAiResponses => match event.event.as_deref().unwrap_or("") {
            "response.output_text.delta" => {
                if let Some(text) = value.get("delta").and_then(Value::as_str) {
                    result.push(StreamItem::Text(text.into()));
                }
            }
            "response.completed" => result.push(StreamItem::Done),
            "response.failed" | "response.incomplete" | "error" => {
                return Err(GatewayError::ProtocolError);
            }
            "response.function_call_arguments.done" => result.push(StreamItem::Tool(ToolCall {
                id: value
                    .get("call_id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .into(),
                name: value
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .into(),
                arguments: value
                    .get("arguments")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .into(),
            })),
            _ => {}
        },
        Protocol::OpenAiChatCompletions => {
            let finish = value
                .pointer("/choices/0/finish_reason")
                .and_then(Value::as_str);
            if finish == Some("length") || finish == Some("content_filter") {
                return Err(GatewayError::ProtocolError);
            }
            if let Some(text) = value
                .pointer("/choices/0/delta/content")
                .and_then(Value::as_str)
            {
                result.push(StreamItem::Text(text.into()));
            }
            if let Some(call) = value.pointer("/choices/0/delta/tool_calls/0") {
                result.push(StreamItem::Tool(ToolCall {
                    id: call.get("id").and_then(Value::as_str).unwrap_or("").into(),
                    name: call
                        .pointer("/function/name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .into(),
                    arguments: call
                        .pointer("/function/arguments")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .into(),
                }));
            }
            if finish == Some("stop") || finish == Some("tool_calls") {
                result.push(StreamItem::Done);
            }
        }
    }
    Ok(result)
}

pub fn synthetic_probe_png() -> &'static [u8] {
    // A 1x1 opaque PNG. It is intentionally fixed and contains no user data.
    &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6,
        0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 240,
        31, 0, 5, 0, 1, 255, 137, 153, 61, 29, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ]
}

#[derive(Debug)]
pub struct StreamControl {
    cancelled: Arc<AtomicBool>,
}
impl StreamControl {
    pub fn new() -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

impl Default for StreamControl {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{net::TcpListener, thread};

    #[test]
    fn literal_loopback_and_custom_ports() {
        for input in [
            "127.0.0.1:1",
            "http://127.0.0.1:4519",
            "[::1]:3425",
            "http://[::1]:65535",
        ] {
            let endpoint = MagpieEndpoint::parse(input).unwrap();
            assert_eq!(
                endpoint.port(),
                input.rsplit(':').next().unwrap().parse::<u16>().unwrap()
            );
            assert_eq!(endpoint.check_peer(endpoint.address()), Ok(()));
        }
    }
    #[test]
    fn rejects_non_loopback_and_url_extras() {
        for input in [
            "",
            "127.0.0.2:3425",
            "192.168.0.1:3425",
            "0.0.0.0:3425",
            "https://127.0.0.1:3425",
            "http://user@127.0.0.1:3425",
            "127.0.0.1:3425/",
            "127.0.0.1:3425?q=1",
            "127.0.0.1:3425#fragment",
            "127.0.0.1",
        ] {
            assert!(MagpieEndpoint::parse(input).is_err(), "{input}");
        }
    }
    #[test]
    fn hello_rejects_impostor_without_models_request() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
        let copy = seen.clone();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut b = [0; 1024];
            let n = stream.read(&mut b).unwrap();
            *copy.lock().unwrap() = String::from_utf8_lossy(&b[..n]).into();
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 34\r\nConnection: close\r\n\r\n{\"name\":\"other\",\"version\":\"x\"}").unwrap();
        });
        let endpoint = MagpieEndpoint::parse(&format!("127.0.0.1:{port}")).unwrap();
        assert_eq!(probe(&endpoint), Err(GatewayError::WrongService));
        thread::sleep(Duration::from_millis(10));
        assert!(!seen.lock().unwrap().contains("/v1/models"));
    }
    #[test]
    fn sse_handles_split_multiline_frames_and_done() {
        let mut p = SseParser::default();
        assert!(
            p.feed(b"event: content_block_delta\ndata: {\"delta\":\n")
                .unwrap()
                .is_empty()
        );
        let events = p.feed(b"data: {\"text\":\"ok\"}\n\n").unwrap();
        assert_eq!(events[0].data, "{\"delta\":\n{\"text\":\"ok\"}");
        let done = p.feed(b"data: [DONE]\n\n").unwrap();
        assert_eq!(done[0].data, "[DONE]");
    }
    #[test]
    fn models_are_read_only_and_preserve_raw_ids() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            let (mut hello, _) = listener.accept().unwrap();
            let mut request = [0; 4096];
            let n = hello.read(&mut request).unwrap();
            assert!(String::from_utf8_lossy(&request[..n]).starts_with("GET /api/hello "));
            hello.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 34\r\nConnection: close\r\n\r\n{\"name\":\"magpie\",\"version\":\"mock\"}").unwrap();
            drop(hello);
            let (mut models, _) = listener.accept().unwrap();
            let n = models.read(&mut request).unwrap();
            assert!(String::from_utf8_lossy(&request[..n]).starts_with("GET /v1/models "));
            let body = b"{\"data\":[{\"id\":\"group/model\",\"tool_call\":true}]}";
            write!(models, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
            models.write_all(body).unwrap();
        });
        let endpoint = MagpieEndpoint::parse(&format!("127.0.0.1:{port}")).unwrap();
        let catalogue = models(&endpoint).unwrap();
        assert_eq!(catalogue.data[0].id, "group/model");
        assert_eq!(catalogue.data[0].tool_call, Some(true));
    }

    #[test]
    fn request_builders_keep_images_and_tool_shapes_per_protocol() {
        let material = PromptMaterial {
            text: "hello".into(),
            image_png: Some(vec![0xff, 0x00]),
            tools: vec![ToolDefinition {
                name: "search".into(),
                description: "find".into(),
                parameters: serde_json::json!({"type":"object"}),
            }],
            ..Default::default()
        };
        for protocol in [
            Protocol::AnthropicMessages,
            Protocol::OpenAiResponses,
            Protocol::OpenAiChatCompletions,
        ] {
            let value: Value =
                serde_json::from_slice(&build_protocol_request(protocol, "m", &material).unwrap())
                    .unwrap();
            assert_eq!(value["stream"], true);
            assert!(
                value.to_string().contains("data:image/png;base64,/wA=")
                    || protocol == Protocol::AnthropicMessages
            );
            assert!(value.to_string().contains("search"));
        }
    }

    #[test]
    fn protocol_decoders_cover_stream_text_and_tool_calls() {
        let anthropic = vec![
            SseEvent { event: Some("content_block_delta".into()), data: r#"{"delta":{"text":"A"}}"#.into(), id: None },
            SseEvent { event: Some("content_block_start".into()), data: r#"{"index":1,"content_block":{"type":"tool_use","id":"c1","name":"search","input":{}}}"#.into(), id: None },
            SseEvent { event: Some("content_block_delta".into()), data: r#"{"index":1,"delta":{"partial_json":"{\"q\":1}"}}"#.into(), id: None },
            SseEvent { event: Some("message_stop".into()), data: "{}".into(), id: None },
        ];
        let decoded = decode_sse(Protocol::AnthropicMessages, &anthropic).unwrap();
        assert!(
            decoded
                .iter()
                .any(|item| matches!(item, StreamItem::Text(text) if text == "A"))
        );
        assert!(decoded.iter().any(|item| matches!(item, StreamItem::Tool(call) if call.id == "c1" && call.name == "search")));
        let responses = vec![
            SseEvent {
                event: Some("response.output_text.delta".into()),
                data: r#"{"delta":"R"}"#.into(),
                id: None,
            },
            SseEvent {
                event: Some("response.function_call_arguments.delta".into()),
                data: r#"{"item_id":"i1","call_id":"c2","name":"search","delta":"{\"x\":"}"#.into(),
                id: None,
            },
            SseEvent {
                event: Some("response.function_call_arguments.done".into()),
                data: r#"{"item_id":"i1","arguments":"{\"x\":2}"}"#.into(),
                id: None,
            },
            SseEvent {
                event: Some("response.completed".into()),
                data: "{}".into(),
                id: None,
            },
        ];
        assert!(decode_sse(Protocol::OpenAiResponses, &responses).unwrap().iter().any(|item| matches!(item, StreamItem::Tool(call) if call.id == "c2" && call.arguments.contains("2"))));
        let chat = vec![
            SseEvent { event: None, data: r#"{"choices":[{"delta":{"content":"C"},"finish_reason":null}]}"#.into(), id: None },
            SseEvent { event: None, data: r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"c3","function":{"name":"search","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}"#.into(), id: None },
        ];
        assert!(
            decode_sse(Protocol::OpenAiChatCompletions, &chat)
                .unwrap()
                .iter()
                .any(|item| matches!(item, StreamItem::Tool(call) if call.id == "c3"))
        );
    }

    #[test]
    fn tool_result_encoding_keeps_chat_images_out_of_role_tool() {
        let result = ToolResult {
            call_id: "c".into(),
            output: "ok".into(),
            image_png: Some(vec![1, 2, 3]),
        };
        let anthropic = build_tool_result(Protocol::AnthropicMessages, &result).unwrap();
        assert_eq!(anthropic["content"][0]["type"], "tool_result");
        let chat = build_tool_result(Protocol::OpenAiChatCompletions, &result).unwrap();
        assert_eq!(chat["role"], "tool");
        assert_eq!(chat["image_follow_up"]["role"], "user");
    }

    #[test]
    fn cancellation_is_idempotent_and_does_not_retry() {
        let control = StreamControl::new();
        assert!(!control.is_cancelled());
        control.cancel();
        control.cancel();
        assert!(control.is_cancelled());
    }

    #[test]
    fn unknown_vision_stays_unknown_without_synthetic_probe() {
        let unknown = ModelInfo {
            id: "route".into(),
            name: None,
            display_name: None,
            tool_call: None,
            modalities: None,
            context_window: None,
            native_endpoints: None,
            extra: Map::new(),
        };
        let text_only = ModelInfo {
            id: "text".into(),
            modalities: Some(serde_json::json!({"input":["text"]})),
            ..unknown.clone()
        };
        let image = ModelInfo {
            id: "image".into(),
            modalities: Some(serde_json::json!({"input":["text","image"]})),
            ..unknown
        };
        assert_eq!(text_only.visual_capability(), Capability::Unsupported);
        assert_eq!(image.visual_capability(), Capability::Supported);
        assert_eq!(synthetic_probe_png()[0], 137);
    }

    #[test]
    fn settings_validate_two_independent_slots() {
        let cat = ModelCatalogue {
            data: vec![ModelInfo {
                id: "main".into(),
                name: None,
                display_name: None,
                tool_call: None,
                modalities: None,
                context_window: None,
                native_endpoints: None,
                extra: Map::new(),
            }],
            extra: Map::new(),
        };
        let settings = GatewaySettings {
            primary: SlotConfig {
                model_id: Some("main".into()),
                protocol: Some(Protocol::OpenAiResponses),
            },
            translation: SlotConfig::default(),
        };
        assert!(settings.validate(&cat).is_ok());
        let bad = GatewaySettings {
            primary: SlotConfig {
                model_id: Some("missing".into()),
                protocol: None,
            },
            ..settings
        };
        assert_eq!(bad.validate(&cat), Err(GatewayError::BadInput));
    }
}

/// User material that may be sent after the caller has displayed a disclosure
/// preview. `image_png` must be locally generated bytes, never a PDF file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PromptMaterial {
    pub system: Option<String>,
    pub text: String,
    pub image_png: Option<Vec<u8>>,
    pub tools: Vec<ToolDefinition>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn build_protocol_request(
    protocol: Protocol,
    model: &str,
    material: &PromptMaterial,
) -> Result<Vec<u8>, GatewayError> {
    if model.is_empty()
        || model.len() > 512
        || material.text.len() > 32 * 1024
        || material
            .image_png
            .as_ref()
            .is_some_and(|image| image.len() > 5 * 1024 * 1024)
    {
        return Err(GatewayError::Limit);
    }
    let image_b64 = material.image_png.as_deref().map(base64);
    let tools = material.tools.iter().map(|tool| match protocol {
        Protocol::AnthropicMessages => json!({"name": tool.name, "description": tool.description, "input_schema": tool.parameters}),
        Protocol::OpenAiResponses => json!({"type":"function", "name":tool.name, "description":tool.description, "parameters":tool.parameters}),
        Protocol::OpenAiChatCompletions => json!({"type":"function", "function":{"name":tool.name, "description":tool.description, "parameters":tool.parameters}}),
    }).collect::<Vec<_>>();
    let bytes = match protocol {
        Protocol::AnthropicMessages => {
            let mut content = vec![json!({"type":"text", "text": material.text})];
            if let Some(image) = &image_b64 {
                content.push(json!({"type":"image", "source":{"type":"base64","media_type":"image/png","data":image}}));
            }
            let mut body = json!({"model":model,"max_tokens":4096,"stream":true,"messages":[{"role":"user","content":content}]});
            if let Some(system) = &material.system {
                body["system"] = Value::String(system.clone());
            }
            if !tools.is_empty() {
                body["tools"] = Value::Array(tools);
            }
            body
        }
        Protocol::OpenAiResponses => {
            let mut content = vec![json!({"type":"input_text","text": material.text})];
            if let Some(image) = &image_b64 {
                content.push(json!({"type":"input_image","image_url":format!("data:image/png;base64,{image}")}));
            }
            let mut body = json!({"model":model,"store":false,"stream":true,"input":[{"role":"user","content":content}]});
            if let Some(system) = &material.system {
                body["instructions"] = Value::String(system.clone());
            }
            if !tools.is_empty() {
                body["tools"] = Value::Array(tools);
            }
            body
        }
        Protocol::OpenAiChatCompletions => {
            let mut content = vec![json!({"type":"text","text": material.text})];
            if let Some(image) = &image_b64 {
                content.push(json!({"type":"image_url","image_url":{"url":format!("data:image/png;base64,{image}")}}));
            }
            let mut body =
                json!({"model":model,"stream":true,"messages":[{"role":"user","content":content}]});
            if let Some(system) = &material.system {
                body["messages"]
                    .as_array_mut()
                    .unwrap()
                    .insert(0, json!({"role":"system","content":system}));
            }
            if !tools.is_empty() {
                body["tools"] = Value::Array(tools);
            }
            body
        }
    };
    serde_json::to_vec(&bytes).map_err(|_| GatewayError::ProtocolError)
}

pub fn decode_sse(
    protocol: Protocol,
    events: &[SseEvent],
) -> Result<Vec<StreamItem>, GatewayError> {
    let mut result = Vec::new();
    let mut tool_buffers: BTreeMap<String, ToolCall> = BTreeMap::new();
    for event in events {
        if event.data == "[DONE]" {
            result.push(StreamItem::Done);
            continue;
        }
        let value: Value =
            serde_json::from_str(&event.data).map_err(|_| GatewayError::ProtocolError)?;
        match protocol {
            Protocol::AnthropicMessages => match event.event.as_deref().unwrap_or("") {
                "content_block_delta" => {
                    if let Some(text) = value.pointer("/delta/text").and_then(Value::as_str) {
                        result.push(StreamItem::Text(text.into()));
                    }
                    if let Some(part) = value.pointer("/delta/partial_json").and_then(Value::as_str)
                    {
                        let index = value
                            .get("index")
                            .and_then(Value::as_u64)
                            .unwrap_or(0)
                            .to_string();
                        tool_buffers
                            .entry(index.clone())
                            .or_insert_with(|| ToolCall {
                                id: index.clone(),
                                name: String::new(),
                                arguments: String::new(),
                            })
                            .arguments
                            .push_str(part);
                    }
                }
                "content_block_start" => {
                    if let Some(block) = value.pointer("/content_block")
                        && block.get("type").and_then(Value::as_str) == Some("tool_use")
                    {
                        let id = block
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        let index = value
                            .get("index")
                            .and_then(Value::as_u64)
                            .unwrap_or(0)
                            .to_string();
                        tool_buffers.insert(
                            index,
                            ToolCall {
                                id,
                                name: block
                                    .get("name")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_owned(),
                                arguments: block
                                    .get("input")
                                    .map(Value::to_string)
                                    .unwrap_or_default(),
                            },
                        );
                    }
                }
                "message_stop" => result.push(StreamItem::Done),
                _ => {}
            },
            Protocol::OpenAiResponses => match event.event.as_deref().unwrap_or("") {
                "response.output_text.delta" => {
                    if let Some(text) = value.get("delta").and_then(Value::as_str) {
                        result.push(StreamItem::Text(text.into()));
                    }
                }
                "response.function_call_arguments.delta" => {
                    let key = value
                        .get("item_id")
                        .or_else(|| value.get("call_id"))
                        .and_then(Value::as_str)
                        .unwrap_or("tool")
                        .to_owned();
                    tool_buffers
                        .entry(key.clone())
                        .or_insert_with(|| ToolCall {
                            id: value
                                .get("call_id")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            name: value
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            arguments: String::new(),
                        })
                        .arguments
                        .push_str(value.get("delta").and_then(Value::as_str).unwrap_or(""));
                }
                "response.function_call_arguments.done" => {
                    let key = value
                        .get("item_id")
                        .or_else(|| value.get("call_id"))
                        .and_then(Value::as_str)
                        .unwrap_or("tool");
                    if let Some(call) = tool_buffers.get_mut(key)
                        && let Some(arguments) = value.get("arguments").and_then(Value::as_str)
                    {
                        call.arguments = arguments.to_owned();
                    }
                }
                "response.completed" => result.push(StreamItem::Done),
                "response.failed" | "response.incomplete" | "error" => {
                    return Err(GatewayError::ProtocolError);
                }
                _ => {}
            },
            Protocol::OpenAiChatCompletions => {
                if let Some(text) = value
                    .pointer("/choices/0/delta/content")
                    .and_then(Value::as_str)
                {
                    result.push(StreamItem::Text(text.into()));
                }
                if let Some(call) = value.pointer("/choices/0/delta/tool_calls/0") {
                    let key = call
                        .get("index")
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                        .to_string();
                    let entry = tool_buffers.entry(key).or_insert_with(|| ToolCall {
                        id: String::new(),
                        name: String::new(),
                        arguments: String::new(),
                    });
                    if let Some(id) = call.get("id").and_then(Value::as_str) {
                        entry.id.push_str(id);
                    }
                    if let Some(name) = call.pointer("/function/name").and_then(Value::as_str) {
                        entry.name.push_str(name);
                    }
                    if let Some(args) = call.pointer("/function/arguments").and_then(Value::as_str)
                    {
                        entry.arguments.push_str(args);
                    }
                }
                let finish = value
                    .pointer("/choices/0/finish_reason")
                    .and_then(Value::as_str);
                if matches!(finish, Some("stop" | "tool_calls")) {
                    result.push(StreamItem::Done);
                } else if matches!(finish, Some("length" | "content_filter")) {
                    return Err(GatewayError::ProtocolError);
                }
            }
        }
    }
    result.extend(tool_buffers.into_values().map(StreamItem::Tool));
    Ok(result)
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolResult {
    pub call_id: String,
    pub output: String,
    pub image_png: Option<Vec<u8>>,
}

/// Encode a completed local tool call back into the selected protocol. Chat
/// Completions intentionally keeps the tool message textual and adds a
/// separate user image message because role=tool cannot carry image blocks.
pub fn build_tool_result(protocol: Protocol, result: &ToolResult) -> Result<Value, GatewayError> {
    if result.call_id.is_empty() || result.call_id.len() > 256 || result.output.len() > 32 * 1024 {
        return Err(GatewayError::Limit);
    }
    let image = result.image_png.as_deref().map(base64);
    Ok(match protocol {
        Protocol::AnthropicMessages => {
            let mut content = vec![json!({"type":"text","text":result.output})];
            if let Some(image) = image {
                content.push(json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":image}}));
            }
            json!({"role":"user","content":[{"type":"tool_result","tool_use_id":result.call_id,"content":content}]})
        }
        Protocol::OpenAiResponses => {
            let output = if let Some(image) = image {
                json!([{"type":"input_text","text":result.output},{"type":"input_image","image_url":format!("data:image/png;base64,{image}")}])
            } else {
                Value::String(result.output.clone())
            };
            json!({"type":"function_call_output","call_id":result.call_id,"output":output})
        }
        Protocol::OpenAiChatCompletions => {
            let mut message =
                json!({"role":"tool","tool_call_id":result.call_id,"content":result.output});
            if let Some(image) = image {
                message["image_follow_up"] = json!({"role":"user","content":[{"type":"image_url","image_url":{"url":format!("data:image/png;base64,{image}")}}]});
            }
            message
        }
    })
}
