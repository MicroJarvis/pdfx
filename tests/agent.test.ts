import { describe, expect, it } from "vitest";
import { parseAgentEvents } from "../src/ipc/agent";

const expected = { requestId: "agent-1", streamId: "stream-1", epoch: 4 } as const;
const disclosure = { callId: "call-1", toolName: "read_page_range", pageIndices: [2], regions: [] };

describe("Agent event wire", () => {
  it("accepts ordered tool disclosure and one terminal", () => {
    const events = parseAgentEvents([
      { v: 1, ...expected, seq: 0, type: "accepted", data: { turnId: "turn-1", sessionId: "session-1", maxToolSteps: 6 } },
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
      { v: 1, ...expected, seq: 0, type: "accepted", data: { turnId: "turn-1", sessionId: "session-1", maxToolSteps: 6 } },
      { v: 1, ...expected, seq: 2, type: "terminal", data: { state: "cancelled", code: "CANCELLED", partial: true } },
    ], expected)).toThrow("PROTOCOL_ERROR");
    expect(() => parseAgentEvents([
      { v: 1, ...expected, seq: 0, type: "terminal", data: { state: "failed", code: "CANCELLED", partial: false } },
    ], expected)).toThrow("PROTOCOL_ERROR");
  });
});
