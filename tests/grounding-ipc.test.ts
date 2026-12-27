import { beforeEach, expect, it, vi } from "vitest";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

import { listBacklinks, resolveAnchor } from "../src/ipc/grounding";

const doc = { epoch: 7, docHandle: "handle-1", pageCount: 3 };

beforeEach(() => invoke.mockReset());

it("resolves citation clicks through the native anchor registry", async () => {
  invoke.mockResolvedValueOnce({
    state: "valid",
    snapshot: {
      anchorId: "p1_b0",
      docId: "sha256:0000000000000000000000000000000000000000000000000000000000000000",
      epoch: 7,
      pageIndex: 1,
      geometryVersion: "visual-normalized-v1",
      bbox: [0.1, 0.2, 0.8, 0.4],
      parserVersion: "grounding-v1",
      textFingerprint: "digest",
    },
  });

  const result = await resolveAnchor(doc, "p1_b0");
  expect(result.state).toBe("valid");
  expect(invoke).toHaveBeenCalledWith("resolve_anchor", {
    key: expect.objectContaining({ v: 1, epoch: 7, seq: 0 }),
    docHandle: "handle-1",
    anchorId: "p1_b0",
  });
});

it("loads page backlinks from the native registry", async () => {
  invoke.mockResolvedValueOnce(["answer-1", "answer-2"]);
  await expect(listBacklinks(doc, 1)).resolves.toEqual(["answer-1", "answer-2"]);
  expect(invoke).toHaveBeenCalledWith("list_backlinks", {
    key: expect.objectContaining({ v: 1, epoch: 7, seq: 0 }),
    docHandle: "handle-1",
    pageIndex: 1,
  });
});
