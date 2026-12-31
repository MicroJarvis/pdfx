import { beforeEach, expect, it, vi } from "vitest";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

import { getDocumentOutline, getEntity } from "../src/ipc/academic";

const doc = {
  epoch: 12,
  docHandle: "handle-academic",
  pageCount: 2,
  docId: `sha256:${"a".repeat(64)}` as const,
};
const entity = {
  id: "figure-1", kind: "figure", label: "Figure", number: "1", caption: "Accuracy",
  pageIndex: 1, bbox: [.1, .2, .8, .6], captionBBox: [.1, .62, .8, .68], mentions: ["p0_b2"], confidence: .92,
};

beforeEach(() => invoke.mockReset());

it("accepts bounded outline sections and entities for the requested document", async () => {
  invoke.mockResolvedValueOnce({
    docId: doc.docId, pageCount: 2, parserVersion: "academic-structure-v3", geometryVersion: "visual-normalized-v1",
    pages: [{ pageIndex: 0, displayPage: 1 }, { pageIndex: 1, displayPage: 2 }],
    sections: [{ id: "section-1", title: "Introduction", level: 1, startPage: 0, endPage: 1, estimatedTokens: 700, bbox: [.1, .1, .9, .2], source: "pdf-outlines" }],
    entities: [entity], references: [], mentions: [],
  });
  await expect(getDocumentOutline(doc)).resolves.toMatchObject({ docId: doc.docId, entities: [entity] });
  expect(invoke).toHaveBeenCalledWith("get_document_outline", {
    key: expect.objectContaining({ epoch: 12, v: 1, seq: 0 }), docHandle: doc.docHandle, includeEntities: true,
  });
});

it("normalizes the Rust caption rectangle and rejects malformed or conflicting fields", async () => {
  const { captionBBox, ...rest } = entity;
  invoke.mockResolvedValueOnce({ docId: doc.docId, entity: { ...rest, captionBbox: captionBBox } });
  await expect(getEntity(doc, entity.id)).resolves.toMatchObject(entity);
  for (const invalid of [{ ...rest, captionBbox: [0, 0, 0, 1] }, { ...entity, captionBbox: captionBBox }]) {
    invoke.mockResolvedValueOnce({ docId: doc.docId, entity: invalid });
    await expect(getEntity(doc, entity.id)).rejects.toThrow("PROTOCOL_ERROR");
  }
});

it("rejects cross-document, malformed, and unbounded entity responses", async () => {
  invoke.mockResolvedValueOnce({ docId: `sha256:${"b".repeat(64)}`, entity });
  await expect(getEntity(doc, entity.id)).rejects.toThrow("PROTOCOL_ERROR");

  invoke.mockResolvedValueOnce({ docId: doc.docId, entity: { ...entity, pageIndex: 2 } });
  await expect(getEntity(doc, entity.id)).rejects.toThrow("PROTOCOL_ERROR");
});
