import { flushSync } from "react-dom";
import { isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { memo, useCallback, useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from "react";
import { closeDocument, indexViewport, openDocument, renderTile, shortDigest, type Document, type Tile, type View } from "../ipc/pdf";
import { listPapers, listWatchedDirectories, pickWatchedDirectory, removeWatchedDirectory, removePaper, updatePaperProgress, type PaperRecord, type WatchedDirectory } from "../ipc/library";
import { cropRegion, selectText, type EvidencePill, type TextSelectionRequest } from "../ipc/selection";
import { geometryVersion } from "../ipc/region";
import { resolveAnchor, type GroundedCitation } from "../ipc/grounding";
import { getDocumentOutline, type AcademicCitationMention, type AcademicEntity, type AcademicReference, type AcademicOutline } from "../ipc/academic";
import { CitationHotspot, CitationPopover, citationCanJump } from "./CitationPopover";
import { EntityHotspot, EntityPortal, type PortalTarget } from "./EntityPortal";
import { AgentSidebar, type PageBacklinks } from "./AgentSidebar";
import { AnnotationLayer, AnnotationPanel } from "./annotations/Annotations";
import { annotationPosition } from "./annotations/model";
import { useAnnotations } from "./annotations/useAnnotations";
import { AcademicPanel, type AcademicPanelMode } from "./AcademicPanel";
import { PageTranslation, TranslationStatus, usePageTranslation, views, type TranslationMode } from "./PageTranslation";
import { viewportPages } from "./pageQueue";
import { TranslateBubble } from "./TranslateBubble";
import { AGENT_PANE_RESIZER_WIDTH, clampAgentPaneWidth, loadAgentPaneWidth, maxAgentPaneWidth, MIN_AGENT_PANE_WIDTH, resetAgentPaneWidth, saveAgentPaneWidth } from "./agentPane";
import { layout, pageAt, pointsToCss, project, projectedPoint, readingPoint, visible, withReturnTiles, type Bounds, type Layout } from "./layout";
import { DocumentTabs, openTab, persistPosition, portalSource, useReopen, type ReadingState, type PaperTab } from "./DocumentTabs";
import { PaperLibraryList } from "./PaperLibraryList";
import { browseReaderMode, escapeReaderMode, isReaderModePressed, toggleReaderMode, type ReaderMode, type SelectableReaderMode } from "./selectionMode";
import { scheduler, TileSurfaces } from "./tileScheduler";
import "./citation-portal.css";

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

interface TileProps {
  doc: Document;
  tile: Tile;
  view: View;
  surfaces: TileSurfaces;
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

function PillPreview({ pill, remove, translate, annotate }: { pill: EvidencePill; remove: () => void; translate: () => void; annotate: (() => void) | undefined }) {
  const preview = useRef<HTMLImageElement>(null);
  useLayoutEffect(() => {
    const image = preview.current;
    if (!image || !pill.bytes) return;
    const url = URL.createObjectURL(new Blob([pill.bytes.buffer as ArrayBuffer], { type: "image/png" }));
    image.src = url;
    return () => {
      image.removeAttribute("src");
      URL.revokeObjectURL(url);
    };
  }, [pill.bytes]);
  return <article className="context-pill">
    <div className="pill-heading"><span>第 {pill.pageIndex + 1} 页</span>
      <button className="annotate-selection" disabled={!annotate} onClick={annotate}>{pill.image ? "区域批注" : "高亮"}</button>
      <button className="translate-pill" onClick={translate}>翻译</button><button aria-label="移除材料" onClick={remove}>×</button></div>
    {pill.bytes ? <img ref={preview} alt={`第 ${pill.pageIndex + 1} 页裁区 ${pill.image?.width}×${pill.image?.height}`} /> : <p>{pill.text}</p>}
    {pill.image && <small>{pill.image.width} × {pill.image.height} px · {pill.image.byteLength} bytes</small>}
  </article>;
}

const PageTile = memo(function PageTile({ doc, tile, view, schedule, surfaces, retry, fail }: TileProps) {
  const slot = useRef<HTMLSpanElement>(null);
  const painted = useRef<View>(undefined);
  const [x, y] = tile.tileOrigin;
  const [w, h] = tile.fullSize;
  useLayoutEffect(() => {
    const canvas = surfaces.take(tile.width, tile.height);
    canvas.style.visibility = "hidden";
    slot.current!.appendChild(canvas);
    painted.current = undefined;
    return () => surfaces.release(canvas);
  }, [surfaces]);
  useLayoutEffect(() => {
    const canvas = slot.current!.firstElementChild as HTMLCanvasElement;
    canvas.dataset.origin = tile.tileOrigin.join("-");
    Object.assign(canvas.style, { left: x / w * 100 + "%", top: y / h * 100 + "%",
      width: tile.width / w * 100 + "%", height: tile.height / h * 100 + "%" });
  }, [surfaces, x, y, w, h, tile.width, tile.height]);
  useLayoutEffect(() => {
    if (!schedule) return;
    const canvas = slot.current!.firstElementChild as HTMLCanvasElement;
    if (painted.current === view && canvas.width && canvas.height) return;
    const abort = new AbortController();
    const remove = schedule(canvas, async () => {
      try {
        const image = await renderTile(doc, tile, view, abort.signal);
        if (abort.signal.aborted) return;
        // Assigning even the current width or height discards the backing store.
        if (canvas.width !== image.width) canvas.width = image.width;
        if (canvas.height !== image.height) canvas.height = image.height;
        // Tiles are uploaded as raw pixels and sampled by paperColors for
        // every translated line. Prefer a CPU-readable surface to repeated
        // synchronous GPU readbacks. The backing dimensions stay unchanged.
        canvas.getContext("2d", { alpha: false, willReadFrequently: true })!.putImageData(image, 0, 0);
        painted.current = view;
        canvas.dataset.view = String(view.viewRev);
        canvas.style.visibility = "";
        // putImageData copies synchronously. Discard the single-use IPC
        // response now instead of waiting for WebKit to collect each 4 MiB
        // packet. Unsupported/non-transferable buffers can still be GC'd.
        const bytes = image.data.buffer;
        if ("transfer" in bytes && typeof bytes.transfer === "function") {
          try { bytes.transfer(0); } catch { /* Host-owned backing store. */ }
        }
      } catch (error) {
        if (!abort.signal.aborted) fail(error);
      }
    });
    return () => { remove(); abort.abort(); };
  }, [doc, tile.pageIndex, x, y, view, retry, schedule, surfaces, fail]);
  return <span ref={slot} style={{ display: "contents" }} />;
}, (a, b) => a.doc === b.doc && a.view === b.view && a.schedule === b.schedule && a.surfaces === b.surfaces &&
  a.retry === b.retry && a.fail === b.fail && a.tile.pageIndex === b.tile.pageIndex &&
  a.tile.width === b.tile.width && a.tile.height === b.tile.height &&
  a.tile.tileOrigin[0] === b.tile.tileOrigin[0] && a.tile.tileOrigin[1] === b.tile.tileOrigin[1] &&
  a.tile.fullSize[0] === b.tile.fullSize[0] && a.tile.fullSize[1] === b.tile.fullSize[1]);

function bounds(el: HTMLElement): Bounds {
  return { width: el.clientWidth, height: el.clientHeight, left: el.scrollLeft, top: el.scrollTop };
}

const clamp = (zoom: number) => Math.min(8, Math.max(0.01, zoom));

const sidebarTabs = [
  { mode: "agent" as const, label: "AI 问答" },
  { mode: "outline" as const, label: "目录" },
  { mode: "entities" as const, label: "图表与公式" },
  { mode: "annotations" as const, label: "批注" },
];

function SidebarTabs({ mode, select, close }: {
  mode: NonNullable<ReadingState["sidebarMode"]>;
  select: (mode: NonNullable<ReadingState["sidebarMode"]>) => void;
  close: () => void;
}) {
  const move = (event: ReactKeyboardEvent<HTMLButtonElement>) => {
    if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
    event.preventDefault();
    const buttons = Array.from(event.currentTarget.parentElement?.querySelectorAll<HTMLButtonElement>(".agent-dock-tab") ?? []);
    const current = buttons.indexOf(event.currentTarget);
    const next = event.key === "Home" ? 0 : event.key === "End" ? buttons.length - 1
      : (current + (event.key === "ArrowRight" ? 1 : -1) + buttons.length) % buttons.length;
    buttons[next]?.focus();
    buttons[next]?.click();
  };
  return <div className="agent-dock-tabs" role="tablist" aria-label="侧栏视图">
    {sidebarTabs.map(tab => <button key={tab.mode} type="button" className="agent-dock-tab" role="tab"
      aria-selected={mode === tab.mode} aria-controls="reader-sidebar-panel" tabIndex={mode === tab.mode ? 0 : -1}
      onClick={() => select(tab.mode)} onKeyDown={move}>{tab.label}</button>)}
    <button type="button" className="agent-dock-close" aria-label="收起侧栏" title="收起侧栏" onClick={close}>收起</button>
  </div>;
}

function Viewer({ doc, documentTitle, opening, revoke, onLibraryError, initial, capture }: {
  initial: ReadingState | undefined;
  capture: React.Ref<() => ReadingState>;
  doc: Document;
  documentTitle: string;
  opening: boolean;
  revoke: (reason: unknown) => void;
  onLibraryError: () => void;
}) {
  const ref = useRef<HTMLElement>(null);
  const mirror = useRef<HTMLDivElement>(null);
  const [translationMode, setTranslationMode] = useState<TranslationMode>(initial?.translationMode ?? "original");
  const dual = translationMode === "dual";
  const splitRef = useRef<HTMLDivElement>(null);
  const [fitWidth, setFitWidth] = useState(0);
  const [gutter, setGutter] = useState(0);
  const suspended = useRef(false);
  const [resume, setResume] = useState(0);
  // Opening invalidates the old epoch before the new handle arrives. Abort
  // pending tiles, keep painted canvases, and resume if the picker is cancelled.
  const schedule = useMemo(() => opening ? null : scheduler(), [opening]);
  const [box, setBox] = useState<Bounds>({ width: 0, height: 0, top: 0, left: 0 });
  useLayoutEffect(() => { schedule?.refresh(); }, [box, schedule]);
  const [dpr, setDpr] = useState(window.devicePixelRatio);
  const pinchStart = useRef(1);
  const [manual, setManual] = useState<number | null>(initial?.manual ?? null);
  const [error, setError] = useState("");
  const [mode, setMode] = useState<ReaderMode>(initial?.mode ?? "browse");
  const [pills, setPills] = useState<EvidencePill[]>([]);
  const [translation, setTranslation] = useState<{ pills: EvidencePill[]; preview: boolean }>();
  const selectionRevision = useRef(0);
  const dismissTranslation = useCallback(() => {
    selectionRevision.current++;
    setTranslation(undefined);
  }, []);
  const [agentOpen, setAgentOpen] = useState(initial?.agentOpen ?? true);
  const [sidebarMode, setSidebarMode] = useState<NonNullable<ReadingState["sidebarMode"]>>(initial?.sidebarMode ?? "agent");
  const showAnnotations = () => { setAgentOpen(true); setSidebarMode("annotations"); };
  const annotations = useAnnotations(doc, initial?.annotations, showAnnotations);
  const draft = useRef({ question: initial?.draft?.question ?? "", autoTools: false });
  const [restored, setRestored] = useState(false);
  const [activeCitation, setActiveCitation] = useState<GroundedCitation>();
  const [academicHighlight, setAcademicHighlight] = useState<{ pageIndex: number; bbox: [number, number, number, number]; entityId?: string }>();
  const [backlinks, setBacklinks] = useState<PageBacklinks>({});
  const [backlinkPage, setBacklinkPage] = useState<number>();
  const citationRequest = useRef(0);
  const [academic, setAcademic] = useState<AcademicOutline>();
  const [citationPreview, setCitationPreview] = useState<{ mention: AcademicCitationMention; reference?: AcademicReference; ambiguous: boolean }>();
  const citationCloseTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const citationHoverTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const citationHoverGeneration = useRef(0);
  const citationHover = useRef<{ mentionId: string; docId: string; docHandle: string } | undefined>(undefined);
  const [portal, setPortal] = useState<PortalTarget | undefined>(initial?.portal);
  const portalPinned = useRef(Boolean(initial?.portal));
  const [citationReturn, setCitationReturn] = useState<{ point: ReturnType<typeof readingPoint>; manual: number | null; top: number; left: number }>();
  const [agentReturn, setAgentReturn] = useState<typeof citationReturn>();
  const [citationRestore, setCitationRestore] = useState<{ point: ReturnType<typeof readingPoint>; manual: number | null; top: number; left: number }>();
  const portalRevision = useRef(0);
  const portalAbort = useRef<AbortController | undefined>(undefined);
  const portalCloseTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const entityHoverTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const entityHoverGeneration = useRef(0);
  const entityHover = useRef<{ id: string; docId: string; docHandle: string } | undefined>(undefined);
  const restorePortal = useCallback((value: PortalTarget | undefined) => {
    portalPinned.current = Boolean(value);
    setPortal(value);
  }, []);
  const reopened = useReopen(doc, initial, setManual, restorePortal, setTranslationMode, portalRevision);
  const applied = useRef(false);
  const workspaceRef = useRef<HTMLDivElement>(null);
  const [preferredWidth, setPreferredWidth] = useState(() => loadAgentPaneWidth());
  const [workspaceWidth, setWorkspaceWidth] = useState(window.innerWidth);
  const [panelOpen, setPanelOpen] = useState(false);
  const comparing = (panelOpen || dual) && workspaceWidth > 900;
  const agentMax = maxAgentPaneWidth(workspaceWidth, comparing);
  const agentWidth = clampAgentPaneWidth(preferredWidth, workspaceWidth, comparing);
  const draggedWidth = useRef<number | undefined>(undefined);
  const [resizingAgent, setResizingAgent] = useState(false);
  const dragOffset = useRef(0);
  const previousUserSelect = useRef<string | undefined>(undefined);
  const updateBacklinks = useCallback((next: PageBacklinks) => {
    setBacklinks(next);
    setBacklinkPage(page => page !== undefined && next[page] ? page : undefined);
  }, []);
  const fail = useCallback((reason: unknown) => {
    if (!ref.current) return;
    const code = errorCode(reason);
    if (code === "PDF_LOCKED" || code === "DENIED") revoke(reason);
    else setError(message(reason));
  }, [revoke]);
  const [retry, setRetry] = useState(0);
  const widest = useMemo(() => Math.max(...doc.pages.map(p => p.width)), [doc]);
  // Local selection comparison keeps the previous scale. A full-page
  // pair fits two identical columns with a one-pixel separator.
  const unsplitWidth = agentOpen && workspaceWidth > 900
    ? workspaceWidth - clampAgentPaneWidth(preferredWidth, workspaceWidth, dual) - AGENT_PANE_RESIZER_WIDTH : fitWidth;
  // Each pane has its own borderless scrollport, including in dual mode.
  const fit = (dual ? (unsplitWidth - 1) / 2 : unsplitWidth) - gutter;
  const zoom = manual ?? clamp((fit - 40) / (widest * pointsToCss));
  const pages = useMemo(() => layout(doc.pages, zoom, box.width, box.height), [doc, zoom, box.width, box.height]);
  const saved = useRef<{ pages: typeof pages; box: Bounds; point: ReturnType<typeof readingPoint> } | null>(null);
  function remember(box: Bounds) {
    const old = saved.current;
    if (suspended.current || !old || old.box.width !== box.width || old.box.height !== box.height) return;
    // Ignore scroll events generated by our own projection. Otherwise
    // integer scroll offsets accumulate rounding drift during a gesture.
    if (old.box.top !== box.top || old.box.left !== box.left) {
      saved.current = { pages: old.pages, box, point: readingPoint(old.pages, box) };
    }
  }
  useImperativeHandle(capture, () => () => {
    const el = ref.current!;
    remember(bounds(el));
    const point = saved.current?.point ?? readingPoint(pages, box);
    return { point, manual, mode, translationMode, sidebarMode, agentOpen, draft: draft.current, annotations: annotations.tab,
      ...(portal && portalPinned.current ? { portal: portalSource(portal) } : {}) };
  });
  const changeZoom = (value: React.SetStateAction<number | null>) => {
    // Include even a scroll that hasn't delivered its scroll event yet.
    const el = ref.current!;
    remember(bounds(el));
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
      const previousPage = saved.current?.point.index;
      const width = splitRef.current!.clientWidth;
      const next = bounds(el);
      if (!width || !next.width || !next.height) {
        suspended.current = true;
        return;
      }
      setFitWidth(width);
      setGutter(el.offsetWidth - next.width);
      // RO may return to identical dimensions after a native clamp to zero.
      // Keep the last valid anchor until the layout commit, even if a scroll
      // event arrives before that commit.
      if (suspended.current) {
        // Do not publish a transient first page to the progress writer.
        if (saved.current) {
          next.top = saved.current.box.top;
          next.left = saved.current.box.left;
        }
        setResume(n => n + 1);
      } else remember(next);
      // Commit page transitions before the browser paints the scrolled
      // strip. Ordinary motion within a page can still be batched.
      if (previousPage !== saved.current?.point.index) {
        flushSync(() => setBox(next));
      } else {
        setBox(old => old.top === next.top && old.left === next.left &&
          old.width === next.width && old.height === next.height ? old : next);
      }
      setDpr(window.devicePixelRatio);
    };
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    observer.observe(splitRef.current!);
    el.addEventListener("scroll", measure, { passive: true });
    window.addEventListener("resize", measure);
    document.addEventListener("visibilitychange", measure);
    measure();
    return () => {
      observer.disconnect();
      el.removeEventListener("scroll", measure);
      window.removeEventListener("resize", measure);
      document.removeEventListener("visibilitychange", measure);
    };
  }, []);

  useEffect(() => {
    const query = matchMedia(`(resolution: ${dpr}dppx)`);
    const update = () => setDpr(window.devicePixelRatio);
    query.addEventListener("change", update);
    return () => query.removeEventListener("change", update);
  }, [dpr]);

  useLayoutEffect(() => {
    const el = ref.current!;
    if (!box.width || !box.height) return;
    const height = el.clientHeight;
    if (!el.clientWidth || !height) {
      suspended.current = true;
      return;
    }
    // Zoom can toggle the horizontal scrollbar before ResizeObserver runs.
    // Rebuild with the live height before a clamped readback replaces the anchor.
    if (height !== box.height) {
      setBox({ ...box, height });
      return;
    }
    suspended.current = false;
    // The DOM now has the new height and WebKit may have clamped scrollTop.
    // Restore from the last pre-mutation center, then measure actual travel.
    const point = (!applied.current && reopened?.point) || saved.current?.point || initial?.point;
    if (reopened?.point) applied.current = true;
    if (point) {
      const { top, left } = project(pages, box, point);
      el.scrollTo({ top: Math.round(top), left: Math.round(left), behavior: "instant" });
    }
    if (!point && doc.lastPageIndex > 0) {
      const row = pages.rows[doc.lastPageIndex]!;
      el.scrollTop = pages.physical(row.top - Math.max(20, (box.height - row.height) / 2));
    }
    const next = { ...box, top: el.scrollTop, left: el.scrollLeft };
    saved.current = { pages, box: next, point: projectedPoint(pages, next, point) };
    setBox(next);
    setRestored(true);
  }, [pages, reopened?.point, resume]);

  useEffect(() => {
    if (!box.width) return;
    // Keep existing canvases during continuous zoom. Redraw at device
    // resolution once input settles, independently of page layout.
    const timer = setTimeout(() => {
      setError("");
      setView(old => old.viewRev && old.zoom === zoom && old.dpr === dpr
        ? old : { zoom, dpr, viewRev: old.viewRev + 1 });
    }, view.viewRev ? 100 : 0);
    return () => clearTimeout(timer);
  }, [zoom, dpr, box.width]);

  useEffect(() => {
    const el = ref.current!.parentElement!;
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

  const [previous, setPrevious] = useState<{
    row: ReturnType<typeof visible>[number]; layout: Layout; view: View; target: number;
  }>();
  const jump = (i: number, instantOverride = false) => {
    cancelCitationHover();
    cancelEntityHover();
    const el = ref.current!;
    // WebKit can abandon a smooth scroll anywhere on a compressed track,
    // even while visible. Commit the target now so later input always wins.
    const instant = instantOverride || pages.height > pages.track || document.hidden ||
      matchMedia("(prefers-reduced-motion: reduce)").matches;
    // Bound the return path to one adjacent, already painted page. A new
    // document remounts the viewer. Never carry work across a view change.
    const source = paintRows.find(r => r.page.pageIndex === current);
    if (source && pills.length && !pair && !translating && pages.height <= pages.track && Math.abs(i-current) === 1) {
      const painted = new Set(Array.from(el.querySelectorAll<HTMLCanvasElement>(
        `section[data-page="${current}"] canvas[data-view="${view.viewRev}"]`), c => c.dataset.origin));
      const tiles = source.tiles.filter(t => painted.has(t.tileOrigin.join("-")));
      setPrevious({ row: { ...source, tiles }, layout: pages, view, target: i });
    } else setPrevious(undefined);
    const row = pages.rows[i]!;
    const top = pages.physical(row.top - Math.max(20, (box.height - row.height) / 2));
    el.scrollTo({ top: instant ? Math.round(top) : top, behavior: instant ? "instant" : "smooth" });
    if (instant) {
      const next = { ...box, top: el.scrollTop, left: el.scrollLeft };
      remember(next);
      flushSync(() => setBox(next));
    }
  };
  const jumpAcademic = (target: { pageIndex: number; bbox?: [number, number, number, number]; entityId?: string }, instantOverride = false) => {
    if (!target.bbox || target.bbox.length !== 4) {
      jump(target.pageIndex, instantOverride);
      return;
    }
    jump(target.pageIndex, instantOverride);
    const next = { pageIndex: target.pageIndex, bbox: target.bbox, ...(target.entityId ? { entityId: target.entityId } : {}) };
    setAcademicHighlight(next);
    window.setTimeout(() => setAcademicHighlight(current => current === next ? undefined : current), 1200);
  };
  const resizeAgent = (requested: number, persist = true) => {
    const next = clampAgentPaneWidth(requested, workspaceWidth, comparing);
    setPreferredWidth(next);
    if (persist) saveAgentPaneWidth(next);
    else draggedWidth.current = next;
  };
  const beginAgentResize = (event: React.PointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    dragOffset.current = event.clientX - event.currentTarget.getBoundingClientRect().left;
    previousUserSelect.current = document.body.style.userSelect;
    document.body.style.userSelect = "none";
    setResizingAgent(true);
  };
  const moveAgentResize = (event: React.PointerEvent<HTMLDivElement>) => {
    if (!resizingAgent || !workspaceRef.current) return;
    const bounds = workspaceRef.current.getBoundingClientRect();
    resizeAgent(event.clientX - bounds.left - dragOffset.current, false);
  };
  const endAgentResize = (event: React.PointerEvent<HTMLDivElement>) => {
    if (!resizingAgent) return;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
    document.body.style.userSelect = previousUserSelect.current ?? "";
    previousUserSelect.current = undefined;
    setResizingAgent(false);
    if (draggedWidth.current !== undefined) saveAgentPaneWidth(draggedWidth.current);
    draggedWidth.current = undefined;
  };
  const adjustAgentResize = (delta: number) => resizeAgent(agentWidth + delta);
  useLayoutEffect(() => {
    if (!workspaceRef.current) return;
    const workspace = workspaceRef.current;
    const fit = () => {
      if (workspace.clientWidth) setWorkspaceWidth(workspace.clientWidth);
    };
    const observer = new ResizeObserver(fit);
    observer.observe(workspace);
    fit();
    return () => observer.disconnect();
  }, [agentOpen]);
  useEffect(() => () => {
    if (previousUserSelect.current !== undefined) document.body.style.userSelect = previousUserSelect.current;
  }, []);
  useEffect(() => {
    if (opening || !restored) return;
    void updatePaperProgress(doc.docId, current).catch(onLibraryError);
  }, [doc.docId, current, opening, restored, onLibraryError]);
  useEffect(() => {
    if (opening || !restored || !reopened) return;
    const save = () => {
      const point = saved.current?.point;
      if (point) persistPosition(doc.docId, { point, manual, translationMode,
        ...(portal && portalPinned.current ? { portal } : {}) }, onLibraryError);
    };
    const timer = window.setTimeout(save, 180);
    window.addEventListener("pagehide", save);
    return () => { window.clearTimeout(timer); window.removeEventListener("pagehide", save); };
  }, [doc.docId, current, manual, translationMode, portal, opening, restored, reopened, onLibraryError]);
  const onCitation = async (citation: GroundedCitation) => {
    setAgentOpen(true);
    setSidebarMode("agent");
    const request = ++citationRequest.current;
    setBacklinkPage(undefined);
    if (citation.state !== "valid" || !citation.snapshot) {
      setError(citation.reason ?? "引用未核实，已阻止跳转。");
      return;
    }
    try {
      const resolution = await resolveAnchor(doc, citation.snapshot.anchorId);
      if (!ref.current || request !== citationRequest.current) return;
      if (resolution.state !== "valid" || !resolution.snapshot) {
        setError(resolution.reason ?? "引用已失效，已阻止跳转。");
        return;
      }
      if (resolution.snapshot.docId !== doc.docId || resolution.snapshot.epoch !== doc.epoch ||
          resolution.snapshot.anchorId !== citation.snapshot.anchorId || !pages.rows[resolution.snapshot.pageIndex]) {
        setError("引用属于另一份文档或旧版本，已阻止跳转。");
        return;
      }
      const resolvedCitation = { ...citation, snapshot: resolution.snapshot };
      setError("");
      const { pageIndex, bbox } = resolution.snapshot;
      const start = bounds(ref.current);
      setAgentReturn({ point: readingPoint(pages, start), manual, top: start.top, left: start.left });
      ref.current.scrollTo({ ...annotationPosition(pages, start, { pageIndex, bbox, quads: [] }), behavior: "instant" });
      setActiveCitation(resolvedCitation);
      window.setTimeout(() => setActiveCitation(current => current === resolvedCitation ? undefined : current), 900);
    } catch (reason) {
      if (request !== citationRequest.current) return;
      setError(errorCode(reason) === "NOT_FOUND" ? "引用已失效，已阻止跳转。" : message(reason));
    }
  };
  const onBacklink = (pageIndex: number) => {
    setAgentOpen(true);
    setSidebarMode("agent");
    setBacklinkPage(pageIndex);
  };
  const first = pageAt(pages, logicalTop);
  const last = pageAt(pages, logicalTop + box.height);
  const revision = useRef(0);
  const [index, setIndex] = useState("");
  // A cold outline query can precede the worker's final index commit.
  // Retry once per document, never on every scroll or viewport refresh.
  const [indexedHandle, setIndexedHandle] = useState<string>();
  const [quality, setQuality] = useState<Awaited<ReturnType<typeof indexViewport>>>();
  const notice = quality?.diagnostics?.[current];
  const [selectionIssue, setSelectionIssue] = useState("");
  const qualityHint = selectionIssue || (quality?.scannedPages === doc.pageCount
    ? "扫描文档，无法检索文字。请手动框选原图。"
    : notice?.hint || "");
  // Index requests clear per-page hints while changing the visible range.
  // Reserve the button height after its first appearance in this document.
  // Never keep stale diagnostics or a clickable hidden control.
  const [reserveNotice, setReserveNotice] = useState(false);
  useLayoutEffect(() => {
    if (qualityHint) setReserveNotice(true);
  }, [qualityHint]);
  const selectRegion = () => setMode("region");
  useEffect(() => {
    if (!restored || !box.height || opening) return;
    const rev = ++revision.current;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout>;
    async function update() {
      try {
        const status = await indexViewport(doc, rev, first, last);
        if (stopped) return;
        if (status.error) throw new Error(status.error);
        setQuality(status);
        if (status.ready && status.pages === doc.pageCount) {
          setIndexedHandle(doc.docHandle);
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
    setQuality(undefined);
    setSelectionIssue("");
    setIndex("");
    void update();
    return () => { stopped = true; clearTimeout(timer); };
  }, [doc, first, last, box.height, opening, restored, revoke]);

  const pair = dual && !panelOpen;
  // Leave space for the full-resolution preview while dragging a region.
  const margin = mode === "region" ? Math.min(128, box.height) : box.height;
  const rows = view.viewRev ? visible(pages, { ...box, top: logicalTop }, view, pair ? 2 : 1, margin) : [];
  const translating = translationMode !== "original" && restored && !opening;
  const paintRows = previous && previous.layout === pages && previous.view === view &&
    previous.target === current && pills.length && !opening && !pair && !translating
    ? withReturnTiles(rows, previous.row, { ...box, top: logicalTop }) : rows;
  const surfaces = useMemo(() => new TileSurfaces(), [doc]);
  useLayoutEffect(() => () => surfaces.limit(0), [surfaces]);
  useLayoutEffect(() => {
    const active = paintRows.reduce((n, row) => row.tiles.reduce((a, t) => a + 4 * t.width * t.height, n), 0);
    surfaces.limit(opening || pair || translating || pills.length || mode === "region" ? 0 : (96 << 20) - active);
  }, [surfaces, paintRows, opening, pair, translating, pills.length, mode]);
  const queue = usePageTranslation(doc, translating ? viewportPages(rows, { ...box, top: logicalTop }) : [], translationMode);
  // Both panes share one layout, zoom and logical track. Only the primary
  // drives projection. A scroll on the right feeds the same primary viewport.
  useLayoutEffect(() => {
    const other = mirror.current;
    const primary = ref.current!;
    if (!other) return;
    const copy = (from: HTMLElement, to: HTMLElement) => {
      if (!from.clientWidth || !from.clientHeight || !to.clientWidth || !to.clientHeight) return;
      if (from.scrollTop !== to.scrollTop) to.scrollTop = from.scrollTop;
      if (from.scrollLeft !== to.scrollLeft) to.scrollLeft = from.scrollLeft;
    };
    const forward = () => copy(primary, other);
    const reverse = () => copy(other, primary);
    forward();
    primary.addEventListener("scroll", forward);
    other.addEventListener("scroll", reverse);
    return () => {
      primary.removeEventListener("scroll", forward);
      other.removeEventListener("scroll", reverse);
    };
  }, [pair, pages]);
  const addSelection = useCallback(async (pending: Promise<EvidencePill[]>) => {
    const revision = ++selectionRevision.current;
    setTranslation(undefined);
    try {
      const selection = await pending;
      if (revision === selectionRevision.current) setSelectionIssue("");
      setPills(old => [...old, ...selection.filter(pill => !old.some(item => item.id === pill.id))]);
      // A slow crop must never replace a more recent selection's bubble.
      if (revision === selectionRevision.current && selection.length) setTranslation({ pills: selection, preview: false });
    } catch (error) {
      if (errorCode(error) !== "CORRUPT") fail(error);
      else if (revision === selectionRevision.current) setSelectionIssue("选区文字层损坏，无法引用或翻译。请手动框选原图。");
    }
  }, [fail]);
  const removePill = (id: string) => {
    setPills(old => old.filter(pill => pill.id !== id));
    setTranslation(old => old?.pills.some(pill => pill.id === id) ? undefined : old);
  };
  useEffect(() => { if (opening) dismissTranslation(); }, [opening, dismissTranslation]);
  useEffect(() => {
    if (opening) { cancelCitationHover(); clearCitationClose(); setAcademic(undefined); setCitationPreview(undefined); return; }
    let live = true;
    void getDocumentOutline(doc).then(value => { if (live) setAcademic(value); }).catch(() => { if (live) setAcademic(undefined); });
    return () => { live = false; cancelCitationHover(); clearCitationClose(); };
  }, [doc, opening, indexedHandle]);
  const clearCitationClose = () => {
    if (citationCloseTimer.current) clearTimeout(citationCloseTimer.current);
    citationCloseTimer.current = undefined;
  };
  const cancelCitationHover = (mentionId?: string) => {
    if (mentionId && citationHover.current?.mentionId !== mentionId) return;
    citationHoverGeneration.current++;
    if (citationHoverTimer.current) clearTimeout(citationHoverTimer.current);
    citationHoverTimer.current = undefined;
    citationHover.current = undefined;
  };
  const showCitation = (mention: AcademicCitationMention) => {
    cancelCitationHover();
    clearCitationClose();
    const refs = academic?.references.filter(reference => mention.referenceIds.includes(reference.id));
    setCitationPreview({ mention, ...(refs?.length === 1 ? { reference: refs[0] } : {}), ambiguous: Boolean(refs && refs.length > 1) || mention.referenceIds.length !== 1 });
  };
  const previewCitation = (mention: AcademicCitationMention) => {
    cancelCitationHover();
    clearCitationClose();
    const generation = citationHoverGeneration.current;
    citationHover.current = { mentionId: mention.id, docId: doc.docId, docHandle: doc.docHandle };
    citationHoverTimer.current = setTimeout(() => {
      const active = citationHover.current;
      if (!active || generation !== citationHoverGeneration.current || active.mentionId !== mention.id || active.docId !== doc.docId || active.docHandle !== doc.docHandle || opening) return;
      citationHoverTimer.current = undefined;
      citationHover.current = undefined;
      showCitation(mention);
    }, 120);
  };
  const keepCitation = () => clearCitationClose();
  const scheduleCitationClose = () => { clearCitationClose(); citationCloseTimer.current = setTimeout(() => { citationCloseTimer.current = undefined; setCitationPreview(undefined); }, 180); };
  const closeCitation = () => { cancelCitationHover(); clearCitationClose(); setCitationPreview(undefined); };
  const clearPortalClose = useCallback(() => {
    if (portalCloseTimer.current) clearTimeout(portalCloseTimer.current);
    portalCloseTimer.current = undefined;
  }, []);
  const closePortal = useCallback(() => {
    clearPortalClose();
    entityHoverGeneration.current++;
    if (entityHoverTimer.current) clearTimeout(entityHoverTimer.current);
    entityHoverTimer.current = undefined;
    entityHover.current = undefined;
    portalAbort.current?.abort();
    portalAbort.current = undefined;
    portalRevision.current++;
    portalPinned.current = false;
    setPortal(undefined);
  }, [clearPortalClose]);
  const requestPortal = useCallback((target: PortalTarget, pinned: boolean) => {
    clearPortalClose();
    portalAbort.current?.abort();
    const revision = ++portalRevision.current;
    portalPinned.current = pinned;
    setPortal(target);
    const controller = new AbortController();
    portalAbort.current = controller;
    void cropRegion(doc, target.pageIndex, target.bbox, 288, controller.signal).then(image => {
      if (controller.signal.aborted || revision !== portalRevision.current) return;
      setPortal(current => {
        if (!current || revision !== portalRevision.current) return current;
        const { error: _error, ...rest } = current;
        return { ...rest, image };
      });
    }).catch(reason => {
      if (controller.signal.aborted || revision !== portalRevision.current) return;
      setPortal(current => current && revision === portalRevision.current
        ? { ...current, error: "高清裁区暂不可用，已保留标题与来源。" }
        : current);
      if (["PDF_LOCKED", "DENIED", "STALE_HANDLE"].includes(errorCode(reason))) fail(reason);
    });
  }, [clearPortalClose, doc, fail]);
  const cancelEntityHover = useCallback(() => {
    entityHoverGeneration.current++;
    if (entityHoverTimer.current) clearTimeout(entityHoverTimer.current);
    entityHoverTimer.current = undefined;
    entityHover.current = undefined;
    if (!portalPinned.current) closePortal();
  }, [closePortal]);
  const keepPortal = useCallback(() => clearPortalClose(), [clearPortalClose]);
  const schedulePortalClose = useCallback(() => {
    if (portalPinned.current) return;
    clearPortalClose();
    portalCloseTimer.current = setTimeout(() => {
      portalCloseTimer.current = undefined;
      closePortal();
    }, 180);
  }, [clearPortalClose, closePortal]);
  const previewEntity = useCallback((entity: AcademicEntity) => {
    if (portalPinned.current) return;
    clearPortalClose();
    const current = entityHover.current;
    if (current?.id === entity.id && current.docId === doc.docId && current.docHandle === doc.docHandle && portal) return;
    entityHoverGeneration.current++;
    const generation = entityHoverGeneration.current;
    if (entityHoverTimer.current) clearTimeout(entityHoverTimer.current);
    entityHover.current = { id: entity.id, docId: doc.docId, docHandle: doc.docHandle };
    entityHoverTimer.current = setTimeout(() => {
      const active = entityHover.current;
      if (!active || generation !== entityHoverGeneration.current || active.id !== entity.id || active.docId !== doc.docId || active.docHandle !== doc.docHandle || opening || portalPinned.current) return;
      entityHoverTimer.current = undefined;
      requestPortal({ pageIndex: entity.pageIndex, bbox: entity.bbox, title: `${entity.label} ${entity.number}`, subtitle: entity.caption, entity }, false);
    }, 150);
  }, [clearPortalClose, doc, opening, portal, requestPortal]);
  const leaveEntity = useCallback((entityId: string) => {
    if (portalPinned.current) return;
    if (entityHover.current?.id !== entityId) return;
    entityHoverGeneration.current++;
    if (entityHoverTimer.current) clearTimeout(entityHoverTimer.current);
    entityHoverTimer.current = undefined;
    schedulePortalClose();
  }, [schedulePortalClose]);
  const pinCrop = useCallback((pageIndex: number, bbox: [number, number, number, number], title: string, subtitle?: string, entity?: AcademicEntity) => {
    entityHoverGeneration.current++;
    if (entityHoverTimer.current) clearTimeout(entityHoverTimer.current);
    entityHoverTimer.current = undefined;
    entityHover.current = undefined;
    requestPortal({ pageIndex, bbox, title, ...(subtitle ? { subtitle } : {}), ...(entity ? { entity } : {}) }, true);
  }, [requestPortal]);
  const pinEntity = useCallback((entity: AcademicEntity) => {
    void pinCrop(entity.pageIndex, entity.bbox, `${entity.label} ${entity.number}`, entity.caption, entity);
  }, [pinCrop]);
  const pinPill = useCallback((pill: EvidencePill) => {
    if (pill.image) void pinCrop(pill.pageIndex, pill.bbox, "框选区域", `第 ${pill.pageIndex + 1} 页`);
  }, [pinCrop]);
  useEffect(() => {
    if (opening) cancelEntityHover();
    return () => cancelEntityHover();
  }, [doc, opening, cancelEntityHover]);
  useLayoutEffect(() => {
    if (!citationRestore || !box.width || suspended.current) return;
    const el = ref.current!;
    const { top: projectedTop, left: projectedLeft } = project(pages, box, citationRestore.point);
    const top = Math.max(0, Math.min(el.scrollHeight - el.clientHeight, citationRestore.top));
    const left = Math.max(0, Math.min(el.scrollWidth - el.clientWidth, citationRestore.left));
    el.scrollTo({ top: Number.isFinite(top) ? Math.round(top) : Math.round(projectedTop), left: Number.isFinite(left) ? Math.round(left) : Math.round(projectedLeft), behavior: "instant" });
    // Commit once. A second write on a later frame overwrites newer input.
    const next = bounds(el);
    saved.current = { pages, box: next, point: readingPoint(pages, next) };
    setBox(next);
    setCitationRestore(undefined);
    setCitationReturn(undefined);
  }, [citationRestore, pages, box, resume]);
  const changeMode = (requested: SelectableReaderMode) => setMode(old => toggleReaderMode(old, requested));
  const browse = () => setMode(browseReaderMode());
  const strip = (right: boolean, translated: boolean) => (
    <div className="strip" style={{ width: pages.width, height: pages.track }}>
      {paintRows.map(({ page, top, left, width, height, tiles }) =>
        <section key={page.pageIndex} data-page={page.pageIndex} inert={tiles === previous?.row.tiles} aria-label={`第 ${page.pageIndex + 1} 页`} style={{ top: top - logicalTop + box.top, left, width, height }}>
          {tiles.map(tile => <PageTile key={tile.tileOrigin.join("-")} {...{ tile, doc, view, retry, fail, surfaces }} schedule={tiles === previous?.row.tiles ? null : schedule} />)}
          {translated && <PageTranslation queue={queue} pageIndex={page.pageIndex} pdfRotate={page.pdfRotate} width={width} height={height} />}
          <AnnotationLayer state={annotations} page={page.pageIndex} />
          <SelectionOverlay doc={doc} pageIndex={page.pageIndex} pills={pills} onSelection={addSelection}
            interactive={!right && mode === "region"} />
          {mode === "browse" && (!right || translated) && academic?.mentions.filter(mention => mention.pageIndex === page.pageIndex).map(mention => {
            const refs = academic.references.filter(reference => mention.referenceIds.includes(reference.id));
            const canJump = citationCanJump(mention, refs);
            return <CitationHotspot key={mention.id} mention={mention} canJump={canJump}
              onPreview={() => previewCitation(mention)} onCancelPreview={() => cancelCitationHover(mention.id)} onOpen={() => showCitation(mention)} />;
          })}
          {mode === "browse" && (!right || translated) && academic?.entities.filter(entity => entity.pageIndex === page.pageIndex && entity.confidence >= .75).map(entity =>
            <EntityHotspot key={`entity-hotspot-${entity.id}`} entity={entity}
              onPreview={() => previewEntity(entity)} onLeave={() => leaveEntity(entity.id)} onOpen={() => pinEntity(entity)} />
          )}
          {activeCitation?.snapshot?.pageIndex === page.pageIndex && <div
            className="grounding-highlight"
            style={{ left: `${activeCitation.snapshot.bbox[0] * 100}%`, top: `${activeCitation.snapshot.bbox[1] * 100}%`, width: `${(activeCitation.snapshot.bbox[2] - activeCitation.snapshot.bbox[0]) * 100}%`, height: `${(activeCitation.snapshot.bbox[3] - activeCitation.snapshot.bbox[1]) * 100}%` }}
            aria-label="引用定位高亮"
          />}
          {academicHighlight?.pageIndex === page.pageIndex && <div
            className="academic-highlight"
            style={{ left: `${academicHighlight.bbox[0] * 100}%`, top: `${academicHighlight.bbox[1] * 100}%`, width: `${(academicHighlight.bbox[2] - academicHighlight.bbox[0]) * 100}%`, height: `${(academicHighlight.bbox[3] - academicHighlight.bbox[1]) * 100}%` }}
            aria-label="学术结构定位高亮"
          />}
          {!opening && backlinks[page.pageIndex] && <button type="button" className="page-backlink"
            style={{ top: 8 + Math.max(0, Math.min(height - 44, logicalTop - top)),
              right: 8 + Math.max(0, left + width - box.left - box.width) }}
            onClick={() => onBacklink(page.pageIndex)}>
            {backlinks[page.pageIndex]!.answers.length} 条 Agent 反查
          </button>}
        </section>)}
      {!right && mode === "text" && <TextSelectionOverlay doc={doc} pages={pages} logicalTop={logicalTop} box={box}
        onSelection={addSelection} dismissOnTap={Boolean(translation)} />}
    </div>
  );
  return <>
    <nav aria-label="阅读工具">
      <button disabled={!current} onClick={() => jump(current - 1)} aria-label="上一页">↑</button>
      <span>{current + 1} / {doc.pageCount}</span>
      <button disabled={current === doc.pageCount - 1} onClick={() => jump(current + 1)} aria-label="下一页">↓</button>
      <i />
      <button aria-label="缩小" onClick={() => changeZoom(clamp(zoom / 1.2))}>−</button>
      <button className="zoom-percent" title="原始大小" onClick={() => changeZoom(1)}>{Math.round(zoom * 100)}%</button>
      <button aria-label="放大" onClick={() => changeZoom(clamp(zoom * 1.2))}>+</button>
      <button aria-pressed={manual === null} onClick={() => changeZoom(null)}>适应页宽</button>
      <button aria-pressed={isReaderModePressed(mode, "browse")} onClick={browse}>浏览</button>
      <button aria-pressed={isReaderModePressed(mode, "text")} onClick={() => changeMode("text")}>划词</button>
      <button aria-pressed={isReaderModePressed(mode, "region")} onClick={() => changeMode("region")}>框选</button>
      <button aria-pressed={agentOpen} aria-expanded={agentOpen} onClick={() => setAgentOpen(open => !open)}>侧栏</button>
      <div className="translation-modes" role="group" aria-label="翻译视图">
        {(Object.keys(views) as TranslationMode[]).map(value => <button key={value}
          aria-pressed={translationMode === value} onClick={() => setTranslationMode(value)}>{views[value]}</button>)}
      </div>
    </nav>
    <div ref={workspaceRef} className={`viewer-workspace${resizingAgent ? " resizing-agent" : ""}`}>
      {agentOpen && <>
        <div className="agent-dock" style={{ width: agentWidth, flexBasis: agentWidth }}>
          <SidebarTabs mode={sidebarMode} select={next => { setAgentOpen(true); setSidebarMode(next); }} close={() => setAgentOpen(false)} />
          <div id="reader-sidebar-panel" className="agent-dock-panel" role="tabpanel" aria-label={sidebarTabs.find(tab => tab.mode === sidebarMode)?.label}>
          {restored && !opening && sidebarMode === "agent" && <AgentSidebar draft={draft} doc={doc} documentTitle={documentTitle} currentPage={current} pills={pills}
            qualityHint={qualityHint} selectRegion={selectRegion}
            removePill={removePill} onError={fail}
            onAnnotate={annotations.canAdd ? message => annotations.answer(message, current) : undefined}
            onCitation={onCitation}
            onBacklinks={updateBacklinks} backlink={backlinkPage === undefined ? undefined : backlinks[backlinkPage]}
            dismissBacklink={() => setBacklinkPage(undefined)} />}
          {restored && !opening && sidebarMode === "annotations" && <AnnotationPanel state={annotations} current={current}
            jump={anchor => ref.current?.scrollTo({ ...annotationPosition(pages, box, anchor), behavior: "instant" })} />}
          {restored && !opening && (sidebarMode === "outline" || sidebarMode === "entities") && <AcademicPanel key={indexedHandle} doc={doc} mode={sidebarMode as AcademicPanelMode} jump={jumpAcademic} onPin={pinEntity} />}
          </div>
        </div>
        <div className="pane-resizer" role="separator" aria-label="调整 PDF 与 Agent 分栏宽度"
          aria-orientation="vertical" aria-valuemin={Math.min(MIN_AGENT_PANE_WIDTH, agentMax)}
          aria-valuemax={agentMax} aria-valuenow={agentWidth} tabIndex={0}
          onPointerDown={beginAgentResize} onPointerMove={moveAgentResize} onPointerUp={endAgentResize} onPointerCancel={endAgentResize} onLostPointerCapture={endAgentResize}
          onDoubleClick={() => resizeAgent(resetAgentPaneWidth(workspaceWidth, comparing))}
          onKeyDown={event => {
            if (event.key === "ArrowLeft") { event.preventDefault(); adjustAgentResize(-16); }
            if (event.key === "ArrowRight") { event.preventDefault(); adjustAgentResize(16); }
          }} />
      </>}
      <div className="reading-split" ref={splitRef}>
        <div className="pdf-pane" onPointerDownCapture={event => {
          // The draggable Portal header must not capture its close button.
          if ((event.target as Element).closest(".entity-portal header button")) event.stopPropagation();
        }}>
          <div className={pair ? "page-pair" : "page-single"}>
            <main ref={ref} className="viewport" onScroll={schedule?.refresh} data-view={view.viewRev} data-zoom={zoom} data-render-zoom={view.zoom} data-height={pages.height} tabIndex={0} aria-label={translating && !pair ? "PDF 原址译文" : "PDF 原版页面"}>
              {strip(false, translating && !pair)}
            </main>
            {pair && <div ref={mirror} className="viewport" onScroll={schedule?.refresh} data-zoom={zoom} tabIndex={0} aria-label="PDF 原址译文">
              {strip(true, translating)}
            </div>}
          </div>
          {agentReturn && <button className="agent-return" onClick={() => {
            citationRequest.current++;
            setCitationRestore(agentReturn);
            setManual(agentReturn.manual);
            setAgentReturn(undefined);
            setActiveCitation(undefined);
          }}>返回引用前位置</button>}
          {error && <aside role="alert">{error}<button onClick={() => { setError(""); setRetry(retry + 1); }}>重试</button></aside>}
          {pills.length > 0 && <aside className="context-tray" aria-label="Context Pills">
            <header><strong>Context Pills</strong><button onClick={() => { setPills([]); dismissTranslation(); }}>清空</button></header>
            {pills.map(pill => <PillPreview key={pill.id} pill={pill} remove={() => removePill(pill.id)}
              annotate={annotations.canAdd ? () => { annotations.selection(pill); removePill(pill.id); } : undefined}
              translate={() => { selectionRevision.current++; setTranslation({ pills: [pill], preview: true }); }} />)}
          </aside>}
          {citationPreview && <CitationPopover mention={citationPreview.mention} {...(citationPreview.reference ? { reference: citationPreview.reference } : {})} reverseMentions={academic?.mentions.filter(item => citationPreview.reference?.mentions.includes(item.id)) ?? []}
            ambiguous={citationPreview.ambiguous} onClose={closeCitation} onKeepAlive={keepCitation}
            onScheduleClose={scheduleCitationClose} onJump={() => {
              if (!citationPreview.reference || !ref.current) return;
              remember(bounds(ref.current));
              setCitationReturn({ point: saved.current?.point ?? readingPoint(pages, { ...box, top: ref.current.scrollTop, left: ref.current.scrollLeft }), manual, top: ref.current.scrollTop, left: ref.current.scrollLeft });
              jumpAcademic({ pageIndex: citationPreview.reference.pageIndex, bbox: citationPreview.reference.bbox }, true);
            }} onReturn={citationReturn ? () => {
              setCitationRestore(citationReturn);
              setManual(citationReturn.manual);
            } : undefined} />}
          {portal && <EntityPortal target={portal} pinned={portalPinned.current} onClose={closePortal}
            onKeepAlive={keepPortal} onScheduleClose={schedulePortalClose}
            onJump={(pageIndex, bbox) => jumpAcademic({ pageIndex, bbox })} />}
        </div>
        {!opening && translation && <TranslateBubble key={translation.pills[0]!.id + translation.preview}
          doc={doc} pages={pages} box={box} pills={translation.pills} openPreview={translation.preview}
          close={dismissTranslation} onPanelChange={setPanelOpen} onPin={pinPill} />}
      </div>
    </div>
    <footer className={reserveNotice ? "has-notice" : undefined}>{qualityHint && <button type="button" title={qualityHint} onClick={selectRegion}>
      {qualityHint.split("。")[0]} · 框选看图
    </button>}{translating ? <TranslationStatus queue={queue} doc={doc} cancel={() => setTranslationMode("original")} />
      : <><span>只读 · {dpr}×</span><span data-index={index}>{index}</span><code title={doc.docId}>SHA-256　{shortDigest(doc.docId)}…</code></>}</footer>
  </>;
}

export function Reader() {
  const desktop = isTauri();
  const [tabs, setTabs] = useState<PaperTab[]>([]);
  const [doc, setDoc] = useState<Document>();
  const capture = useRef<() => ReadingState>(null);
  const [papers, setPapers] = useState<PaperRecord[]>([]);
  const [directories, setDirectories] = useState<WatchedDirectory[]>([]);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const switching = useRef(false);
  const listRevision = useRef(0);
  const [libraryNotice, setLibraryNotice] = useState("");
  const reportLibraryError = useCallback(() => setLibraryNotice("文献库暂时无法更新"), []);
  const refreshPapers = useCallback(async () => {
    if (!desktop) return;
    const revision = ++listRevision.current;
    try {
      const records = await listPapers();
      if (revision === listRevision.current) {
        setPapers(records);
        setLibraryNotice("");
      }
    } catch {
      if (revision === listRevision.current) reportLibraryError();
    }
  }, [desktop, reportLibraryError]);

  useEffect(() => {
    if (!desktop) return;
    let stop: (() => void) | undefined;
    let active = true;
    void listWatchedDirectories().then(roots => { if (active) setDirectories(roots); }).catch(reportLibraryError);
    void listen("paper-library-changed", () => { void refreshPapers(); }).then(unlisten => {
      if (active) stop = unlisten;
      else unlisten();
    }).catch(reportLibraryError);
    return () => { active = false; stop?.(); };
  }, [desktop, refreshPapers, reportLibraryError]);

  useEffect(() => {
    void refreshPapers();
    // The worker may refine a paper's title after indexing its first page.
    if (!doc) return;
    const timers = [350, 1500, 4000].map(delay => window.setTimeout(refreshPapers, delay));
    return () => timers.forEach(timer => window.clearTimeout(timer));
  }, [doc, refreshPapers]);

  const revoke = useCallback((reason: unknown) => {
    if (switching.current) return;
    setDoc(current => current === doc ? undefined : current);
    setError(message(reason));
  }, [doc]);

  async function activate(id?: Document["docId"], action: "tab" | "picker" | "close" = "tab") {
    if (switching.current || (action === "tab" && id === doc?.docId)) return;
    switching.current = true;
    const reading = capture.current?.();
    if (doc && reading) persistPosition(doc.docId, reading, reportLibraryError);
    // Run stream cleanups before invoking native open/close, even for a
    // same-document picker result that reuses the stored transcript.
    flushSync(() => setBusy(true));
    setError("");
    const saved = tabs.map(tab => tab.docId === doc?.docId && reading ? { ...tab, reading } : tab);
    try {
      if (!id && action !== "picker") {
        setTabs(action === "close" ? saved.filter(tab => tab.docId !== doc?.docId) : saved);
        setDoc(undefined);
        if (doc) await closeDocument(doc);
        return;
      }

      // Always obtain a fresh native snapshot, even if the picker ultimately
      // returns the current paper. Only the verified digest selects a tab.
      const opened = await openDocument(id);
      if (id && opened.docId !== id) {
        await closeDocument(opened);
        throw new Error("DOC_CHANGED");
      }
      const nextTabs = openTab(saved, opened);
      setTabs(nextTabs);
      setDoc(opened);
    } catch (reason) {
      if (errorCode(reason) !== "CANCELLED") {
        if (id || action === "picker") setTabs(saved);
        setDoc(undefined);
        setError(message(reason));
      }
    } finally {
      switching.current = false;
      setBusy(false);
    }
  }

  function close(id: Document["docId"]) {
    if (doc?.docId === id) void activate(undefined, "close");
    else setTabs(old => old.filter(tab => tab.docId !== id));
  }

  async function addDirectory() {
    if (busy) return;
    setBusy(true);
    try { setPapers(await pickWatchedDirectory()); setDirectories(await listWatchedDirectories()); await refreshPapers(); }
    catch (reason) { if (errorCode(reason) !== "CANCELLED") setError("无法添加文件夹，请重试。"); }
    finally { setBusy(false); }
  }

  async function removeDirectory(id: number) {
    if (busy) return;
    setBusy(true);
    try { setPapers(await removeWatchedDirectory(id)); setDirectories(await listWatchedDirectories()); await refreshPapers(); }
    catch { setError("无法移除文件夹，请重试。"); }
    finally { setBusy(false); }
  }

  async function deleteRecord(record: PaperRecord) {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      await removePaper(record.docId);
      close(record.docId);
      await refreshPapers();
    } catch {
      setError("移除失败，请重试。");
    } finally {
      setBusy(false);
    }
  }

  const currentPaper = papers.find(paper => paper.docId === doc?.docId);
  const currentTab = tabs.find(tab => tab.docId === doc?.docId);
  return <div className="reader">
    <header className="tab-bar">
      <img className="brand-mark" src="/pdfx-brand-mark.png" alt="" aria-hidden="true" />
      <strong>PDFX</strong>
      <DocumentTabs tabs={tabs} papers={papers} active={doc?.docId} disabled={busy} activate={activate} close={close} />
      {doc && <button className="open" disabled={busy} onClick={() => void activate(undefined, "picker")}>
        {busy ? "正在打开…" : "打开 PDF"}</button>}
    </header>
    {libraryNotice && <div className="library-notice" role="status">{libraryNotice}</div>}
    {error && <div className="library-notice" role="alert">{error}</div>}
    {doc ? <div className="reader-center" inert={busy}>
      <Viewer key={`${doc.docHandle}:${doc.epoch}`} doc={doc} documentTitle={currentPaper?.title ?? doc.name}
        capture={capture} initial={currentTab?.reading} opening={busy} revoke={revoke} onLibraryError={reportLibraryError} />
    </div> : <PaperLibraryList records={papers} directories={directories} desktop={desktop} busy={busy}
      onOpen={record => void activate(record?.docId, record ? "tab" : "picker")}
      onMetadataSaved={refreshPapers}
      onRemove={record => void deleteRecord(record)} onAddDirectory={() => void addDirectory()}
      onRemoveDirectory={id => void removeDirectory(id)} />}
  </div>;
}
