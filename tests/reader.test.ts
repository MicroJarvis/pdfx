import { expect, it } from "vitest";
import type { Envelope } from "../contracts/bindings";
import { pageIndex } from "../src/ipc/region";
import { tilePixels, type Page, type Tile } from "../src/ipc/pdf";
import { layout, pageAt, visible } from "../src/reader/layout";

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
    pageIndex: pageIndex(i, 1000), width: 612, height: 792, pdfRotate: 0,
    mediaBox: [0, 0, 612, 792], cropBox: [0, 0, 612, 792],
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
