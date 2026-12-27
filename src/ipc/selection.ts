import { invoke } from "@tauri-apps/api/core";
import type { CropInput, CropPreview, Envelope, PageIndex, Quad, TextSelection } from "../../contracts/bindings";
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

export function selectText(doc: { epoch: number; docHandle: string; pageCount: number }, page: number, bbox: [number, number, number, number]) {
  const index = pageIndex(page, doc.pageCount);
  return invoke<TextSelection>("select_text", {
    epoch: doc.epoch, docHandle: doc.docHandle, pageIndex: index, bbox,
  });
}

export async function cropRegion(
  doc: { epoch: number; docHandle: string; pageCount: number },
  page: number,
  bbox: [number, number, number, number],
  dpi = 288,
) {
  const key: Envelope = {
    v: 1, requestId: crypto.randomUUID(), streamId: crypto.randomUUID(), epoch: doc.epoch, seq: 0,
  };
  const input: CropInput = { pageIndex: pageIndex(page, doc.pageCount), geometryVersion, bbox, dpi };
  const buffer = await invoke<ArrayBuffer>("crop_region", { key, docHandle: doc.docHandle, input });
  const packet = unpack(key, buffer);
  const data = packet.data as CropPreview & { pageIndex?: number; geometryVersion?: string; bbox?: [number, number, number, number] };
  if (data.mime !== "image/png" || data.byteLength !== packet.pixels.length || data.width < 1 || data.height < 1 ||
      data.pixelRect.length !== 4 || data.pixelRect[0] >= data.pixelRect[2] || data.pixelRect[1] >= data.pixelRect[3]) {
    throw new Error("PROTOCOL_ERROR");
  }
  return { ...data, id: data.binaryId, pageIndex: pageIndex(page, doc.pageCount), geometryVersion, bbox, bytes: new Uint8Array(packet.pixels) } satisfies EvidencePill;
}
