import { isTauri } from "@tauri-apps/api/core";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { openDocument, renderTile, type Document, type Tile, type View } from "../ipc/pdf";
import { layout, pageAt, pointsToCss, visible, type Bounds } from "./layout";

const message = (error: unknown) => {
  const code = error instanceof Error ? error.message : String(error);
  switch (code) {
    case "STREAM_BROKEN": return "渲染进程中断，请重试。";
    case "TIMEOUT": return "渲染超时，请重试。";
    case "PDF_LOCKED": return "此文档需要密码。";
    case "CORRUPT": return "无法解析这份 PDF。";
    case "LIMIT": return "文档超过当前读取上限。";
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
  schedule: ReturnType<typeof scheduler>;
  retry: number;
  fail: (error: string) => void;
}

function PageTile({ doc, tile, view, schedule, retry, fail }: TileProps) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [x, y] = tile.tileOrigin;
  const [w, h] = tile.fullSize;
  useEffect(() => {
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
        if (!abort.signal.aborted) fail(message(error));
      }
    });
    return () => { remove(); abort.abort(); };
  }, [doc, tile.pageIndex, x, y, view, retry, schedule, fail]);
  return <canvas ref={ref} style={{ left: x / w * 100 + "%", top: y / h * 100 + "%",
    width: tile.width / w * 100 + "%", height: tile.height / h * 100 + "%" }} />;
}

const clamp = (zoom: number) => Math.min(8, Math.max(0.01, zoom));

function Viewer({ doc }: { doc: Document }) {
  const ref = useRef<HTMLElement>(null);
  const schedule = useMemo(scheduler, []);
  const [box, setBox] = useState<Bounds>({ width: 0, height: 0, top: 0, left: 0 });
  const [dpr, setDpr] = useState(window.devicePixelRatio);
  const pinchStart = useRef(1);
  const [manual, setManual] = useState<number | null>(null);
  const [error, fail] = useState("");
  const [retry, setRetry] = useState(0);
  const widest = useMemo(() => Math.max(...doc.pages.map(p => p.width)), [doc]);
  const zoom = manual ?? clamp((box.width - 40) / (widest * pointsToCss));
  const pages = useMemo(() => layout(doc.pages, zoom, box.width), [doc, zoom, box.width]);
  const previous = useRef<ReturnType<typeof layout> | null>(null);
  const [view, setView] = useState<View>({ zoom, dpr, viewRev: 0 });
  const current = pageAt(pages, box.top + box.height / 2);

  useLayoutEffect(() => {
    const el = ref.current!;
    const measure = () => {
      setBox({ width: el.clientWidth, height: el.clientHeight, left: el.scrollLeft, top: el.scrollTop });
      setDpr(window.devicePixelRatio);
    };
    const observer = new ResizeObserver(measure);
    observer.observe(el);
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
    const old = previous.current;
    if (old) {
      const center = el.scrollTop + el.clientHeight / 2;
      const i = pageAt(old, center);
      const before = old.rows[i]!, after = pages.rows[i]!;
      const ratio = after.height / before.height;
      el.scrollTop = after.top + (center - before.top) * ratio - el.clientHeight / 2;
      el.scrollLeft = (pages.width - el.clientWidth) / 2 +
        (el.scrollLeft - (old.width - el.clientWidth) / 2) * ratio;
    }
    previous.current = pages;
    setBox(value => ({ ...value, top: el.scrollTop, left: el.scrollLeft }));
  }, [pages, box.width]);

  useEffect(() => {
    if (!box.width) return;
    // Keep existing canvases during continuous zoom. Redraw at device
    // resolution once input settles, independently of page layout.
    const timer = setTimeout(() => {
      fail("");
      setView(old => ({ zoom, dpr, viewRev: old.viewRev + 1 }));
    }, view.viewRev ? 100 : 0);
    return () => clearTimeout(timer);
  }, [zoom, dpr, box.width]);

  useEffect(() => {
    const el = ref.current!;
    const wheel = (event: WheelEvent) => {
      if (!event.ctrlKey && !event.metaKey) return;
      event.preventDefault();
      setManual(old => clamp((old ?? zoom) * Math.exp(-event.deltaY / 300)));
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
      if (Number.isFinite(scale)) setManual(clamp(pinchStart.current * scale));
    };
    el.addEventListener("gesturestart", start);
    el.addEventListener("gesturechange", pinch);
    return () => {
      el.removeEventListener("wheel", wheel);
      el.removeEventListener("gesturestart", start);
      el.removeEventListener("gesturechange", pinch);
    };
  }, [zoom]);

  const jump = (i: number) => {
    const el = ref.current!;
    const instant = document.hidden || matchMedia("(prefers-reduced-motion: reduce)").matches;
    el.scrollTo({ top: pages.rows[i]!.top - 20, behavior: instant ? "instant" : "smooth" });
    if (instant) setBox(old => ({ ...old, top: el.scrollTop }));
  };
  const rows = view.viewRev ? visible(pages, box, view) : [];
  return <>
    <nav aria-label="阅读工具">
      <button disabled={!current} onClick={() => jump(current - 1)} aria-label="上一页">↑</button>
      <span>{current + 1} / {doc.pageCount}</span>
      <button disabled={current === doc.pageCount - 1} onClick={() => jump(current + 1)} aria-label="下一页">↓</button>
      <i />
      <button aria-label="缩小" onClick={() => setManual(clamp(zoom / 1.2))}>−</button>
      <button title="原始大小" onClick={() => setManual(1)}>{Math.round(zoom * 100)}%</button>
      <button aria-label="放大" onClick={() => setManual(clamp(zoom * 1.2))}>+</button>
      <button aria-pressed={manual === null} onClick={() => setManual(null)}>适应页宽</button>
    </nav>
    <main ref={ref} className="viewport" tabIndex={0} aria-label="PDF 原版页面">
      <div className="strip" style={{ width: pages.width, height: pages.height }}>
        {rows.map(({ page, top, left, width, height, tiles }) =>
          <section key={page.pageIndex} aria-label={`第 ${page.pageIndex + 1} 页`} style={{ top, left, width, height }}>
            {tiles.map(tile => <PageTile key={tile.tileOrigin.join("-")} {...{ tile, doc, view, schedule, retry, fail }} />)}
          </section>)}
      </div>
    </main>
    {error && <aside role="alert">{error}<button onClick={() => { fail(""); setRetry(retry + 1); }}>重试</button></aside>}
    <footer><span>只读 · {dpr}×</span><code title={doc.docId}>SHA-256　{doc.docId.slice(0, 16)}…</code></footer>
  </>;
}

export function Reader() {
  const [doc, setDoc] = useState<Document>();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const desktop = isTauri();
  async function open() {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      setDoc(await openDocument());
    } catch (reason) {
      if (reason !== "CANCELLED") {
        setDoc(undefined);
        setError(message(reason));
      }
    } finally { setBusy(false); }
  }
  const button = <button className="open" onClick={open} disabled={busy || !desktop}>
    {busy ? "正在打开…" : "打开 PDF"}</button>;
  return <div className="reader">
    <header><strong>PDFX</strong><span>{doc?.name ?? "本地阅读"}</span>{doc && button}</header>
    {doc ? <Viewer key={doc.docHandle} doc={doc} /> :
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
  </div>;
}
