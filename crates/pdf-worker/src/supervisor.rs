mod cache;
mod index;
use crate::{process::Process, sha256, wire::*};
pub use index::IndexStatus;
use pdfx_contracts::{
    CropInput, DocId, ErrorCode, GeometryVersion, PageIndex, Quad, Rect, TextEvidence,
    TextSelection, TextSelectionInput,
    stream::{Cursor, Envelope, Stream, Terminal},
};
use pdfx_paper::PageText;
use pdfx_paper::academic::AcademicIndex;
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
    /// Already authorized immutable bytes. Never reopen an attachment by path.
    OpenBytes(String, Vec<u8>),
    Render {
        doc_handle: String,
        args: Render,
    },
    Crop {
        doc_handle: String,
        input: CropInput,
    },
    SelectText {
        doc_handle: String,
        input: TextSelectionInput,
    },
}

#[derive(Debug)]
pub enum Output {
    Ready(u32),
    Opened(Document),
    Rendered(Bitmap, Vec<u8>),
    Cropped(Crop, Vec<u8>),
    Selected(TextSelection),
}

#[derive(Debug)]
pub struct Outcome {
    pub envelope: Envelope,
    pub terminal: Terminal,
    pub result: Result<Output, ErrorCode>,
}

struct Pending {
    viewport_tile: bool,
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
    // An idle engine belongs to the same grant as its document and index.
    // In flight, the future owns it instead and cancellation drops both pipes.
    idle: Option<Process>,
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
        if matches!(action, Action::Open(_) | Action::OpenBytes(..)) {
            if self.epoch.checked_add(1) != Some(key.epoch) {
                return Err(ErrorCode::StaleHandle);
            }
            // Reuse a healthy pipe. Open drops the previous document before
            // reading the new payload, even if the new access check fails.
            let prepared = self.idle.take();
            self.invalidate(key.epoch);
            self.idle = prepared;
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
                // A view change obsoletes tiles only. In particular, the first
                // frame must not cancel a restored, document-space Portal crop.
                for pending in self.pending.values_mut().filter(|p| p.viewport_tile) {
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
        if let Action::SelectText { doc_handle, input } = action {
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
                viewport_tile: matches!(action, Action::Render { .. }),
                key: key.clone(),
                stop: Some(stop),
                stream: Stream::default(),
            },
        );
        Ok(rx)
    }
}

/// Read once from an authorized path. The catalog and worker must observe
/// the same bytes, including any binary streams after document metadata.
pub fn read_snapshot(path: &std::path::Path) -> Result<Vec<u8>, ErrorCode> {
    let file = File::open(path).map_err(|_| ErrorCode::IoFailed)?;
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
    Ok(bytes)
}

/// The short session lock owns cancellation vs publication. A separate async
/// lock serializes pipe access without ever blocking cancel on a native call.
#[derive(Clone)]
pub struct Supervisor {
    exe: PathBuf,
    session: Arc<Mutex<Session>>,
    cache: Option<cache::Store>,
    pipe: Arc<AsyncMutex<()>>,
}

impl Supervisor {
    pub fn new(exe: PathBuf) -> Self {
        Self {
            exe,
            session: Arc::default(),
            cache: None,
            pipe: Arc::default(),
        }
    }
    /// Warm only the verified engine while the empty reader loads. No file
    /// grant, document or cached text is acquired before a successful Open.
    pub async fn prepare(&self) -> Result<(), ErrorCode> {
        let epoch = self.epoch();
        let _permit = self.pipe.lock().await;
        let needed = {
            let session = self.session.lock().unwrap();
            session.epoch == epoch && session.idle.is_none()
        };
        if needed {
            let process = timeout(Duration::from_secs(10), Process::start(&self.exe, epoch))
                .await
                .map_err(|_| ErrorCode::Timeout)??;
            let mut session = self.session.lock().unwrap();
            if session.epoch == epoch || session.pending.keys().any(|(e, _)| *e == session.epoch) {
                session.idle = Some(process);
            }
        }
        Ok(())
    }

    pub fn epoch(&self) -> u32 {
        self.session.lock().unwrap().epoch
    }

    /// Return a cloned, access-checked snapshot descriptor for the live
    /// document. The PDF bytes and PDFium handle remain private to the worker.
    pub fn current_document(&self, epoch: u32, handle: &str) -> Result<Document, ErrorCode> {
        let session = self.session.lock().unwrap();
        session.authorize(epoch, handle)?;
        session
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.data.clone())
            .ok_or(ErrorCode::StaleHandle)
    }

    pub fn cancel(&self, key: &Envelope) -> bool {
        self.session
            .lock()
            .unwrap()
            .pending
            .get_mut(&(key.epoch, key.request_id.clone()))
            .is_some_and(|task| task.key == *key && task.cancel())
    }

    /// A delayed close from an old tab must never invalidate a newer snapshot.
    pub fn close_document(&self, epoch: u32, handle: &str) -> Result<(), ErrorCode> {
        let mut session = self.session.lock().unwrap();
        session.authorize(epoch, handle)?;
        Self::reset_session(&mut session);
        Ok(())
    }

    pub fn reset(&self) {
        Self::reset_session(&mut self.session.lock().unwrap());
    }

    fn reset_session(session: &mut Session) {
        let next = session.epoch.saturating_add(1);
        session.invalidate(next);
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
        let opening = matches!(action, Action::Open(_) | Action::OpenBytes(..));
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
            if opening && session.epoch == key.epoch {
                session.idle = None;
            }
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
                    if opening && session.epoch == key.epoch {
                        session.idle = None;
                    }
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
        if let Action::SelectText { doc_handle, input } = action {
            let selection = self.select_text_cached(key.epoch, &doc_handle, input)?;
            return Ok((Output::Selected(selection), None));
        }
        let _permit = self.pipe.lock().await;
        let idle = {
            let mut session = self.session.lock().unwrap();
            if session.epoch != key.epoch {
                return Err(ErrorCode::Cancelled);
            }
            session.idle.take()
        };
        // A cancelled or timed-out future drops the child with both pipes.
        // Never return a half-read process to the next request.
        let mut active = match idle {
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
            Action::Open(_) | Action::OpenBytes(..) => {
                let (name, bytes, doc_sha256) = tokio::task::spawn_blocking(move || match action {
                    Action::Open(path) => {
                        let bytes = read_snapshot(&path)?;
                        let hash = sha256(&bytes);
                        let name = path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        Ok((name, bytes, hash))
                    }
                    Action::OpenBytes(name, bytes) => {
                        if bytes.len() > FILE_LIMIT || !bytes.starts_with(b"%PDF-") {
                            return Err(ErrorCode::BadInput);
                        }
                        let hash = sha256(&bytes);
                        Ok((name, bytes, hash))
                    }
                    _ => unreachable!(),
                })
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
            Action::SelectText { .. } => unreachable!("selected text handled before worker access"),
        };
        let mut session = self.session.lock().unwrap();
        if session.epoch == key.epoch {
            session.idle = Some(active);
        }
        Ok(result)
    }
}

impl Supervisor {
    pub fn select_text(
        &self,
        epoch: u32,
        handle: &str,
        input: TextSelectionInput,
    ) -> Result<TextSelection, ErrorCode> {
        self.select_text_cached(epoch, handle, input)
    }

    fn select_text_cached(
        &self,
        epoch: u32,
        handle: &str,
        input: TextSelectionInput,
    ) -> Result<TextSelection, ErrorCode> {
        let (start, start_uv, end, end_uv, pages) = {
            let session = self.session.lock().unwrap();
            let count = session.authorize(epoch, handle)?;
            let (start, start_uv, end, end_uv) = input.validate(count)?;
            // A document can be open before the text-index job is published,
            // and cache-less supervisors never publish one. Selection must
            // keep the same retryable contract in both cases.
            let job = session.index.as_ref().ok_or(ErrorCode::Busy)?;
            if let Some(error) = job.status.error {
                return Err(error);
            }
            let first = start.get().min(end.get());
            let last = start.get().max(end.get());
            let pages = (first..=last)
                .map(|index| job.visible.get(&index).cloned().ok_or(ErrorCode::Busy))
                .collect::<Result<Vec<_>, _>>()?;
            (start, start_uv, end, end_uv, pages)
        };

        let (start, start_uv, end, end_uv) = if start.get() <= end.get() {
            (start, start_uv, end, end_uv)
        } else {
            (end, end_uv, start, start_uv)
        };
        for (page, [x, y]) in [(&pages[0], start_uv), (pages.last().unwrap(), end_uv)] {
            if page.diagnostic.intersects([x, y, x, y]) {
                return Err(ErrorCode::Corrupt);
            }
        }
        let start_position = nearest_body_position(&pages[0], start_uv).unwrap_or(0);
        let end_position = nearest_body_position(pages.last().unwrap(), end_uv).unwrap_or(0);
        let group_id = Uuid::new_v4().to_string();
        let mut evidence = Vec::new();
        for (offset, page) in pages.iter().enumerate() {
            let page_index = PageIndex::new(start.get() + offset as u32, u32::MAX)?;
            let body = body_glyphs(page);
            if body.is_empty() {
                continue;
            }
            let (lo, hi) = if start.get() == end.get() {
                let (lo, hi) = if start_position <= end_position {
                    (start_position, end_position)
                } else {
                    (end_position, start_position)
                };
                (lo, hi)
            } else if page_index == start {
                (start_position, body.len() - 1)
            } else if page_index == end {
                (0, end_position)
            } else {
                (0, body.len() - 1)
            };
            let glyphs = &body[lo..=hi];
            let Some(anchor) =
                make_evidence(page, page_index, glyphs, evidence.len() as u32, &group_id)?
            else {
                continue;
            };
            evidence.push(anchor);
        }
        Ok(TextSelection { group_id, evidence })
    }
}

fn body_glyphs(page: &PageText) -> Vec<usize> {
    page.lines
        .iter()
        .filter(|line| line.role == pdfx_paper::Role::Body)
        .flat_map(|line| line.glyphs.clone().map(|index| index as usize))
        .collect()
}

fn nearest_body_position(page: &PageText, uv: [f64; 2]) -> Option<usize> {
    body_glyphs(page)
        .into_iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            glyph_distance(page.glyphs[*a].bbox, uv)
                .total_cmp(&glyph_distance(page.glyphs[*b].bbox, uv))
                .then(a.cmp(b))
        })
        .map(|(position, _)| position)
}

fn glyph_distance([left, top, right, bottom]: [f64; 4], [u, v]: [f64; 2]) -> f64 {
    let dx = if u < left {
        left - u
    } else if u > right {
        u - right
    } else {
        0.
    };
    let dy = if v < top {
        top - v
    } else if v > bottom {
        v - bottom
    } else {
        0.
    };
    dx.mul_add(dx, dy * dy)
}

fn make_evidence(
    page: &PageText,
    page_index: PageIndex,
    glyphs: &[usize],
    ordinal: u32,
    group_id: &str,
) -> Result<Option<TextEvidence>, ErrorCode> {
    if glyphs.is_empty() {
        return Ok(None);
    }
    let mut left: f64 = 1.;
    let mut top: f64 = 1.;
    let mut right: f64 = 0.;
    let mut bottom: f64 = 0.;
    for &index in glyphs {
        let [l, t, r, b] = page.glyphs[index].bbox;
        left = left.min(l);
        top = top.min(t);
        right = right.max(r);
        bottom = bottom.max(b);
    }
    let bbox = Rect::try_from([left, top, right, bottom]).map_err(|_| ErrorCode::GeometryUnsafe)?;
    let picked: HashSet<_> = glyphs.iter().copied().collect();
    let offsets: Vec<_> = page
        .source
        .iter()
        .enumerate()
        .filter_map(|(offset, source)| {
            source.and_then(|index| picked.contains(&(index as usize)).then_some(offset))
        })
        .collect();
    let mut text = String::new();
    if let (Some(first), Some(last)) = (offsets.first(), offsets.last()) {
        text.extend(page.text.chars().skip(*first).take(last - first + 1));
    }
    Ok(Some(TextEvidence {
        ordinal,
        anchor_id: format!("text_{group_id}_{ordinal}"),
        page_index,
        geometry_version: GeometryVersion::VisualNormalizedV1,
        bbox,
        quads: glyphs
            .iter()
            .map(|&index| Quad(page.glyphs[index].quad()))
            .collect(),
        text: text.trim().to_owned(),
    }))
}
