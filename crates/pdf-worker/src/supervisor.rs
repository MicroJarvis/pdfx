mod cache;
mod index;
use crate::{process::Process, sha256, wire::*};
pub use index::IndexStatus;
use pdfx_contracts::{
    DocId, ErrorCode,
    stream::{Cursor, Envelope, Stream, Terminal},
};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::Read,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{Mutex as AsyncMutex, oneshot},
    time::timeout,
};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    pub doc_handle: String,
    pub doc_id: DocId,
    pub page_count: usize,
    pub pages: Vec<Page>,
    pub name: String,
    #[serde(skip)]
    access: Access,
}

impl Document {
    pub fn check_access(&self) -> Result<(), ErrorCode> {
        self.access.check()
    }
}

struct Snapshot {
    data: Document,
    bytes: Vec<u8>,
}

#[derive(Debug)]
pub enum Action {
    Health,
    Open(PathBuf),
    Render { doc_handle: String, args: Render },
}

#[derive(Debug)]
pub enum Output {
    Ready(u32),
    Opened(Document),
    Rendered(Bitmap, Vec<u8>),
}

#[derive(Debug)]
pub struct Outcome {
    pub envelope: Envelope,
    pub terminal: Terminal,
    pub result: Result<Output, ErrorCode>,
}

struct Pending {
    key: Envelope,
    stop: Option<oneshot::Sender<()>>,
    stream: Stream,
}

impl Pending {
    fn cancel(&mut self) -> bool {
        if !self.stream.cancel() {
            return false;
        }
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        true
    }
}

#[derive(Default)]
struct Session {
    index: Option<index::Job>,
    epoch: u32,
    view_rev: u32,
    snapshot: Option<Arc<Snapshot>>,
    pending: HashMap<(u32, String), Pending>,
    requests: HashSet<String>,
    streams: HashSet<String>,
}

impl Session {
    fn invalidate(&mut self, epoch: u32) {
        for pending in self.pending.values_mut() {
            pending.cancel();
        }
        *self = Self {
            epoch,
            // Admitted tasks keep their own stream until they publish cancellation.
            pending: std::mem::take(&mut self.pending),
            ..Self::default()
        };
    }

    fn begin(
        &mut self,
        key: &Envelope,
        action: &Action,
    ) -> Result<oneshot::Receiver<()>, ErrorCode> {
        Cursor::new(key)?;
        if self.pending.len() >= 32 {
            return Err(ErrorCode::Backpressure);
        }
        if matches!(action, Action::Open(_)) {
            if self.epoch.checked_add(1) != Some(key.epoch) {
                return Err(ErrorCode::StaleHandle);
            }
            self.invalidate(key.epoch);
        }
        if self.epoch != key.epoch {
            return Err(ErrorCode::StaleHandle);
        }
        if self.requests.contains(&key.request_id) || self.streams.contains(&key.stream_id) {
            return Err(ErrorCode::Conflict);
        }
        if self.requests.len() >= 500_000 {
            return Err(ErrorCode::Backpressure);
        }
        if let Action::Render { doc_handle, args } = action {
            let snap = self.snapshot.as_ref().ok_or(ErrorCode::StaleHandle)?;
            if *doc_handle != snap.data.doc_handle || args.view_rev < self.view_rev {
                return Err(ErrorCode::StaleHandle);
            }
            args.bitmap(&snap.data.pages)?;
            if args.view_rev > self.view_rev {
                for pending in self.pending.values_mut() {
                    pending.cancel();
                }
                self.view_rev = args.view_rev;
            }
        }
        let (stop, rx) = oneshot::channel();
        self.requests.insert(key.request_id.clone());
        self.streams.insert(key.stream_id.clone());
        self.pending.insert(
            (key.epoch, key.request_id.clone()),
            Pending {
                key: key.clone(),
                stop: Some(stop),
                stream: Stream::default(),
            },
        );
        Ok(rx)
    }
}

fn snapshot(path: PathBuf) -> Result<(String, Vec<u8>, String), ErrorCode> {
    let file = File::open(&path).map_err(|_| ErrorCode::IoFailed)?;
    let before = file.metadata().map_err(|_| ErrorCode::IoFailed)?;
    if !before.is_file() || before.len() > FILE_LIMIT as u64 {
        return Err(ErrorCode::Limit);
    }
    let mut bytes = Vec::with_capacity(before.len() as usize);
    (&file)
        .take(FILE_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ErrorCode::IoFailed)?;
    let after = file.metadata().map_err(|_| ErrorCode::IoFailed)?;
    if before.len() != bytes.len() as u64
        || before.len() != after.len()
        || before.modified().ok() != after.modified().ok()
    {
        return Err(ErrorCode::DocChanged);
    }
    if !bytes[..bytes.len().min(1024)]
        .windows(5)
        .any(|s| s == b"%PDF-")
    {
        return Err(ErrorCode::Corrupt);
    }
    let hash = sha256(&bytes);
    Ok((
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        bytes,
        hash,
    ))
}

/// The short session lock owns cancellation vs publication. A separate async
/// lock serializes pipe access without ever blocking cancel on a native call.
#[derive(Clone)]
pub struct Supervisor {
    exe: PathBuf,
    session: Arc<Mutex<Session>>,
    cache: Option<cache::Store>,
    process: Arc<AsyncMutex<Option<Process>>>,
}

impl Supervisor {
    pub fn new(exe: PathBuf) -> Self {
        Self {
            exe,
            session: Arc::default(),
            cache: None,
            process: Arc::default(),
        }
    }
    /// Warm only the verified engine while the empty reader loads. No file
    /// grant, document or cached text is acquired before a successful Open.
    pub async fn prepare(&self) -> Result<(), ErrorCode> {
        let epoch = self.epoch();
        let mut slot = self.process.lock().await;
        if slot.is_none() && self.epoch() == epoch {
            let process = timeout(Duration::from_secs(10), Process::start(&self.exe, epoch))
                .await
                .map_err(|_| ErrorCode::Timeout)??;
            let session = self.session.lock().unwrap();
            if session.epoch == epoch || !session.pending.is_empty() {
                *slot = Some(process);
            }
        }
        Ok(())
    }

    pub fn epoch(&self) -> u32 {
        self.session.lock().unwrap().epoch
    }

    pub fn cancel(&self, key: &Envelope) -> bool {
        self.session
            .lock()
            .unwrap()
            .pending
            .get_mut(&(key.epoch, key.request_id.clone()))
            .is_some_and(|task| task.key == *key && task.cancel())
    }

    pub fn reset(&self) {
        let mut session = self.session.lock().unwrap();
        let next = session.epoch.saturating_add(1);
        session.invalidate(next);
        if let Ok(mut slot) = self.process.try_lock() {
            slot.take();
        }
    }

    /// Only admitted calls own a terminal. An invalid or replayed request
    /// cannot finish the original call or get another terminal for its ID.
    pub async fn execute(
        &self,
        mut key: Envelope,
        action: Action,
        budget: Duration,
    ) -> Result<Outcome, ErrorCode> {
        let started = std::time::Instant::now();
        let mut stop = self.session.lock().unwrap().begin(&key, &action)?;
        let work = timeout(budget, self.perform(&key, action));
        let result = tokio::select! {
            biased;
            _=&mut stop=>Err(ErrorCode::Cancelled),
            done=work=>done.unwrap_or(Err(ErrorCode::Timeout)),
        };
        let mut session = self.session.lock().unwrap();
        let mut stream = session
            .pending
            .remove(&(key.epoch, key.request_id.clone()))
            .expect("admitted task")
            .stream;
        let (terminal, result) = if let Some(cancelled) = stream.finish_cancel() {
            (cancelled, Err(ErrorCode::Cancelled))
        } else {
            match result {
                Ok((output, snapshot)) => {
                    stream.begin_commit();
                    if let Some(snapshot) = snapshot {
                        session.index = self.cache.as_ref().map(|store| {
                            index::Job::start(
                                self,
                                store.clone(),
                                snapshot.clone(),
                                key.epoch,
                                started,
                            )
                        });
                        session.snapshot = Some(snapshot);
                    }
                    (stream.finish_commit(Ok(())).unwrap(), Ok(output))
                }
                Err(code) => {
                    // A failed access check during recovery revokes this epoch's handle.
                    if matches!(code, ErrorCode::PdfLocked | ErrorCode::Denied)
                        && key.epoch == session.epoch
                    {
                        session.index = None;
                        session.snapshot = None;
                    }
                    (stream.fail(code).expect("worker cannot cancel"), Err(code))
                }
            }
        };
        key.seq = 1;
        Ok(Outcome {
            envelope: key,
            terminal,
            result,
        })
    }

    async fn perform(
        &self,
        key: &Envelope,
        action: Action,
    ) -> Result<(Output, Option<Arc<Snapshot>>), ErrorCode> {
        let mut slot = self.process.lock().await;
        // A cancelled or timed-out future drops the child with both pipes.
        // Never return a half-read process to the next request.
        let mut active = match slot.take() {
            Some(child) => child,
            None => Process::start(&self.exe, key.epoch).await?,
        };
        let result = match action {
            Action::Health => {
                active.health(key).await?;
                (
                    Output::Ready(active.child.id().ok_or(ErrorCode::StreamBroken)?),
                    None,
                )
            }
            Action::Open(path) => {
                let (name, bytes, doc_sha256) = tokio::task::spawn_blocking(move || snapshot(path))
                    .await
                    .map_err(|_| ErrorCode::IoFailed)??;
                let (access, pages) = active.open(key, &bytes).await?;
                access.check()?;
                let data = Document {
                    access,
                    doc_handle: Uuid::new_v4().to_string(),
                    doc_id: DocId::try_from(format!("sha256:{doc_sha256}"))?,
                    page_count: pages.len(),
                    pages,
                    name,
                };
                (
                    Output::Opened(data.clone()),
                    Some(Arc::new(Snapshot { data, bytes })),
                )
            }
            Action::Render { args, .. } => {
                let snap = self
                    .session
                    .lock()
                    .unwrap()
                    .snapshot
                    .clone()
                    .ok_or(ErrorCode::StaleHandle)?;
                snap.data.check_access()?;
                let expected = args.bitmap(&snap.data.pages)?;
                let (info, pixels) = active
                    .render(key, args, expected, &snap.bytes, &snap.data.pages)
                    .await?;
                (Output::Rendered(info, pixels), None)
            }
        };
        *slot = Some(active);
        Ok(result)
    }
}
