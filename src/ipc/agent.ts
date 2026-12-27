import { invoke } from "@tauri-apps/api/core";
import type { AgentContextKind, AgentContextPill, AgentToolDisclosure, DocId, GeometryVersion } from "../../contracts/bindings";
import type { EvidencePill } from "./selection";
import { geometryVersion } from "./region";
import { cancelMagpieStream, type Protocol } from "./magpie";

export type AgentEvent =
  | { v: 1; requestId: string; streamId: string; epoch: number; seq: number; type: "accepted"; data: { turnId: string; sessionId: string; maxToolSteps: number } }
  | { v: 1; requestId: string; streamId: string; epoch: number; seq: number; type: "delta"; data: { text: string } }
  | { v: 1; requestId: string; streamId: string; epoch: number; seq: number; type: "image"; data: { bytes: number[] } }
  | { v: 1; requestId: string; streamId: string; epoch: number; seq: number; type: "tool_pending"; data: { callId: string; name: string; arguments: string; disclosure: AgentToolDisclosure } }
  | { v: 1; requestId: string; streamId: string; epoch: number; seq: number; type: "tool_result"; data: { callId: string; name: string; output: string; imageBytes: number[] | null; disclosure: AgentToolDisclosure } }
  | { v: 1; requestId: string; streamId: string; epoch: number; seq: number; type: "terminal"; data: { state: "completed" | "cancelled" | "failed"; code?: string; partial: boolean } };

export interface AgentStreamInput {
  manual?: string;
  protocol: Protocol;
  modelId: string;
  question: string;
  system?: string;
  contextPills: AgentContextPill[];
  sessionId: string;
  docHandle: string;
  currentPage: number;
  autoTools: boolean;
  maxToolSteps?: number;
  requestId: string;
  streamId: string;
  epoch: number;
}

export interface AgentStoredMessage {
  id: string;
  role: "user" | "assistant" | "tool";
  text: string;
  toolName?: string;
  disclosure?: AgentToolDisclosure;
  createdAt: number;
  imageBytes?: number[];
}

const protocol: (condition: unknown) => asserts condition = (condition: unknown) => {
  if (!condition) throw new Error("PROTOCOL_ERROR");
};

function isIdentifier(value: unknown): value is string {
  return typeof value === "string" && value.length > 0 && value.length <= 128 && /^[A-Za-z0-9._:-]+$/.test(value);
}

function isDisclosure(value: unknown): value is AgentToolDisclosure {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const item = value as Record<string, unknown>;
  return isIdentifier(item.callId) && typeof item.toolName === "string" && item.toolName.length > 0 &&
    Array.isArray(item.pageIndices) && item.pageIndices.every(page => Number.isInteger(page) && page >= 0) &&
    Array.isArray(item.regions) && item.regions.every(region => Array.isArray(region) && region.length === 4 && region.every(value => typeof value === "number" && Number.isFinite(value)));
}

function parseEvent(value: unknown): AgentEvent {
  protocol(value && typeof value === "object" && !Array.isArray(value));
  const item = value as Record<string, unknown>;
  protocol(item.v === 1 && isIdentifier(item.requestId) && isIdentifier(item.streamId) && Number.isInteger(item.epoch) && Number.isInteger(item.seq));
  const base = { v: 1 as const, requestId: item.requestId as string, streamId: item.streamId as string, epoch: item.epoch as number, seq: item.seq as number };
  switch (item.type) {
    case "accepted": {
      const data = item.data as Record<string, unknown>;
      protocol(data && isIdentifier(data.turnId) && isIdentifier(data.sessionId) && Number.isInteger(data.maxToolSteps));
      return { ...base, type: "accepted", data: { turnId: data.turnId as string, sessionId: data.sessionId as string, maxToolSteps: data.maxToolSteps as number } };
    }
    case "delta": {
      const data = item.data as Record<string, unknown>;
      protocol(data && typeof data.text === "string");
      return { ...base, type: "delta", data: { text: data.text as string } };
    }
    case "image": {
      const data = item.data as Record<string, unknown>;
      protocol(data && Array.isArray(data.bytes) && data.bytes.every(byte => Number.isInteger(byte) && byte >= 0 && byte <= 255));
      return { ...base, type: "image", data: { bytes: data.bytes as number[] } };
    }
    case "tool_pending": {
      const data = item.data as Record<string, unknown>;
      protocol(data && isIdentifier(data.callId) && typeof data.name === "string" && typeof data.arguments === "string" && isDisclosure(data.disclosure));
      return { ...base, type: "tool_pending", data: { callId: data.callId as string, name: data.name as string, arguments: data.arguments as string, disclosure: data.disclosure as AgentToolDisclosure } };
    }
    case "tool_result": {
      const data = item.data as Record<string, unknown>;
      protocol(data && isIdentifier(data.callId) && typeof data.name === "string" && typeof data.output === "string" && (data.imageBytes === null || (Array.isArray(data.imageBytes) && data.imageBytes.every(byte => Number.isInteger(byte) && byte >= 0 && byte <= 255))) && isDisclosure(data.disclosure));
      return { ...base, type: "tool_result", data: { callId: data.callId as string, name: data.name as string, output: data.output as string, imageBytes: data.imageBytes as number[] | null, disclosure: data.disclosure as AgentToolDisclosure } };
    }
    case "terminal": {
      const data = item.data as Record<string, unknown>;
      protocol(data && ["completed", "cancelled", "failed"].includes(data.state as string) && typeof data.partial === "boolean");
      if (data.state === "completed") protocol(data.code === undefined);
      if (data.state === "cancelled") protocol(data.code === "CANCELLED");
      if (data.state === "failed") protocol(typeof data.code === "string" && data.code !== "CANCELLED");
      return { ...base, type: "terminal", data: { state: data.state as "completed" | "cancelled" | "failed", ...(data.code === undefined ? {} : { code: data.code as string }), partial: data.partial as boolean } };
    }
    default:
      throw new Error("PROTOCOL_ERROR");
  }
}

export function parseAgentEvents(value: unknown, expected: Pick<AgentStreamInput, "requestId" | "streamId" | "epoch">): AgentEvent[] {
  protocol(Array.isArray(value));
  let next = 0;
  let terminal = false;
  const events = value.map(parseEvent);
  for (const event of events) {
    protocol(event.requestId === expected.requestId && event.streamId === expected.streamId && event.epoch === expected.epoch && event.seq === next);
    next++;
    if (event.type === "terminal") {
      protocol(!terminal);
      terminal = true;
    } else {
      protocol(!terminal);
    }
  }
  protocol(events.length > 0 && terminal);
  return events;
}

export function contextPillInput(pill: EvidencePill, docId: DocId): AgentContextPill {
  const kind: AgentContextKind = pill.image ? "image" : "text";
  return {
    id: pill.id,
    label: pill.image ? `截图 · 第 ${pill.pageIndex + 1} 页` : `选区 · 第 ${pill.pageIndex + 1} 页`,
    kind,
    docId,
    pageIndex: pill.pageIndex,
    geometryVersion: geometryVersion as GeometryVersion,
    bbox: pill.bbox,
    ...(kind === "text" ? { text: pill.text ?? "" } : { imagePng: Array.from(pill.bytes ?? []) }),
  };
}

export async function startAgent(input: AgentStreamInput): Promise<AgentEvent[]> {
  const raw = await invoke<unknown>("agent_stream", { input });
  return parseAgentEvents(raw, input);
}

export async function cancelAgent(streamId: string): Promise<boolean> {
  return cancelMagpieStream(streamId);
}

function storageKey(docId: DocId) {
  return `pdfx.agent.session.${docId}`;
}

export function loadAgentMessages(docId: DocId): AgentStoredMessage[] {
  if (typeof localStorage === "undefined") return [];
  try {
    const value: unknown = JSON.parse(localStorage.getItem(storageKey(docId)) ?? "[]");
    return Array.isArray(value) ? value.filter(item => item && typeof item === "object") as AgentStoredMessage[] : [];
  } catch {
    return [];
  }
}

export function saveAgentMessages(docId: DocId, messages: AgentStoredMessage[]): void {
  if (typeof localStorage === "undefined") return;
  const compact = messages.map(message => ({
    ...message,
    // L3 keeps recent text and tool metadata while unloading old image bytes.
    imageBytes: message.imageBytes && messages.indexOf(message) >= messages.length - 2 ? message.imageBytes : undefined,
    text: messages.indexOf(message) < messages.length - 8 ? message.text.slice(0, 280) : message.text,
  }));
  localStorage.setItem(storageKey(docId), JSON.stringify(compact));
}
