import { isTauri } from "@tauri-apps/api/core";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { indexViewport, openDocument, renderTile, shortDigest, type Document, type Tile, type View } from "../ipc/pdf";
import { listPapers, removePaper, setPaperTitle, updatePaperProgress, type PaperRecord } from "../ipc/library";
import { cropRegion, selectText, type EvidencePill, type TextSelectionRequest } from "../ipc/selection";
import { geometryVersion } from "../ipc/region";
import { resolveAnchor, type GroundedCitation } from "../ipc/grounding";
import { AgentSidebar } from "./AgentSidebar";
import { TranslateBubble } from "./TranslateBubble";
import { clampAgentPaneWidth, loadAgentPaneWidth, maxAgentPaneWidth, MIN_AGENT_PANE_WIDTH, MIN_PDF_PANE_WIDTH, resetAgentPaneWidth, saveAgentPaneWidth } from "./agentPane";
import { layout, pageAt, pointsToCss, project, readingPoint, visible, type Bounds, type Layout } from "./layout";
import { PaperLibraryList } from "./PaperLibraryList";
import { browseReaderMode, escapeReaderMode, isReaderModePressed, toggleReaderMode, type ReaderMode, type SelectableReaderMode } from "./selectionMode";

const errorCode = (error: unknown) => error instanceof Error ? error.message : String(error);
const message = (error: unknown) => {
  switch (errorCode(error)) {
    case "STREAM_BROKEN": return "渲染进程中断，请重试。";
    case "TIMEOUT": return "渲染超时，请重试。";
    case "PDF_LOCKED": return "此 PDF 已加密，无法打开。请选择未加密的文档。";
    case "DENIED": return "没有读取此 PDF 的权限。请选择其他文档。";
    case "CORRUPT": return "无法解析这份 PDF。";
    case "LIMIT": return "文档超过当前读取上限。";
    case "BUSY": return "正在建立文字索引，请稍候。";
    case "GEOMETRY_UNSAFE": return "无法确认页面尺寸、单位或旋转，已停止加载。";
    case "DOC_CHANGED": return "文件已更改，请重新打开。";
    default: return "读取失败，请重新打开文档。";
  }
};

// Two in flight leaves room for transfer while the worker draws the next tile.
// Queued tiles disappear on unmount before crossing IPC.
function scheduler() {
  let active = 0;
  const queue = new Map<HTMLCanvasElement, () => Promise<void>>();
  function pump() {
    if (active >= 2 || !queue.size) return;
    const distance = (canvas: HTMLCanvasElement) => {
      const r = canvas.getBoundingClientRect();
      return Math.max(0, r.top - innerHeight, -r.bottom);
    };
    const canvas = [...queue.keys()].sort((a, b) => distance(a) - distance(b))[0]!;
    const run = queue.get(canvas)!;
    queue.delete(canvas);
    active++;
    void run().finally(() => { active--; pump(); });
  }
  return (canvas: HTMLCanvasElement, run: () => Promise<void>) => {
    queue.set(canvas, run);
    queueMicrotask(pump);
    return () => queue.delete(canvas);
  };
}

interface TileProps {
  doc: Document;
  tile: Tile;
  view: View;
  schedule: ReturnType<typeof scheduler> | null;
  retry: number;
  fail: (error: unknown) => void;
}

function SelectionOverlay({
  doc, pageIndex, pills, onSelection, interactive,
}: {
  doc: Document;
  pageIndex: number;
  pills: EvidencePill[];
  onSelection: (pending: Promise<EvidencePill[]>) => void;
  interactive: boolean;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const start = useRef<[number, number] | undefined>(undefined);
  const [draft, setDraft] = useState<[number, number, number, number]>();
  const pagePills = pills.filter(pill => pill.pageIndex === pageIndex);
  useEffect(() => {
    if (!interactive) {
      start.current = undefined;
      setDraft(undefined);
    }
  }, [interactive]);
  const point = (event: React.PointerEvent) => {
    const box = ref.current!.getBoundingClientRect();
    return [Math.max(0, Math.min(1, (event.clientX - box.left) / box.width)),
      Math.max(0, Math.min(1, (event.clientY - box.top) / box.height))] as [number, number];
  };
  const finish = (event: React.PointerEvent) => {
    if (!start.current) return;
    const [sx, sy] = start.current;
    const [ex, ey] = point(event);
    start.current = undefined;
    const bbox: [number, number, number, number] = [Math.min(sx, ex), Math.min(sy, ey), Math.max(sx, ex), Math.max(sy, ey)];
    setDraft(undefined);
    if (bbox[2] - bbox[0] < 0.002 || bbox[3] - bbox[1] < 0.002) return;
    onSelection(cropRegion(doc, pageIndex, bbox).then(image => [{
      id: image.binaryId, pageIndex: image.pageIndex, geometryVersion,
      bbox: image.bbox, image, bytes: image.bytes,
    }]));
  };
  return <div ref={ref} className="page-overlay" style={{ pointerEvents: interactive ? "auto" : "none" }}
    onPointerDown={interactive ? event => {
      if (event.button !== 0) return;
      event.currentTarget.setPointerCapture(event.pointerId);
      const p = point(event); start.current = p; setDraft([p[0], p[1], p[0], p[1]]);
    } : undefined} onPointerMove={interactive ? event => {
      if (!start.current) return;
      const p = point(event); const [sx, sy] = start.current;
      setDraft([Math.min(sx, p[0]), Math.min(sy, p[1]), Math.max(sx, p[0]), Math.max(sy, p[1])]);
    } : undefined} onPointerUp={interactive ? finish : undefined}
    onPointerCancel={interactive ? () => { start.current = undefined; setDraft(undefined); } : undefined}>
    {pagePills.flatMap(pill => pill.quads?.length ? pill.quads.map((quad, index) => {
      const xs = quad.map(point => point[0]); const ys = quad.map(point => point[1]);
      const bbox: [number, number, number, number] = [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)];
      return <div key={`${pill.id}-${index}`} className="selection-mark" style={{ left: `${bbox[0] * 100}%`, top: `${bbox[1] * 100}%`, width: `${(bbox[2] - bbox[0]) * 100}%`, height: `${(bbox[3] - bbox[1]) * 100}%` }} />;
    }) : [<div key={pill.id} className="selection-mark" style={{ left: `${pill.bbox[0] * 100}%`, top: `${pill.bbox[1] * 100}%`, width: `${(pill.bbox[2] - pill.bbox[0]) * 100}%`, height: `${(pill.bbox[3] - pill.bbox[1]) * 100}%` }} />])}
    {draft && <div className="selection-draft" style={{ left: `${draft[0] * 100}%`, top: `${draft[1] * 100}%`, width: `${(draft[2] - draft[0]) * 100}%`, height: `${(draft[3] - draft[1]) * 100}%` }} />}
  </div>;
}

type SelectionPoint = { page: number; uv: [number, number] };

function TextSelectionOverlay({
  doc, pages, logicalTop, box, onSelection, dismissOnTap,
}: {
  doc: Document;
  pages: Layout;
  logicalTop: number;
  box: Bounds;
  dismissOnTap: boolean;
  onSelection: (pending: Promise<EvidencePill[]>) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const start = useRef<SelectionPoint | undefined>(undefined);
  const [draft, setDraft] = useState<SelectionPoint | undefined>(undefined);
  const clamp = (value: number) => Math.max(0, Math.min(1, value));
  const point = (event: React.PointerEvent): SelectionPoint => {
    const viewport = ref.current!.closest("main")!.getBoundingClientRect();
    const y = logicalTop + event.clientY - viewport.top;
    const page = pageAt(pages, y);
    const row = pages.rows[page]!;
    const left = (pages.width - row.width) / 2;
    return {
      page,
      uv: [
        clamp((event.clientX - viewport.left + box.left - left) / row.width),
        clamp((event.clientY - viewport.top - (row.top - logicalTop)) / row.height),
      ],
    };
  };
  const finish = (event: React.PointerEvent) => {
    const first = start.current;
    if (!first) return;
    const last = point(event);
    start.current = undefined;
    setDraft(undefined);
    // A click outside an open translation dismisses it. A drag still selects.
    if (dismissOnTap && first.page === last.page &&
      first.uv.every((v, i) => v === last.uv[i])) return;
    const request: TextSelectionRequest = {
      startPage: first.page,
      startUv: first.uv,
      endPage: last.page,
      endUv: last.uv,
    };
    onSelection(selectText(doc, request).then(result => result.evidence.map(evidence => ({
      id: evidence.anchorId, pageIndex: evidence.pageIndex, geometryVersion,
      bbox: evidence.bbox, text: evidence.text, quads: evidence.quads,
    }))));
  };
  const renderDraft = () => {
    const first = start.current;
    const last = draft;
    if (!first || !last) return null;
    const ordered = first.page < last.page || (first.page === last.page && first.uv[1] <= last.uv[1])
      ? [first, last] as const : [last, first] as const;
    const [a, b] = ordered;
    return Array.from({ length: b.page - a.page + 1 }, (_, offset) => {
      const page = a.page + offset;
      const row = pages.rows[page]!;
      const left = (pages.width - row.width) / 2;
      const x0 = page === a.page ? a.uv[0] : 0;
      const y0 = page === a.page ? a.uv[1] : 0;
      const x1 = page === b.page ? b.uv[0] : 1;
      const y1 = page === b.page ? b.uv[1] : 1;
      return <div key={page} className="selection-draft" style={{
        left: left + Math.min(x0, x1) * row.width,
        top: row.top - logicalTop + box.top + Math.min(y0, y1) * row.height,
        width: Math.max(1, Math.abs(x1 - x0) * row.width),
        height: Math.max(1, Math.abs(y1 - y0) * row.height),
      }} />;
    });
  };
  return <div ref={ref} className="selection-strip-overlay" onPointerDown={event => {
    if (event.button !== 0) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    const p = point(event); start.current = p; setDraft(p);
  }} onPointerMove={event => {
    if (!start.current) return;
    setDraft(point(event));
  }} onPointerUp={finish} onPointerCancel={() => { start.current = undefined; setDraft(undefined); }}>
    {renderDraft()}
  </div>;
}

function PillPreview({ pill, remove, translate }: { pill: EvidencePill; remove: () => void; translate: () => void }) {
  const url = useMemo(() => pill.bytes ? URL.createObjectURL(new Blob([pill.bytes.buffer as ArrayBuffer], { type: "image/png" })) : undefined, [pill.bytes]);
  useEffect(() => () => { if (url) URL.revokeObjectURL(url); }, [url]);
  return <article className="context-pill">
    <div className="pill-heading"><span>第 {pill.pageIndex + 1} 页</span><button className="translate-pill" onClick={translate}>翻译</button><button aria-label="移除材料" onClick={remove}>×</button></div>
    {url ? <img src={url} alt={`第 ${pill.pageIndex + 1} 页裁区 ${pill.image?.width}×${pill.image?.height}`} /> : <p>{pill.text}</p>}
    {pill.image && <small>{pill.image.width} × {pill.image.height} px · {pill.image.byteLength} bytes</small>}
  </article>;
}

function PageTile({ doc, tile, view, schedule, retry, fail }: TileProps) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [x, y] = tile.tileOrigin;
  const [w, h] = tile.fullSize;
  useEffect(() => {
    if (!schedule) return;
    const canvas = ref.current!;
    const abort = new AbortController();
    const remove = schedule(canvas, async () => {
      try {
        const image = await renderTile(doc, tile, view, abort.signal);
        if (abort.signal.aborted) return;
        canvas.width = image.width;
        canvas.height = image.height;
        canvas.getContext("2d", { alpha: false })!.putImageData(image, 0, 0);
        canvas.dataset.view = String(view.viewRev);
      } catch (error) {
        if (!abort.signal.aborted) fail(error);
      }
    });
    return () => { remove(); abort.abort(); };
  }, [doc, tile.pageIndex, x, y, view, retry, schedule, fail]);
  return <canvas ref={ref} style={{ left: x / w * 100 + "%", top: y / h * 100 + "%",
    width: tile.width / w * 100 + "%", height: tile.height / h * 100 + "%" }} />;
}

const clamp = (zoom: number) => Math.min(8, Math.max(0.01, zoom));

function Viewer({ doc, documentTitle, opening, revoke, onLibraryError }: {
  doc: Document;
  documentTitle: string;
  opening: boolean;
  revoke: (reason: unknown) => void;
  onLibraryError: () => void;
}) {
  const ref = useRef<HTMLElement>(null);
  const splitRef = useRef<HTMLDivElement>(null);
  const [fitWidth, setFitWidth] = useState(0);
  // Opening invalidates the old epoch before the new handle arrives. Abort
  // pending tiles, keep painted canvases, and resume if the picker is cancelled.
  const schedule = useMemo(() => opening ? null : scheduler(), [opening]);
  const [box, setBox] = useState<Bounds>({ width: 0, height: 0, top: 0, left: 0 });
  const [dpr, setDpr] = useState(window.devicePixelRatio);
  const pinchStart = useRef(1);
  const [manual, setManual] = useState<number | null>(null);
  const [error, setError] = useState("");
  const [mode, setMode] = useState<ReaderMode>("browse");
  const [pills, setPills] = useState<EvidencePill[]>([]);
  const [translation, setTranslation] = useState<{ pills: EvidencePill[]; preview: boolean }>();
  const selectionRevision = useRef(0);
  const dismissTranslation = useCallback(() => {
    selectionRevision.current++;
    setTranslation(undefined);
  }, []);
  const [agentOpen, setAgentOpen] = useState(false);
  const initialPageApplied = useRef(false);
  const [activeCitation, setActiveCitation] = useState<GroundedCitation>();
  const [backlinks, setBacklinks] = useState<Record<number, string[]>>({});
  const [focusMessageId, setFocusMessageId] = useState<string>();
  const workspaceRef = useRef<HTMLDivElement>(null);
  const [agentWidth, setAgentWidth] = useState(() => {
    const estimatedWorkspaceWidth = typeof window === "undefined" ? 1000 : Math.max(600, window.innerWidth - 280);
    return clampAgentPaneWidth(loadAgentPaneWidth(), estimatedWorkspaceWidth);
  });
  const [workspaceWidth, setWorkspaceWidth] = useState(0);
  const agentWidthRef = useRef(agentWidth);
  const [resizingAgent, setResizingAgent] = useState(false);
  const previousUserSelect = useRef<string | undefined>(undefined);
  const updateBacklinks = useCallback((next: Record<number, string[]>) => setBacklinks(next), []);
  const fail = useCallback((reason: unknown) => {
    const code = errorCode(reason);
    if (code === "PDF_LOCKED" || code === "DENIED") revoke(reason);
    else setError(message(reason));
  }, [revoke]);
  const [retry, setRetry] = useState(0);
  const widest = useMemo(() => Math.max(...doc.pages.map(p => p.width)), [doc]);
  // Comparison changes the viewing window only. Keep the page scale tied
  // to the unsplit reader width and project the existing reading point.
  const zoom = manual ?? clamp((fitWidth - 40) / (widest * pointsToCss));
  const pages = useMemo(() => layout(doc.pages, zoom, box.width, box.height), [doc, zoom, box.width, box.height]);
  const saved = useRef<{ pages: typeof pages; box: Bounds; point: ReturnType<typeof readingPoint> } | null>(null);
  function remember(box: Bounds) {
    const old = saved.current;
    if (!old || old.box.width !== box.width || old.box.height !== box.height) return;
    // Ignore scroll events generated by our own projection. Otherwise
    // integer scroll offsets accumulate rounding drift during a gesture.
    if (old.box.top !== box.top || old.box.left !== box.left) {
      saved.current = { pages: old.pages, box, point: readingPoint(old.pages, box) };
    }
  }
  const changeZoom = (value: React.SetStateAction<number | null>) => {
    // Include even a scroll that hasn't delivered its scroll event yet.
    const el = ref.current!;
    remember({ ...box, top: el.scrollTop, left: el.scrollLeft });
    setManual(value);
  };
  const [view, setView] = useState<View>({ zoom, dpr, viewRev: 0 });
  const logicalTop = pages.logical(box.top);
  const current = pageAt(pages, logicalTop + box.height / 2);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      dismissTranslation();
      if (mode !== "browse") {
        event.preventDefault();
        setMode(escapeReaderMode(mode));
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [mode, dismissTranslation]);

  useLayoutEffect(() => {
    const el = ref.current!;
    const measure = () => {
      setFitWidth(splitRef.current!.clientWidth);
      const next = { width: el.clientWidth, height: el.clientHeight, left: el.scrollLeft, top: el.scrollTop };
      remember(next);
      setBox(next);
      setDpr(window.devicePixelRatio);
    };
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    observer.observe(splitRef.current!);
    el.addEventListener("scroll", measure, { passive: true });
    window.addEventListener("resize", measure);
    measure();
    return () => {
      observer.disconnect();
      el.removeEventListener("scroll", measure);
      window.removeEventListener("resize", measure);
    };
  }, []);

  useEffect(() => {
    const query = matchMedia(`(resolution: ${dpr}dppx)`);
    const update = () => setDpr(window.devicePixelRatio);
    query.addEventListener("change", update);
    return () => query.removeEventListener("change", update);
  }, [dpr]);

  useLayoutEffect(() => {
    if (!box.width) return;
    const el = ref.current!;
    // The DOM now has the new height and WebKit may have clamped scrollTop.
    // Restore from the last pre-mutation center, then measure actual travel.
    const point = saved.current?.point;
    if (point) {
      const { top, left } = project(pages, box, point);
      el.scrollTo({ top: Math.round(top), left: Math.round(left), behavior: "instant" });
    }
    const next = { ...box, top: el.scrollTop, left: el.scrollLeft };
    const actual = readingPoint(pages, next);
    // A boundary can make the requested center unreachable. Retain only
    // subpixel rounding residuals, never an offscreen position.
    if (point && point.index === actual.index) {
      const row = pages.rows[point.index]!;
      if (Math.abs(point.x - actual.x) * row.width < 1) actual.x = point.x;
      if (Math.abs(point.y - actual.y) * row.height < 1) actual.y = point.y;
    }
    saved.current = { pages, box: next, point: actual };
    setBox(next);
  }, [pages]);

  useEffect(() => {
    if (!box.width) return;
    // Keep existing canvases during continuous zoom. Redraw at device
    // resolution once input settles, independently of page layout.
    const timer = setTimeout(() => {
      setError("");
      setView(old => ({ zoom, dpr, viewRev: old.viewRev + 1 }));
    }, view.viewRev ? 100 : 0);
    return () => clearTimeout(timer);
  }, [zoom, dpr, box.width]);

  useEffect(() => {
    const el = ref.current!;
    const wheel = (event: WheelEvent) => {
      if (!event.ctrlKey && !event.metaKey) return;
      event.preventDefault();
      changeZoom(old => clamp((old ?? zoom) * Math.exp(-event.deltaY / 300)));
    };
    el.addEventListener("wheel", wheel, { passive: false });
    // WebKit delivers trackpad pinches as gesture events on macOS.
    const start = (event: Event) => {
      event.preventDefault();
      pinchStart.current = zoom;
    };
    const pinch = (event: Event) => {
      event.preventDefault();
      const scale = (event as Event & { scale: number }).scale;
      if (Number.isFinite(scale)) changeZoom(clamp(pinchStart.current * scale));
    };
    el.addEventListener("gesturestart", start);
    el.addEventListener("gesturechange", pinch);
    return () => {
      el.removeEventListener("wheel", wheel);
      el.removeEventListener("gesturestart", start);
      el.removeEventListener("gesturechange", pinch);
    };
  }, [pages]);

  const jump = (i: number) => {
    const el = ref.current!;
    // WebKit can abandon a smooth scroll anywhere on a compressed track,
    // even while visible. Commit the target now so later input always wins.
    const instant = pages.height > pages.track || document.hidden ||
      matchMedia("(prefers-reduced-motion: reduce)").matches;
    const row = pages.rows[i]!;
    const top = pages.physical(row.top - Math.max(20, (box.height - row.height) / 2));
    el.scrollTo({ top: instant ? Math.round(top) : top, behavior: instant ? "instant" : "smooth" });
    if (instant) {
      const next = { ...box, top: el.scrollTop, left: el.scrollLeft };
      remember(next);
      setBox(next);
    }
  };
  const resizeAgent = (requested: number, persist = true) => {
    const availableWorkspaceWidth = workspaceRef.current?.clientWidth ?? MIN_AGENT_PANE_WIDTH + MIN_PDF_PANE_WIDTH;
    setWorkspaceWidth(availableWorkspaceWidth);
    const next = clampAgentPaneWidth(requested, availableWorkspaceWidth);
    agentWidthRef.current = next;
    setAgentWidth(next);
    if (persist) saveAgentPaneWidth(next);
  };
  const beginAgentResize = (event: React.PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    previousUserSelect.current = document.body.style.userSelect;
    document.body.style.userSelect = "none";
    setResizingAgent(true);
  };
  const moveAgentResize = (event: React.PointerEvent<HTMLDivElement>) => {
    if (!resizingAgent || !workspaceRef.current) return;
    const bounds = workspaceRef.current.getBoundingClientRect();
    resizeAgent(bounds.right - event.clientX, false);
  };
  const endAgentResize = (event: React.PointerEvent<HTMLDivElement>) => {
    if (!resizingAgent) return;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
    document.body.style.userSelect = previousUserSelect.current ?? "";
    previousUserSelect.current = undefined;
    setResizingAgent(false);
    saveAgentPaneWidth(agentWidthRef.current);
  };
  const adjustAgentResize = (delta: number) => resizeAgent(agentWidth + delta);
  useLayoutEffect(() => {
    if (!agentOpen || !workspaceRef.current) return;
    const workspace = workspaceRef.current;
    const fit = () => {
      setWorkspaceWidth(workspace.clientWidth);
      agentWidthRef.current = clampAgentPaneWidth(agentWidthRef.current, workspace.clientWidth);
      setAgentWidth(agentWidthRef.current);
      saveAgentPaneWidth(agentWidthRef.current);
    };
    const observer = new ResizeObserver(fit);
    observer.observe(workspace);
    fit();
    return () => observer.disconnect();
  }, [agentOpen]);
  useEffect(() => () => {
    if (previousUserSelect.current !== undefined) document.body.style.userSelect = previousUserSelect.current;
  }, []);
  useLayoutEffect(() => {
    if (!box.width || initialPageApplied.current) return;
    initialPageApplied.current = true;
    if (doc.lastPageIndex > 0) jump(Math.min(doc.lastPageIndex, doc.pageCount - 1));
  }, [box.width, doc.docHandle, doc.lastPageIndex, doc.pageCount, pages]);

  useEffect(() => {
    if (opening) return;
    void updatePaperProgress(doc.docId, current).catch(onLibraryError);
  }, [doc.docId, current, opening, onLibraryError]);
  const onCitation = async (citation: GroundedCitation, messageId: string) => {
    setAgentOpen(true);
    setFocusMessageId(messageId);
    if (citation.state !== "valid" || !citation.snapshot) {
      setError(citation.reason ?? "引用未核实，已阻止跳转。");
      return;
    }
    try {
      const resolution = await resolveAnchor(doc, citation.snapshot.anchorId);
      if (resolution.state !== "valid" || !resolution.snapshot) {
        setError(resolution.reason ?? "引用已失效，已阻止跳转。");
        return;
      }
      if (resolution.snapshot.docId !== doc.docId || resolution.snapshot.epoch !== doc.epoch) {
        setError("引用属于另一份文档或旧版本，已阻止跳转。");
        return;
      }
      const resolvedCitation = { ...citation, snapshot: resolution.snapshot };
      setError("");
      jump(resolution.snapshot.pageIndex);
      setActiveCitation(resolvedCitation);
      window.setTimeout(() => setActiveCitation(current => current === resolvedCitation ? undefined : current), 900);
    } catch (reason) {
      setError(errorCode(reason) === "NOT_FOUND" ? "引用已失效，已阻止跳转。" : message(reason));
    }
  };
  const onBacklink = (pageIndex: number) => {
    const messageId = backlinks[pageIndex]?.[0];
    if (!messageId) return;
    setAgentOpen(true);
    setFocusMessageId(messageId);
  };
  const first = pageAt(pages, logicalTop);
  const last = pageAt(pages, logicalTop + box.height);
  const revision = useRef(0);
  const [index, setIndex] = useState("");
  useEffect(() => {
    if (!box.height || opening) return;
    const rev = ++revision.current;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout>;
    async function update() {
      try {
        const status = await indexViewport(doc, rev, first, last);
        if (stopped) return;
        if (status.error) throw new Error(status.error);
        if (status.ready && status.pages === doc.pageCount) {
          setIndex("文字索引已就绪");
        } else {
          setIndex(status.ready ? `文字索引 ${status.pages} / ${doc.pageCount}` : "正在索引当前页…");
          timer = setTimeout(update, status.ready ? 500 : 75);
        }
      } catch (reason) {
        if (stopped) return;
        if (["PDF_LOCKED", "DENIED", "STALE_HANDLE"].includes(errorCode(reason))) revoke(reason);
        else setIndex("文字索引不可用，请重新打开");
      }
    }
    setIndex("");
    void update();
    return () => { stopped = true; clearTimeout(timer); };
  }, [doc, first, last, box.height, opening, revoke]);

  const rows = view.viewRev ? visible(pages, { ...box, top: logicalTop }, view) : [];
  const addSelection = useCallback(async (pending: Promise<EvidencePill[]>) => {
    const revision = ++selectionRevision.current;
    setTranslation(undefined);
    try {
      const selection = await pending;
      setPills(old => [...old, ...selection.filter(pill => !old.some(item => item.id === pill.id))]);
      // A slow crop must never replace a more recent selection's bubble.
      if (revision === selectionRevision.current && selection.length) setTranslation({ pills: selection, preview: false });
    } catch (error) { fail(error); }
  }, [fail]);
  const removePill = (id: string) => {
    setPills(old => old.filter(pill => pill.id !== id));
    setTranslation(old => old?.pills.some(pill => pill.id === id) ? undefined : old);
  };
  useEffect(() => { if (opening) dismissTranslation(); }, [opening, dismissTranslation]);
  const changeMode = (requested: SelectableReaderMode) => setMode(old => toggleReaderMode(old, requested));
  const browse = () => setMode(browseReaderMode());
  return <>
    <nav aria-label="阅读工具">
      <button disabled={!current} onClick={() => jump(current - 1)} aria-label="上一页">↑</button>
      <span>{current + 1} / {doc.pageCount}</span>
      <button disabled={current === doc.pageCount - 1} onClick={() => jump(current + 1)} aria-label="下一页">↓</button>
      <i />
      <button aria-label="缩小" onClick={() => changeZoom(clamp(zoom / 1.2))}>−</button>
      <button title="原始大小" onClick={() => changeZoom(1)}>{Math.round(zoom * 100)}%</button>
      <button aria-label="放大" onClick={() => changeZoom(clamp(zoom * 1.2))}>+</button>
      <button aria-pressed={manual === null} onClick={() => changeZoom(null)}>适应页宽</button>
      <button aria-pressed={isReaderModePressed(mode, "browse")} onClick={browse}>浏览</button>
      <button aria-pressed={isReaderModePressed(mode, "text")} onClick={() => changeMode("text")}>划词</button>
      <button aria-pressed={isReaderModePressed(mode, "region")} onClick={() => changeMode("region")}>框选</button>
      <button aria-pressed={agentOpen} aria-expanded={agentOpen} onClick={() => setAgentOpen(open => !open)}>Agent</button>
    </nav>
    <div ref={workspaceRef} className={`viewer-workspace${resizingAgent ? " resizing-agent" : ""}`}>
      <div className="reading-split" ref={splitRef}>
        <div className="pdf-pane">
          <main ref={ref} className="viewport" data-view={view.viewRev} data-zoom={zoom} data-render-zoom={view.zoom} data-height={pages.height} tabIndex={0} aria-label="PDF 原版页面">
            <div className="strip" style={{ width: pages.width, height: pages.track }}>
              {rows.map(({ page, top, left, width, height, tiles }) =>
                <section key={page.pageIndex} aria-label={`第 ${page.pageIndex + 1} 页`} style={{ top: top - logicalTop + box.top, left, width, height }}>
                  {tiles.map(tile => <PageTile key={tile.tileOrigin.join("-")} {...{ tile, doc, view, schedule, retry, fail }} />)}
                  <SelectionOverlay doc={doc} pageIndex={page.pageIndex} pills={pills} onSelection={addSelection}
                    interactive={mode === "region"} />
                  {activeCitation?.snapshot?.pageIndex === page.pageIndex && <div
                    className="grounding-highlight"
                    style={{ left: `${activeCitation.snapshot.bbox[0] * 100}%`, top: `${activeCitation.snapshot.bbox[1] * 100}%`, width: `${(activeCitation.snapshot.bbox[2] - activeCitation.snapshot.bbox[0]) * 100}%`, height: `${(activeCitation.snapshot.bbox[3] - activeCitation.snapshot.bbox[1]) * 100}%` }}
                    aria-label="引用定位高亮"
                  />}
                  {backlinks[page.pageIndex]?.length && <button type="button" className="page-backlink"
                    style={{ right: 8 + Math.max(0, left + width - box.left - box.width) }}
                    onClick={() => onBacklink(page.pageIndex)}>
                    {backlinks[page.pageIndex]!.length} 条 Agent 反查
                  </button>}
                </section>)}
              {mode === "text" && <TextSelectionOverlay doc={doc} pages={pages} logicalTop={logicalTop} box={box}
                onSelection={addSelection} dismissOnTap={Boolean(translation)} />}
            </div>
          </main>
          {error && <aside role="alert">{error}<button onClick={() => { setError(""); setRetry(retry + 1); }}>重试</button></aside>}
          {pills.length > 0 && <aside className="context-tray" aria-label="Context Pills">
            <header><strong>Context Pills</strong><button onClick={() => { setPills([]); dismissTranslation(); }}>清空</button></header>
            {pills.map(pill => <PillPreview key={pill.id} pill={pill} remove={() => removePill(pill.id)}
              translate={() => { selectionRevision.current++; setTranslation({ pills: [pill], preview: true }); }} />)}
          </aside>}
        </div>
        {!opening && translation && <TranslateBubble key={translation.pills[0]!.id + translation.preview}
          doc={doc} pages={pages} box={box} pills={translation.pills} openPreview={translation.preview}
          close={dismissTranslation} />}
      </div>
      {agentOpen && <>
        <div className="pane-resizer" role="separator" aria-label="调整 PDF 与 Agent 分栏宽度"
          aria-orientation="vertical" aria-valuemin={Math.min(MIN_AGENT_PANE_WIDTH, maxAgentPaneWidth(workspaceWidth || workspaceRef.current?.clientWidth || 0))}
          aria-valuemax={maxAgentPaneWidth(workspaceWidth || workspaceRef.current?.clientWidth || 0)} aria-valuenow={Math.round(agentWidth)} tabIndex={0}
          onPointerDown={beginAgentResize} onPointerMove={moveAgentResize} onPointerUp={endAgentResize} onPointerCancel={endAgentResize}
          onDoubleClick={() => resizeAgent(resetAgentPaneWidth(workspaceRef.current?.clientWidth ?? 0))}
          onKeyDown={event => {
            if (event.key === "ArrowLeft") { event.preventDefault(); adjustAgentResize(-16); }
            if (event.key === "ArrowRight") { event.preventDefault(); adjustAgentResize(16); }
          }} />
        <div className="agent-dock" style={{ width: agentWidth, flexBasis: agentWidth }}>
          <AgentSidebar doc={doc} documentTitle={documentTitle} currentPage={current} pills={pills}
            removePill={removePill} onError={fail}
            onClose={() => setAgentOpen(false)} onCitation={onCitation}
            onBacklinks={updateBacklinks} focusMessageId={focusMessageId} />
        </div>
      </>}
    </div>
    <footer><span>只读 · {dpr}×</span><span data-index={index}>{index}</span><code title={doc.docId}>SHA-256　{shortDigest(doc.docId)}…</code></footer>
  </>;
}

export function Reader() {
  const [doc, setDoc] = useState<Document>();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const desktop = isTauri();
  const [papers, setPapers] = useState<PaperRecord[]>([]);
  const [libraryNotice, setLibraryNotice] = useState("");
  const reportLibraryError = useCallback(() => {
    setLibraryNotice("论文列表暂时无法更新");
    window.setTimeout(() => setLibraryNotice(""), 3000);
  }, []);
  const refreshPapers = useCallback(async () => {
    if (!desktop) return;
    try {
      setPapers(await listPapers());
      setLibraryNotice("");
    } catch {
      reportLibraryError();
    }
  }, [desktop, reportLibraryError]);
  useEffect(() => { void refreshPapers(); }, [refreshPapers]);
  const revoke = useCallback((reason: unknown) => {
    setDoc(undefined);
    setError(message(reason));
  }, []);
  async function open(record?: PaperRecord) {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      const opened = await openDocument(record?.docId);
      if (record && opened.docId !== record.docId) {
        setDoc(undefined);
        setError("重新定位的文件指纹与原论文不一致，请选择原 PDF。");
      } else {
        setDoc(opened);
      }
      void refreshPapers();
      for (const delay of [350, 1500, 4000]) {
        window.setTimeout(() => void refreshPapers(), delay);
      }
    } catch (reason) {
      if (errorCode(reason) !== "CANCELLED") revoke(reason);
    } finally { setBusy(false); }
  }
  const button = <button className="open" onClick={() => void open()} disabled={busy || !desktop}>
    {busy ? "正在打开…" : "打开 PDF"}</button>;
  const currentPaper = papers.find(paper => paper.docId === doc?.docId);
  return <div className="reader">
    <header><strong>PDFX</strong><span>{currentPaper?.title ?? doc?.name ?? "本地阅读"}</span>
      {libraryNotice && <span className="library-notice" role="status">{libraryNotice}</span>}
      {doc && button}</header>
    <div className="reader-body">
      <PaperLibraryList records={papers} currentDocId={doc?.docId}
        onOpen={record => void open(record)}
        onRename={(record, title) => { void setPaperTitle(record.docId, title).then(refreshPapers).catch(reportLibraryError); }}
        onRemove={record => { void removePaper(record.docId).then(refreshPapers).catch(reportLibraryError); }} />
      <div className="reader-center">
        {doc ? <Viewer key={doc.docHandle} doc={doc} documentTitle={currentPaper?.title ?? doc.name} opening={busy} revoke={revoke} onLibraryError={reportLibraryError} /> :
          <main className="empty">
            <svg width="110" height="128" viewBox="0 0 110 128" aria-hidden="true">
              <g stroke="currentColor" strokeWidth="2" strokeLinejoin="round">
                <rect x="14" y="15" width="74" height="99" rx="6" fill="#dfeae4" transform="rotate(-9 51 64)" />
                <rect x="26" y="11" width="74" height="99" rx="6" fill="white" />
                <path d="M39 30h26M39 43h48M39 51h48M39 59h37M39 85h48M39 93h30" />
                <path d="M39 72h48" stroke="#e4b442" strokeWidth="8" />
              </g>
            </svg>
            <h1>打开本地文档</h1>
            <p>{desktop ? "保留原版排版，原文件始终只读。" : "请在桌面应用中打开 PDF。"}</p>
            {button}
            {error && <p role="alert">{error}</p>}
          </main>}
      </div>
    </div>
  </div>;
}
