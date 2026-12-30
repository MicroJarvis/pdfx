import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { DocumentTabs, openTab, parseSnapshot, snapshotOf, type PaperTab } from "../src/reader/DocumentTabs";
import { expect, it, vi } from "vitest";
import type { Envelope } from "../contracts/bindings";
import { geometryVersion, pageIndex } from "../src/ipc/region";
import vectors from "./contracts.json";
import { documentPacket, tilePixels, type Page, type Tile } from "../src/ipc/pdf";
import { filterPapers, paperProgress, type PaperRecord } from "../src/ipc/library";
import { layout, pageAt, project, projectedPoint, readingPoint, visible, withReturnTiles } from "../src/reader/layout";
import { scheduler, TileSurfaces } from "../src/reader/tileScheduler";
import { browseReaderMode, escapeReaderMode, isReaderModePressed, toggleReaderMode, type ReaderMode } from "../src/reader/selectionMode";
import { clampAgentPaneWidth, loadAgentPaneWidth, maxAgentPaneWidth, MIN_AGENT_PANE_WIDTH, MIN_PDF_PANE_WIDTH, resetAgentPaneWidth, saveAgentPaneWidth } from "../src/reader/agentPane";

const key: Envelope = { v: 1, requestId: "r", streamId: "s", epoch: 2, seq: 0 };
const view = { zoom: 1.5, dpr: 2, viewRev: 8 };
const tile: Tile = { pageIndex: pageIndex(0, 1), tileOrigin: [0, 0], fullSize: [1, 1], width: 1, height: 1 };

function packet(fields: object, bytes = 4) {
  const header = new TextEncoder().encode(JSON.stringify({
    envelope: { ...key, seq: 1 }, ok: true, error: null,
    terminal: { state: "completed", partial: false },
    data: { ...tile, viewRev: 8 }, ...fields,
  }));
  const buffer = new ArrayBuffer(4 + header.length + bytes);
  new DataView(buffer).setUint32(0, header.length);
  new Uint8Array(buffer, 4).set(header);
  return buffer;
}

it("checks identity, generation, tile dimensions and byte count before drawing", () => {
  const pixels = (buffer: ArrayBuffer) => tilePixels(key, buffer, tile, view);
  expect(pixels(packet({}))).toHaveLength(4);
  for (const invalid of [{ seq: 0 }, { requestId: "wrong" }, { streamId: "wrong" }, { epoch: 1 }]) {
    expect(() => pixels(packet({ envelope: { ...key, seq: 1, ...invalid } }))).toThrow();
  }
  for (const invalid of [{ pageIndex: 1 }, { width: 2 }, { viewRev: 7 }, { tileOrigin: [0, 1024] }]) {
    expect(() => pixels(packet({ data: { ...tile, viewRev: 8, ...invalid } }))).toThrow();
  }
  expect(() => pixels(packet({ terminal: { state: "completed", partial: true } }))).toThrow();
  expect(() => pixels(packet({}, 3))).toThrow();
});

it("virtualizes a 1000-page strip and keeps DPR out of layout", () => {
  const pages: Page[] = Array.from({ length: 1000 }, (_, i) => ({
    pageIndex: pageIndex(i, 1000), width: 612, height: 792, userUnit: 1, pdfRotate: 0,
    geometryVersion, mediaBox: [0, 0, 612, 792], cropBox: [0, 0, 612, 792],
  }));
  const strip = layout(pages, view.zoom, 1280);
  const box = { width: 1280, height: 800, top: strip.rows[500]!.top, left: 0 };
  expect(pageAt(strip, box.top)).toBe(500);
  const rows = visible(strip, box, view);
  expect(rows.length).toBeLessThan(5);
  const row = rows.find(r => r.page.pageIndex === 500)!;
  expect(row.left).toBe(28);
  expect(row.tiles[0]!.fullSize).toEqual([2448, 3168]);
  expect(row.tiles.at(-1)!.width).toBe(400);
  expect(visible(strip, box, { ...view, dpr: 1 }).map(r => r.top)).toEqual(rows.map(r => r.top));
});

const unitPage: Page = {
  pageIndex: pageIndex(0, 1), width: 800, height: 600, userUnit: 2, pdfRotate: 90,
  geometryVersion, mediaBox: [0, 0, 340, 440], cropBox: [10, 20, 310, 420],
};

it("validates canonical IDs and effective geometry on received documents", () => {
  const parse = (docId: string, fields: object = {}) => documentPacket(key, packet({
    data: { docId, name: "units.pdf", docHandle: "h", pageCount: 1, lastPageIndex: 0, pages: [{ ...unitPage, ...fields }] },
  }, 0));
  expect(parse(vectors.docId).pages[0]).toEqual(unitPage);
  for (const bad of vectors.invalidDocIds) expect(() => parse(bad)).toThrow("PROTOCOL_ERROR");
  for (const bad of [{ userUnit: 0 }, { userUnit: 1 }, { userUnit: 75001 }, { width: 1600 },
    { geometryVersion: "v2" }, { geometryVersion: undefined }, { pdfRotate: 45 }, { cropBox: [10, 20, 310, 420, 100] }]) {
    expect(() => parse(vectors.docId, bad)).toThrow("PROTOCOL_ERROR");
  }
});

it("keeps the library first, outside the closable document list, even with an active PDF", () => {
  const first = { docId: vectors.docId as PaperTab["docId"], name: "first.pdf" };
  const second = { docId: `sha256:${"b".repeat(64)}` as PaperTab["docId"], name: "second.pdf" };
  const tabs = openTab(openTab([], first), second);
  const render = (tabs: PaperTab[]) => renderToStaticMarkup(createElement(DocumentTabs, {
    tabs, active: tabs[0]?.docId, papers: [], disabled: false, activate: () => {}, close: () => {},
  }));
  expect(render([])).toContain('aria-selected="true">文献库');
  expect(render([])).not.toContain("close-tab");
  const markup = render(tabs);
  expect(markup.indexOf("文献库")).toBeLessThan(markup.indexOf("first.pdf"));
  expect(markup.match(/class="close-tab"/g)).toHaveLength(2);
  expect(markup).toContain('aria-selected="true" title="first.pdf"');
});

it("deduplicates by digest while retaining only the paper's own reading state", () => {
  const a: PaperTab = {
    docId: vectors.docId as PaperTab["docId"], name: "first.pdf",
    reading: { point: { index: 7, x: 0, y: .3 }, manual: 1.8, mode: "text", agentOpen: false,
      draft: { question: "alpha", autoTools: false } },
  };
  const b = { docId: `sha256:${"b".repeat(64)}` as PaperTab["docId"], name: a.name };
  const two = openTab([a], b);
  const reopened = { ...a, name: "renamed.pdf", docHandle: "new", epoch: 3 };
  expect(openTab(two, reopened)).toEqual([{ ...a, name: "renamed.pdf" }, b]);
  expect(two).toEqual([a, b]);
});

it("filters the paper list and formats the persisted physical page", () => {
  const records: PaperRecord[] = [{
    docId: vectors.docId as PaperRecord["docId"], fileName: "graph-neural-networks.pdf", title: "Graph Neural Networks", hasCustomTitle: false,
    pageIndex: 4, pageCount: 12, firstOpened: 1, lastOpened: 2, pathExists: true, author: "Ada Lovelace", tags: ["graphs"], matchSummary: "message passing body",
  }, {
    docId: `sha256:${"b".repeat(64)}` as PaperRecord["docId"], fileName: "other-paper.pdf", title: "Other Paper", hasCustomTitle: true,
    pageIndex: 0, pageCount: 3, firstOpened: 1, lastOpened: 1, pathExists: false,
  }];
  expect(filterPapers(records, "graph")).toEqual([records[0]]);
  expect(filterPapers(records, "other-paper.pdf")).toEqual([records[1]]);
  expect(filterPapers(records, "lovelace")).toEqual([records[0]]);
  expect(filterPapers(records, "graphs")).toEqual([records[0]]);
  expect(filterPapers(records, "message passing")).toEqual([records[0]]);
  expect(filterPapers(records, "")).toEqual(records);
  expect(paperProgress(records[0]!)).toBe("第 5 / 12 页");
});

it.each(vectors.projections)("matches PDFium at zoom $zoom, DPR $dpr, U=$unit", ({ pt, unit, zoom, dpr, px, edge }) => {
  const page = { ...unitPage, width: pt[0]!, height: pt[1]!, userUnit: unit };
  const bounds = { width: 1400, height: 950, left: 0, top: 0 };
  const strip = layout([page], zoom, bounds.width, bounds.height);
  const row = visible(strip, bounds, { zoom, dpr, viewRev: 1 })[0]!;
  expect(row.width).toBeCloseTo(400 * unit * zoom * 4 / 3);
  expect(row.height).toBeCloseTo(300 * unit * zoom * 4 / 3);
  expect(row.tiles[0]!.fullSize).toEqual(px);
  expect(row.tiles.reduce((area, t) => area + t.width * t.height, 0)).toEqual(px[0]! * px[1]!);
  const last = row.tiles.at(-1)!;
  expect([last.width, last.height]).toEqual(edge);
});

it("keeps all 10000 pages addressable across bounded scroll and zoom", () => {
  const pages = Array.from({ length: 10000 }, (_, i): Page => ({
    pageIndex: pageIndex(i, 10000), width: 612, height: 792, userUnit: 1, pdfRotate: 0,
    geometryVersion, mediaBox: [0, 0, 612, 792], cropBox: [0, 0, 612, 792],
  }));
  const box = { width: 1120, height: 671, top: 0, left: 0 };
  const small = layout(pages, 1, box.width, box.height);
  for (const zoom of [1080 / 816 * 1.2 ** 5, 8]) {
    const strip = layout(pages, zoom, box.width, box.height);
    expect(strip.height).toBeGreaterThan(33554432);
    expect(strip.track).toBeLessThan(33554432);
    expect(strip.logical(strip.track - box.height)).toBeCloseTo(strip.height - box.height);
    for (const [i,row] of strip.rows.entries()) {
      const top = Math.round(strip.physical(row.top));
      const point = readingPoint(strip, { ...box, top });
      if (point.index !== i) throw new Error("unreachable page " + i);
      const next = readingPoint(small, { ...box, ...project(small, box, point) });
      if (next.index !== i) throw new Error("lost page " + i);
    }
  }
});

it.each([[1120, 638], [1103, 620]])("keeps sub-track precision across 10k zoom cycles at %ipx", (width, height) => {
  const pages = Array.from({ length: 10000 }, (_, i): Page => ({
    ...unitPage, pageIndex: pageIndex(i, 10000), width: 612, height: 792,
  }));
  const box = { width, height, top: 0, left: 0 };
  const fixed = 1080 / 816 * 1.2 ** 5;
  const fit = (width - 40) / 816 * 1.2 ** 5;
  for (const zoom of [fixed, fit, 8]) {
    const start = layout(pages, zoom, width, height);
    const stride = 1056 * zoom + 20;
    expect(start.track).toBe(16000000);
    expect(start.height).toBeCloseTo(10000 * stride + 20, 3);
    const ratio = (10000 * stride + 20 - height) / (16000000 - height);
    const top = Math.round(9999 * stride / ratio);
    let point = readingPoint(start, { ...box, top });
    expect(point.index).toBe(9999);
    const path = zoom === 8 ? [4.5, 4, 5.5, 6, zoom] : [5, 7, 5.5, 4.5, zoom];
    const layouts = path.map(z => layout(pages, z, width, height));
    for (let cycle = 0; cycle < 3; cycle++) {
      for (const next of layouts) {
        const y = Math.round(project(next, box, point).top);
        point = projectedPoint(next, { ...box, top: y }, point);
        expect(point.index).toBe(9999);
      }
      expect(Math.round(project(start, box, point).top)).toBe(top);
    }
    const moved = { ...box, top: top + 9 };
    expect(projectedPoint(start, moved, point)).toEqual(readingPoint(start, moved));
    const end = { ...box, top: start.track - height };
    expect(projectedPoint(start, end, { ...point, y: 1 })).toEqual(readingPoint(start, end));
  }
});

it("keeps the fitted bottom through a rounded 100% step but accepts a later scroll", () => {
  const pages = Array.from({ length: 4 }, (_, i) => ({ ...unitPage, pageIndex: pageIndex(i, 4),
    width: i % 2 ? 240 : 180, height: i % 2 ? 180 : 240 }));
  const box = { width: 1120, height: 638, top: 3242, left: 0 };
  const fitted = layout(pages, 1080 / 320, box.width, box.height);
  const actual = layout(pages, 1, box.width, box.height);
  // The fourth page starts at 3050, with 511 of its 810 px above center.
  const point = { index: 3, x: 0, y: 511 / 810 };
  expect(readingPoint(fitted, box)).toEqual(point);
  const ideal = project(actual, box, point).top;
  expect(ideal).toBeCloseTo(1071.4074074074);
  const rounded = { ...box, top: Math.round(ideal) };
  const preserved = projectedPoint(actual, rounded, point);
  expect(project(fitted, box, preserved).top).toBe(3242);
  expect(project(fitted, box, readingPoint(actual, rounded)).top).toBe(3240.625);
  const moved = { ...rounded, top: rounded.top - 2 };
  expect(projectedPoint(actual, moved, point)).toEqual(readingPoint(actual, moved));
});

it("projects the pre-shrink center onto a short last page", () => {
  const pages = Array.from({ length: 4 }, (_, i) => ({ ...unitPage, pageIndex: pageIndex(i, 4),
    width: i % 2 ? 240 : 180, height: i % 2 ? 180 : 240 }));
  const from = layout(pages, 8, 1120, 671);
  const box = { width: 1120, height: 671, top: from.track - 671, left: (from.width - 1120) / 2 };
  const point = readingPoint(from, box);
  expect(point.index).toBe(3);
  const to = layout(pages, 1, 1120, 671);
  const restored = readingPoint(to, { ...box, ...project(to, box, point) });
  expect(restored.index).toBe(3);
  expect(restored.x).toBeCloseTo(point.x);
  expect(restored.y).toBeCloseTo(point.y);
});

it("exits text and region selection from the active button, browse button, and Escape", () => {
  let mode: ReaderMode = "browse";
  expect(isReaderModePressed(mode, "browse")).toBe(true);

  mode = toggleReaderMode(mode, "text");
  expect(mode).toBe("text");
  expect(isReaderModePressed(mode, "text")).toBe(true);
  mode = toggleReaderMode(mode, "text");
  expect(mode).toBe("browse");

  mode = toggleReaderMode(mode, "region");
  expect(mode).toBe("region");
  expect(isReaderModePressed(mode, "region")).toBe(true);
  mode = browseReaderMode();
  expect(mode).toBe("browse");

  mode = toggleReaderMode("text", "region");
  expect(mode).toBe("region");
  mode = escapeReaderMode(mode);
  expect(mode).toBe("browse");
});

it("clamps the Agent pane while preserving the minimum readable PDF width", () => {
  expect(maxAgentPaneWidth(1000)).toBe(650);
  expect(clampAgentPaneWidth(100, 1000)).toBe(MIN_AGENT_PANE_WIDTH);
  expect(clampAgentPaneWidth(1000, 1000)).toBe(650);
  expect(clampAgentPaneWidth(1000, 700)).toBe(371);
  expect(clampAgentPaneWidth(Number.NaN, 1000)).toBe(390);
  expect(resetAgentPaneWidth(700)).toBe(371);
  expect(clampAgentPaneWidth(371, 700) + MIN_PDF_PANE_WIDTH + 9).toBe(700);
});

it("reserves translation space before clamping the dock and keyboard steps", () => {
  expect(maxAgentPaneWidth(1024, true)).toBe(495);
  expect(maxAgentPaneWidth(2000, true)).toBe(1300);
  expect(resetAgentPaneWidth(901, true)).toBe(372);
  const width = clampAgentPaneWidth(650, 1024, true);
  expect(clampAgentPaneWidth(width - 16, 1024, true)).toBe(479);
  expect(clampAgentPaneWidth(width + 16, 1024, true)).toBe(width);
  expect(clampAgentPaneWidth(650, 1024)).toBe(650);
});

it("recovers an invalid persisted Agent width without poisoning layout storage", () => {
  const values = new Map<string, string>();
  const storage = {
    getItem: (key: string) => values.get(key) ?? null,
    setItem: (key: string, value: string) => { values.set(key, value); },
  } as Storage;
  expect(loadAgentPaneWidth(storage)).toBe(390);
  saveAgentPaneWidth(517.6, storage);
  expect(loadAgentPaneWidth(storage)).toBe(518);
  values.set("pdfx.agent-pane.width.v1", JSON.stringify({ version: 1, width: "wide" }));
  expect(loadAgentPaneWidth(storage)).toBe(390);
  values.set("pdfx.agent-pane.width.v1", "broken");
  expect(loadAgentPaneWidth(storage)).toBe(390);
});

it("round-trips fit and custom positions while excluding grant-bound Portal pixels and drafts", () => {
  const point = { index: 3, x: -.12, y: .41 };
  const source = { pageIndex: 1, bbox: [.1, .2, .3, .4] as [number, number, number, number], title: "Source" };
  const portal = { ...source, image: { ...source, width: 12, height: 12, bytes: new Uint8Array([42]) } };
  for (const manual of [null, 1.2]) {
    const live = { point, manual, portal, draft: "not persisted", docHandle: "expired" };
    const snapshot = snapshotOf(live);
    expect(snapshot).toEqual({ version: 1, point, manual, zoomMode: manual === null ? "fit" : "custom", portal: source });
    expect(parseSnapshot(snapshot, 5)).toEqual({ point, manual, portal: source });
  }
});

it("persists the selected translation reading mode with the position", () => {
  const point = { index: 0, x: .2, y: .3 };
  const snapshot = snapshotOf({ point, manual: null, translationMode: "dual" });
  expect(snapshot.translationMode).toBe("dual");
  expect(parseSnapshot(snapshot, 1)).toEqual({ point, manual: null, translationMode: "dual" });
  expect(parseSnapshot({ ...snapshot, translationMode: "unsafe" }, 1)).toEqual({ point, manual: null });
});

it("isolates missing state and unsafe Portal coordinates from an otherwise usable page", () => {
  const reading = { point: { index: 1, x: 0, y: .5 }, manual: 2 };
  const state = snapshotOf(reading);
  expect(parseSnapshot(null, 2)).toBeUndefined();
  expect(parseSnapshot(state, 1)).toBeUndefined();
  expect(parseSnapshot({ ...state, manual: Infinity }, 2)?.manual).toBeNull();
  for (const bbox of [[0, 0, 2, 1], [.5, 0, .1, .2], [0, 0, 1, NaN]]) {
    expect(parseSnapshot({ ...state, portal: { pageIndex: 0, bbox, title: "Old" } }, 2)).toEqual(reading);
  }
});

it.each([800, 1100])("evicts only offscreen tiles in paired %i px panes", width => {
  const pages = Array.from({ length: 12 }, (_, i): Page => ({
    ...unitPage, pageIndex: pageIndex(i, 12), width: 612, height: 792,
  }));
  const box = { top: 4800, left: 150, width, height: 900 };
  const strip = layout(pages, 2, box.width, box.height);
  const render = { zoom: 2, dpr: 3, viewRev: 1 };
  const rows = visible(strip, box, render, 2);
  const bytes = rows.flatMap(row => row.tiles).reduce((n,t) => n + t.width * t.height * 4, 0);
  // At 1100px the visible tiles alone cost 128 MiB. Prefer complete
  // coverage, and admit no speculative tile in that case.
  expect(bytes * 2).toBe((width === 800 ? 96 : 128) << 20);
  for (const row of strip.rows) {
    for (let y = 0; y < 6336; y += 1024) {
      for (let x = 0; x < 4896; x += 1024) {
        const left = 20 + x / 3, top = row.top + y / 3;
        if (left < box.left + box.width && top < box.top + box.height &&
            left + 1024 / 3 > box.left && top + 1024 / 3 > box.top) {
          expect(rows.find(r => r.page === row.page)?.tiles.map(t => t.tileOrigin)).toContainEqual([x,y]);
        }
      }
    }
  }
});

it("charges tile rounding against the scrollport prefetch budget", () => {
  const pages = Array.from({ length: 8 }, (_, i): Page => ({
    ...unitPage, pageIndex: pageIndex(i, 8), width: 612, height: 792,
  }));
  const box = { top: 1608, left: 170, width: 881, height: 678 };
  const rows = visible(layout(pages, 1.5, box.width, box.height), box, { zoom: 1.5, dpr: 2, viewRev: 2 });
  const bytes = rows.flatMap(row => row.tiles).reduce((n, t) => n + t.width * t.height * 4, 0);
  expect(bytes).toBeLessThanOrEqual(3 * box.width * box.height * 16);
  expect(rows.find(row => row.page.pageIndex === 1)?.tiles.map(t => t.tileOrigin))
    .toEqual(expect.arrayContaining([[0, 0], [1024, 0], [2048, 0], [0, 1024], [1024, 1024], [2048, 1024]]));
});

it("retains only painted neighbors and never displaces current tiles", () => {
  const pages = Array.from({ length: 3 }, (_, i): Page => ({
    ...unitPage, pageIndex: pageIndex(i, 3), width: 612, height: 792,
  }));
  const box = { top: 0, left: 170, width: 881, height: 678 };
  const strip = layout(pages, view.zoom, box.width, box.height);
  const first = visible(strip, box, view, 1, 128)[0]!;
  const next = visible(strip, { ...box, top: 1604 }, view, 1, 128);
  const target = { ...box, top: 1604 };
  const added = withReturnTiles(next, first, target);
  expect(added.find(row => row.page === pages[1])).toBe(next.find(row => row.page === pages[1]));
  const retained = added.find(row => row.page === pages[0])!;
  expect(retained.tiles).toEqual(expect.arrayContaining(first.tiles));
  expect(withReturnTiles(added, first, target)).toEqual(added);
  expect(withReturnTiles(next, first, { ...target, top: 1603 })).toBe(next);
  expect(withReturnTiles(next, { ...first, tiles: [] }, target)).toBe(next);
  const huge = Array.from({ length: 24 }, (_, i): Tile => ({
    ...tile, width: 1024, height: 1024, tileOrigin: [i*1024,0], fullSize: [24*1024,1024],
  }));
  expect(withReturnTiles(next, { ...first, tiles: huge }, target)).toBe(next);
  const full = [{ ...next.at(-1)!, tiles: huge }];
  expect(withReturnTiles(full, first, target)).toBe(full);
});

it("keeps all visible region pixels on both sides of a page boundary", () => {
  const pages = Array.from({ length: 3 }, (_, i): Page => ({
    ...unitPage, pageIndex: pageIndex(i, 3), width: 612, height: 792,
  }));
  const box = { top: 1234, left: 170, width: 881, height: 678 };
  const rows = visible(layout(pages, view.zoom, box.width, box.height), box, view, 1, 128);
  expect(rows.map(row => row.page.pageIndex)).toEqual([0,1]);
  for (const x of [0,1024,2048]) {
    for (const y of [2048,3072]) expect(rows[0]!.tiles.map(t => t.tileOrigin)).toContainEqual([x,y]);
    expect(rows[1]!.tiles.map(t => t.tileOrigin)).toContainEqual([x,0]);
  }
});

it("keeps the neighboring selection overlay even outside the region raster margin", () => {
  const pages = Array.from({ length: 3 }, (_, i): Page => ({
    ...unitPage, pageIndex: pageIndex(i, 3), width: 612, height: 792,
  }));
  const box = { top: 2100, left: 170, width: 881, height: 678 };
  const strip = layout(pages, view.zoom, box.width, box.height);
  const normal = visible(strip, box, view);
  const region = visible(strip, box, view, 1, 128);
  expect(region.map(r => r.page)).toEqual(normal.map(r => r.page));
  expect(region[0]!.page).toBe(pages[0]);
  expect(region[0]!.tiles).toEqual([]);
  expect(region[1]!.tiles.length).toBeGreaterThan(0);
});

it("does not dispatch stale prefetch after a stalled write and resumes retained tiles", async () => {
  const schedule = scheduler();
  const viewport = { clientHeight: 678, clientWidth: 881, getBoundingClientRect: () => ({ top: 0, left: 0 }) };
  let y = 0;
  const tile = (top: number) => ({
    isConnected: true, closest: () => viewport,
    getBoundingClientRect: () => ({ top: top - y, bottom: top - y + 512, left: 0, right: 512 }),
  } as unknown as HTMLCanvasElement);
  const calls: string[] = [];
  let finish!: () => void;
  const busy = new Promise<void>(resolve => { finish = resolve; });
  schedule(tile(0), () => busy);
  const remove = schedule(tile(720), async () => { calls.push("old"); });
  schedule(tile(1200), async () => { calls.push("retained"); });
  await Promise.resolve();
  y = 3000;
  finish();
  await busy;
  await Promise.resolve();
  expect(calls).toEqual([]);
  remove();
  schedule(tile(3100), async () => { calls.push("visible"); });
  await Promise.resolve();
  expect(calls).toEqual(["visible"]);
  y = 1200;
  schedule.refresh();
  await Promise.resolve();
  expect(calls).toEqual(["visible", "retained"]);
});

it("clears and detaches surfaces, evicts by bytes, and drains at document retirement", () => {
  const pool = new TileSurfaces();
  let detached = 0, cleared = 0;
  const create = () => ({
    width: 1024, height: 1024, dataset: { view: "5" },
    remove() { detached++; },
    getContext: () => ({ clearRect: () => cleared++ }),
  } as unknown as HTMLCanvasElement);
  pool.limit(4 << 20);
  const first = create(), next = create();
  pool.release(first);
  pool.release(next);
  expect([detached, cleared, first.width, first.height]).toEqual([2, 2, 0, 0]);
  expect(pool.take(1024, 1024)).toBe(next);
  expect(next.dataset.view).toBeUndefined();
  next.dataset.view = "6";
  pool.release(next);
  pool.limit(0);
  expect([next.width, next.height]).toEqual([0, 0]);
  const late = create();
  pool.release(late);
  expect(late.width).toBe(0);
});

it("rechecks pending input before prefetch after a slow upload without delaying visible work", async () => {
  vi.useFakeTimers();
  try {
    const schedule = scheduler();
    const viewport = { clientHeight: 678, clientWidth: 881, getBoundingClientRect: () => ({ top: 0, left: 0 }) };
    const tile = (top: number) => ({
      isConnected: true, closest: () => viewport,
      getBoundingClientRect: () => ({ top, bottom: top + 512, left: 0, right: 512 }),
    } as unknown as HTMLCanvasElement);
    const calls: string[] = [];
    let finish!: () => void;
    const busy = new Promise<void>(resolve => { finish = resolve; });
    schedule(tile(0), () => busy);
    const remove = schedule(tile(800), async () => { calls.push("obsolete"); });
    await Promise.resolve();
    vi.advanceTimersByTime(1025);
    finish();
    await busy;
    expect(calls).toEqual([]);
    expect(remove()).toBe(true);
    schedule(tile(200), async () => { calls.push("visible"); });
    await Promise.resolve();
    expect(calls).toEqual(["visible"]);
    await vi.runAllTimersAsync();
    expect(calls).toEqual(["visible"]);
  } finally {
    vi.useRealTimers();
  }
});

it("rechecks old visible tiles after a stalled upload and still paints a retained target", async () => {
  vi.useFakeTimers();
  try {
    const schedule = scheduler();
    const viewport = { clientHeight: 678, clientWidth: 881, getBoundingClientRect: () => ({ top: 0, left: 0 }) };
    const tile = () => ({
      isConnected: true, closest: () => viewport,
      getBoundingClientRect: () => ({ top: 0, bottom: 512, left: 0, right: 512 }),
    } as unknown as HTMLCanvasElement);
    const calls: string[] = [];
    let finish!: () => void;
    const busy = new Promise<void>(resolve => { finish = resolve; });
    schedule(tile(), () => busy);
    schedule(tile(), () => busy);
    const remove = schedule(tile(), async () => { calls.push("obsolete"); });
    schedule(tile(), async () => { calls.push("retained"); });
    await Promise.resolve();
    vi.advanceTimersByTime(1175);
    finish();
    await busy;
    expect(calls).toEqual([]);
    expect(remove()).toBe(true);
    await vi.runAllTimersAsync();
    expect(calls).toEqual(["retained"]);
  } finally {
    vi.useRealTimers();
  }
});
