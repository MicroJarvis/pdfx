import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { activitySummary, contextPillInputs, formatPageRanges, loadAgentMessages, parseAgentEvents, saveAgentMessages, type AgentStoredMessage } from "../src/ipc/agent";
import { ActivityLog, AgentSettingsPanel, AgentSidebar, isToolCapabilityUnconfirmed, resetToolCapabilityOnSelectionChange, toggleAgentView, toolCapabilityNotice } from "../src/reader/AgentSidebar";
import { defaultAgentModel, endpointSourceLabel, validateMagpieEndpoint } from "../src/ipc/magpie";
import type { Document } from "../src/ipc/pdf";
import type { EvidencePill } from "../src/ipc/selection";

const expected = { requestId: "agent-1", streamId: "stream-1", epoch: 4 } as const;
const disclosure = { callId: "call-1", toolName: "read_page_range", pageIndices: [2], regions: [] };

describe("Agent event wire", () => {
  it("accepts ordered tool disclosure and one terminal", () => {
    const events = parseAgentEvents([
      { v: 1, ...expected, seq: 0, type: "accepted", data: { turnId: "turn-1", sessionId: "session-1", maxToolSteps: 6, toolCapability: "supported", visionCapability: "supported" } },
      { v: 1, ...expected, seq: 1, type: "delta", data: { text: "先查一下" } },
      { v: 1, ...expected, seq: 2, type: "tool_pending", data: { callId: "call-1", name: "read_page_range", arguments: "{\"start_page\":2,\"end_page\":2}", disclosure } },
      { v: 1, ...expected, seq: 3, type: "tool_result", data: { callId: "call-1", name: "read_page_range", output: "{\"pages\":[]}", imageBytes: null, disclosure } },
      { v: 1, ...expected, seq: 4, type: "delta", data: { text: "完成" } },
      { v: 1, ...expected, seq: 5, type: "terminal", data: { state: "completed", partial: false } },
    ], expected);
    expect(events.at(-1)?.type).toBe("terminal");
    expect(events).toHaveLength(6);
  });

  it("rejects gaps, post-terminal frames, and cancelled failures", () => {
    expect(() => parseAgentEvents([
      { v: 1, ...expected, seq: 0, type: "accepted", data: { turnId: "turn-1", sessionId: "session-1", maxToolSteps: 6, toolCapability: "unknown", visionCapability: "unknown" } },
      { v: 1, ...expected, seq: 2, type: "terminal", data: { state: "cancelled", code: "CANCELLED", partial: true } },
    ], expected)).toThrow("PROTOCOL_ERROR");
    expect(() => parseAgentEvents([
      { v: 1, ...expected, seq: 0, type: "terminal", data: { state: "failed", code: "CANCELLED", partial: false } },
    ], expected)).toThrow("PROTOCOL_ERROR");
    expect(() => parseAgentEvents([
      { v: 1, ...expected, seq: 0, type: "accepted", data: { turnId: "turn-1", sessionId: "session-1", maxToolSteps: 6, toolCapability: "unknown", visionCapability: "unknown" } },
      { v: 1, ...expected, seq: 1, type: "terminal", data: { state: "completed", partial: false } },
      { v: 1, ...expected, seq: 2, type: "delta", data: { text: "late" } },
    ], expected)).toThrow("PROTOCOL_ERROR");
  });
});

describe("Agent activity presentation", () => {
  it("compresses continuous page disclosures into ranges", () => {
    expect(formatPageRanges([0, 1, 2, 7])).toBe("P1–P3, P8");
    expect(formatPageRanges(Array.from({ length: 73 }, (_, page) => page))).toBe("P1–P73（共 73 页）");
    expect(formatPageRanges([2, 2, 0, -1, 1])).toBe("P1–P3");
  });

  it("summarizes pending and completed process items without expanding them", () => {
    expect(activitySummary([{ id: "tool-1", kind: "tool", text: "", status: "pending", toolName: "read_page_range", callId: "call-1" }])).toBe("正在思考并查阅当前文档…");
    expect(activitySummary([{ id: "tool-1", kind: "tool", text: "done", status: "completed", toolName: "read_page_range", callId: "call-1" }])).toBe("已查阅当前文档（1 次只读工具 · 展开过程）");
    expect(activitySummary([{ id: "thinking-1", kind: "thinking", text: "checking" }])).toBe("思考与查阅过程（1 步）");
  });

  it("renders the process disclosure closed by default", () => {
    const markup = renderToStaticMarkup(createElement(ActivityLog, {
      items: [{ id: "tool-1", kind: "tool", text: "done", status: "completed", toolName: "read_page_range", callId: "call-1" }],
    }));
    expect(markup).toContain("<details");
    expect(markup).not.toMatch(/<details[^>]*\bopen(?:=|\s|>)/);
    expect(markup).toContain("read_page_range");
  });
});

it("opens in the conversation view without exposing model configuration controls", () => {
  const doc = {
    epoch: 1,
    docHandle: "handle-1",
    docId: "sha256:agent-test" as Document["docId"],
    name: "paper.pdf",
    pageCount: 1,
    pages: [],
    lastPageIndex: 0,
  } as Document;
  const markup = renderToStaticMarkup(createElement(AgentSidebar, {
    doc,
    documentTitle: "Paper title",
    currentPage: 0,
    pills: [],
    removePill: () => {},
    onError: () => {},
    onCitation: () => {},
    onBacklinks: () => {},
    backlink: undefined,
    dismissBacklink: () => {},
  }));
  expect(markup).toContain("配置");
  expect(markup).toContain("打开配置");
  expect(markup).not.toContain("主力模型");
  expect(markup).not.toContain("允许 Agent 读取当前文档");
  expect(markup).not.toContain("<select");
  expect(toggleAgentView("conversation")).toBe("settings");
  expect(toggleAgentView("settings")).toBe("conversation");
});

it("keeps settings layout in its own DOM subtree and preserves narrow-pane CSS contracts", () => {
  const markup = renderToStaticMarkup(createElement(AgentSettingsPanel, {
    children: createElement("section", { className: "agent-config-section" }, "Long setting text"),
  }));
  expect(markup).toBe('<div class="agent-settings-panel"><section class="agent-config-section">Long setting text</section></div>');
});

describe("Agent tool capability state", () => {
  it("treats an absent or unknown capability as unconfirmed", () => {
    expect(isToolCapabilityUnconfirmed(undefined)).toBe(true);
    expect(isToolCapabilityUnconfirmed("unknown")).toBe(true);
    expect(isToolCapabilityUnconfirmed("supported")).toBe(false);
    expect(isToolCapabilityUnconfirmed("unsupported")).toBe(false);
    expect(toolCapabilityNotice(undefined, true)).toContain("工具能力尚未确认");
    expect(toolCapabilityNotice("unknown", true)).toContain("工具能力尚未确认");
  });

  it.each(["slot", "model", "protocol"] as const)("clears the previous supported state after %s changes", change => {
    expect(resetToolCapabilityOnSelectionChange("supported", change)).toBeUndefined();
  });
});

it("keeps user image pills local until vision is supported", () => {
  const textPill = { id: "anchor-1", pageIndex: 0, geometryVersion: "visual-normalized-v1", bbox: [0.1, 0.1, 0.5, 0.5], text: "text" } as EvidencePill;
  const imagePill = { id: "crop-1", pageIndex: 0, geometryVersion: "visual-normalized-v1", bbox: [0.1, 0.1, 0.5, 0.5], image: {} as EvidencePill["image"], bytes: new Uint8Array([1, 2, 3]) } as EvidencePill;
  const pills = [textPill, imagePill];
  expect(contextPillInputs(pills, "sha256:agent-test", "unknown")).toHaveLength(1);
  expect(contextPillInputs(pills, "sha256:agent-test", "unsupported")).toHaveLength(1);
  expect(contextPillInputs(pills, "sha256:agent-test", "supported")).toHaveLength(2);
});

describe("Agent session persistence", () => {
  const store = new Map<string, string>();
  let failWrites = false;
  const localStorageMock = {
    getItem: (key: string) => store.get(key) ?? null,
    setItem: (key: string, value: string) => { if (failWrites) throw new Error("interrupted"); store.set(key, value); },
    removeItem: (key: string) => { store.delete(key); },
  };
  const docId = "sha256:agent-test" as const;
  const message = (text: string): AgentStoredMessage => ({ id: `m-${text}`, role: "user", text, createdAt: 1 });

  beforeEach(() => {
    store.clear();
    failWrites = false;
    Object.defineProperty(globalThis, "localStorage", { configurable: true, value: localStorageMock });
  });

  afterEach(() => {
    Reflect.deleteProperty(globalThis, "localStorage");
  });

  it("commits to double slots and recovers the previous valid generation", () => {
    saveAgentMessages(docId, [message("first")]);
    saveAgentMessages(docId, [message("second")]);
    expect(loadAgentMessages(docId)).toEqual([message("second")]);
    const newestSlot = [...store.keys()].find(key => key.includes("slot.1"));
    expect(newestSlot).toBeDefined();
    store.set(newestSlot!, "broken");
    expect(loadAgentMessages(docId)).toEqual([message("first")]);
  });

  it("rejects a checksum mismatch and preserves doc isolation", () => {
    saveAgentMessages(docId, [message("safe")]);
    const slot = [...store.keys()].find(key => key.includes("slot."));
    expect(slot).toBeDefined();
    const value = JSON.parse(store.get(slot!)!);
    value.messages[0].text = "tampered";
    store.set(slot!, JSON.stringify(value));
    expect(loadAgentMessages(docId)).toEqual([]);
    expect(loadAgentMessages("sha256:other")).toEqual([]);
  });

  it("keeps the previous generation when the next commit is interrupted", () => {
    saveAgentMessages(docId, [message("stable")]);
    failWrites = true;
    saveAgentMessages(docId, [message("interrupted")]);
    expect(loadAgentMessages(docId)).toEqual([message("stable")]);
  });

  it("loads a valid legacy snapshot for migration recovery", () => {
    store.set(`pdfx.agent.session.${docId}`, JSON.stringify([message("legacy")]));
    expect(loadAgentMessages(docId)).toEqual([message("legacy")]);
  });
});

describe("on-demand Agent default", () => {
  it("skips unusable entries and binds a declared protocol to the chosen model", () => {
    const model = { id: "local/fast", native_endpoints: ["/v1/responses", "/v1/chat/completions"] };
    const models = [{ id: " " }, { id: "images", native_endpoints: ["/v1/images"] }, model];
    expect(defaultAgentModel(models)).toEqual({ model, protocol: "open-ai-responses" });
    expect(defaultAgentModel(models, "open-ai-chat-completions")?.protocol).toBe("open-ai-chat-completions");
  });
  it("keeps unknown support distinct from an empty or incompatible catalogue", () => {
    expect(defaultAgentModel([])).toBeUndefined();
    expect(defaultAgentModel([{ id: "x", native_endpoints: [] }])).toBeUndefined();
    expect(defaultAgentModel([{ id: "x" }])?.protocol).toBe("anthropic-messages");
  });
});

describe("Magpie endpoint configuration", () => {
  it("accepts supported loopback forms and only an empty string clears", () => {
    for (const value of ["127.0.0.1:3425", "http://127.0.0.1:4100", "[::1]:3425", "localhost:3425"]) {
      expect(validateMagpieEndpoint(value)).toBe(value);
    }
    expect(validateMagpieEndpoint("")).toBeNull();
    expect(endpointSourceLabel("Custom")).toBe("自定义配置");
    expect(endpointSourceLabel("Environment")).toBe("MAGPIE_ADDR");
  });

  it("rejects non-loopback and unsafe URL forms", () => {
    for (const value of [
      "192.168.0.1:3425", "0.0.0.0:3425", "https://127.0.0.1:3425",
      "127.0.0.1", "127.0.0.1:0", "127.0.0.1:65536", "127.0.0.1:3425/path",
      "127.0.0.1:3425?x=1", "user@127.0.0.1:3425", "[::1]3425",
      " 127.0.0.1:3425", "127.0.0.1:3425 ", "\t127.0.0.1:3425", "127.0.0.1:3425\n", "   ",
    ]) {
      expect(() => validateMagpieEndpoint(value)).toThrow();
    }
  });
});
