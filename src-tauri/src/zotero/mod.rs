//! Opt-in, read-only Zotero source. Only serializable projections leave Rust.
mod api;
mod storage;
#[cfg(test)]
mod tests;
use api::{Client, Revision, valid_key};
use pdfx_contracts::ErrorCode;
use pdfx_library::{
    Metadata, PaperLibrary,
    metadata::{first_author, safe, year},
};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use storage::{Attachment, Storage, valid_name};
use tauri::{Emitter, State, WebviewWindow};

#[derive(Debug, Serialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Error {
    Offline,
    Disabled,
    Timeout,
    Protocol,
    Redirect,
    Unsafe,
    Limit,
    Request,
    Server,
    Changed,
    Storage,
    Missing,
    Size,
    InvalidPdf,
    Busy,
    Cancelled,
}
type Result<T> = std::result::Result<T, Error>;

#[derive(Serialize)]
pub struct Collection {
    key: String,
    name: String,
}
#[derive(Serialize)]
pub struct Item {
    key: String,
    title: String,
    authors: Vec<String>,
    #[serde(rename = "firstAuthor")]
    first_author: Option<String>,
    venue: String,
    year: String,
    doi: String,
    arxiv: String,
    tags: Vec<String>,
    collections: Vec<String>,
}
#[derive(Serialize)]
pub struct Catalog {
    collections: Vec<Collection>,
    items: Vec<Item>,
    authorized: bool,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct File {
    key: String,
    name: String,
    doc_id: Option<String>,
    error: Option<Error>,
}

fn text(v: &Value) -> String {
    let t = v.as_str().unwrap_or("").trim();
    if !safe(t) {
        return String::new();
    }
    let display: String = t.chars().filter(|c| !c.is_control()).take(512).collect();
    if safe(&display) {
        display
    } else {
        String::new()
    }
}
fn array(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn item(row: &Value) -> Option<Item> {
    let data = &row["data"];
    let kind = data["itemType"].as_str()?;
    if matches!(kind, "note" | "annotation")
        || kind == "attachment" && (data["parentItem"].is_string() || attachment(data).is_none())
    {
        return None;
    }
    let mut arxiv = String::new();
    for field in ["arXiv", "archiveID", "archiveLocation", "url", "extra"] {
        for line in data[field].as_str().unwrap_or("").lines() {
            let line = line.trim();
            let lower = line.to_ascii_lowercase();
            if [
                "arxiv:",
                "http://arxiv.org/",
                "https://arxiv.org/",
                "https://www.arxiv.org/",
            ]
            .iter()
            .any(|prefix| lower.starts_with(prefix))
                || field == "arXiv"
                || (matches!(field, "archiveID" | "archiveLocation")
                    && text(&data["archive"]).eq_ignore_ascii_case("arxiv"))
            {
                arxiv = text(&Value::String(line.into()));
                break;
            }
        }
        if !arxiv.is_empty() {
            break;
        }
    }
    let year = [&row["meta"]["parsedDate"], &data["date"]]
        .iter()
        .find_map(|v| {
            v.as_str()?
                .split(|c: char| !c.is_ascii_digit())
                .find(|s| year(s).is_some())
        })
        .unwrap_or_default()
        .to_owned();
    let authors: Vec<String> = array(&data["creators"])
        .filter(|c| {
            matches!(
                c["creatorType"].as_str(),
                Some("author" | "bookAuthor") | None
            )
        })
        .map(|c| {
            if c["name"].is_string() {
                text(&c["name"])
            } else {
                format!("{} {}", text(&c["firstName"]), text(&c["lastName"]))
                    .trim()
                    .to_owned()
            }
        })
        .filter(|s| !s.is_empty())
        .collect();
    let title = text(&data["title"]);
    Some(Item {
        key: text(&row["key"]),
        title: if title.is_empty() {
            "未命名文献".into()
        } else {
            title
        },
        first_author: authors.iter().find_map(|a| first_author(a)),
        venue: ["publicationTitle", "proceedingsTitle", "conferenceName"]
            .into_iter()
            .map(|key| text(&data[key]))
            .find(|v| !v.is_empty() && !v.eq_ignore_ascii_case("unknown"))
            .unwrap_or_default(),
        authors,
        year,
        doi: if data["DOI"].as_str().is_some_and(|d| !d.is_empty()) {
            text(&data["DOI"])
        } else {
            data["extra"]
                .as_str()
                .unwrap_or_default()
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.trim()
                        .eq_ignore_ascii_case("doi")
                        .then(|| text(&Value::String(value.trim().to_owned())))
                })
                .unwrap_or_default()
        },
        arxiv,
        tags: array(&data["tags"])
            .map(|v| text(&v["tag"]))
            .filter(|s| !s.is_empty())
            .collect(),
        collections: array(&data["collections"])
            .map(text)
            .filter(|s| valid_key(s))
            .collect(),
    })
}
fn attachment(data: &Value) -> Option<String> {
    let name = data["filename"].as_str()?;
    (data["itemType"] == "attachment"
        && data["contentType"] == "application/pdf"
        && valid_name(name)
        && matches!(
            data["linkMode"].as_str(),
            Some("imported_file" | "imported_url") | None
        ))
    .then(|| name.into())
}

#[derive(Default)]
struct Session {
    storage: Option<Storage>,
    revision: Revision,
    // Standalone PDFs have a filename here. Regular items require /children.
    items: BTreeMap<String, Option<String>>,
    metadata: BTreeMap<String, Metadata>,
    parent: BTreeMap<String, String>,
    grants: BTreeMap<String, (String, Attachment)>,
}
#[derive(Default, Clone)]
pub struct Source(Arc<Mutex<Session>>);

fn client() -> Result<Client> {
    let port = 23119;
    #[cfg(all(debug_assertions, feature = "reader-smoke"))]
    let port = if super::zotero_fixture().is_some() {
        std::env::var("PDFX_MOCK_PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .ok_or(Error::Unsafe)?
    } else {
        port
    };
    Client::connect(api::HOST, port, Duration::from_secs(20))
}

impl Session {
    fn enrich(&self, store: &PaperLibrary, id: &str, key: Option<&str>) -> Result<()> {
        let grant = match key {
            Some(k) => self
                .grants
                .get_key_value(k)
                .filter(|(_, (digest, _))| digest == id),
            None => self.grants.iter().find(|(_, (digest, _))| digest == id),
        };
        if let Some((file, _)) = grant
            && let Some(data) = self
                .parent
                .get(file)
                .and_then(|parent| self.metadata.get(parent))
        {
            store
                .apply_metadata(id, data, false)
                .map_err(|_| Error::Storage)?;
        }
        Ok(())
    }

    fn refresh(&mut self, mut api: Client) -> Result<Catalog> {
        let collections = api
            .pages("collections")?
            .iter()
            .map(|v| Collection {
                key: text(&v["key"]),
                name: text(&v["data"]["name"]),
            })
            .collect();
        let mut items = vec![];
        let mut keys = BTreeMap::new();
        for v in api.pages("items")? {
            if let Some(entry) = item(&v) {
                keys.insert(entry.key.clone(), attachment(&v["data"]));
                items.push(entry);
            }
        }
        if self.revision.server != api.revision.server {
            self.grants.clear();
        }
        self.metadata = items
            .iter()
            .map(|item| {
                (
                    item.key.clone(),
                    Metadata::zotero(item.first_author.clone(), &item.venue, &item.year),
                )
            })
            .collect();
        self.items = keys;
        self.revision = api.revision;
        Ok(Catalog {
            collections,
            items,
            authorized: self.storage.is_some(),
        })
    }

    fn files(&mut self, mut api: Client, key: &str) -> Result<Vec<File>> {
        let storage = self.storage.as_ref().ok_or(Error::Storage)?;
        let standalone = self.items.get(key).ok_or(Error::Changed)?;
        if api.revision.server != self.revision.server {
            return Err(Error::Changed);
        }
        let mut attachments = vec![];
        if let Some(name) = standalone {
            attachments.push(Attachment {
                key: key.into(),
                name: name.clone(),
            });
        } else {
            for v in api.pages(&format!("items/{key}/children"))? {
                if v["data"]["parentItem"] == key
                    && let Some(name) = attachment(&v["data"])
                {
                    attachments.push(Attachment {
                        key: text(&v["key"]),
                        name,
                    });
                }
            }
            if api.revision != self.revision {
                return Err(Error::Changed);
            }
        }
        if attachments.is_empty() {
            return Err(Error::Missing);
        }
        if attachments.len() > 16 {
            return Err(Error::Limit);
        }
        let mut files = vec![];
        let mut verified = BTreeMap::new();
        for file in attachments {
            let result = api
                .file_url(&file.key)
                .and_then(|url| storage.read(&file, Some(&url)));
            let (doc_id, error) = match result {
                Ok(bytes) => {
                    let id = format!("sha256:{}", pdfx_pdf_worker::sha256(&bytes));
                    verified.insert(file.key.clone(), (id.clone(), file.clone()));
                    (Some(id), None)
                }
                Err(e @ (Error::Missing | Error::Unsafe | Error::Size | Error::InvalidPdf)) => {
                    (None, Some(e))
                }
                Err(e) => return Err(e),
            };
            files.push(File {
                key: file.key,
                name: file.name,
                doc_id,
                error,
            });
        }
        for file in &files {
            self.grants.remove(&file.key);
            self.parent.insert(file.key.clone(), key.into());
        }
        self.grants.extend(verified);
        Ok(files)
    }
}
impl Source {
    async fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Session) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let state = self.0.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let mut session = state.try_lock().map_err(|_| Error::Busy)?;
            let result = f(&mut session);
            if matches!(result, Err(Error::Changed)) {
                session.items.clear();
                session.grants.clear();
            }
            result
        })
        .await
        .map_err(|_| Error::Busy)?
    }
    pub async fn enrich(&self, store: PaperLibrary, id: String, key: Option<String>) {
        let _ = self
            .run(move |session| session.enrich(&store, &id, key.as_deref()))
            .await;
    }
    pub async fn snapshot(
        &self,
        id: String,
        key: Option<String>,
    ) -> std::result::Result<Option<(String, Vec<u8>)>, ErrorCode> {
        self.run(move |session| {
            let Some((_, file)) = session
                .grants
                .values()
                .find(|(digest, f)| digest == &id && key.as_ref().is_none_or(|k| k == &f.key))
            else {
                return Ok(None);
            };
            let bytes = session
                .storage
                .as_ref()
                .ok_or(Error::Storage)?
                .read(file, None)?;
            if format!("sha256:{}", pdfx_pdf_worker::sha256(&bytes)) != id {
                return Err(Error::Changed);
            }
            Ok(Some((file.name.clone(), bytes)))
        })
        .await
        .map_err(|e| match e {
            Error::Changed => ErrorCode::DocChanged,
            Error::Busy => ErrorCode::Busy,
            _ => ErrorCode::Denied,
        })
    }
}

fn authorize(window: &WebviewWindow) -> Result<()> {
    super::authorize(window).map_err(|_| Error::Unsafe)
}
#[tauri::command]
pub async fn zotero_refresh(
    window: WebviewWindow,
    library: State<'_, PaperLibrary>,
    source: State<'_, Source>,
) -> Result<Catalog> {
    authorize(&window)?;
    let store = library.inner().clone();
    let catalog = source
        .run(move |session| {
            let catalog = session.refresh(client()?)?;
            for (file, (id, _)) in &session.grants {
                session.enrich(&store, id, Some(file))?;
            }
            Ok(catalog)
        })
        .await?;
    let _ = window.emit("paper-library-changed", ());
    Ok(catalog)
}
#[tauri::command]
pub async fn zotero_storage(window: WebviewWindow, source: State<'_, Source>) -> Result<()> {
    authorize(&window)?;
    #[cfg(all(debug_assertions, feature = "reader-smoke"))]
    let grant = super::zotero_fixture().map(|p| p.join("storage"));
    #[cfg(not(all(debug_assertions, feature = "reader-smoke")))]
    let grant = None;
    let path = match grant {
        Some(p) => p,
        None => rfd::AsyncFileDialog::new()
            .set_title("选择 Zotero 数据目录中的 storage 文件夹")
            .pick_folder()
            .await
            .ok_or(Error::Cancelled)?
            .path()
            .to_owned(),
    };
    source
        .run(move |session| {
            session.storage = Some(Storage::grant(&path)?);
            session.grants.clear();
            Ok(())
        })
        .await
}
#[tauri::command]
pub async fn zotero_files(
    library: State<'_, PaperLibrary>,
    window: WebviewWindow,
    source: State<'_, Source>,
    key: String,
) -> Result<Vec<File>> {
    authorize(&window)?;
    if !valid_key(&key) {
        return Err(Error::Unsafe);
    }
    let store = library.inner().clone();
    let files = source
        .run(move |session| {
            let files = session.files(client()?, &key)?;
            for file in &files {
                if let Some(id) = &file.doc_id {
                    session.enrich(&store, id, Some(&file.key))?;
                }
            }
            Ok(files)
        })
        .await?;
    let _ = window.emit("paper-library-changed", ());
    Ok(files)
}
