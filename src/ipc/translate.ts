import { Channel, invoke } from "@tauri-apps/api/core";
import type { Protocol } from "./magpie";
import type { EvidencePill } from "./selection";
import type { Document } from "./pdf";

type Selection = Pick<Document, "epoch" | "docHandle"> & { anchors: string[] };
type Route = { slot: "primary" | "translation"; modelId: string; protocol: Protocol; origin: string };
export type Preview = { source: string; context: string; imageDigest: string | null; route: Route };
export type Target = "zh" | "en";
export type StreamKey = { requestId: string; streamId: string; epoch: number };
type Packet = StreamKey & { v: 1; seq: number } & (
  | { type: "accepted"; data: Route }
  | { type: "delta"; data: { text: string } }
  | { type: "terminal"; data:
    | { state: "cancelled" }
    | { state: "completed"; text: string }
    | { state: "failed"; code: string; fallback?: string } }
);

export function selectionFor(doc: Pick<Document, "epoch" | "docHandle">, pills: EvidencePill[]): Selection {
  return { epoch: doc.epoch, docHandle: doc.docHandle, anchors: pills.map(p => p.id) };
}

export function previewTranslation(selection: Selection): Promise<Preview> {
  return invoke("translation_preview", { selection });
}

export type Translation = {
  view: "bubble" | "panel";
  phase: "ready" | "streaming" | "completed" | "cancelled" | "failed";
  text: string;
  error: string;
  key?: StreamKey;
  seq: number;
};

export const initialTranslation: Translation = { view: "bubble", phase: "ready", text: "", error: "", seq: 0 };

export type Action =
  | { type: "toggle" }
  | { type: "start"; key: StreamKey }
  | { type: "cancel" }
  | { type: "event"; event: Packet }
  | { type: "failure"; streamId: string; error: string };

export function updateTranslation(state: Translation, action: Action): Translation {
  if (action.type === "toggle") return { ...state, view: state.view === "bubble" ? "panel" : "bubble" };
  if (action.type === "start" && state.phase !== "streaming") {
    return { ...initialTranslation, view: state.view, phase: "streaming", key: action.key };
  }
  if (state.phase !== "streaming" || !state.key) return state;
  if (action.type === "cancel") return { ...state, phase: "cancelled", text: "" };
  const failed = (error: string): Translation => ({ ...state, phase: "failed", text: "", error });
  if (action.type === "failure") return action.streamId === state.key.streamId ? failed(action.error) : state;
  if (action.type !== "event") return state;
  const e = action.event;
  if (e.epoch !== state.key.epoch || e.requestId !== state.key.requestId || e.streamId !== state.key.streamId) return state;
  if (e.v !== 1 || e.seq !== state.seq || !e.data) return failed("PROTOCOL_ERROR");
  const next = { ...state, seq: state.seq + 1 };
  if (e.type === "accepted" && !state.seq) return next;
  if (e.type === "delta" && state.seq && typeof e.data.text === "string") return { ...next, text: state.text + e.data.text };
  if (e.type === "terminal") {
    if (e.data.state === "cancelled") return { ...next, phase: "cancelled", text: "" };
    if (e.data.state === "failed" && typeof e.data.code === "string") return failed(e.data.code);
    if (e.data.state === "completed" && state.text && e.data.text === state.text) return { ...next, phase: "completed" };
  }
  return failed("PROTOCOL_ERROR");
}

export async function streamTranslation(
  selection: Selection, preview: Preview, target: Target, key: StreamKey, crop: Uint8Array | undefined,
  dispatch: (action: Action) => void,
) {
  if (preview.imageDigest && !crop) throw new Error("DENIED");
  if (preview.imageDigest && crop && crop.length > 5 * 1024 * 1024) throw new Error("LIMIT");
  const input = {
    requestId: key.requestId, streamId: key.streamId, selection, preview, target,
    imagePng: preview.imageDigest && crop ? Array.from(crop) : null,
  };
  let ended = false;
  const onEvent = new Channel<Packet>(event => {
    if (ended || !event || event.epoch !== key.epoch || event.streamId !== key.streamId || event.requestId !== key.requestId) return;
    ended = event.type === "terminal";
    dispatch({ type: "event", event });
  });
  await invoke("translate_stream", { input, onEvent });
  // A large final message can arrive via Tauri's asynchronous channel fetch.
  if (!ended) await new Promise(resolve => setTimeout(resolve, 1000));
  if (!ended) throw new Error("STREAM_BROKEN");
}
