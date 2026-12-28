import { Channel, invoke } from "@tauri-apps/api/core";
import type { Protocol } from "./magpie";
import type { EvidencePill } from "./selection";
import type { Document } from "./pdf";

type Selection = Pick<Document, "epoch" | "docHandle"> & { anchors: string[] };
export type Route = { slot: "primary" | "translation"; modelId: string; protocol: Protocol; origin: string };
export type Preview = { source: string; context: string; imageDigest: string | null; route: Route };
export type Target = "zh" | "en";
export type Rule = { sourceTerm: string; targetTerm: string; caseSensitive: boolean; wholeWord: boolean };
export type Glossary = {
  glossaryVersion: number;
  terms: (Rule & { origin: "user" | "builtin"; updatedAt: number })[];
  invalidated: number;
  visibleInvalidated: boolean;
};
type Edit = { expectedVersion: number; previous: string | null; replacement: Rule | null; visibleBlock: string | null };

export function documentGlossary(
  { docId, docHandle, epoch }: Pick<Document, "docId" | "docHandle" | "epoch">, edit: Edit | null = null,
): Promise<Glossary> {
  return invoke("document_glossary", { binding: { docId, docHandle, epoch }, edit });
}

export type StreamKey = { requestId: string; streamId: string; epoch: number };
type Packet = StreamKey & { v: 1; seq: number } & (
  | { type: "accepted"; data: Route }
  | { type: "delta"; data: { text: string } }
  | { type: "terminal"; data:
    | { state: "cancelled" }
    | { state: "completed"; text: string; cacheHit?: boolean; blockHash?: string | null }
    | { state: "failed"; code: string; fallback?: string } }
);

export function selectionFor(doc: Pick<Document, "epoch" | "docHandle">, pills: EvidencePill[]): Selection {
  return { epoch: doc.epoch, docHandle: doc.docHandle, anchors: pills.map(p => p.id) };
}

export function previewTranslation(selection: Selection): Promise<Preview> {
  return invoke("translation_preview", { selection });
}

export function verifyTranslationVision(selection: Selection, preview: Preview): Promise<boolean> {
  return invoke("translation_vision", { selection, preview });
}

export function cancelTranslation(key: StreamKey): Promise<boolean> {
  return invoke("cancel_translation", { key });
}

export function sameStream(a: StreamKey, b: StreamKey) {
  return a.requestId === b.requestId && a.epoch === b.epoch && a.streamId === b.streamId;
}

export type Translation = {
  view: "bubble" | "panel";
  phase: "ready" | "streaming" | "completed" | "cancelled" | "failed";
  text: string;
  error: string;
  cacheHit?: boolean;
  blockHash?: string | null;
  key?: StreamKey;
  seq: number;
};

export const initialTranslation: Translation = { view: "bubble", phase: "ready", text: "", error: "", seq: 0 };

export type Action =
  | { type: "toggle" }
  | { type: "start"; key: StreamKey }
  | { type: "cancel"; key: StreamKey }
  | { type: "event"; event: Packet }
  | { type: "failure"; key: StreamKey; error: string };

export function updateTranslation(state: Translation, action: Action): Translation {
  if (action.type === "toggle") return { ...state, view: state.view === "bubble" ? "panel" : "bubble" };
  if (action.type === "start" && state.phase !== "streaming") {
    if (state.key && sameStream(state.key, action.key)) return state;
    return { ...initialTranslation, view: state.view, phase: "streaming", key: action.key };
  }
  if (state.phase !== "streaming" || !state.key) return state;
  if (action.type === "cancel") return sameStream(action.key, state.key) ? { ...state, phase: "cancelled", text: "" } : state;
  const failed = (error: string): Translation => ({ ...state, phase: "failed", text: "", error });
  if (action.type === "failure") return sameStream(action.key, state.key) ? failed(action.error) : state;
  if (action.type !== "event") return state;
  const e = action.event;
  if (!sameStream(e, state.key)) return state;
  if (e.v !== 1 || e.seq !== state.seq || !e.data) return failed("PROTOCOL_ERROR");
  const next = { ...state, seq: state.seq + 1 };
  if (e.type === "accepted" && !state.seq) return next;
  if (e.type === "delta" && state.seq && typeof e.data.text === "string") return { ...next, text: state.text + e.data.text };
  if (e.type === "terminal") {
    if (e.data.state === "cancelled") return { ...next, phase: "cancelled", text: "" };
    if (e.data.state === "failed" && typeof e.data.code === "string") return failed(e.data.code);
    if (e.data.state === "completed" && state.text && e.data.text === state.text) return {
      ...next, phase: "completed", cacheHit: e.data.cacheHit === true, blockHash: e.data.blockHash ?? null,
    };
  }
  return failed("PROTOCOL_ERROR");
}

export async function streamTranslation(
  selection: Selection, preview: Preview, target: Target, key: StreamKey, crop: Uint8Array | undefined,
  dispatch: (action: Action) => void, confirmImage = false, force = false,
) {
  if (key.epoch !== selection.epoch) throw new Error("STALE_HANDLE");
  if (preview.imageDigest && (!crop?.length || !confirmImage)) throw new Error("DENIED");
  if (preview.imageDigest && crop && crop.length > 5 * 1024 * 1024) throw new Error("LIMIT");
  const input = {
    key, selection, preview, target, confirmImage, ...(force ? { force } : {}),
    imagePng: preview.imageDigest && crop ? Array.from(crop) : null,
  };
  await streamPackets("translate_stream", input, key, dispatch);
}

export async function streamPackets(command: "translate_stream" | "translate_block", input: object,
  key: StreamKey, dispatch: (action: Action) => void, retired = () => false) {
  let ended = false;
  const onEvent = new Channel<Packet>(event => {
    if (ended || retired() || !event || !sameStream(event, key)) return;
    ended = event.type === "terminal";
    dispatch({ type: "event", event });
  });
  await invoke(command, { input, onEvent });
  if (retired()) return;
  // A large final message can arrive via Tauri's asynchronous channel fetch.
  if (!ended) await new Promise(resolve => setTimeout(resolve, 1000));
  if (!ended) throw new Error("STREAM_BROKEN");
}
