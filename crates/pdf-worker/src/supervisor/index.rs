//! One cancellable task per authorized snapshot. All PDFium calls borrow the
//! existing pipe one page at a time. CPU and SQLite work run off the UI thread.
use super::{cache::Store, *};
use pdfx_contracts::PageIndex;
use pdfx_paper::{Context, EDGE_RADIUS, Layout, PageText};
use std::{collections::BTreeMap, sync::Weak, time::Instant};
use tokio::{runtime::Handle, sync::watch};

#[derive(Debug, Default, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexStatus {
    pub scanned_pages: usize,
    pub diagnostics: BTreeMap<u32, PageNotice>,
    pub peak_pending_pages: usize,
    pub peak_batch_glyphs: usize,
    pub batches: usize,
    pub ready: bool,
    pub pages: usize,
    pub cached: bool,
    pub error: Option<ErrorCode>,
    pub open_us: u64,
    pub tier0_us: Option<u64>,
    pub tier1_us: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageNotice {
    kind: pdfx_paper::PageKind,
    hint: &'static str,
    hidden: u32,
    corrupted: usize,
    image_percent: u8,
}
impl From<&PageText> for PageNotice {
    fn from(page: &PageText) -> Self {
        let d = &page.diagnostic;
        Self {
            kind: d.kind,
            hint: d.hint(),
            hidden: d.hidden,
            corrupted: d.corrupted.len(),
            image_percent: d.image_percent,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Window {
    rev: u32,
    first: u32,
    last: u32,
}

impl Window {
    fn priority(self, n: u32) -> impl Iterator<Item = u32> {
        (self.first..=self.last)
            .chain((self.first.saturating_sub(2)..self.first).rev())
            .chain(self.last + 1..(self.last + 3).min(n))
    }
}

pub(super) struct Job {
    academic: Option<Arc<AcademicIndex>>,
    revision: u32,
    window: watch::Sender<Window>,
    _cancel: oneshot::Sender<()>,
    graphics: HashMap<u32, Arc<Vec<[f64; 4]>>>,
    pub(super) visible: HashMap<u32, Arc<PageText>>,
    pub(super) status: IndexStatus,
}

fn require_academic_index<T>(academic: Option<&T>) -> Result<(), ErrorCode> {
    academic.map(|_| ()).ok_or(ErrorCode::Busy)
}

impl Supervisor {
    pub fn scan_count(&self, epoch: u32, handle: &str) -> Result<usize, ErrorCode> {
        let session = self.session.lock().unwrap();
        session.authorize(epoch, handle)?;
        Ok(session.index.as_ref().map_or(0, |j| j.status.scanned_pages))
    }

    pub fn check_document(&self, epoch: u32, handle: &str, id: &str) -> Result<(), ErrorCode> {
        let session = self.session.lock().unwrap();
        session.authorize(epoch, handle)?;
        if session
            .snapshot
            .as_ref()
            .is_none_or(|s| s.data.doc_id.as_str() != id)
        {
            return Err(ErrorCode::StaleHandle);
        }
        Ok(())
    }

    pub fn with_cache(mut self, cache_dir: PathBuf) -> Self {
        self.cache = Some(Store::new(cache_dir));
        self
    }

    /// Only the live document can update priority or read derived data.
    pub fn viewport(
        &self,
        epoch: u32,
        handle: &str,
        rev: u32,
        first: u32,
        last: u32,
    ) -> Result<IndexStatus, ErrorCode> {
        let mut session = self.session.lock().unwrap();
        let count = session.authorize(epoch, handle)?;
        PageIndex::new(last, count)?;
        if first > last || last - first > 63 {
            return Err(ErrorCode::BadInput);
        }
        let job = session.index.as_mut().ok_or(ErrorCode::NotFound)?;
        let old = *job.window.borrow();
        let changed = (old.first, old.last) != (first, last);
        if rev < job.revision || (rev == job.revision && changed) {
            return Err(ErrorCode::StaleHandle);
        }
        job.revision = rev;
        if changed {
            job.status.ready = false;
            job.visible.clear();
            job.graphics.clear();
            job.window.send_replace(Window { rev, first, last });
        }
        let mut status = job.status.clone();
        status.diagnostics = job
            .visible
            .iter()
            .filter(|(i, _)| (first..=last).contains(i))
            .map(|(&id, p)| (id, PageNotice::from(p.as_ref())))
            .collect();
        if status.ready {
            for id in first..=last {
                status.diagnostics.entry(id).or_insert(PageNotice {
                    kind: pdfx_paper::PageKind::Limited,
                    hint: "视口文字过密，请缩小页范围或框选原图。",
                    hidden: 0,
                    corrupted: 0,
                    image_percent: 0,
                });
            }
        }
        Ok(status)
    }

    /// The index may retain two neighbours on either side. Automatic
    /// translation is restricted to the current viewport, including on IPC.
    pub fn translation_blocks(
        &self,
        epoch: u32,
        handle: &str,
        doc_id: &str,
        index: u32,
    ) -> Result<Vec<pdfx_paper::Paragraph>, ErrorCode> {
        let (page, graphics, size, academic) = {
            let session = self.session.lock().unwrap();
            PageIndex::new(index, session.authorize(epoch, handle)?)?;
            let doc = &session
                .snapshot
                .as_ref()
                .ok_or(ErrorCode::StaleHandle)?
                .data;
            if doc.doc_id.as_str() != doc_id {
                return Err(ErrorCode::StaleHandle);
            }
            let job = session.index.as_ref().ok_or(ErrorCode::NotFound)?;
            if let Some(error) = job.status.error {
                return Err(error);
            }
            let window = job.window.borrow();
            if !(window.first..=window.last).contains(&index) {
                return Err(ErrorCode::Busy);
            }
            // Do not expose foreground translation until the complete academic
            // index has classified references. This keeps cache lookup,
            // replay, writes and gateway batches out of the pending window.
            require_academic_index(job.academic.as_ref())?;
            let academic = job.academic.clone();
            (
                job.visible.get(&index).cloned().ok_or(ErrorCode::Busy)?,
                job.graphics.get(&index).cloned().ok_or(ErrorCode::Busy)?,
                doc.pages[index as usize].visual_points(),
                academic,
            )
        };
        let blocks = page.translation_blocks_with_graphics(size, &graphics);
        Ok(match academic {
            Some(academic) => blocks
                .into_iter()
                .filter(|block| academic.translation_allowed(index, block.bbox, &block.source))
                .collect(),
            None => blocks,
        })
    }

    pub fn text_page(
        &self,
        epoch: u32,
        handle: &str,
        index: u32,
    ) -> Result<Arc<PageText>, ErrorCode> {
        let session = self.session.lock().unwrap();
        PageIndex::new(index, session.authorize(epoch, handle)?)?;
        let job = session.index.as_ref().ok_or(ErrorCode::NotFound)?;
        if let Some(error) = job.status.error {
            return Err(error);
        }
        job.visible.get(&index).cloned().ok_or(ErrorCode::Busy)
    }

    /// All expensive work belongs to the cancellable snapshot job.
    pub fn academic_index(
        &self,
        epoch: u32,
        handle: &str,
    ) -> Result<Arc<AcademicIndex>, ErrorCode> {
        let session = self.session.lock().unwrap();
        session.authorize(epoch, handle)?;
        let job = session.index.as_ref().ok_or(ErrorCode::NotFound)?;
        if let Some(error) = job.status.error {
            return Err(error);
        }
        job.academic
            .clone()
            .ok_or(if job.status.tier1_us.is_some() {
                ErrorCode::Limit
            } else {
                ErrorCode::Busy
            })
    }
}

impl Session {
    pub(super) fn authorize(&self, epoch: u32, handle: &str) -> Result<u32, ErrorCode> {
        let snap = self.snapshot.as_ref().ok_or(ErrorCode::StaleHandle)?;
        if self.epoch != epoch || snap.data.doc_handle != handle {
            return Err(ErrorCode::StaleHandle);
        }
        snap.data.check_access()?;
        Ok(snap.data.page_count as u32)
    }
}

// Bound memory by character count as well as by page count.
const GLYPH_BUDGET: usize = 320_000;

struct Run {
    features: BTreeMap<u32, pdfx_paper::academic::Features>,
    // Retain committed bounded pages so a glyph-budget split can still build
    // one complete academic index before the cache is marked reusable.
    academic_pages: Vec<Arc<PageText>>,
    host: Weak<Mutex<Session>>,
    pipe: Arc<AsyncMutex<()>>,
    exe: PathBuf,
    snap: Arc<Snapshot>,
    epoch: u32,
    started: Instant,
    window: watch::Receiver<Window>,
    cancel: oneshot::Receiver<()>,
}

impl Job {
    pub(super) fn start(
        host: &Supervisor,
        store: Store,
        snap: Arc<Snapshot>,
        epoch: u32,
        started: Instant,
    ) -> Self {
        let open_us = started.elapsed().as_micros() as u64;
        let (tx, window) = watch::channel(Window {
            rev: 0,
            first: 0,
            last: 0,
        });
        let (stop, cancel) = oneshot::channel();
        let mut run = Run {
            features: BTreeMap::new(),
            academic_pages: Vec::new(),
            host: Arc::downgrade(&host.session),
            pipe: host.pipe.clone(),
            exe: host.exe.clone(),
            snap,
            epoch,
            started,
            window,
            cancel,
        };
        tokio::task::spawn_blocking(move || {
            if let Err(error) = run.work(store)
                && let Some(host) = run.host.upgrade()
            {
                let mut session = host.lock().unwrap();
                if session.epoch != epoch {
                    return;
                }
                if matches!(error, ErrorCode::PdfLocked | ErrorCode::Denied) {
                    session.snapshot = None;
                    session.index = None;
                } else if let Some(job) = session.index.as_mut() {
                    job.status.error = Some(error);
                    job.status.ready = false;
                    job.visible.clear();
                    job.graphics.clear();
                }
            }
        });
        Self {
            academic: None,
            revision: 0,
            window: tx,
            _cancel: stop,
            visible: HashMap::new(),
            graphics: HashMap::new(),
            status: IndexStatus {
                open_us,
                ..IndexStatus::default()
            },
        }
    }
}

fn io(_: rusqlite::Error) -> ErrorCode {
    ErrorCode::IoFailed
}

impl Run {
    fn publish(&self, f: impl FnOnce(&mut Job) -> Result<(), ErrorCode>) -> Result<(), ErrorCode> {
        let host = self.host.upgrade().ok_or(ErrorCode::Cancelled)?;
        let mut session = host.lock().unwrap();
        session.authorize(self.epoch, &self.snap.data.doc_handle)?;
        f(session.index.as_mut().ok_or(ErrorCode::Cancelled)?)
    }

    fn load(&mut self, id: u32) -> Result<Layout, ErrorCode> {
        let epoch = self.epoch;
        let doc = &self.snap;
        let pipe = &self.pipe;
        let exe = &self.exe;
        let host = &self.host;
        let work = async {
            let _permit = pipe.lock().await;
            let idle = {
                let h = host.upgrade().ok_or(ErrorCode::Cancelled)?;
                let mut session = h.lock().unwrap();
                session.authorize(epoch, &doc.data.doc_handle)?;
                session.idle.take()
            };
            let mut child = match idle {
                Some(p) => p,
                None => Process::start(exe, epoch).await?,
            };
            let extraction = child
                .extract(epoch, id, &doc.bytes, &doc.data.pages)
                .await?;
            let h = host.upgrade().ok_or(ErrorCode::Cancelled)?;
            let mut session = h.lock().unwrap();
            session.authorize(epoch, &doc.data.doc_handle)?;
            session.idle = Some(child);
            Ok(extraction)
        };
        let Extraction { glyphs, features } = Handle::current().block_on(async {
            tokio::select! {
                biased;
                _=&mut self.cancel=>Err(ErrorCode::Cancelled),
                r=timeout(Duration::from_secs(10),work)=>r.unwrap_or(Err(ErrorCode::Timeout)),
            }
        })?;
        let p = &doc.data.pages[id as usize];
        let layout = Layout::new(id, glyphs, [p.width, p.height])
            .diagnose(features.diagnostic.clone(), !features.graphics.is_empty())
            .with_graphics(&features.graphics);
        if doc.data.page_count <= 100 {
            self.features.insert(id, features);
        }
        Ok(layout)
    }

    fn work(&mut self, store: Store) -> Result<(), ErrorCode> {
        let n = self.snap.data.page_count as u32;
        // A new database needs durable schema writes. Do not put these
        // writes ahead of the first viewport on an empty cache.
        let mut academic = None;
        let mut scanned = 0;
        let cached = store.exists()
            && store.with(&self.snap.data, |db| {
                if !db.complete(n as usize).map_err(io)? {
                    return Ok(false);
                }
                let (count, has_academic) = db.summary().map_err(io)?;
                if count > n as usize {
                    return Err(ErrorCode::IoFailed);
                }
                scanned = count;
                if has_academic {
                    academic = db.read_academic().map_err(io)?.map(Arc::new);
                }
                // A bounded document must have a structure index before its
                // text cache is reusable. Cached PageText does not retain the
                // extraction features required by AcademicIndex::parse, so
                // accepting a missing index would leave eligibility unknown
                // and could replay old reference text. Very large documents
                // intentionally never build Tier 1, so they may retain their
                // text cache while translation remains pending.
                Ok(academic.is_some() || (!has_academic && n > 100))
            })?;
        if !cached {
            scanned = 0;
        }
        let mut done = if cached { n } else { 0 };
        let mut pending = BTreeMap::<u32, Layout>::new();
        let mut shown = None;
        let mut start = Instant::now();
        loop {
            let window = *self.window.borrow_and_update();
            if shown != Some(window) {
                let mut wanted: Vec<_> = window.priority(n).collect();
                // Discard obsolete speculative pages on a fast scroll. Keep
                // the current background batch bounded even for 10k pages.
                let mut retained = 0;
                pending.retain(|&id, page| {
                    if (done.saturating_sub(EDGE_RADIUS)..done).contains(&id) {
                        return true;
                    }
                    if (done..done + batch(n) + EDGE_RADIUS).contains(&id)
                        && retained < GLYPH_BUDGET
                    {
                        retained += page.glyph_count();
                        return true;
                    }
                    wanted.contains(&id)
                });
                let mut visible = HashMap::new();
                let mut graphics = HashMap::new();
                let mut context = Context::default();
                let mut count = 0;
                let mut admitted = 0;
                for &id in &wanted {
                    if self
                        .window
                        .has_changed()
                        .map_err(|_| ErrorCode::Cancelled)?
                    {
                        break;
                    }
                    if id < done {
                        let (page, bounds) =
                            store.with(&self.snap.data, |db| db.read(id).map_err(io))?;
                        graphics.insert(id, Arc::new(bounds));
                        count += page.glyphs.len();
                        visible.insert(id, Arc::new(page));
                    } else {
                        let page = match pending.entry(id) {
                            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                            std::collections::btree_map::Entry::Vacant(e) => {
                                e.insert(self.load(id)?)
                            }
                        };
                        count += page.glyph_count();
                        if count <= GLYPH_BUDGET {
                            context.observe(page);
                        }
                    }
                    if count > GLYPH_BUDGET {
                        // Defer the rest of a dense window, without poisoning
                        // the worker, disk index or subsequent smaller windows.
                        visible.remove(&id);
                        graphics.remove(&id);
                        break;
                    }
                    admitted += 1;
                }
                wanted.truncate(admitted);
                if self
                    .window
                    .has_changed()
                    .map_err(|_| ErrorCode::Cancelled)?
                {
                    continue;
                }
                // A three-page first window cannot confirm the middle page
                // of an alternating header. Read only missing edge evidence.
                // Extra pages never enter the visible set or the word counts.
                let lo = window.first.saturating_sub(2).max(done);
                let hi = (window.last + 3).min(n);
                let neighbors = (lo.saturating_sub(EDGE_RADIUS)..lo)
                    .rev()
                    .chain(hi..(hi + EDGE_RADIUS).min(n));
                for id in neighbors {
                    if self
                        .window
                        .has_changed()
                        .map_err(|_| ErrorCode::Cancelled)?
                    {
                        break;
                    }
                    let mut nearby =
                        lo.max(id.saturating_sub(EDGE_RADIUS))..hi.min(id + EDGE_RADIUS + 1);
                    if !nearby
                        .any(|i| wanted.contains(&i) && context.needs_edge_evidence(&pending[&i]))
                    {
                        continue;
                    }
                    if let Some(layout) = pending.get(&id) {
                        context.observe_edges(layout);
                    } else {
                        context.observe_edges(&self.load(id)?);
                    }
                }
                if self
                    .window
                    .has_changed()
                    .map_err(|_| ErrorCode::Cancelled)?
                {
                    continue;
                }
                for &id in &wanted {
                    if id >= done {
                        visible.insert(id, Arc::new(pending[&id].finish(&context)));
                        graphics.insert(id, Arc::new(pending[&id].graphics.clone()));
                    }
                }
                self.publish(|job| {
                    if *job.window.borrow() == window {
                        job.visible = visible;
                        job.graphics = graphics;
                        job.status.ready = true;
                        job.status.cached = cached;
                        job.status.pages = done as usize;
                        job.status.scanned_pages = scanned;
                        job.status.peak_pending_pages =
                            job.status.peak_pending_pages.max(pending.len());
                        if job.status.tier0_us.is_none() {
                            job.status.tier0_us = Some(self.started.elapsed().as_micros() as u64);
                            start = Instant::now();
                            if cached {
                                job.academic = academic.take();
                                job.status.tier1_us = Some(0);
                            }
                        }
                    }
                    Ok(())
                })?;
                shown = Some(window);
                continue;
            }
            if done == n {
                Handle::current()
                    .block_on(self.window.changed())
                    .map_err(|_| ErrorCode::Cancelled)?;
                continue;
            }
            // Keep two pages on both sides, including at a glyph-budget cut.
            let limit = (done + batch(n)).min(n);
            let mut end = done;
            let mut count = 0;
            while end < limit && count < GLYPH_BUDGET {
                let Some(page) = pending.get(&end) else {
                    break;
                };
                if count + page.glyph_count() > GLYPH_BUDGET {
                    break;
                }
                count += page.glyph_count();
                end += 1;
            }
            let evidence_end = (end + EDGE_RADIUS).min(n);
            if let Some(id) = (end..evidence_end).find(|id| !pending.contains_key(id)) {
                pending.insert(id, self.load(id)?);
                if n > 100 {
                    std::thread::sleep(Duration::from_millis(2));
                }
                continue;
            }
            let mut context = Context::default();
            for i in done.saturating_sub(EDGE_RADIUS)..evidence_end {
                if (done.saturating_sub(1)..end + 1).contains(&i) {
                    context.observe(&pending[&i]);
                } else {
                    context.observe_edges(&pending[&i]);
                }
            }
            let pages: Vec<_> = (done..end)
                .map(|i| Arc::new(pending[&i].finish(&context)))
                .collect();
            self.publish(|_| Ok(()))?;
            // Parse only after every bounded page batch has committed. A dense
            // document may split the text cache across batches, but its academic
            // index still needs the complete page set and feature map.
            let parsed = if end == n && n <= 100 {
                let mut complete_pages = self.academic_pages.clone();
                complete_pages.extend(pages.iter().cloned());
                AcademicIndex::parse(&complete_pages, &self.features)
                    .or_else(|| Some(AcademicIndex::empty()))
                    .map(Arc::new)
            } else {
                None
            };
            scanned += pages
                .iter()
                .filter(|page| page.diagnostic.kind == pdfx_paper::PageKind::Scan)
                .count();
            let committed_pages = pages.clone();
            store.with(&self.snap.data, |db| {
                let tx = db
                    .stage(&pages, &pending, parsed.as_deref(), scanned)
                    .map_err(io)?;
                // Invalidation and publication share a linearization point.
                // A cancelled batch drops its transaction without a commit.
                self.publish(|job| {
                    tx.commit().map_err(io)?;
                    for page in pages {
                        if let Some(slot) = job.visible.get_mut(&page.page_index) {
                            *slot = page;
                        }
                    }
                    job.status.scanned_pages = scanned;
                    job.status.peak_pending_pages =
                        job.status.peak_pending_pages.max(pending.len());
                    job.status.peak_batch_glyphs = job.status.peak_batch_glyphs.max(count);
                    job.status.batches += 1;
                    job.status.pages = end as usize;
                    if end == n {
                        job.academic = parsed;
                        job.status.tier1_us = Some(start.elapsed().as_micros() as u64);
                    }
                    Ok(())
                })
            })?;
            if n <= 100 {
                self.academic_pages.extend(committed_pages);
            }
            pending.retain(|&id, _| end < n && id >= end.saturating_sub(EDGE_RADIUS));
            done = end;
        }
    }
}

fn batch(n: u32) -> u32 {
    if n <= 100 { n } else { 32 }
}

#[cfg(test)]
mod tests {
    use super::require_academic_index;
    use pdfx_contracts::ErrorCode;

    #[test]
    fn translation_waits_for_academic_index_before_any_plan() {
        assert_eq!(require_academic_index::<()>(None), Err(ErrorCode::Busy));
        let ready = ();
        assert_eq!(require_academic_index(Some(&ready)), Ok(()));
    }
}
