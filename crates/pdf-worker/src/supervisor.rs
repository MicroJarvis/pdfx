mod cache;
mod index;
use crate::{process::Process, sha256, wire::*};
pub use index::IndexStatus;
use pdfx_contracts::{
    CropInput, DocId, ErrorCode, GeometryVersion, PageIndex, Quad, Rect, TextEvidence,
    TextSelection,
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
    Render {
        doc_handle: String,
        args: Render,
    },
    Crop {
        doc_handle: String,
        input: CropInput,
    },
}

#[derive(Debug)]
pub enum Output {
    Ready(u32),
    Opened(Document),
    Rendered(Bitmap, Vec<u8>),
    Cropped(Crop, Vec<u8>),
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
        if let Action::Crop { doc_handle, input } = action {
            let snap = self.snapshot.as_ref().ok_or(ErrorCode::StaleHandle)?;
            if *doc_handle != snap.data.doc_handle {
                return Err(ErrorCode::StaleHandle);
            }
            input.validate(snap.data.page_count as u32)?;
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
            Action::Crop { input, .. } => {
                let snap = self
                    .session
                    .lock()
                    .unwrap()
                    .snapshot
                    .clone()
                    .ok_or(ErrorCode::StaleHandle)?;
                snap.data.check_access()?;
                let (page_index, bbox) = input.validate(snap.data.page_count as u32)?;
                let args = CropRequest {
                    page_index: page_index.get(),
                    bbox: bbox.bounds(),
                    dpi: input.dpi,
                };
                let expected = args.bitmap(&snap.data.pages)?;
                let (info, png) = active
                    .crop(key, args, expected, &snap.bytes, &snap.data.pages)
                    .await?;
                (Output::Cropped(info, png), None)
            }
        };
        *slot = Some(active);
        Ok(result)
    }
}

impl Supervisor {
    pub fn select_text(
        &self,
        epoch: u32,
        handle: &str,
        page_index: u32,
        bbox: [f64; 4],
    ) -> Result<TextSelection, ErrorCode> {
        let count = self.session.lock().unwrap().authorize(epoch, handle)?;
        let page = PageIndex::new(page_index, count)?;
        let rect = Rect::try_from(bbox).map_err(|_| ErrorCode::GeometryUnsafe)?;
        let text = self.text_page(epoch, handle, page.get())?;
        let mut selected = vec![false; text.glyphs.len()];
        let [u0, v0, u1, v1] = rect.bounds();
        for (i, glyph) in text.glyphs.iter().enumerate() {
            let [l, t, r, b] = glyph.bbox;
            let cx = (l + r) * 0.5;
            let cy = (t + b) * 0.5;
            selected[i] = cx >= u0 && cx <= u1 && cy >= v0 && cy <= v1;
        }
        let mut quads = Vec::new();
        let mut spans = Vec::new();
        for line in &text.lines {
            if line.role != pdfx_paper::Role::Body {
                continue;
            }
            let mut run: Vec<usize> = Vec::new();
            let mut flush = |run: &mut Vec<usize>| {
                if run.is_empty() {
                    return;
                }
                let mut left: f64 = 1.;
                let mut top: f64 = 1.;
                let mut right: f64 = 0.;
                let mut bottom: f64 = 0.;
                for &i in run.iter() {
                    let [l, t, r, b] = text.glyphs[i].bbox;
                    left = left.min(l);
                    top = top.min(t);
                    right = right.max(r);
                    bottom = bottom.max(b);
                }
                if let Ok(r) = Rect::try_from([left, top, right, bottom]) {
                    quads.extend(run.iter().map(|&i| Quad(text.glyphs[i].quad())));
                    spans.push((r, run.clone()));
                }
                run.clear();
            };
            for i in line.glyphs.clone() {
                let i = i as usize;
                if selected[i] {
                    run.push(i);
                } else {
                    flush(&mut run);
                }
            }
            flush(&mut run);
        }
        if spans.is_empty() {
            return Ok(TextSelection {
                group_id: Uuid::new_v4().to_string(),
                evidence: vec![],
            });
        }
        let mut left: f64 = 1.;
        let mut top: f64 = 1.;
        let mut right: f64 = 0.;
        let mut bottom: f64 = 0.;
        let mut excerpt = String::new();
        for (n, (span, glyphs)) in spans.iter().enumerate() {
            let [l, t, r, b] = span.bounds();
            left = left.min(l);
            top = top.min(t);
            right = right.max(r);
            bottom = bottom.max(b);
            let picked: std::collections::HashSet<_> = glyphs.iter().copied().collect();
            let offsets: Vec<_> = text
                .source
                .iter()
                .enumerate()
                .filter_map(|(offset, source)| {
                    source.and_then(|i| picked.contains(&(i as usize)).then_some(offset))
                })
                .collect();
            let mut part = String::new();
            if let (Some(first), Some(last)) = (offsets.first(), offsets.last()) {
                part.extend(text.text.chars().skip(*first).take(*last - *first + 1));
            }
            let part = part.trim();
            if !part.is_empty() {
                if n > 0 {
                    excerpt.push('\n');
                }
                excerpt.push_str(part);
            }
        }
        let bbox =
            Rect::try_from([left, top, right, bottom]).map_err(|_| ErrorCode::GeometryUnsafe)?;
        Ok(TextSelection {
            group_id: Uuid::new_v4().to_string(),
            evidence: vec![TextEvidence {
                anchor_id: format!("text_{}", Uuid::new_v4()),
                page_index: page,
                geometry_version: GeometryVersion::VisualNormalizedV1,
                bbox,
                quads,
                text: excerpt,
            }],
        })
    }
}
