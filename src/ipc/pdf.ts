import { invoke } from "@tauri-apps/api/core";
import type { DocId, Envelope, PageIndex, Rect } from "../../contracts/bindings";
import { geometryVersion, pageIndex } from "./region";
import { cursor, isTerminal } from "./stream";

export interface Page {
  geometryVersion: typeof geometryVersion;
  pageIndex: PageIndex;
  width: number;
  height: number;
  userUnit: number;
  pdfRotate: 0 | 90 | 180 | 270;
  mediaBox: Rect;
  cropBox: Rect;
}

export interface Document {
  epoch: number;
  docHandle: string;
  docId: DocId;
  name: string;
  pageCount: number;
  pages: Page[];
  lastPageIndex: number;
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

export function isDocId(value: unknown): value is DocId {
  return typeof value === "string" && /^sha256:[0-9a-f]{64}$/.test(value);
}

export function shortDigest(id: DocId) {
  return id.slice("sha256:".length, "sha256:".length + 16);
}

export function documentEpoch() {
  return invoke<number>("document_epoch");
}

export async function openDocument(docId?: string, attachment?: string): Promise<Document> {
  const key = envelope(await documentEpoch() + 1);
  return documentPacket(key, await invoke<ArrayBuffer>("open_document", { key, docId: docId ?? null, attachment: attachment ?? null }));
}

export async function closeDocument({ epoch, docHandle }: Document) {
  await invoke("close_document", { epoch, docHandle });
}

export function documentPacket(key: Envelope, buffer: ArrayBuffer): Document {
  const { data, pixels } = unpack(key, buffer);
  protocol(!pixels.length && Array.isArray(data.pages) && data.pages.length === data.pageCount &&
    data.pageCount > 0 && data.pageCount <= 10000 && typeof data.name === "string" && typeof data.docHandle === "string" &&
    isDocId(data.docId) && Number.isInteger(data.lastPageIndex) && data.lastPageIndex >= 0 && data.lastPageIndex < data.pageCount);
  data.pages.forEach((page: Page, i: number) => {
    protocol([page.mediaBox, page.cropBox].every(rect =>
      Array.isArray(rect) && rect.length === 4 && rect.every(Number.isFinite)));
    const [ml, mb, mr, mt] = page.mediaBox;
    const [cl, cb, cr, ct] = page.cropBox;
    const width = (Math.min(mr, cr) - Math.max(ml, cl)) * page.userUnit;
    const height = (Math.min(mt, ct) - Math.max(mb, cb)) * page.userUnit;
    const swapped = page.pdfRotate === 90 || page.pdfRotate === 270;
    protocol(page.geometryVersion === geometryVersion && pageIndex(i, data.pageCount) === page.pageIndex &&
      Number.isFinite(page.userUnit) && page.userUnit > 0 && page.userUnit <= 75000 &&
      page.width === (swapped ? height : width) && page.height === (swapped ? width : height) &&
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

export interface IndexStatus {
  scannedPages?: number;
  diagnostics?: Record<number, { kind: "blank" | "graphic" | "scan" | "text" | "mixed" | "corrupted" | "limited"; hint: string; hidden: number; corrupted: number; imagePercent: number }>;
  ready: boolean;
  pages: number;
  error: string | null;
}

// Only the page window and revision cross IPC. Text and anchors stay in Rust.
export async function indexViewport(doc: Document, revision: number, first: number, last: number) {
  const status = await invoke<IndexStatus>("index_viewport", {
    epoch: doc.epoch, docHandle: doc.docHandle, revision, first, last
  });
  protocol(typeof status.ready === "boolean" && Number.isInteger(status.pages) &&
    status.pages >= 0 && status.pages <= doc.pageCount && (status.error === null || typeof status.error === "string"));
  if (status.diagnostics) {
    protocol(Number.isInteger(status.scannedPages) && status.scannedPages! >= 0 && status.scannedPages! <= status.pages);
    for (const [id, value] of Object.entries(status.diagnostics)) {
      protocol(Number.isInteger(+id) && +id >= first && +id <= last &&
        ["blank", "graphic", "scan", "text", "mixed", "corrupted", "limited"].includes(value.kind) &&
        typeof value.hint === "string" && value.hint.length <= 256 &&
        [value.hidden, value.corrupted, value.imagePercent].every(n => Number.isInteger(n) && n >= 0) && value.imagePercent <= 100);
    }
  }
  return status;
}
