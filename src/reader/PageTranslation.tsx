import { memo, useLayoutEffect, useMemo, useReducer, useRef, useState } from "react";
import type { Document } from "../ipc/pdf";
import type { ReadingState } from "./DocumentTabs";
import { PageQueue, type Block } from "./pageQueue";
import { DocumentGlossary } from "./TranslatePanel";

export type TranslationMode = NonNullable<ReadingState["translationMode"]>;
export const views = { original: "原文", inplace: "全文原址译文", dual: "原文·译文双栏对照" };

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
  const chars = Array.from(text.replace(/\s+/g, " ").trim());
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
  return lines.map(line => {
    let color: number[] | undefined;
    const coverage = [0, 0];
    // Sample against the actual expanded mask. This makes adjacent chart ink
    // veto the whole run before the extra antialiasing margin is painted.
    const source = line;
    for (const { tile, x, y, sx, sy } of tiles) {
      const left = (source.x - x) * sx, right = left + source.w * sx;
      const top = (source.y - y) * sy, bottom = top + source.h * sy;
      const start = Math.max(0, Math.floor(vertical ? top : left));
      const end = Math.min(vertical ? tile.height : tile.width, Math.ceil(vertical ? bottom : right));
      if (start >= end) continue;
      const edges = [Math.floor(vertical ? left : top) - 3, Math.ceil(vertical ? right : bottom) + 2];
      for (const [side, edge] of edges.entries()) {
        const limit = vertical ? tile.width : tile.height;
        const bandStart = Math.max(0, edge);
        const bandEnd = Math.min(limit, edge + 2);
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
        const rgb = [0,1,2].map(c => {
          const values = Array.from({ length: data.length / 4 }, (_, i) => data[i*4+c]!).sort((a,b) => a-b);
          return values[values.length >> 1]!;
        });
        color ??= rgb;
        let different = 0;
        for (let i = 0; i < data.length; i += 4) {
          if (color.some((channel,c) => Math.abs(data[i+c]! - channel) > 34)) different++;
        }
        // Allow sparse antialiasing from adjacent text, not a second fill.
        if (different > data.length / 4 * .18) return undefined;
        coverage[side] = coverage[side]! + (end - start) / (vertical ? sy : sx);
      }
    }
    // Wait for all tiles spanned by the line before deciding it is safe.
    if (!color || coverage.some(n => n + .01 < (vertical ? source.h : source.w))) return undefined;
    return { background: "rgb(" + color.join(",") + ")", color: color[1]! > 130 ? "#171b1b" : "white" };
  });
}

const Paragraph = memo(function Paragraph({ block, width, height, text, streaming }: {
  block: Block; width: number; height: number; text: string; streaming: boolean;
}) {
  const root = useRef<HTMLDivElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const [paper, setPaper] = useState<ReturnType<typeof paperColors>>([]);
  const lines = useMemo(() => {
    const [blockLeft, blockTop, blockRight, blockBottom] = block.bbox;
    const bounds = { left: blockLeft * width, top: blockTop * height, right: blockRight * width, bottom: blockBottom * height };
    const raw = block.lines.map(([l,t,r,b]) => {
      const w = (r-l)*width, h = (b-t)*height;
      return { x: l*width, y: t*height, w, h, length: block.turn % 2 ? h : w, size: block.turn % 2 ? w : h };
    });
    const expanded = raw.map(line => {
      const pad = Math.min(2.4, Math.max(.8, Math.min(line.w, line.h) * .08));
      const x = Math.max(bounds.left, line.x - pad);
      const y = Math.max(bounds.top, line.y - pad);
      const right = Math.min(bounds.right, line.x + line.w + pad);
      const bottom = Math.min(bounds.bottom, line.y + line.h + pad);
      return { ...line, x, y, w: Math.max(1, right - x), h: Math.max(1, bottom - y) };
    });
    for (let i = 0; i + 1 < expanded.length; i++) {
      const line = expanded[i]!;
      const next = expanded[i + 1]!;
      const gap = block.turn % 2 ? next.x - (line.x + line.w) : next.y - (line.y + line.h);
      if (gap <= 0 || gap > 3) continue;
      if (block.turn % 2) {
        line.w += gap / 2;
        next.x -= gap / 2;
        next.w += gap / 2;
      } else {
        line.h += gap / 2;
        next.y -= gap / 2;
        next.h += gap / 2;
      }
    }
    return expanded;
  }, [block, width, height]);
  useLayoutEffect(() => {
    const page = root.current!.parentElement!;
    const sample = () => setPaper(paperColors(page, lines, block.turn % 2 !== 0));
    sample();
    const observer = new MutationObserver(sample);
    observer.observe(page, { attributes: true, attributeFilter: ["data-view"], subtree: true });
    return () => observer.disconnect();
  }, [lines, block.turn]);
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
  const firstVisible = paper.findIndex((ink, i) => ink && (!streaming || fit.lines[i]));
  return <div ref={root} className="page-paragraph" data-overflow={fit.overflow} data-streaming={streaming}>
    {lines.map(({ x, y, w, h, length, size }, i) => !paper[i] || (streaming && !fit.lines[i]) ? null : <button key={i} className="page-ink" title={text}
      onClick={() => dialog.current?.showModal()} tabIndex={i === firstVisible ? 0 : -1} aria-label={i === firstVisible ? text : "查看完整译文"}
      style={{ ...paper[i], left: x, top: y, width: w, height: h }}>
      <span style={{ width: length, height: size, left: (w-length)/2, top: (h-size)/2,
        transform: "rotate(" + block.turn * 90 + "deg)", lineHeight: size + "px", fontSize: fit.size, fontWeight: weight,
        textAlign: block.heading ? "center" : "left" }}>{fit.lines[i]}</span>
    </button>)}
    <dialog className="page-dialog" ref={dialog} aria-label="完整译文">
      <form method="dialog"><button>关闭</button></form><b>完整译文</b><p>{text}</p>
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
