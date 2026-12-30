import { invoke } from "@tauri-apps/api/core";

export type EndpointSource = "Manual" | "Custom" | "Environment" | "MagpieSettings" | "Default";
export type Capability = "supported" | "unsupported" | "unknown";
export type Protocol = "anthropic-messages" | "open-ai-responses" | "open-ai-chat-completions";

export interface MagpieHello {
  name: "magpie";
  version: string;
}

export interface MagpieProbeResult {
  origin: string;
  source: EndpointSource;
  hello: MagpieHello;
}

export interface MagpieModel {
  id: string;
  name?: string;
  display_name?: string;
  tool_call?: boolean;
  modalities?: unknown;
  context_window?: number;
  native_endpoints?: unknown;
  [key: string]: unknown;
}

export interface MagpieCatalogue {
  data: MagpieModel[];
  [key: string]: unknown;
}

export interface MagpieSlot {
  modelId: string | null;
  protocol: Protocol | null;
}

export interface MagpieSettings {
  primary: MagpieSlot;
  translation: MagpieSlot;
  endpoint?: string | null;
}

export function validateMagpieEndpoint(value: string): string | null {
  const input = value.trim();
  if (!input) return null;
  if (input.includes(" ") || input.includes("\t") || input.includes("\n") || input.includes("\r")) {
    throw new TypeError("地址不能包含空白字符");
  }
  if (input.startsWith("https://") || input.includes("?") || input.includes("#") || input.includes("@")) {
    throw new TypeError("只允许本机 HTTP 地址，不允许路径、查询参数、片段或用户信息");
  }
  const address = input.startsWith("http://") ? input.slice("http://".length) : input;
  if (address.includes("/")) {
    throw new TypeError("只允许本机 HTTP 地址，不允许路径、查询参数、片段或用户信息");
  }
  let host: string;
  let portText: string;
  if (address.startsWith("[")) {
    const match = /^\[([^\]]+)\]:(\d+)$/.exec(address);
    if (!match) throw new TypeError("地址格式无效");
    host = match[1]!;
    portText = match[2]!;
  } else {
    const match = /^([^:]+):(\d+)$/.exec(address);
    if (!match) throw new TypeError("地址格式无效");
    host = match[1]!;
    portText = match[2]!;
  }
  if (host !== "127.0.0.1" && host !== "localhost" && host !== "::1") {
    throw new TypeError("只允许 127.0.0.1、localhost 或 ::1");
  }
  const port = Number(portText);
  if (!Number.isInteger(port) || port < 1 || port > 65535 || /^0/.test(portText)) {
    throw new TypeError("端口必须是 1 到 65535 之间的整数");
  }
  return input;
}

export function endpointSourceLabel(source: EndpointSource | undefined): string {
  switch (source) {
    case "Manual": return "单次请求";
    case "Custom": return "自定义配置";
    case "Environment": return "MAGPIE_ADDR";
    case "MagpieSettings": return "Magpie 配置文件";
    case "Default": return "默认";
    default: return "未检测";
  }
}

export interface VisionProbeResult {
  status: "requiresConfirmation" | "unknown" | "supported" | "unsupported";
  modelId: string;
  localPreview: boolean;
  sent?: boolean;
  bytes?: number[];
  reason?: string;
}

export interface MagpieToolDefinition {
  name: string;
  description: string;
  parameters: Record<string, unknown>;
}

export interface MagpieStreamInput {
  manual?: string;
  protocol: Protocol;
  modelId: string;
  text: string;
  system?: string;
  imagePng?: number[];
  tools: MagpieToolDefinition[];
  requestId: string;
  streamId: string;
  epoch: number;
}

export type MagpieStreamKind =
  | { type: "text"; text: string }
  | { type: "image"; bytes: number[] }
  | { type: "tool"; id: string; name: string; arguments: string }
  | { type: "completed" }
  | { type: "cancelled" }
  | { type: "failed"; code: string };

export interface MagpieStreamEvent {
  requestId: string;
  streamId: string;
  epoch: number;
  seq: number;
  kind: MagpieStreamKind;
}

export async function probeMagpie(manual?: string): Promise<MagpieProbeResult> {
  return invoke("magpie_probe", { manual: manual ?? null });
}

export async function fetchMagpieModels(manual?: string): Promise<MagpieCatalogue> {
  return invoke("magpie_models", { manual: manual ?? null });
}

// Match the protocol names used by the native catalogue check. An omitted
// endpoint list means unknown support. Keep the user's protocol in that case.
export function defaultAgentModel(models: MagpieModel[], preferred: Protocol = "anthropic-messages") {
  const names: Record<Protocol, string> = {
    "anthropic-messages": "messages", "open-ai-responses": "responses", "open-ai-chat-completions": "chat",
  };
  const encoder = new TextEncoder();
  const protocols = [preferred, ...Object.keys(names) as Protocol[]];
  for (const model of models) {
    if (!model.id.trim() || encoder.encode(model.id).length > 512) continue;
    if (model.native_endpoints == null) return { model, protocol: preferred };
    const endpoints = JSON.stringify(model.native_endpoints).toLowerCase();
    const protocol = protocols.find(p => endpoints.includes(names[p]));
    if (protocol) return { model, protocol };
  }
}

export function modelLabel(model: MagpieModel): string {
  return model.display_name ?? model.name ?? model.id;
}

export async function loadMagpieSettings(): Promise<MagpieSettings> {
  return invoke("magpie_load_settings");
}

export async function saveMagpieSettings(settings: MagpieSettings): Promise<void> {
  return invoke("magpie_save_settings", { settings });
}

/** Unknown vision is tested only with the fixed built-in synthetic PNG. */
export async function probeSyntheticVision(modelId: string, confirmed: boolean, manual?: string, protocol?: Protocol): Promise<VisionProbeResult> {
  return invoke("magpie_probe_vision", { manual: manual ?? null, modelId, confirmed, protocol: protocol ?? null });
}

export async function cancelMagpieStream(streamId: string): Promise<boolean> {
  return invoke("magpie_cancel_stream", { streamId });
}

export async function streamMagpie(input: MagpieStreamInput): Promise<MagpieStreamEvent[]> {
  return invoke("magpie_stream", { input });
}

export function visualCapability(model: MagpieModel): Capability {
  if (model.modalities === undefined || model.modalities === null) return "unknown";
  const metadata = model.modalities;
  const input = typeof metadata === "object" && "input" in metadata ? metadata.input : metadata;
  return (Array.isArray(input) ? input : [input]).some(v => typeof v === "string" && v.toLowerCase() === "image")
    ? "supported" : "unsupported";
}

export function validateSlotSelection(settings: MagpieSettings, catalogue: MagpieCatalogue): void {
  for (const slot of [settings.primary, settings.translation]) {
    if (slot.modelId !== null && !catalogue.data.some((model) => model.id === slot.modelId)) {
      throw new TypeError(`Unknown Magpie model ${slot.modelId}`);
    }
  }
}
