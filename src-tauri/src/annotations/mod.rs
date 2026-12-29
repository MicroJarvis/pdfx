//! Only the native supervisor chooses the full-file digest and page count.
//! Reading a PDF never waits for its optional companion.
#[cfg(test)]
mod golden;
mod schema;
#[cfg(test)]
mod tests;
pub(crate) mod verification;

use pdfx_contracts::{DocId, ErrorCode, PageIndex};
use pdfx_pdf_worker::Supervisor;
use schema::Snapshot;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{Manager, State, WebviewWindow};
use verification::Source;
pub(crate) use verification::remember;

const MAX_BYTES: u64 = 32 * 1024 * 1024;
type Result<T> = std::result::Result<T, ErrorCode>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct Submission {
    tab_id: String,
    request_id: String,
    #[serde(skip_serializing)]
    source: Option<Source>,
}

#[tauri::command]
pub(crate) async fn annotations(
    window: WebviewWindow,
    host: State<'_, Supervisor>,
    runtime: State<'_, crate::GatewayRuntime>,
    epoch: u32,
    doc_handle: String,
    update: Option<Value>,
    submission: Option<Submission>,
) -> Result<Value> {
    super::authorize(&window)?;
    let doc = host.current_document(epoch, &doc_handle)?;
    if update.is_some() != submission.is_some()
        || submission.as_ref().is_some_and(|s| {
            !crate::grounding::valid_evidence_id(&s.tab_id)
                || !crate::grounding::valid_evidence_id(&s.request_id)
        })
    {
        return Err(ErrorCode::BadInput);
    }
    let trusted = if let Some(source) = submission.as_ref().and_then(|s| s.source.as_ref()) {
        let registry = runtime
            .evidence_registry
            .lock()
            .map_err(|_| ErrorCode::Busy)?;
        source
            .verify(
                &registry,
                &doc_handle,
                &doc.doc_id,
                epoch,
                doc.page_count as u32,
            )
            .into_iter()
            .flatten()
            .collect()
    } else {
        vec![]
    };
    let root = window
        .path()
        .app_local_data_dir()
        .map_err(|_| ErrorCode::IoFailed)?
        .join("annotations");
    #[cfg(all(debug_assertions, feature = "reader-smoke"))]
    let root = crate::zotero_fixture().map_or(root, |p| p.join("annotations"));
    tauri::async_runtime::spawn_blocking(move || {
        let mut store = Store::new(&root, &doc.doc_id, doc.page_count as u32);
        store.trusted = trusted;
        let mut reply = store.access(update)?;
        reply["submission"] = json!(submission);
        Ok(reply)
    })
    .await
    .map_err(|_| ErrorCode::IoFailed)?
}

struct Store<'a> {
    id: &'a DocId,
    count: u32,
    primary: PathBuf,
    backup: PathBuf,
    trusted: Vec<schema::Anchor<PageIndex>>,
}

impl<'a> Store<'a> {
    fn new(dir: &Path, id: &'a DocId, count: u32) -> Self {
        let name = &id.as_str()["sha256:".len()..];
        let primary = dir.join(format!("{name}.pdfx.json"));
        let backup = primary.with_added_extension("bak");
        Self {
            id,
            count,
            primary,
            backup,
            trusted: vec![],
        }
    }

    fn access(&self, update: Option<Value>) -> Result<Value> {
        let dir = self.primary.parent().ok_or(ErrorCode::IoFailed)?;
        fs::create_dir_all(dir).map_err(|_| ErrorCode::IoFailed)?;
        let lock = private_file(&self.primary.with_added_extension("lock"), false)
            .map_err(|_| ErrorCode::IoFailed)?;
        lock.lock().map_err(|_| ErrorCode::IoFailed)?;

        let (mut data, recovered) = self.load()?;
        let mut backup_failed = false;
        if let Some(raw) = update {
            let mut next = Snapshot::from_ipc(raw, self.id, self.count)?;
            if next.revision != data.revision {
                return Err(ErrorCode::Conflict);
            }
            next.authorize(&data, &self.trusted)?;
            next.revision = next.revision.checked_add(1).ok_or(ErrorCode::Limit)?;
            let bytes = next.encode()?;
            if bytes.len() as u64 > MAX_BYTES {
                return Err(ErrorCode::Limit);
            }
            data = Snapshot::decode(&bytes, self.id, self.count)?;
            atomic_write(&self.primary, &bytes, || Ok(()))?;
            // The primary rename is the commit point. Mirror the committed
            // bytes separately so even the first save survives corruption.
            backup_failed = atomic_write(&self.backup, &bytes, || Ok(())).is_err();
        }
        Ok(json!({"data":data, "recovered":recovered, "backupFailed":backup_failed}))
    }

    fn read(&self, path: &Path) -> Result<Option<Snapshot>> {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(ErrorCode::IoFailed),
        };
        let mut bytes = Vec::new();
        file.take(MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| ErrorCode::IoFailed)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(ErrorCode::Limit);
        }
        match Snapshot::decode(&bytes, self.id, self.count) {
            Ok(data) => Ok(Some(data)),
            Err(ErrorCode::BadVersion) => Err(ErrorCode::BadVersion),
            Err(_) => {
                let archive = path.with_added_extension(format!("corrupt.{}", stamp()));
                fs::rename(path, archive).map_err(|_| ErrorCode::IoFailed)?;
                Err(ErrorCode::Corrupt)
            }
        }
    }

    fn load(&self) -> Result<(Snapshot, bool)> {
        let mut recovered = match self.read(&self.primary) {
            Ok(Some(data)) => return Ok((data, false)),
            Ok(None) => false,
            Err(ErrorCode::Corrupt) => true,
            Err(e) => return Err(e),
        };
        match self.read(&self.backup) {
            Ok(Some(data)) => {
                let bytes = data.encode()?;
                atomic_write(&self.primary, &bytes, || Ok(()))?;
                return Ok((Snapshot::decode(&bytes, self.id, self.count)?, true));
            }
            Ok(None) => (),
            Err(ErrorCode::Corrupt) => recovered = true,
            Err(e) => return Err(e),
        }
        Ok((
            Snapshot {
                doc_id: self.id.clone(),
                revision: 0,
                annotations: Vec::new(),
            },
            recovered,
        ))
    }
}

fn stamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}

fn private_file(path: &Path, exclusive: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .read(true)
        .write(true)
        .create(true)
        .create_new(exclusive)
        .open(path)
}

fn atomic_write(
    path: &Path,
    bytes: &[u8],
    before_rename: impl FnOnce() -> io::Result<()>,
) -> Result<()> {
    let temp = path.with_added_extension(format!("tmp.{}", stamp()));
    let mut file = private_file(&temp, true).map_err(|_| ErrorCode::IoFailed)?;
    let result = (|| -> io::Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        before_rename()?;
        fs::rename(&temp, path)?;
        #[cfg(unix)]
        File::open(path.parent().unwrap())?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result.map_err(|_| ErrorCode::IoFailed)
}
