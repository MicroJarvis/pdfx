import { afterEach, expect, it, vi } from "vitest";
import { PageQueue, viewportPages, type Block } from "../src/reader/pageQueue";
import { typeset } from "../src/reader/PageTranslation";
import type { Action, Route, StreamKey } from "../src/ipc/translate";
import type { Page } from "../src/ipc/pdf";
import { layout, visible } from "../src/reader/layout";
import { geometryVersion } from "../src/ipc/region";

const route: Route = { origin: "http://127.0.0.1:3425", modelId: "mock", protocol: "open-ai-responses", slot: "primary" };
const doc = { docId: "sha256:abc", epoch: 9, docHandle: "grant" } as const;
const block = (hash: string): Block => ({ bbox: [0,.1,.5,.2], lines: [[0,.1,.5,.2]], turn: 0, heading: false, hash, terms: "old", cached: null });
afterEach(() => vi.useRealTimers());

it("filters the render buffer and empty edge intersections out of a 73 page document", () => {
  const pages = Array.from({ length: 73 }, (_, pageIndex) => ({ pageIndex, width: 450, height: 600 } as Page));
  const geometry = layout(pages, 1, 640, 810);
  const box = { top: geometry.rows[37]!.top - 10, left: 0, width: 640, height: 810 };
  const rows = visible(geometry, box, { dpr: 1, zoom: 1, viewRev: 1 });
  expect(rows.map(r => r.page.pageIndex)).toEqual([36,37,38]);
  expect(viewportPages(rows, box)).toEqual([37]);
  expect(viewportPages(rows, { ...box, top: box.top + 21 })).toEqual([37,38]);
  expect(viewportPages(rows, { ...box, left: 620 })).toEqual([]);
});

it("limits to two distinct active blocks, discards departed queues and rejects late A-B-A packets", async () => {
  vi.useFakeTimers();
  const sent: { page: number; key: StreamKey; dispatch: (action: Action) => void; finish: () => void }[] = [];
  const cancels: StreamKey[] = [];
  let active = 0, max = 0;
  const queue = new PageQueue(doc, () => {}, {
    plan: async (_, pageIndex) => ({ pageIndex, geometryVersion, route, blocks: [1,1,2,3,4].map(i => block(pageIndex + "/" + i)) }),
    stream: (_, task, key, dispatch) => new Promise<void>(resolve => {
      max = Math.max(max, ++active);
      sent.push({ page: task.pageIndex, key, dispatch, finish: () => { active--; resolve(); } });
      dispatch({ type: "event", event: { ...key, v: 1, seq: 0, type: "accepted", data: route } });
    }),
    cancel: async key => { cancels.push(key); return true; },
  });
  for (const page of [0, 46, 0]) {
    queue.setViewport([page]);
    for (const s of sent.slice(-2)) s.finish();
    await vi.advanceTimersByTimeAsync(100);
    expect(queue.progress().total).toBe(4);
    expect(queue.entries(page)[2]?.state.phase).toBe("streaming");
    expect(queue.entries(page)[3]?.state.phase).toBe("ready");
  }
  expect(max).toBe(2);
  expect(sent.map(s => s.page)).toEqual([0,0,46,46,0,0]);
  expect(cancels).toEqual(sent.slice(0,4).map(s => s.key));
  for (const {dispatch, key} of sent.slice(0,4)) {
    dispatch({ type: "event", event: { ...key, v: 1, seq: 1, type: "delta", data: { text: "late" } } });
    dispatch({ type: "event", event: { ...key, v: 1, seq: 2, type: "terminal", data: { state: "completed", text: "late" } } });
  }
  expect(queue.entries(0)[0]!.state.text).toBe("");
  queue.setViewport([]);
  expect(cancels).toEqual(sent.map(s => s.key));
  expect(new Set(cancels.map(s => s.streamId)).size).toBe(6);
});

it("measures variable ink widths, shrinks within the line height and keeps overflow detectable", () => {
  const measure = (s: string, size: number) => Array.from(s).length * size;
  const result = typeset([32,21], 13, "甲乙丙丁戊", measure);
  expect(result.lines).toEqual(["甲乙丙","丁戊"]);
  expect(result.size).toBeLessThan(11);
  expect(result.overflow).toBe(false);
  expect(typeset([32,21], 13, "甲乙丙丁戊己庚辛", measure).overflow).toBe(true);
});
