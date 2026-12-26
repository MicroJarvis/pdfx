import { invoke } from "@tauri-apps/api/core";
import type { Envelope, PageIndex } from "../../contracts/bindings";
import { pageIndex } from "./region";
import { cursor, isTerminal } from "./stream";

export interface Page {
  pageIndex: PageIndex;
  width: number;
  height: number;
  pdfRotate: 0 | 90 | 180 | 270;
  mediaBox: number[];
  cropBox: number[];
}

export interface Document {
  epoch: number;
  docHandle: string;
  docId: string;
  name: string;
  pageCount: number;
  pages: Page[];
}

export interface View {
  viewRev: number;
  zoom: number;
  dpr: number;
}

export interface Tile {
  pageIndex: PageIndex;
  tileOrigin: [number, number];
  fullSize: [number, number];
  width: number;
  height: number;
}

function envelope(epoch: number): Envelope {
  return { v: 1, requestId: crypto.randomUUID(), streamId: crypto.randomUUID(), epoch, seq: 0 };
}

function protocol(condition: unknown): asserts condition {
  if (!condition) throw new Error("PROTOCOL_ERROR");
}

export function unpack(key: Envelope, buffer: ArrayBuffer) {
  const accept = cursor(key);
  protocol(accept(key) && buffer instanceof ArrayBuffer && buffer.byteLength >= 4);
  const length = new DataView(buffer).getUint32(0);
  protocol(length <= 4 * 1024 * 1024 && length + 4 <= buffer.byteLength);
  const header = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(new Uint8Array(buffer, 4, length)));
  const { terminal, ok, error, data } = header;
  protocol(isTerminal(terminal) && accept(header.envelope));
  if (terminal.state !== "completed") {
    protocol(ok === false && error?.code === terminal.code && data === null && length + 4 === buffer.byteLength);
    throw new Error(terminal.code);
  }
  protocol(ok === true && error === null && data && typeof data === "object");
  return { data, pixels: new Uint8ClampedArray(buffer, length + 4) };
}

export async function openDocument(): Promise<Document> {
  const key = envelope(await invoke<number>("document_epoch") + 1);
  const { data, pixels } = unpack(key, await invoke<ArrayBuffer>("open_document", { key }));
  protocol(!pixels.length && Array.isArray(data.pages) && data.pages.length === data.pageCount &&
    data.pageCount > 0 && typeof data.name === "string" && typeof data.docHandle === "string" &&
    /^[a-f0-9]{64}$/.test(data.docId));
  data.pages.forEach((page: Page, i: number) => {
    protocol(pageIndex(i, data.pageCount) === page.pageIndex &&
      [page.width, page.height].every(v => Number.isFinite(v) && v > 0 && v <= 100000) &&
      [0, 90, 180, 270].includes(page.pdfRotate));
  });
  return { ...data, epoch: key.epoch };
}

export function tilePixels(key: Envelope, buffer: ArrayBuffer, tile: Tile, view: View) {
  const { data, pixels } = unpack(key, buffer);
  protocol(data.viewRev === view.viewRev && data.pageIndex === tile.pageIndex &&
    data.width === tile.width && data.height === tile.height &&
    [0, 1].every(i => data.fullSize?.[i] === tile.fullSize[i] && data.tileOrigin?.[i] === tile.tileOrigin[i]) &&
    pixels.length === 4 * tile.width * tile.height);
  return pixels;
}

export async function renderTile(doc: Document, tile: Tile, view: View, signal: AbortSignal) {
  const key = envelope(doc.epoch);
  const args = { ...view, pageIndex: tile.pageIndex, tileOrigin: tile.tileOrigin };
  const cancel = () => void invoke("cancel_stream", { key }).catch(() => {});
  signal.throwIfAborted();
  signal.addEventListener("abort", cancel, { once: true });
  try {
    const buffer = await invoke<ArrayBuffer>("render_page", { key, docHandle: doc.docHandle, args });
    signal.throwIfAborted();
    const pixels = tilePixels(key, buffer, tile, view);
    return new ImageData(pixels, tile.width, tile.height);
  } finally {
    signal.removeEventListener("abort", cancel);
  }
}
