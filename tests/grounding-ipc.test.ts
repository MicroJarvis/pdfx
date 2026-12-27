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

it("keeps production evidence IDs intact through resolve and backlink IPC", async () => {
  const evidencePages = [
    { anchorId: "text_123e4567-e89b-12d3-a456-426614174000_12", pageIndex: 0 },
    { anchorId: "crop_123e4567-e89b-12d3-a456-426614174000", pageIndex: 1 },
    { anchorId: "figure-1", pageIndex: 2 },
  ];
  invoke.mockResolvedValue({ state: "valid" });

  for (const { anchorId } of evidencePages) {
    await expect(resolveAnchor(doc, anchorId)).resolves.toEqual({ state: "valid" });
  }

  for (const { anchorId, pageIndex } of evidencePages) {
    const turnId = `turn-for-${anchorId}`;
    invoke.mockResolvedValueOnce([turnId]);
    await expect(listBacklinks({ ...doc, pageCount: 3 }, pageIndex)).resolves.toEqual([turnId]);
  }

  expect(invoke).toHaveBeenNthCalledWith(1, "resolve_anchor", {
    key: expect.objectContaining({ v: 1, epoch: 7, seq: 0 }),
    docHandle: "handle-1",
    anchorId: evidencePages[0]?.anchorId,
  });
  expect(invoke).toHaveBeenNthCalledWith(2, "resolve_anchor", {
    key: expect.objectContaining({ v: 1, epoch: 7, seq: 0 }),
    docHandle: "handle-1",
    anchorId: evidencePages[1]?.anchorId,
  });
  expect(invoke).toHaveBeenNthCalledWith(3, "resolve_anchor", {
    key: expect.objectContaining({ v: 1, epoch: 7, seq: 0 }),
    docHandle: "handle-1",
    anchorId: evidencePages[2]?.anchorId,
  });
  expect(invoke).toHaveBeenNthCalledWith(4, "list_backlinks", {
    key: expect.objectContaining({ v: 1, epoch: 7, seq: 0 }),
    docHandle: "handle-1",
    pageIndex: 0,
  });
  expect(invoke).toHaveBeenNthCalledWith(5, "list_backlinks", {
    key: expect.objectContaining({ v: 1, epoch: 7, seq: 0 }),
    docHandle: "handle-1",
    pageIndex: 1,
  });
  expect(invoke).toHaveBeenNthCalledWith(6, "list_backlinks", {
    key: expect.objectContaining({ v: 1, epoch: 7, seq: 0 }),
    docHandle: "handle-1",
    pageIndex: 2,
  });
});
