import { invoke } from "@tauri-apps/api/core";
import type {
  CropInput, CropPreview, Envelope, PageIndex, Quad, TextSelection,
  TextSelectionInput,
} from "../../contracts/bindings";
import { geometryVersion, pageIndex } from "./region";
import { unpack } from "./pdf";

export type SelectionMode = "text" | "region";

export interface EvidencePill {
  id: string;
  pageIndex: PageIndex;
  geometryVersion: typeof geometryVersion;
  bbox: [number, number, number, number];
  text?: string;
  quads?: Quad[];
  image?: CropPreview;
  bytes?: Uint8Array;
}

export interface TextSelectionRequest {
  startPage: number;
  startUv: [number, number];
  endPage: number;
  endUv: [number, number];
}

function key(epoch: number): Envelope {
  return {
    v: 1,
    requestId: crypto.randomUUID(),
    streamId: crypto.randomUUID(),
    epoch,
    seq: 0,
  };
}

function protocol(condition: unknown): asserts condition {
  if (!condition) throw new Error("PROTOCOL_ERROR");
}

function normalizedPair(value: unknown): value is [number, number] {
  return Array.isArray(value) && value.length === 2 &&
    value.every(v => Number.isFinite(v) && v >= 0 && v <= 1);
}

function normalizedRect(value: unknown): value is [number, number, number, number] {
  return Array.isArray(value) && value.length === 4 && value.every(Number.isFinite) &&
    value.every(v => v >= 0 && v <= 1) && value[0] < value[2] && value[1] < value[3];
}

function sameRect(a: [number, number, number, number], b: [number, number, number, number]) {
  // Decimal JSON conversion can shift a normalized pointer coordinate by one ULP.
  // Keep the returned (registered) coordinates for subsequent evidence lookups.
  return a.every((value, index) => Math.abs(value - b[index]!) <= Number.EPSILON);
}

export function parseTextSelection(data: unknown, doc: { pageCount: number }): TextSelection {
  protocol(data && typeof data === "object" && !Array.isArray(data));
  const value = data as Record<string, unknown>;
  protocol(Object.keys(value).length === 2 && typeof value.groupId === "string" && Array.isArray(value.evidence));
  let previous = -1;
  const evidence = value.evidence.map(raw => {
    protocol(raw && typeof raw === "object" && !Array.isArray(raw));
    const item = raw as Record<string, unknown>;
    protocol(Object.keys(item).length === 7 && Number.isInteger(item.ordinal) &&
      typeof item.pageIndex === "number" && item.ordinal === previous + 1);
    previous = item.ordinal as number;
    const index = pageIndex(item.pageIndex as number, doc.pageCount);
    protocol(item.geometryVersion === geometryVersion && typeof item.anchorId === "string" &&
      normalizedRect(item.bbox) && typeof item.text === "string" && Array.isArray(item.quads));
    const quads = item.quads.map(quad => {
      protocol(Array.isArray(quad) && quad.length === 4 && quad.every(normalizedPair));
      return quad as Quad;
    });
    return {
      ordinal: item.ordinal as number,
      anchorId: item.anchorId as string,
      pageIndex: index,
      geometryVersion: geometryVersion as TextSelection["evidence"][number]["geometryVersion"],
      bbox: item.bbox as [number, number, number, number],
      quads,
      text: item.text as string,
    };
  });
  return { groupId: value.groupId as string, evidence };
}

function isBusy(error: unknown) {
  return error instanceof Error ? error.message === "BUSY" : String(error) === "BUSY";
}

function pause(milliseconds: number) {
  return new Promise<void>(resolve => setTimeout(resolve, milliseconds));
}

export async function selectText(
  doc: { epoch: number; docHandle: string; pageCount: number },
  request: TextSelectionRequest,
) {
  const input: TextSelectionInput = {
    startPage: pageIndex(request.startPage, doc.pageCount),
    startUv: request.startUv,
    endPage: pageIndex(request.endPage, doc.pageCount),
    endUv: request.endUv,
  };
  for (let attempt = 0; ; attempt++) {
    const requestKey = key(doc.epoch);
    try {
      const buffer = await invoke<ArrayBuffer>("select_text", {
        key: requestKey,
        docHandle: doc.docHandle,
        input,
      });
      const packet = unpack(requestKey, buffer);
      return parseTextSelection(packet.data, doc);
    } catch (error) {
      if (!isBusy(error) || attempt >= 2) throw error;
      await pause(75 * (attempt + 1));
    }
  }
}

export async function cropRegion(
  doc: { epoch: number; docHandle: string; pageCount: number },
  page: number,
  bbox: [number, number, number, number],
  dpi = 288,
  signal?: AbortSignal,
) {
  const requestKey = key(doc.epoch);
  const input: CropInput = { pageIndex: pageIndex(page, doc.pageCount), geometryVersion, bbox, dpi };
  signal?.throwIfAborted();
  const cancel = () => void invoke("cancel_stream", { key: requestKey }).catch(() => {});
  signal?.addEventListener("abort", cancel, { once: true });
  try {
    const buffer = await invoke<ArrayBuffer>("crop_region", { key: requestKey, docHandle: doc.docHandle, input });
    signal?.throwIfAborted();
    const packet = unpack(requestKey, buffer);
    return parseCropPreview(packet.data, packet.pixels, input, doc);
  } finally {
    signal?.removeEventListener("abort", cancel);
  }
}

export function parseCropPreview(
  data: unknown,
  pixels: Uint8ClampedArray,
  input: CropInput,
  doc: { pageCount: number },
) {
  protocol(data && typeof data === "object" && !Array.isArray(data));
  const raw = data as Record<string, unknown>;
  protocol(Object.keys(raw).length === 9 && raw.mime === "image/png" && typeof raw.binaryId === "string" &&
    Number.isInteger(raw.byteLength) && (raw.byteLength as number) >= 0 &&
    Number.isInteger(raw.width) && Number.isInteger(raw.height) &&
    Array.isArray(raw.pixelRect) && raw.pixelRect.length === 4 &&
    raw.pixelRect.every(value => Number.isInteger(value) && value >= 0) &&
    raw.pixelRect[0] < raw.pixelRect[2] && raw.pixelRect[1] < raw.pixelRect[3] &&
    raw.geometryVersion === geometryVersion && normalizedRect(raw.bbox));
  const wirePage = pageIndex(raw.pageIndex as number, doc.pageCount);
  const wireBBox = raw.bbox as [number, number, number, number];
  protocol(wirePage === input.pageIndex && sameRect(wireBBox, input.bbox) &&
    (raw.width as number) > 0 && (raw.height as number) > 0 &&
    raw.byteLength === pixels.length);
  return {
    binaryId: raw.binaryId as string,
    mime: "image/png" as const,
    byteLength: raw.byteLength as number,
    width: raw.width as number,
    height: raw.height as number,
    pixelRect: raw.pixelRect as [number, number, number, number],
    pageIndex: wirePage,
    geometryVersion,
    bbox: wireBBox,
    id: raw.binaryId as string,
    bytes: new Uint8Array(pixels),
  } satisfies EvidencePill & CropPreview;
}
