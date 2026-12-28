import { Channel, invoke } from "@tauri-apps/api/core";
import type { AgentContextKind, AgentContextPill, AgentToolDisclosure, DocId, GeometryVersion } from "../../contracts/bindings";
import type { EvidencePill } from "./selection";
import { geometryVersion } from "./region";
import { cancelMagpieStream, type Capability, type Protocol } from "./magpie";
import type { GroundedCitation } from "./grounding";

export type AgentEvent =
  | { v: 1; requestId: string; streamId: string; epoch: number; seq: number; type: "accepted"; data: { turnId: string; sessionId: string; maxToolSteps: number; toolCapability: "supported" | "unsupported" | "unknown"; visionCapability: "supported" | "unsupported" | "unknown"; documentContext?: AgentDocumentContext } }
  | { v: 1; requestId: string; streamId: string; epoch: number; seq: number; type: "delta"; data: { text: string } }
  | { v: 1; requestId: string; streamId: string; epoch: number; seq: number; type: "activity"; data: { kind: "thinking" | "limit"; text: string } }
  | { v: 1; requestId: string; streamId: string; epoch: number; seq: number; type: "image"; data: { bytes: number[] } }
  | { v: 1; requestId: string; streamId: string; epoch: number; seq: number; type: "tool_pending"; data: { callId: string; name: string; arguments: string; disclosure: AgentToolDisclosure } }
  | { v: 1; requestId: string; streamId: string; epoch: number; seq: number; type: "tool_result"; data: { callId: string; name: string; output: string; imageBytes: number[] | null; disclosure: AgentToolDisclosure } }
  | { v: 1; requestId: string; streamId: string; epoch: number; seq: number; type: "grounding"; data: { citations: GroundedCitation[] } }
  | { v: 1; requestId: string; streamId: string; epoch: number; seq: number; type: "terminal"; data: { state: "completed" | "cancelled" | "failed"; code?: string; partial: boolean } };

export interface AgentStreamInput {
  manual?: string;
  protocol: Protocol;
  modelId: string;
  question: string;
  confirmedImages?: string[];
  contextPills: AgentContextPill[];
  sessionId: string;
  docHandle: string;
  currentPage: number;
  autoTools: boolean;
  maxToolSteps?: number;
  requestId: string;
  streamId: string;
  epoch: number;
  messageId: string;
}

export interface AgentDocumentContext {
  title: string;
  docIdFingerprint: string;
  pageCount: number;
  currentPageIndex: number;
  currentPageNumber: number;
  indexStatus: "ready" | "building" | "unavailable";
  homeSummary: string;
  currentSummary: string;
  structure: string[];
  evidenceIds: string[];
}

export interface AgentProcessItem {
  id: string;
  kind: "thinking" | "tool" | "note";
  text: string;
  toolName?: string;
  callId?: string;
  status?: "pending" | "completed" | "cancelled" | "failed";
  disclosure?: AgentToolDisclosure;
  imageBytes?: number[];
}

export interface AgentStoredMessage {
  id: string;
  role: "user" | "assistant" | "tool";
  text: string;
  toolName?: string;
  disclosure?: AgentToolDisclosure;
  createdAt: number;
  imageBytes?: number[];
  citations?: GroundedCitation[];
  process?: AgentProcessItem[];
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
    Array.isArray(item.regions) && item.regions.every(region => Array.isArray(region) && region.length === 4 && region.every(value => typeof value === "number" && Number.isFinite(value))) &&
    (item.evidenceIds === undefined || (Array.isArray(item.evidenceIds) && item.evidenceIds.every(id => isIdentifier(id))));
}

function isDocumentContext(value: unknown): value is AgentDocumentContext {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const item = value as Record<string, unknown>;
  return typeof item.title === "string" && typeof item.docIdFingerprint === "string" &&
    Number.isInteger(item.pageCount) && Number.isInteger(item.currentPageIndex) && Number.isInteger(item.currentPageNumber) &&
    ["ready", "building", "unavailable"].includes(item.indexStatus as string) &&
    typeof item.homeSummary === "string" && typeof item.currentSummary === "string" &&
    Array.isArray(item.structure) && item.structure.every(value => typeof value === "string") &&
    Array.isArray(item.evidenceIds) && item.evidenceIds.every(id => isIdentifier(id));
}

function parseDisclosure(value: unknown): AgentToolDisclosure {
  protocol(isDisclosure(value));
  const item = value as AgentToolDisclosure;
  return { ...item, evidenceIds: Array.isArray(item.evidenceIds) ? item.evidenceIds : [] };
}

function parseEvent(value: unknown): AgentEvent {
  protocol(value && typeof value === "object" && !Array.isArray(value));
  const item = value as Record<string, unknown>;
  protocol(item.v === 1 && isIdentifier(item.requestId) && isIdentifier(item.streamId) && Number.isInteger(item.epoch) && Number.isInteger(item.seq));
  const base = { v: 1 as const, requestId: item.requestId as string, streamId: item.streamId as string, epoch: item.epoch as number, seq: item.seq as number };
  switch (item.type) {
    case "accepted": {
      const data = item.data as Record<string, unknown>;
      protocol(data && isIdentifier(data.turnId) && isIdentifier(data.sessionId) && Number.isInteger(data.maxToolSteps) && ["supported", "unsupported", "unknown"].includes(data.toolCapability as string) && ["supported", "unsupported", "unknown"].includes(data.visionCapability as string));
      if (data.documentContext !== undefined) protocol(isDocumentContext(data.documentContext));
      return { ...base, type: "accepted", data: { turnId: data.turnId as string, sessionId: data.sessionId as string, maxToolSteps: data.maxToolSteps as number, toolCapability: data.toolCapability as "supported" | "unsupported" | "unknown", visionCapability: data.visionCapability as "supported" | "unsupported" | "unknown", ...(data.documentContext ? { documentContext: data.documentContext as AgentDocumentContext } : {}) } };
    }
    case "delta": {
      const data = item.data as Record<string, unknown>;
      protocol(data && typeof data.text === "string");
      return { ...base, type: "delta", data: { text: data.text as string } };
    }
    case "activity": {
      const data = item.data as Record<string, unknown>;
      protocol(data && ["thinking", "limit"].includes(data.kind as string) && typeof data.text === "string" && data.text.length <= 64 * 1024);
      return { ...base, type: "activity", data: { kind: data.kind as "thinking" | "limit", text: data.text as string } };
    }
    case "image": {
      const data = item.data as Record<string, unknown>;
      protocol(data && Array.isArray(data.bytes) && data.bytes.every(byte => Number.isInteger(byte) && byte >= 0 && byte <= 255));
      return { ...base, type: "image", data: { bytes: data.bytes as number[] } };
    }
    case "tool_pending": {
      const data = item.data as Record<string, unknown>;
      protocol(data && isIdentifier(data.callId) && typeof data.name === "string" && typeof data.arguments === "string" && isDisclosure(data.disclosure));
      return { ...base, type: "tool_pending", data: { callId: data.callId as string, name: data.name as string, arguments: data.arguments as string, disclosure: parseDisclosure(data.disclosure) } };
    }
    case "tool_result": {
      const data = item.data as Record<string, unknown>;
      protocol(data && isIdentifier(data.callId) && typeof data.name === "string" && typeof data.output === "string" && (data.imageBytes === null || (Array.isArray(data.imageBytes) && data.imageBytes.every(byte => Number.isInteger(byte) && byte >= 0 && byte <= 255))) && isDisclosure(data.disclosure));
      return { ...base, type: "tool_result", data: { callId: data.callId as string, name: data.name as string, output: data.output as string, imageBytes: data.imageBytes as number[] | null, disclosure: parseDisclosure(data.disclosure) } };
    }
    case "grounding": {
      const data = item.data as Record<string, unknown>;
      protocol(data && Array.isArray(data.citations));
      return { ...base, type: "grounding", data: { citations: data.citations as GroundedCitation[] } };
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

export function parseAgentEvent(value: unknown, expected: Pick<AgentStreamInput, "requestId" | "streamId" | "epoch">, seq: number): AgentEvent {
  const event = parseEvent(value);
  protocol(event.requestId === expected.requestId && event.streamId === expected.streamId && event.epoch === expected.epoch && event.seq === seq);
  return event;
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

export function contextPillInputs(pills: EvidencePill[], docId: DocId, capability: Capability): AgentContextPill[] {
  return pills
    .filter(pill => !pill.image || capability === "supported")
    .map(pill => contextPillInput(pill, docId));
}

export async function startAgent(input: AgentStreamInput, onEvent?: (event: AgentEvent) => void): Promise<AgentEvent[]> {
  const events: AgentEvent[] = [];
  let terminal = false;
  const channel = new Channel<unknown>((raw) => {
    const event = parseAgentEvent(raw, input, events.length);
    protocol(!terminal);
    if (event.type === "terminal") terminal = true;
    events.push(event);
    onEvent?.(event);
  });
  await invoke("agent_stream", { input, onEvent: channel });
  protocol(events.length > 0 && terminal);
  return events;
}

export async function cancelAgent(streamId: string): Promise<boolean> {
  return cancelMagpieStream(streamId);
}

export function formatPageRanges(pageIndices: number[]): string {
  const pages = [...new Set(pageIndices.filter(page => Number.isInteger(page) && page >= 0))].sort((a, b) => a - b);
  if (!pages.length) return "";
  const ranges: string[] = [];
  let start = pages[0]!;
  let end = start;
  for (const page of pages.slice(1)) {
    if (page === end + 1) {
      end = page;
      continue;
    }
    ranges.push(start === end ? `P${start + 1}` : `P${start + 1}–P${end + 1}`);
    start = page;
    end = page;
  }
  ranges.push(start === end ? `P${start + 1}` : `P${start + 1}–P${end + 1}`);
  return `${ranges.join(", ")}${ranges.length === 1 && pages.length >= 4 ? `（共 ${pages.length} 页）` : ""}`;
}

export function activitySummary(process: AgentProcessItem[]): string {
  if (process.some(item => item.kind === "tool" && item.status === "pending")) return "正在思考并查阅当前文档…";
  const tools = process.filter(item => item.kind === "tool").length;
  if (tools) return `已查阅当前文档（${tools} 次只读工具 · 展开过程）`;
  return process.length ? `思考与查阅过程（${process.length} 步）` : "";
}

function legacyStorageKey(docId: DocId) {
  return `pdfx.agent.session.${docId}`;
}

function slotStorageKey(docId: DocId, slot: 0 | 1) {
  return `pdfx.agent.session.${docId}.slot.${slot}`;
}

interface StoredSessionEnvelope {
  version: 1;
  docId: DocId;
  generation: number;
  messages: AgentStoredMessage[];
  checksum: string;
}

function checksum(value: unknown): string {
  const serialized = JSON.stringify(value);
  let first = 2166136261;
  let second = 0x9e3779b9;
  for (let index = 0; index < serialized.length; index++) {
    const code = serialized.charCodeAt(index);
    first = Math.imul(first ^ code, 16777619) >>> 0;
    second = Math.imul(second ^ (code + index), 2246822519) >>> 0;
  }
  return `${first.toString(16).padStart(8, "0")}${second.toString(16).padStart(8, "0")}`;
}

function validStoredMessage(value: unknown): value is AgentStoredMessage {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const item = value as Record<string, unknown>;
  if (!isIdentifier(item.id) || !["user", "assistant", "tool"].includes(item.role as string) || typeof item.text !== "string" || item.text.length > 64 * 1024 || !Number.isInteger(item.createdAt)) return false;
  if (item.toolName !== undefined && (typeof item.toolName !== "string" || item.toolName.length === 0 || item.toolName.length > 128)) return false;
  if (item.disclosure !== undefined && !isDisclosure(item.disclosure)) return false;
  if (item.imageBytes !== undefined && (!Array.isArray(item.imageBytes) || item.imageBytes.length > 5 * 1024 * 1024 || !item.imageBytes.every(byte => Number.isInteger(byte) && byte >= 0 && byte <= 255))) return false;
  if (item.citations !== undefined && (!Array.isArray(item.citations) || item.citations.length > 256 || !item.citations.every(validCitation))) return false;
  if (item.process !== undefined && (!Array.isArray(item.process) || item.process.length > 128 || !item.process.every(validProcessItem))) return false;
  return true;
}

function validProcessItem(value: unknown): value is AgentProcessItem {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const item = value as Record<string, unknown>;
  if (!isIdentifier(item.id) || !["thinking", "tool", "note"].includes(item.kind as string) || typeof item.text !== "string" || item.text.length > 64 * 1024) return false;
  if (item.toolName !== undefined && (typeof item.toolName !== "string" || item.toolName.length === 0 || item.toolName.length > 128)) return false;
  if (item.callId !== undefined && !isIdentifier(item.callId)) return false;
  if (item.status !== undefined && !["pending", "completed", "cancelled", "failed"].includes(item.status as string)) return false;
  if (item.disclosure !== undefined && !isDisclosure(item.disclosure)) return false;
  if (item.imageBytes !== undefined && (!Array.isArray(item.imageBytes) || item.imageBytes.length > 5 * 1024 * 1024 || !item.imageBytes.every(byte => Number.isInteger(byte) && byte >= 0 && byte <= 255))) return false;
  return true;
}

function validCitation(value: unknown): value is GroundedCitation {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const item = value as Record<string, unknown>;
  if (!isIdentifier(item.evidenceId) || !["valid", "unverified", "ambiguous", "missing", "stale"].includes(item.state as string) ||
      !Number.isInteger(item.startByte) || !Number.isInteger(item.endByte) || (item.endByte as number) < (item.startByte as number)) return false;
  if (item.quote !== undefined && typeof item.quote !== "string") return false;
  if (item.reason !== undefined && typeof item.reason !== "string") return false;
  if (item.tier !== undefined && (!Number.isInteger(item.tier) || (item.tier as number) < 1 || (item.tier as number) > 4)) return false;
  if (item.snapshot !== undefined) {
    const snapshot = item.snapshot as Record<string, unknown>;
    if (!snapshot || typeof snapshot !== "object" || !isIdentifier(snapshot.anchorId) || typeof snapshot.docId !== "string" ||
        !Number.isInteger(snapshot.epoch) || !Number.isInteger(snapshot.pageIndex) || snapshot.geometryVersion !== geometryVersion ||
        !Array.isArray(snapshot.bbox) || snapshot.bbox.length !== 4 || !snapshot.bbox.every(value => typeof value === "number" && Number.isFinite(value)) ||
        typeof snapshot.parserVersion !== "string" || typeof snapshot.textFingerprint !== "string") return false;
  }
  return true;
}

function validStoredMessages(value: unknown): value is AgentStoredMessage[] {
  return Array.isArray(value) && value.length <= 256 && value.every(validStoredMessage) && value.reduce((total, message) => total + (message.imageBytes?.length ?? 0) + (message.process?.reduce((sum, item) => sum + (item.imageBytes?.length ?? 0), 0) ?? 0), 0) <= 8 * 1024 * 1024;
}

function parseEnvelope(value: unknown, docId: DocId): StoredSessionEnvelope | undefined {
  if (!value || typeof value !== "object" || Array.isArray(value)) return undefined;
  const item = value as Record<string, unknown>;
  if (item.version !== 1 || item.docId !== docId || !Number.isInteger(item.generation) || (item.generation as number) < 0 || !validStoredMessages(item.messages) || typeof item.checksum !== "string") return undefined;
  const payload = { version: 1 as const, docId, generation: item.generation as number, messages: item.messages as AgentStoredMessage[] };
  return checksum(payload) === item.checksum ? { ...payload, checksum: item.checksum } : undefined;
}

function readEnvelopes(docId: DocId): StoredSessionEnvelope[] {
  if (typeof localStorage === "undefined") return [];
  const values: StoredSessionEnvelope[] = [];
  for (const slot of [0, 1] as const) {
    try {
      const raw = localStorage.getItem(slotStorageKey(docId, slot));
      if (raw) {
        const parsed = parseEnvelope(JSON.parse(raw), docId);
        if (parsed) values.push(parsed);
      }
    } catch {
      // A damaged slot is ignored while the other slot remains recoverable.
    }
  }
  return values;
}

export function loadAgentMessages(docId: DocId): AgentStoredMessage[] {
  if (typeof localStorage === "undefined") return [];
  const envelopes = readEnvelopes(docId);
  if (envelopes.length) return envelopes.sort((a, b) => b.generation - a.generation)[0]!.messages;
  try {
    const legacy = JSON.parse(localStorage.getItem(legacyStorageKey(docId)) ?? "null");
    return validStoredMessages(legacy) ? legacy : [];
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
    process: message.process?.map(item => ({
      ...item,
      text: item.text.slice(0, 16 * 1024),
      imageBytes: message.process && messages.indexOf(message) >= messages.length - 2 ? item.imageBytes : undefined,
    })),
  }));
  if (!validStoredMessages(compact)) return;
  const latest = readEnvelopes(docId).reduce((generation, envelope) => Math.max(generation, envelope.generation), -1);
  const generation = latest + 1;
  const payload = { version: 1 as const, docId, generation, messages: compact };
  const envelope: StoredSessionEnvelope = { ...payload, checksum: checksum(payload) };
  const slot = (generation % 2) as 0 | 1;
  try {
    // Double-slot commit keeps the previous valid snapshot until the new slot
    // has been completely written and validated on the next load.
    localStorage.setItem(slotStorageKey(docId, slot), JSON.stringify(envelope));
  } catch {
    // Keep the last valid slot when storage is full or unavailable.
  }
}
