import React, { memo, useLayoutEffect, useMemo, useReducer, useRef, useState, type ReactNode } from "react";
import type { Document, Page } from "../ipc/pdf";
import type { ReadingState } from "./DocumentTabs";
import { PageQueue, type Block } from "./pageQueue";
import { DocumentGlossary } from "./TranslatePanel";
import { renderToString } from "katex";

export type TranslationMode = NonNullable<ReadingState["translationMode"]>;
export const views = { original: "原文", inplace: "全文原址译文", dual: "原文·译文双栏对照" };

const TRANSLATION_ERROR_REASONS: Record<string, string> = {
  PLACEHOLDER_MISMATCH: "公式或引用占位符校验失败",
  PROTOCOL_ERROR: "译文协议校验失败",
  NOT_FOUND: "未找到可用翻译模型",
  OFFLINE: "当前没有可用的翻译服务",
  BUSY: "翻译服务正忙",
  STREAM_BROKEN: "翻译流中断",
  LIMIT: "译文超过长度限制",
};

export function translationFailureText(error: string): string {
  const code = error.replace(/^Error:\s*/i, "");
  return `${TRANSLATION_ERROR_REASONS[code] ?? "读取译文失败"}（错误码：${code}）`;
}

const INLINE_MARKER = /(?:\[\[?\s*PDF(?:X)?[_ -]?(?:BOLD|ITALIC)[_ -]?(?:OPEN|CLOSE)\]?\]?|PDF(?:X)?[_ -]?(?:BOLD|ITALIC)[_ -]?(?:OPEN|CLOSE))/gi;

type InlineKind = "strong" | "em";

function markerKind(value: string): { kind: InlineKind; open: boolean } | undefined {
  const normalized = value.toUpperCase().replace(/[^A-Z]/g, "");
  if (!normalized.includes("BOLD") && !normalized.includes("ITALIC")) return undefined;
  return {
    kind: normalized.includes("BOLD") ? "strong" : "em",
    open: normalized.endsWith("OPEN"),
  };
}

function katexNode(expression: string, key: string): ReactNode {
  const source = expression.trim();
  if (!source) return null;
  try {
    return <span key={key} className="katex" aria-label={source}>{parseSafeHtml(renderToString(source, {
      displayMode: false,
      // The wrapper already carries the expression for accessibility.
      // Keep hidden MathML and its unmeasurable ranges out of the fit.
      output: "html",
      throwOnError: false,
      strict: false,
      trust: false,
    }))}</span>;
  } catch {
    return <span key={key} className="page-math" aria-label={source}>{source}</span>;
  }
}

const SAFE_TAGS = new Set(["span", "br"]);

function parseSafeHtml(html: string): ReactNode {
  const root: { children: ReactNode[] } = { children: [] };
  const stack: { tag: string; children: ReactNode[]; attrs: Record<string, string> }[] = [];
  const append = (value: ReactNode) => (stack.at(-1) ?? root).children.push(value);
  const attrs = (raw: string) => {
    const out: Record<string, string> = {};
    for (const match of raw.matchAll(/([a-zA-Z_:][-a-zA-Z0-9_:.]*)\s*=\s*["']([^"']*)["']/g)) {
      const name = match[1]!.toLowerCase();
      if (["class", "aria-label", "aria-hidden", "role", "style"].includes(name)) out[name] = match[2]!;
    }
    return out;
  };
  let cursor = 0;
  for (const match of html.matchAll(/<\/?([a-zA-Z][\w:-]*)([^>]*)>/g)) {
    if (match.index! > cursor) append(html.slice(cursor, match.index));
    const tag = match[1]!.toLowerCase();
    const closing = match[0]!.startsWith("</");
    if (closing) {
      const node = stack.pop();
      if (!node || node.tag !== tag) {
        if (node) stack.push(node);
        append(match[0]!);
      } else {
        const props: Record<string, unknown> = {};
        for (const [name, value] of Object.entries(node.attrs)) {
          if (name === "class") props.className = value;
          else if (name === "style") {
            props.style = Object.fromEntries(value.split(";").flatMap(rule => {
              const [property, ...rest] = rule.split(":");
              if (!property || !rest.length) return [];
              const key = property.trim().replace(/-([a-z])/g, (_, c: string) => c.toUpperCase());
              return [[key, rest.join(":").trim()]];
            }));
          } else props[name] = value;
        }
        append(<span key={`${tag}-${cursor}`} {...props}>{node.children}</span>);
      }
    } else if (SAFE_TAGS.has(tag)) {
      stack.push({ tag, children: [], attrs: attrs(match[2]!) });
    } else {
      append(match[0]!);
    }
    cursor = match.index! + match[0]!.length;
  }
  if (cursor < html.length) append(html.slice(cursor));
  while (stack.length) {
    const node = stack.pop()!;
    append(`<${node.tag}>${node.children.join("")}</${node.tag}>`);
  }
  return root.children;
}

function inlineMath(text: string): Array<{ start: number; end: number; expression: string; plain?: string }> {
  const result: Array<{ start: number; end: number; expression: string; plain?: string }> = [];
  const pattern = /\\\(([^\n]*?)\\\)|\$([^$\n]+?)\$/g;
  for (const match of text.matchAll(pattern)) {
    if (match.index === undefined || match[0].startsWith("$$")) continue;
    const expression = match[1] ?? match[2]!;
    const significant = expression.trim();
    if (!significant) continue;
    if (/^[,.;:!?，。；：！？]+$/.test(significant)) {
      result.push({ start: match.index, end: match.index + match[0].length, expression: "", plain: significant });
      continue;
    }
    const previous = result.at(-1);
    const between = previous ? text.slice(previous.end, match.index) : "";
    if (previous && !previous.plain && /^\s*$/.test(between)) {
      previous.end = match.index + match[0].length;
      previous.expression += between + expression;
      continue;
    }
    result.push({ start: match.index, end: match.index + match[0].length, expression });
  }
  return result;
}

export function plainInlineText(text: string) {
  return text
    .replace(INLINE_MARKER, "")
    .replace(/<\/?(?:b|strong|i|em)>|\*\*(?=\S)|(?<=\S)\*\*/gi, "")
    .replace(/\\\(([^\n]*?)\\\)|\$([^$\n]+?)\$/g, (_, a, b) => a ?? b ?? "")
    .replace(/\\[()]/g, "")
    .replace(/\u00ad/g, "");
}

/** Parse controlled formatting and math while leaving every other HTML tag as text. */
export function parseInlineMarkup(text: string): ReactNode {
  const root: { children: ReactNode[] } = { children: [] };
  const stack: { kind: InlineKind; children: ReactNode[]; marker: boolean }[] = [];
  let cursor = 0;
  const append = (value: ReactNode) => (stack.at(-1) ?? root).children.push(value);
  const tokens = /(?:\[\[?\s*PDF(?:X)?[_ -]?(?:BOLD|ITALIC)[_ -]?(?:OPEN|CLOSE)\]?\]?|PDF(?:X)?[_ -]?(?:BOLD|ITALIC)[_ -]?(?:OPEN|CLOSE))|<\/?(?:b|strong|i|em)>|\*\*/gi;
  const math = inlineMath(text);
  type InlineEvent = { start: number; end: number; value: string; math?: { expression: string; plain?: string } };
  const events: InlineEvent[] = [...text.matchAll(tokens)].map(match => ({ start: match.index!, end: match.index! + match[0].length, value: match[0] }))
    .concat(math.map(item => ({ start: item.start, end: item.end, value: text.slice(item.start, item.end), math: item })))
    .sort((a, b) => a.start - b.start || b.end - a.end);
  for (const event of events) {
    if (event.start < cursor) continue;
    if (event.start > cursor) append(text.slice(cursor, event.start));
    const mathEvent = "math" in event ? event.math : undefined;
    if (mathEvent) {
      append(mathEvent.plain ?? katexNode(mathEvent.expression, `math-${event.start}`));
      cursor = event.end;
      continue;
    }
    const marker = markerKind(event.value);
    const tag = /^<\/?(b|strong|i|em)>$/i.exec(event.value);
    const markdown = event.value === "**";
    const kind = marker?.kind ?? (markdown ? "strong" : ["b", "strong"].includes(tag?.[1]?.toLowerCase() ?? "") ? "strong" : "em");
    const open = markdown
      ? !(stack.at(-1)?.kind === "strong" && stack.at(-1)?.marker)
      : marker ? marker.open : !event.value.startsWith("</");
    if (open) stack.push({ kind, children: [], marker: Boolean(marker) || markdown });
    else {
      const node = stack.pop();
      if (!node || node.kind !== kind) {
        if (!marker) append(event.value);
        else if (node) stack.push(node);
      } else {
        append(kind === "strong" ? <strong key={`strong-${event.start}`}>{node.children}</strong> : <em key={`em-${event.start}`}>{node.children}</em>);
      }
    }
    cursor = event.end;
  }
  if (cursor < text.length) append(text.slice(cursor));
  if (stack.length) return plainInlineText(text);
  return root.children;
}

function inlineLineSlices(text: string, lines: string[]): string[] {
  const pieces: { plain: string; raw: string; strong: boolean; em: boolean }[] = [];
  let strong = false, em = false, cursor = 0;
  const events = [...text.matchAll(/(?:\[\[?\s*PDF(?:X)?[_ -]?(?:BOLD|ITALIC)[_ -]?(?:OPEN|CLOSE)\]?\]?|PDF(?:X)?[_ -]?(?:BOLD|ITALIC)[_ -]?(?:OPEN|CLOSE))|<\/?(?:b|strong|i|em)>|\*\*|\\\(([^\n]*?)\\\)|\$([^$\n]+?)\$/gi)]
    .map(match => ({ start: match.index!, end: match.index! + match[0].length, value: match[0], expression: match[1] ?? match[2] }))
    .sort((a, b) => a.start - b.start || b.end - a.end);
  for (const event of events) {
    if (event.start > cursor) for (const char of text.slice(cursor, event.start)) pieces.push({ plain: char, raw: char, strong, em });
    if (event.expression !== undefined) pieces.push({ plain: event.expression, raw: event.value, strong, em });
    else {
      const marker = markerKind(event.value);
      const tag = /^<\/?(b|strong|i|em)>$/i.exec(event.value);
      const kind = marker?.kind ?? (["b", "strong"].includes(tag?.[1]?.toLowerCase() ?? "") ? "strong" : "em");
      const open: boolean = marker ? marker.open : event.value === "**" ? !(strong && !em) : !event.value.startsWith("</");
      if (kind === "strong") strong = open; else em = open;
    }
    cursor = event.end;
  }
  if (cursor < text.length) for (const char of text.slice(cursor)) pieces.push({ plain: char, raw: char, strong, em });
  const normalized = pieces.map(piece => piece.plain).join("").replace(/\s+/g, " ").trim();
  let offset = 0;
  return lines.map(line => {
    const start = normalized.indexOf(line, offset);
    const from = start < 0 ? offset : start;
    const to = from + line.length;
    let position = 0;
    let output = "";
    for (const piece of pieces) {
      const next = position + piece.plain.length;
      if (next > from && position < to) {
        const raw = piece.raw;
        output += piece.strong ? `<strong>${raw}</strong>` : piece.em ? `<em>${raw}</em>` : raw;
      }
      position = next;
    }
    offset = to;
    return output || line;
  });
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
  const failure = error ? translationFailureText(error) : "";
  const status = error ? (error === "NOT_FOUND" ? "请在 Agent 配置模型" : failure)
    : pending ? "正在读取当前页…" : !total ? "当前页无可译段落" : "已译 " + done + " / " + total + (failed ? " · 失败 " + failed : "");
  return <div className="translation-progress">
    <span role="status">{status}</span>
    {error && <button title={`${failure}，点击重试`} aria-label={`${failure}，点击重试`}
      onClick={() => window.dispatchEvent(new Event("pdfx-translation-change"))}>重试</button>}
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

function measureInlineText(ctx: CanvasRenderingContext2D, text: string, size: number, baseWeight: number) {
  let width = 0;
  let cursor = 0;
  let bold = baseWeight >= 600;
  let italic = false;
  const events = [...text.matchAll(/(?:\[\[?\s*PDF(?:X)?[_ -]?(?:BOLD|ITALIC)[_ -]?(?:OPEN|CLOSE)\]?\]?|PDF(?:X)?[_ -]?(?:BOLD|ITALIC)[_ -]?(?:OPEN|CLOSE))|<\/?(?:b|strong|i|em)>|\*\*|\\\(([^\n]*?)\\\)|\$([^$\n]+?)\$/gi)]
    .map(match => ({ start: match.index!, end: match.index! + match[0].length, value: match[0], expression: match[1] ?? match[2] }))
    .sort((a, b) => a.start - b.start || b.end - a.end);
  const add = (value: string) => {
    if (!value) return;
    ctx.font = `${italic ? "italic " : ""}${bold ? 700 : 400} ${size}px system-ui, sans-serif`;
    width += ctx.measureText(value).width;
  };
  for (const event of events) {
    add(text.slice(cursor, event.start));
    if (event.expression !== undefined) {
      ctx.font = `${size}px serif`;
      width += ctx.measureText(event.expression).width + size * .18;
    } else {
      const marker = markerKind(event.value);
      const tag = /^<\/?(b|strong|i|em)>$/i.exec(event.value);
      const kind = marker?.kind ?? (["b", "strong"].includes(tag?.[1]?.toLowerCase() ?? "") ? "strong" : "em");
      const open = marker ? marker.open : !event.value.startsWith("</");
      if (kind === "strong") bold = open ? true : baseWeight >= 600;
      else italic = open;
    }
    cursor = event.end;
  }
  add(text.slice(cursor));
  return width;
}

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

type PaperColor = { background: string; color: string } | undefined;

function samePaperColors(previous: PaperColor[], next: PaperColor[]) {
  return previous.length === next.length && previous.every((sample, index) => {
    const replacement = next[index];
    return sample?.background === replacement?.background && sample?.color === replacement?.color;
  });
}

function median(values: number[]) {
  return values.sort((a, b) => a - b)[Math.floor((values.length - 1) / 2)];
}

// PDFium sends visual rectangles, but columnInterval is already in reading
// order (paper::layout::frame). Undo only the page turn, not glyph rotation.
function readingRect(rect: Block["bbox"], turn: number) {
  for (let i = 0; i < turn; i++) {
    const [l,t,r,b] = rect;
    rect = [t, 1-r, b, 1-l];
  }
  return rect;
}

function bodySize(blocks: Block[], height: number, turn: number) {
  const lines = blocks.flatMap(block => block.turn !== turn || block.heading || block.columnId === 255
    ? [] : block.lines.map(line => readingRect(line, turn))
      .filter(([l,,r]) => r - l > .08).map(([,t,,b]) => (b - t) * height));
  return median(lines) ?? Infinity;
}

const noAdjacentRows: Block["lines"] = [];

// Reserve the same midpoint on both sides, including pending translations
// and headings. PDFium's per-line limits separately guard untranslated ink.
function band(bounds: Block["bbox"][], rows: Block["lines"][], index: number) {
  const [l,t,r,b] = bounds[index]!;
  let above = 0, below = 1;
  const adjacent: Block["lines"] = [];
  for (const [i,group] of rows.entries()) {
    if (i === index) continue;
    for (const row of group) {
      const [x,y,u,v] = row;
      if (x >= r || u <= l) continue;
      if (v <= t) above = Math.max(above, (v+t)/2);
      else if (y >= b) below = Math.min(below, (b+y)/2);
      else adjacent.push(row);
    }
  }
  return { above, below, adjacent: adjacent.length ? adjacent : noAdjacentRows };
}

type PixelAvoidance = Ink[];

// Read the original PDFium pixels only where a neighbouring row intersects
// the current eraser. This keeps antialiased glyph edges and leaves empty
// overlap alone. The geometry path remains the fallback while tiles are still
// pending or a surface cannot be read.
function adjacentInkPixels(page: HTMLElement, line: Ink, adjacent: Block["lines"], width: number, height: number, backgroundHint?: string): PixelAvoidance | undefined {
  if (!adjacent.length) return [];
  const origin = page.getBoundingClientRect();
  const tiles = Array.from(page.querySelectorAll<HTMLCanvasElement>("canvas[data-view]"), tile => {
    const box = tile.getBoundingClientRect();
    return { tile, x: box.left - origin.left, y: box.top - origin.top,
      sx: tile.width / box.width, sy: tile.height / box.height };
  }).filter(item => item.tile.width && item.tile.height && item.sx > 0 && item.sy > 0);
  if (!tiles.length) return undefined;
  const region = (row: Block["lines"][number]) => {
    const [l,t,r,b] = row;
    return { left: Math.max(line.x, l*width), top: Math.max(line.y, t*height),
      right: Math.min(line.x+line.w, r*width), bottom: Math.min(line.y+line.h, b*height) };
  };
  const rows = adjacent.map(row => region(row)).filter(({left,top,right,bottom}) => right > left && bottom > top);
  if (!rows.length) return [];
  const colors = new Map<number,number>();
  const sample = (tile: typeof tiles[number], area: ReturnType<typeof region>, collect: boolean, visit?: (x: number, y: number, pixel: number) => void) => {
    const {tile: canvas,x,y,sx,sy} = tile;
    const left = Math.max(0, Math.floor((area.left-x)*sx));
    const top = Math.max(0, Math.floor((area.top-y)*sy));
    const right = Math.min(canvas.width, Math.ceil((area.right-x)*sx));
    const bottom = Math.min(canvas.height, Math.ceil((area.bottom-y)*sy));
    if (left >= right || top >= bottom) return;
    let data: Uint8ClampedArray;
    try { data = canvas.getContext("2d", { willReadFrequently: true })!.getImageData(left, top, right-left, bottom-top).data; }
    catch { return; }
    for (let py=top; py<bottom; py++) for (let px=left; px<right; px++) {
      const n=((py-top)*(right-left)+(px-left))*4;
      const pixel=data[n]! | (data[n+1]!<<8) | (data[n+2]!<<16);
      if (collect) colors.set(pixel,(colors.get(pixel)??0)+1);
      else visit?.(x+px/sx,y+py/sy,pixel);
    }
  };
  for (const tile of tiles) for (const area of rows) sample(tile, area, true);
  if (!colors.size) return undefined;
  let paper = 0, peak = 0;
  for (const [pixel,count] of colors) if (count > peak) { paper = pixel; peak = count; }
  const hinted = backgroundHint?.match(/rgb\((\d+),\s*(\d+),\s*(\d+)\)/);
  const background = hinted ? hinted.slice(1).map(Number) : [paper&255,(paper>>>8)&255,(paper>>>16)&255];
  const runs: { x: number; y: number; w: number; h: number }[] = [];
  for (const tile of tiles) for (const area of rows) {
    const lineRuns = new Map<number, { start: number; end: number }[]>();
    sample(tile, area, false, (x,y,pixel) => {
      const rgb = [pixel&255,(pixel>>>8)&255,(pixel>>>16)&255];
      if (rgb.every((value,i) => value === background[i])) return;
      const key = y;
      const current = lineRuns.get(key) ?? [];
      const px = x, end = x + 1/tile.sx;
      const last = current.at(-1);
      if (last && px <= last.end + .01) last.end = Math.max(last.end,end);
      else current.push({start:px,end});
      lineRuns.set(key,current);
    });
    for (const [y,current] of lineRuns) for (const run of current) {
      const last = runs.at(-1);
      if (last && Math.abs(last.x-run.start)<.01 && Math.abs(last.w-(run.end-run.start))<.01 && Math.abs(last.y+last.h-y)<.01) last.h += 1/tile.sy;
      else runs.push({x:run.start,y,w:run.end-run.start,h:1/tile.sy});
    }
  }
  return runs;
}

// A descender at the left can extend below the first pixels of the next
// column on the right. Keep the full eraser outside the shared x range until
// the source raster is available, then cut only the neighbouring glyph pixels.
function rowMasks(line: Ink, adjacent: Block["lines"], width: number, height: number, pixels?: PixelAvoidance, sourceInk = line) {
  let parts = [line];
  const geometry = adjacent.map(([l,t,r,b]) => ({
    left: Math.floor(l*width-1), right: Math.ceil(r*width+1),
    top: Math.floor(t*height-.5), bottom: Math.ceil(b*height+.5),
  }));
  const cuts = pixels === undefined ? geometry : geometry.flatMap(area => {
    const overlapX = Math.min(sourceInk.x+sourceInk.w, area.right) - Math.max(sourceInk.x, area.left);
    const overlapY = Math.min(sourceInk.y+sourceInk.h, area.bottom) - Math.max(sourceInk.y, area.top);
    // A subpixel seam has too little raster evidence after PDFium rounding.
    // Keep the established geometric guard there and use pixel cuts only when
    // the source glyph overlap spans several backing pixels.
    if (overlapX < 5 || overlapY < 5) return [area];
    const local = pixels.filter(({x,y,w,h}) => x < area.right && x+w > area.left && y < area.bottom && y+h > area.top);
    return local.length ? local.map(({x,y,w,h}) => ({left:Math.floor(x),right:Math.ceil(x+w),top:Math.floor(y),bottom:Math.ceil(y+h)})) : [area];
  });
  for (const {left,right,top,bottom} of cuts) {
    if (left >= line.x+line.w || right <= line.x || top >= line.y+line.h || bottom <= line.y) continue;
    parts = parts.flatMap(({x,y,w,h}) => {
      const start = Math.max(x,left), end = Math.min(x+w,right);
      if (start >= end || y >= bottom || y+h <= top) return [{x,y,w,h}];
      return [
        {x,y,w:start-x,h}, {x:end,y,w:x+w-end,h},
        {x:start,y,w:end-start,h:top-y}, {x:start,y:bottom,w:end-start,h:y+h-bottom},
      ].filter(p => p.w>0 && p.h>0);
    });
  }
  return parts;
}

// A single owner writes the live font size. Never measure the previous
// React render or feed measured dimensions back into the available box.
function fitFlow(node: HTMLElement, cap: number) {
  const box = node.getBoundingClientRect();
  if (!box.width || !box.height) return;
  const range = document.createRange();
  const formulas = node.querySelectorAll(".katex, .katex-html, .katex-base, .page-math");
  const inside = (r: DOMRect) => r.bottom <= box.bottom + .25 && r.top >= box.top - .25 &&
    r.left >= box.left - .25 && r.right <= box.right + .25;
  const fits = (size: number) => {
    node.style.fontSize = size + "px";
    if (node.scrollHeight > node.clientHeight || node.scrollWidth > node.clientWidth) return false;
    // Integer scroll metrics miss fractional descenders and raised math.
    const walker = document.createTreeWalker(node, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) {
      range.selectNodeContents(walker.currentNode);
      if (![...range.getClientRects()].every(inside)) return false;
    }
    for (const el of formulas) if (!inside(el.getBoundingClientRect())) return false;
    return true;
  };
  if (fits(cap)) return cap;
  let low = 0, high = cap;
  for (let i = 0; i < 12 && high - low > .01; i++) {
    const trial = (low + high) / 2;
    if (fits(trial)) low = trial;
    else high = trial;
  }
  const size = low || Math.min(1, cap);
  node.style.fontSize = size + "px";
  return size;
}

const caption = /^\s*(?:<b>\s*)?(?:fig(?:ure)?\.?|图|table|表)\s*\d+\s*[.:：、]?/i;

const Paragraph = memo(function Paragraph({ block: source, width: pageWidth, height: pageHeight, flowTurn, text, streaming, cap, above, below, adjacent }: {
  adjacent: Block["lines"];
  flowTurn: number | null;
  cap: number; above: number; below: number;
  block: Block; width: number; height: number; text: string; streaming: boolean;
}) {
  const root = useRef<HTMLDivElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const [paper, setPaper] = useState<ReturnType<typeof paperColors>>([]);
  const [pixelAvoidance, setPixelAvoidance] = useState<PixelAvoidance | undefined>();
  const horizontalFlow = flowTurn !== null;
  const turn = flowTurn ?? 0;
  const width = turn % 2 ? pageHeight : pageWidth;
  const height = turn % 2 ? pageWidth : pageHeight;
  const block = useMemo(() => turn ? {
    ...source, turn: 0,
    lines: source.lines.map(line => readingRect(line, turn)),
    limits: source.limits?.map(limit => readingRect(limit, turn)),
  } : source, [source, turn]);
  const vertical = block.turn % 2 !== 0;
  const lines = useMemo(() => block.lines.map(([l,t,r,b],i) => {
    const ink = { x: l*width, y: t*height, w: (r-l)*width, h: (b-t)*height };
    const advance = vertical ? ink.h : ink.w;
    const size = vertical ? ink.w : ink.h;
    const pad = Math.min(3, Math.max(2, size*.14));
    const [left,top,right,bottom] = block.limits?.[i] ?? [0,0,1,1];
    // The backing store is integral while fitted pages can have fractional
    // dimensions. Reserve the extra pixel at a fractional hard boundary.
    const extent = (a: number, b: number, low: number, high: number, scale: number, row = false) => {
      const integral = Math.abs(Math.round(scale)-scale)<.01;
      // A shared line midpoint already reserves half the gap. Do not
      // round it inward a second time at fractional backing scales.
      const start = integral || (row && Math.abs(low-above)<1e-9) ? low*scale : Math.ceil(low*scale+.5);
      const end = integral || (row && Math.abs(high-below)<1e-9) ? high*scale : Math.floor(high*scale-.5);
      return [Math.max(low*scale, Math.min(a*scale,start), Math.round(a*scale-pad)),
        Math.min(high*scale, Math.max(b*scale,end), Math.round(b*scale+pad))] as const;
    };
    const [x,endX] = extent(l,r,left,right,width);
    const [startY,stopY] = extent(t,b,top,bottom,height,!vertical);
    const y = vertical ? startY : Math.max(startY,above*height);
    const endY = vertical ? stopY : Math.min(stopY,below*height);
    const w = endX-x, h = endY-y;
    // A short sign or conjunction can otherwise lose a whole ideograph to
    // the wrap tolerance. Keep a full pixel of clearance at each end.
    const length = advance < 2.5*size ? Math.max(advance, Math.min(advance+1, (vertical ? h : w)-2)) : advance;
    const low = vertical ? left*width : top*height;
    const high = vertical ? right*width : bottom*height;
    const parts = rowMasks({x,y,w,h}, adjacent, width, height, pixelAvoidance, ink);
    return { x, y, w, h, length, size, ink, parts, room: vertical ? w : h, low, high };
  }), [block, width, height, vertical, above, below, adjacent, pixelAvoidance]);
  useLayoutEffect(() => {
    const page = root.current!.parentElement!;
    // Tile sampling always uses the original visual page, before any CSS turn.
    const ink = source.lines.map(([l,t,r,b]) => ({
      x: l*pageWidth, y: t*pageHeight, w: (r-l)*pageWidth, h: (b-t)*pageHeight,
    }));
    const sample = () => {
      const next = paperColors(page, ink, source.turn % 2 !== 0);
      setPaper(previous => samePaperColors(previous, next) ? previous : next);
      const scanned = lines.map((line, i) => adjacentInkPixels(page, line, adjacent, width, height, next[i]?.background));
      const avoidance = scanned.some(value => value === undefined) ? undefined : scanned.flatMap(value => value ?? []);
      setPixelAvoidance(previous => {
        if (previous?.length === avoidance?.length && previous?.every((item, i) => {
          const nextItem = avoidance?.[i];
          return nextItem && Math.abs(item.x-nextItem.x)<.01 && Math.abs(item.y-nextItem.y)<.01 &&
            Math.abs(item.w-nextItem.w)<.01 && Math.abs(item.h-nextItem.h)<.01;
        })) return previous;
        return avoidance;
      });
    };
    sample();
    const observer = new MutationObserver(sample);
    observer.observe(page, { attributes: true, attributeFilter: ["data-view", "width", "height"], subtree: true });
    const resize = new ResizeObserver(sample);
    resize.observe(page);
    return () => { observer.disconnect(); resize.disconnect(); };
  }, [source, pageWidth, pageHeight, adjacent, width, height, lines]);
  const weight = block.heading ? 600 : 400;
  const figureCaption = caption.test(text);
  // Full-width titles and one-line labels keep their original alignment. Only
  // multi-line prose gets a shared column edge so justification cannot reach a
  // gutter or vary with the last painted source run.
  const justifyFlow = horizontalFlow && !block.heading && lines.length > 1;
  const inferredLeft = Math.min(...block.lines.map(line => line[0]), 1);
  const inferredRight = Math.max(...block.lines.map(line => line[2]), 0);
  const columnLeft = block.columnInterval?.[0] ?? inferredLeft;
  const columnRight = block.columnInterval?.[1] ?? inferredRight;
  // Ordinary prose and captions use only unpadded ink and column edges.
  const limits = block.limits ?? [];
  const safeLeft = Math.max(0, columnLeft) * width;
  // Per-row limits protect masks. Text width remains the real ink union
  // bounded by the column edge, so a stale span guard cannot shrink prose.
  const safeRight = Math.min(1, columnRight) * width;
  const fit = useMemo(() => {
    if (horizontalFlow) {
      const local = median(lines.map(line => line.size)) ?? 1;
      const size = block.heading ? local : Math.min(local,cap);
      return { size, lines: lines.map(() => text), overflow: false };
    }
    const ctx = document.createElement("canvas").getContext("2d")!;
    const heights = lines.map(l => l.size).sort((a, b) => a - b);
    const middle = heights[Math.floor(heights.length / 2)] ?? 1;
    return typeset(lines.map(l => l.length), middle, text, (s, size) => measureInlineText(ctx, s, size, weight));
  }, [horizontalFlow, lines, text, weight, cap, block.heading]);
  const richLines = useMemo(() => horizontalFlow ? [] : inlineLineSlices(text, fit.lines), [horizontalFlow, text, fit.lines]);
  // A narrow seam can only join two painted lines in the same paragraph.
  // Leave the ragged ends, missing tiles, and any intervening rules intact.
  const seams = lines.map((line, i) => {
    const next = lines[i+1];
    const color = paper[i]?.background;
    if (adjacent.length || !next || !color || paper[i+1]?.background !== color ||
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
  // Keep the white eraser geometry independent from the translation layout.
  // `x/y/w/h` include the original bleed and hard limits so the source ink is
  // fully covered. Text uses only the union of the unpadded PDF ink boxes.
  const maskLeft = Math.min(...lines.map(line => line.x));
  const maskTop = Math.min(...lines.map(line => line.y));
  const maskRight = Math.max(...lines.map(line => line.x + line.w));
  const maskBottom = Math.max(...lines.map(line => line.y + line.h));
  const inkLeft = Math.min(...lines.map(line => line.ink.x));
  const inkTop = Math.min(...lines.map(line => line.ink.y));
  const inkRight = Math.max(...lines.map(line => line.ink.x + line.ink.w));
  const inkBottom = Math.max(...lines.map(line => line.ink.y + line.ink.h));
  const flowLeft = Math.min(safeRight, Math.max(inkLeft, safeLeft));
  const flowRight = Math.max(flowLeft, Math.min(inkRight, safeRight));
  const flowWidth = flowRight - flowLeft;
  const bodySizeForIndent = median(lines.map(line => line.size)) ?? fit.size;
  const firstInk = lines[0]?.ink.x ?? inkLeft;
  const laterInk = lines.length > 1
    ? Math.min(...lines.slice(1).map(line => line.ink.x))
    : firstInk;
  const indent = firstInk - laterInk;
  const inlineHead = /^\s*<(?:b|strong)>/i.test(text);
  const textIndent = !block.heading && !figureCaption && !inlineHead && lines.length > 1
    && indent >= 0.6 * bodySizeForIndent && indent <= 4 * bodySizeForIndent
    ? indent : 0;
  // A single source row has no interline space for the browser's leading.
  // Allow one pixel on either side, bounded by both the paragraph midpoint
  // and the worker's graphic limits. Never change the horizontal ink span.
  const singleBody = lines.length === 1 && !block.heading && !figureCaption;
  const leading = singleBody ? 1 : 0;
  let flowTop = Math.max(inkTop - leading, above * height, lines[0]?.low ?? inkTop);
  let flowBottom = Math.min(inkBottom + (figureCaption ? 2 : leading), below * height, lines.at(-1)?.high ?? inkBottom);
  for (const [l,t,r,b] of adjacent) {
    if (l*width >= flowRight || r*width <= flowLeft) continue;
    if (t*height > inkTop) flowBottom = Math.min(flowBottom, Math.floor(t*height-.5));
    else if (b*height < inkBottom) flowTop = Math.max(flowTop, Math.ceil(b*height+.5));
  }
  const flowHeight = Math.max(1, flowBottom - flowTop);
  // At small zooms a rounded line box can exceed this budget by a pixel
  // even when all glyphs fit. Keep ordinary multi-line prose at its CSS value.
  const flowLineHeight = figureCaption || singleBody ? 1.25 : undefined;
  const maskWidth = Math.max(1, maskRight - maskLeft);
  const maskHeight = Math.max(1, maskBottom - maskTop);
  const masksReady = lines.length > 0 && lines.every((_, i) => Boolean(paper[i]));
  // The hull is optional. A narrowed guard leaves only the bounded line
  // masks and their shared, guard-checked seams on the page.
  const safeHull = !adjacent.length && limits.every(([l,t,r,b]) => maskLeft >= l*width && maskTop >= t*height &&
    maskRight <= r*width && maskBottom <= b*height);
  const flowBackground = safeHull && masksReady && paper.every(sample => sample?.background === paper[0]?.background)
    ? paper[0]?.background : undefined;
  useLayoutEffect(() => {
    const paragraph = root.current!;
    const node = paragraph.querySelector<HTMLElement>(".page-flow-text");
    if (!node) return;
    let live = true;
    const measure = () => {
      if (!live) return;
      const size = fitFlow(node, fit.size);
      // Preserve the full-size dialog affordance for very dense blocks.
      paragraph.dataset.overflow = String(size !== undefined && size < fit.size*.72);
    };
    measure();
    const resize = new ResizeObserver(measure);
    resize.observe(paragraph);
    void document.fonts.ready.then(measure);
    document.fonts.addEventListener("loadingdone", measure);
    return () => {
      live = false;
      resize.disconnect();
      document.fonts.removeEventListener("loadingdone", measure);
    };
  }, [fit.size, flowWidth, flowHeight, masksReady, horizontalFlow, text, weight, turn]);
  const masks = lines.map(({ parts }, i) => paper[i] && (!streaming || fit.lines[i]) &&
    parts.map(({x,y,w,h},j) => <div key={j} className="page-mask" style={{ background: paper[i]!.background,
      left: horizontalFlow ? x - maskLeft : x, top: horizontalFlow ? y - maskTop : y, width: w, height: h }} />));
  const seamsRelative = horizontalFlow ? seams.map((seam, i) => seam && React.cloneElement(seam, {
    key: `seam-${i}`,
    style: { ...seam.props.style, left: Number(seam.props.style?.left ?? 0) - maskLeft,
      top: Number(seam.props.style?.top ?? 0) - maskTop },
  })) : seams;
  // Rotate the mask and its measured text together about the local top left.
  let left = maskLeft, top = maskTop;
  for (let i = 0; i < turn; i++) [left, top] = [(i % 2 ? width : height) - top, left];
  return <div ref={root} className="page-paragraph" data-overflow={fit.overflow} data-streaming={streaming}
    data-flow={horizontalFlow} style={horizontalFlow ? {
      left, top, width: maskWidth, height: maskHeight,
      transformOrigin: "0 0", transform: turn ? `rotate(${turn*90}deg)` : undefined,
    } : undefined}>
    {horizontalFlow ? <>
      {flowBackground && <div className="page-mask page-flow-mask" style={{ background: flowBackground, left: 0, top: 0, width: maskWidth, height: maskHeight }} />}
      {seamsRelative}{masks}
      {masksReady && <button className="page-ink page-flow" title={text} onClick={() => dialog.current?.showModal()}
        aria-label={text} style={{ left: flowLeft - maskLeft, top: flowTop - maskTop, width: flowWidth, height: flowHeight,
          color: paper[firstVisible]?.color ?? "#171b1b", fontSize: fit.size }}>
        <span className={`page-flow-text${justifyFlow ? " page-flow-justify" : " page-flow-plain"}`} style={{
          fontWeight: weight,
          textAlign: block.heading ? "center" : justifyFlow ? "justify" : "left",
          textAlignLast: "left",
          textIndent: textIndent ? `${textIndent}px` : undefined,
          lineHeight: flowLineHeight,
        }}>{parseInlineMarkup(text)}</span>
      </button>}
    </> : <>
      {seams}{masks}{lines.map(({ x, y, w, h, length, room }, i) => !paper[i] || (streaming && !fit.lines[i]) ? null :
        <button key={i} className="page-ink page-single" title={text} onClick={() => dialog.current?.showModal()}
          tabIndex={i === firstVisible ? 0 : -1} aria-label={i === firstVisible ? text : "查看完整译文"}
          style={{ color: paper[i].color, left: x, top: y, width: w, height: Math.max(h, 1.08 * fit.size + 1), fontSize: fit.overflow ? Math.min(w, h, 10) : undefined }}>
          <span style={{ width: length, height: Math.max(room, 1.08 * fit.size), left: (w-length)/2, top: (h-Math.max(room, 1.08 * fit.size))/2,
            transform: "rotate(" + block.turn * 90 + "deg)", lineHeight: `${Math.max(room, 1.08 * fit.size)}px`,
            fontSize: Math.min(fit.size, Math.max(1, room-1)), fontWeight: weight,
            whiteSpace: "nowrap", overflowWrap: "normal", textAlign: block.heading ? "center" : "left" }}>
            {parseInlineMarkup(richLines[i]!)}
          </span>
        </button>)}
    </>}
    <dialog className="page-dialog" ref={dialog} aria-label="完整译文">
      <form method="dialog"><button>关闭</button></form><b>完整译文</b><p>{parseInlineMarkup(text)}</p>
    </dialog>
  </div>;
});

export function PageTranslation({ queue, pageIndex, width, height, pdfRotate = 0 }: {
  pdfRotate?: Page["pdfRotate"];
  queue: PageQueue; pageIndex: number; width: number; height: number;
}) {
  const entries = queue.entries(pageIndex);
  const blocks = entries.map(entry => entry.block);
  const pageTurn = pdfRotate / 90;
  const cap = bodySize(blocks, pageTurn % 2 ? width : height, pageTurn);
  const visual = blocks.map(block => block.bbox);
  const local = pageTurn ? visual.map(box => readingRect(box, pageTurn)) : visual;
  const rows = blocks.map(block => block.lines);
  const localRows = pageTurn ? rows.map(group => group.map(line => readingRect(line,pageTurn))) : rows;
  return entries.map(({ block, state, retry }, i) => {
    const [l,t,r,b] = block.bbox;
    if (state.phase === "failed" || state.phase === "cancelled") return <button key={i} className="page-retry"
      title={`${translationFailureText(state.error ?? "TRANSLATION_FAILED")}，点击重试`}
      aria-label={`${translationFailureText(state.error ?? "TRANSLATION_FAILED")}，点击重试`} onClick={retry} style={{ left: l*width, top: t*height,
        maxWidth: (r-l)*width, maxHeight: (b-t)*height, fontSize: Math.min(12, (b-t)*height*.9) }}>↻ 重试</button>;
    // Layout has verified the whole paragraph, including short spanning tails.
    // A streamed translation can begin with markup or a partial label.
    const flow = block.turn === pageTurn && (!block.heading || block.lines.length === 1 || block.columnId !== 255);
    return state.text && <Paragraph key={i} block={block} width={width} height={height} text={state.text}
      cap={cap} flowTurn={flow ? pageTurn : null} {...band(flow ? local : visual, flow ? localRows : rows, i)}
      streaming={state.phase === "streaming"} />;
  });
}
