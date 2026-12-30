import { describe, expect, it, vi } from "vitest";
import { geometryVersion } from "../src/ipc/region";
import { PageQueue } from "../src/reader/pageQueue";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const route = { slot: "translation", origin: "http://127.0.0.1:3425", modelId: "loopback", protocol: "open-ai-responses" };
const binding = { docId: ("sha256:" + "a".repeat(64)) as `sha256:${string}`, docHandle: "page", epoch: 7 };
const sleep = (ms: number) => new Promise(resolve => setTimeout(resolve, ms));

function plan(count: number) {
  return {
    geometryVersion, pageIndex: 0, route,
    blocks: Array.from({ length: count }, (_, i) => ({
      bbox: [0, i / count, 1, (i + 1) / count], lines: [[0, i / count, 1, (i + 1) / count]],
      turn: 0, heading: false, hash: `block-${i}`, terms: "", cached: null,
    })),
  };
}

describe("PageQueue parallel loopback", () => {
  it("reaches six in-flight requests and beats the two-lane baseline", async () => {
    let active = 0;
    let peak = 0;
    const started = performance.now();
    const api = {
      plan: vi.fn(async () => plan(12)),
      cancel: vi.fn(async () => true),
      stream: vi.fn(async (_binding: unknown, _task: unknown, key: any, dispatch: (action: any) => void) => {
        active++;
        peak = Math.max(peak, active);
        dispatch({ type: "event", event: { v: 1, ...key, seq: 0, type: "accepted", data: route } });
        await sleep(275);
        dispatch({ type: "event", event: { v: 1, ...key, seq: 1, type: "delta", data: { text: "译文" } } });
        dispatch({ type: "event", event: { v: 1, ...key, seq: 2, type: "terminal", data: { state: "completed", text: "译文" } } });
        active--;
      }),
    };
    const queue = new PageQueue(binding, () => {}, api as any);
    queue.setViewport([0]);
    while (queue.progress().done < 12) await sleep(20);
    const elapsed = performance.now() - started;
    expect(peak).toBeGreaterThanOrEqual(6);
    expect(elapsed).toBeLessThan(850);
    expect(queue.progress().failed).toBe(0);
  });

  it("cancels departed streams and propagates one failure without leaking slots", async () => {
    const api = {
      plan: vi.fn(async () => plan(2)),
      cancel: vi.fn(async () => true),
      stream: vi.fn(async (_binding: unknown, task: any, key: any, dispatch: (action: any) => void) => {
        if (task.ordinal === 0) dispatch({ type: "failure", key, error: "OFFLINE" });
        else await sleep(1000);
      }),
    };
    const queue = new PageQueue(binding, () => {}, api as any);
    queue.setViewport([0]);
    while (queue.progress().failed < 1) await sleep(10);
    expect(queue.progress().failed).toBe(1);
    queue.setViewport([]);
    expect(api.cancel).toHaveBeenCalledTimes(1);
  });
});
