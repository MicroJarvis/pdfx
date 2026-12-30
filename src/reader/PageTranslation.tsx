import { memo, useLayoutEffect, useMemo, useReducer, useRef, useState, type ReactNode } from "react";
import type { Document } from "../ipc/pdf";
import type { ReadingState } from "./DocumentTabs";
import { PageQueue, type Block } from "./pageQueue";
import { DocumentGlossary } from "./TranslatePanel";

export type TranslationMode = NonNullable<ReadingState["translationMode"]>;
export const views = { original: "原文", inplace: "全文原址译文", dual: "原文·译文双栏对照" };

const INLINE_MARKER = /\[\[PDFX_(BOLD|ITALIC)_(OPEN|CLOSE)\]\]/g;

export function plainInlineText(text: string) {
  return text.replace(INLINE_MARKER, "");
}

/** Parse only native translation markers. Malformed nesting degrades to text. */
export function parseInlineMarkup(text: string): ReactNode {
  const root: { children: ReactNode[] } = { children: [] };
  const stack: { kind: "strong" | "em"; children: ReactNode[] }[] = [];
  let cursor = 0;
  const append = (value: ReactNode) => (stack.at(-1) ?? root).children.push(value);
  for (const match of text.matchAll(INLINE_MARKER)) {
    if (match.index! > cursor) append(text.slice(cursor, match.index));
    const kind = match[1] === "BOLD" ? "strong" : "em";
    if (match[2] === "OPEN") {
      stack.push({ kind, children: [] });
    } else {
      const node = stack.pop();
      if (!node || node.kind !== kind) return plainInlineText(text);
      append(kind === "strong" ? <strong>{node.children}</strong> : <em>{node.children}</em>);
    }
    cursor = match.index! + match[0].length;
  }
  if (cursor < text.length) append(text.slice(cursor));
  return stack.length ? plainInlineText(text) : root.children;
}

export function usePageTranslation(doc: Document, indices: number[], mode: TranslationMode) {
  const [, redraw] = useReducer(n => n + 1, 0);
  const queue = useMemo(() => new PageQueue(doc, redraw), [doc]);
  const pages = indices.join(",");
  useLayoutEffect(() => () => queue.setViewport([]), [queue]);
  useLayoutEffect(() => {
    const refresh = () => queue.setViewport(indices, true);
    refresh();
    window.addEventListener("pdfx-translation-change", refresh);
    return () => window.removeEventListener("pdfx-translation-change", refresh);
  }, [queue, pages, mode]);
  return queue;
}

export function TranslationStatus({ queue, doc, cancel }: { queue: PageQueue; doc: Document; cancel: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const { done, total, pending, failed, cached, route } = queue.progress();
  const error = queue.errors.values().next().value;
  const status = error ? (error === "NOT_FOUND" ? "请在 Agent 配置模型" : "读取译文失败")
    : pending ? "正在读取当前页…" : !total ? "当前页无可译段落" : "已译 " + done + " / " + total + (failed ? " · 失败 " + failed : "");
  return <div className="translation-progress">
    <span role="status">{status}</span>
    {error && <button title={error} onClick={() => window.dispatchEvent(new Event("pdfx-translation-change"))}>重试</button>}
    {!!cached && <span>缓存 {cached}</span>}
    {route && <span className="page-route" title={route.modelId}>{route.slot === "primary" ? "回退主力" : "轻量翻译"} · {route.modelId}</span>}
    <button onClick={() => dialog.current?.showModal()}>术语表</button>
    <button onClick={cancel}>取消翻译</button>
    <dialog ref={dialog} className="page-dialog translate-box" aria-label="本篇术语表">
      <form method="dialog"><button>关闭</button></form>
      <DocumentGlossary doc={doc} block={null} streaming={false} onBusy={() => {}} onInvalidate={() => {}} />
    </dialog>
  </div>;
}

// Fit actual Chinese advances into the original ink runs. No paragraph-sized
// white rectangles over a ragged edge, interline rule or column gutter.
export function typeset(lengths: number[], height: number, text: string, measure: (s: string, size: number) => number) {
  const chars = Array.from(plainInlineText(text).replace(/\s+/g, " ").trim());
  const wrap = (size: number) => {
    let offset = 0;
    const lines = lengths.map(length => {
      let low = 0, high = Math.min(chars.length - offset, Math.ceil(length / size * 5));
      while (low < high) {
        const n = Math.ceil((low + high) / 2);
        if (measure(chars.slice(offset, offset + n).join(""), size) <= length - 0.5) low = n;
        else high = n - 1;
      }
      offset += low;
      return chars.slice(offset - low, offset).join("");
    });
    return { size, lines, overflow: offset < chars.length };
  };
  const max = Math.max(1, height * .97);
  const min = Math.min(max, Math.max(9, max * .72));
  let result = wrap(max);
  if (result.overflow) {
    let lo = min, hi = max;
    result = wrap(lo);
    if (!result.overflow) for (let i = 0; i < 5; i++) {
      const test = wrap((lo + hi) / 2);
      if (test.overflow) hi = test.size;
      else { result = test; lo = test.size; }
    }
  }
  return result;
}

type Ink = { x: number; y: number; w: number; h: number };

// A form or page-sized background can hide multiple paints behind one PDFium
// object. Sample both long edges of each actual run in backing-store pixels.
// If the two sides disagree, leave that region in the original raster.
export function paperColors(page: HTMLElement, lines: Ink[], vertical: boolean) {
  const origin = page.getBoundingClientRect();
  const tiles = Array.from(page.querySelectorAll<HTMLCanvasElement>("canvas[data-view]"), tile => {
    const box = tile.getBoundingClientRect();
    return { tile, x: box.left - origin.left, y: box.top - origin.top, sx: tile.width / box.width, sy: tile.height / box.height };
  });
  return lines.map(source => {
    // The mode is stable when a nearby row contributes many different
    // antialiasing shades. A second flat fill persists across the band.
    const counts = new Map<number,number>();
    const bands: { pixels: Uint32Array; length: number; depth: number }[] = [];
    const coverage = [0, 0];
    for (const { tile, x, y, sx, sy } of tiles) {
      const left = (source.x - x) * sx, right = left + source.w * sx;
      const top = (source.y - y) * sy, bottom = top + source.h * sy;
      const start = Math.max(0, Math.floor(vertical ? top : left));
      const end = Math.min(vertical ? tile.height : tile.width, Math.ceil(vertical ? bottom : right));
      if (start >= end) continue;
      const edges = [Math.floor(vertical ? left : top) - 2, Math.ceil(vertical ? right : bottom) - 1];
      for (const [side, edge] of edges.entries()) {
        const limit = vertical ? tile.width : tile.height;
        const bandStart = Math.max(0, edge);
        const bandEnd = Math.min(limit, edge + 3);
        if (bandStart >= bandEnd) continue;
        const ctx = tile.getContext("2d")!;
        let data: Uint8ClampedArray;
        try {
          data = vertical
            ? ctx.getImageData(bandStart, start, bandEnd - bandStart, end - start).data
            : ctx.getImageData(start, bandStart, end - start, bandEnd - bandStart).data;
        } catch {
          return undefined;
        }
        const pixels = new Uint32Array(data.buffer);
        bands.push({ pixels, length: end-start, depth: bandEnd-bandStart });
        for (const pixel of pixels) counts.set(pixel, (counts.get(pixel) ?? 0)+1);
        coverage[side] = coverage[side]! + (end - start) / (vertical ? sy : sx);
      }
    }
    // Wait for all tiles spanned by the line before deciding it is safe.
    if (!counts.size || coverage.some(n => n + .01 < (vertical ? source.h : source.w))) return undefined;
    let paper = 0, peak = 0;
    for (const [pixel,count] of counts) if (count > peak) { paper = pixel; peak = count; }
    const rgb = [paper & 255, (paper >>> 8) & 255, (paper >>> 16) & 255];
    for (const { pixels, length, depth } of bands) {
      let run = 0;
      for (let i=0; i<length; i++) {
        let solid = true;
        const first = pixels[vertical ? i*depth : i]!;
        for (let j=0; j<depth; j++) {
          const pixel = pixels[vertical ? i*depth+j : j*length+i]!;
          if (pixel !== first || rgb.every((c,k) => Math.abs(((pixel >>> (8*k)) & 255) - c) <= 34)) {
            solid = false;
            break;
          }
        }
        run = solid ? run+1 : 0;
        if (run > Math.max(5,length*.15)) return undefined;
      }
    }
    return { background: "rgb(" + rgb.join(",") + ")", color: rgb[1]! > 130 ? "#171b1b" : "white" };
  });
}

const Paragraph = memo(function Paragraph({ block, width, height, text, streaming }: {
  block: Block; width: number; height: number; text: string; streaming: boolean;
}) {
  const root = useRef<HTMLDivElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const [paper, setPaper] = useState<ReturnType<typeof paperColors>>([]);
  const vertical = block.turn % 2 !== 0;
  const lines = useMemo(() => block.lines.map(([l,t,r,b],i) => {
    const ink = { x: l*width, y: t*height, w: (r-l)*width, h: (b-t)*height };
    const advance = vertical ? ink.h : ink.w;
    const size = vertical ? ink.w : ink.h;
    const pad = Math.min(3, Math.max(2, size*.14));
    const [left,top,right,bottom] = block.limits?.[i] ?? [0,0,1,1];
    // The backing store is integral while fitted pages can have fractional
    // dimensions. Reserve the extra pixel at a fractional hard boundary.
    const extent = (a: number, b: number, low: number, high: number, scale: number) => {
      const start = Math.abs(Math.round(scale)-scale)<.01 ? low*scale : Math.ceil(low*scale+.5);
      const end = Math.abs(Math.round(scale)-scale)<.01 ? high*scale : Math.floor(high*scale-.5);
      return [Math.max(Math.min(a*scale,start), Math.round(a*scale-pad)),
        Math.min(Math.max(b*scale,end), Math.round(b*scale+pad))] as const;
    };
    const [x,endX] = extent(l,r,left,right,width);
    const [y,endY] = extent(t,b,top,bottom,height);
    const w = endX-x, h = endY-y;
    // A short sign or conjunction can otherwise lose a whole ideograph to
    // the wrap tolerance. Keep a full pixel of clearance at each end.
    const length = advance < 2.5*size ? Math.max(advance, Math.min(advance+1, (vertical ? h : w)-2)) : advance;
    const low = vertical ? left*width : top*height;
    const high = vertical ? right*width : bottom*height;
    return { x, y, w, h, length, size, ink, room: vertical ? w : h, low, high };
  }), [block, width, height, vertical]);
  useLayoutEffect(() => {
    const page = root.current!.parentElement!;
    const sample = () => setPaper(paperColors(page, lines.map(line => line.ink), vertical));
    sample();
    const observer = new MutationObserver(sample);
    observer.observe(page, { attributes: true, attributeFilter: ["data-view"], subtree: true });
    return () => observer.disconnect();
  }, [lines, vertical]);
  const weight = block.heading ? 600 : 400;
  const fit = useMemo(() => {
    const ctx = document.createElement("canvas").getContext("2d")!;
    const heights = lines.map(l => l.size).sort((a, b) => a - b);
    const median = heights[Math.floor(heights.length / 2)] ?? 1;
    return typeset(lines.map(l => l.length), median, text, (s, size) => {
      ctx.font = weight + " " + size + "px system-ui, sans-serif";
      return ctx.measureText(s).width;
    });
  }, [lines, text, weight]);
  // A narrow seam can only join two painted lines in the same paragraph.
  // Leave the ragged ends, missing tiles, and any intervening rules intact.
  const seams = lines.map((line, i) => {
    const next = lines[i+1];
    const color = paper[i]?.background;
    if (!next || !color || paper[i+1]?.background !== color ||
        (streaming && (!fit.lines[i] || !fit.lines[i+1]))) return null;
    const [a,b] = block.turn === 1 || block.turn === 2 ? [next,line] : [line,next];
    const start = vertical ? a.x+a.w : a.y+a.h;
    const end = vertical ? b.x : b.y;
    if (end<=start || end-start>2 || a.high<end || b.low>start) return null;
    const left = vertical ? start : Math.max(a.x,b.x);
    const top = vertical ? Math.max(a.y,b.y) : start;
    const w = (vertical ? end : Math.min(a.x+a.w,b.x+b.w))-left;
    const h = (vertical ? Math.min(a.y+a.h,b.y+b.h) : end)-top;
    return w>0 && h>0 && <div className="page-mask" key={i}
      style={{ background: color, left, top, width: w, height: h }} />;
  });
  const firstVisible = paper.findIndex((ink, i) => ink && (!streaming || fit.lines[i]));
  return <div ref={root} className="page-paragraph" data-overflow={fit.overflow} data-streaming={streaming}>
    {seams}
    {lines.map(({x,y,w,h}, i) => paper[i] && (!streaming || fit.lines[i]) &&
      <div key={i} className="page-mask" style={{background:paper[i].background,left:x,top:y,width:w,height:h}} />)}
    {lines.map(({ x, y, w, h, length, room }, i) => !paper[i] || (streaming && !fit.lines[i]) ? null : <button key={i} className="page-ink" title={text}
      onClick={() => dialog.current?.showModal()} tabIndex={i === firstVisible ? 0 : -1} aria-label={i === firstVisible ? text : "查看完整译文"}
      style={{ color: paper[i].color, left: x, top: y, width: w, height: h, fontSize: fit.overflow ? Math.min(w,h,10) : undefined }}>
      <span style={{ width: length, height: room, left: (w-length)/2, top: (h-room)/2,
        transform: "rotate(" + block.turn * 90 + "deg)", lineHeight: vertical ? room + "px" : 1.5, fontSize: Math.min(fit.size, Math.max(1, room-3)), fontWeight: weight,
        whiteSpace: vertical ? "pre" : "normal", overflowWrap: "anywhere",
        textAlign: block.heading ? "center" : "left" }}>{fit.lines[i]}</span>
    </button>)}
    <dialog className="page-dialog" ref={dialog} aria-label="完整译文">
      <form method="dialog"><button>关闭</button></form><b>完整译文</b><p>{parseInlineMarkup(text)}</p>
    </dialog>
  </div>;
});

export function PageTranslation({ queue, pageIndex, width, height }: {
  queue: PageQueue; pageIndex: number; width: number; height: number;
}) {
  return queue.entries(pageIndex).map(({ block, state, retry }, i) => {
    const [l,t,r,b] = block.bbox;
    if (state.phase === "failed" || state.phase === "cancelled") return <button key={i} className="page-retry"
      title={state.error} aria-label="重试此段" onClick={retry} style={{ left: l*width, top: t*height,
        maxWidth: (r-l)*width, maxHeight: (b-t)*height, fontSize: Math.min(12, (b-t)*height*.9) }}>↻ 重试</button>;
    return state.text && <Paragraph key={i} block={block} width={width} height={height} text={state.text}
      streaming={state.phase === "streaming"} />;
  });
}
