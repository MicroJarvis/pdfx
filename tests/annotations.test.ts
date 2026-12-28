import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { parseGroundingCitations, type GroundingEvidence } from "../src/ipc/grounding";
import type { Document, Page } from "../src/ipc/pdf";
import { geometryVersion, pageIndex } from "../src/ipc/region";
import { SafeMarkdown } from "../src/reader/AgentSidebar";
import { layout } from "../src/reader/layout";
import { annotations, annotationPosition, answerNote, pageNote, palette, selectionNote } from "../src/reader/annotations/model";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const pages: Page[] = ([0, 90, 180, 270] as const).map((pdfRotate, index) => ({
  pageIndex: pageIndex(index, 4), geometryVersion, mediaBox: [0, 0, 200, 280], cropBox: [10, 20, 190, 260],
  width: index % 2 ? 240 : 180, height: index % 2 ? 180 : 240, pdfRotate, userUnit: 1,
}));
const doc: Document = { docId: `sha256:${"a".repeat(64)}`, docHandle: "handle", epoch: 2, name: "A",
  pages, pageCount: 4, lastPageIndex: 0 };

describe("local annotations", () => {
  it.each(pages)("projects the visual anchor once at $pdfRotate degrees and fractional zoom", page => {
    // Red square centers from the real rotations.pdf PDFium pipeline fixture.
    const [x, y] = [[38, 38], [202, 38], [142, 202], [38, 142]][page.pageIndex]! as [number, number];
    const anchor = selectionNote({ id: "s", geometryVersion, pageIndex: page.pageIndex, text: "text",
      bbox: [(x-3)/page.width, (y-3)/page.height, (x+3)/page.width, (y+3)/page.height] }).anchors[0]!;
    for (const zoom of [.375, 1, 1.37, 4.65, 8]) {
      const box = { width: 22, height: 24, top: 0, left: 0 };
      const rows = layout(pages, zoom, box.width, box.height);
      const position = annotationPosition(rows, box, anchor);
      const row = rows.rows[page.pageIndex]!;
      expect(position.left + box.width / 2 - (rows.width - row.width) / 2).toBeCloseTo(x * zoom * 96 / 72);
      expect(rows.logical(position.top) + box.height / 2 - row.top).toBeCloseTo(y * zoom * 96 / 72);
    }
  });

  it("copies verified UTF-8 answer anchors, discards invalid spans and never copies tool or image data", async () => {
    const text = '证明 [[cite:e1|"test"]] [[cite:e2]] [[cite:fake]]';
    const e1: GroundingEvidence = { evidenceId: "e1", anchorId: "src1", epoch: 2, docId: doc.docId, geometryVersion,
      pageIndex: pageIndex(1, 4), bbox: [.1, .3, .7, .4], text: "test" };
    const e2 = { ...e1, evidenceId: "e2", anchorId: "src2", pageIndex: pageIndex(3, 4) };
    const { citations } = parseGroundingCitations(text, { e1, e2 }, doc.docId, doc.epoch);
    const message = { id: "m", role: "assistant" as const, text, citations, createdAt: 1, imageBytes: [0,1],
      process: [{ id: "thought", kind: "thinking" as const, text: "private" }] };
    vi.mocked(invoke).mockResolvedValueOnce([true,true,false]);
    const { note } = await answerNote(doc, 0, message);
    expect(invoke).toHaveBeenCalledWith("verify_annotation_citations", {
      docHandle: doc.docHandle, epoch: doc.epoch, source: { messageId: "m", citations }
    });
    expect(note.anchors.map(a => a.pageIndex)).toEqual([1, 3]);
    expect(note.anchors[0]?.citation).toMatchObject({ anchorId: "src1", evidenceId: "e1", quote: "test", startByte: 7 });
    expect(note.body).toBe("证明 [P2] [P4] [未核实]");
    expect(JSON.stringify(note)).not.toMatch(/private|imageBytes|fake/);
    vi.mocked(invoke).mockResolvedValueOnce([true,true,false]);
    expect((await answerNote({ ...doc, docId: `sha256:${"b".repeat(64)}` }, 0, message)).note.anchors[0]!.citation).toBeUndefined();
    citations[0]!.snapshot!.bbox[0] = -1;
    expect(note.anchors[0]!.bbox[0]).toBe(.1);
    citations[1]!.startByte++;
    vi.mocked(invoke).mockResolvedValueOnce([true,true,false]);
    const { note: fallback } = await answerNote(doc, 2, message);
    expect(fallback.manual).toBe(true);
    expect(fallback.anchors).toEqual(pageNote(doc, 2).anchors);
  });

  it("keeps rejected citations non-jumpable and redacts raw IDs and path-shaped pseudo-citations before IPC", async () => {
    const text = 'Result [[cite:ctx_p3|"test"]] ctx_p3 【ctx_home】 [p9_b4] [[cite:/Users/name/private.pdf]] [[cite:C:\\secret.pdf]]';
    const evidence: GroundingEvidence = { evidenceId: "ctx_p3", anchorId: "ctx_123", epoch: 2, docId: doc.docId,
      geometryVersion, pageIndex: pageIndex(2, 4), bbox: [0,0,1,1], text: "test" };
    const { citations } = parseGroundingCitations(text, { ctx_p3: evidence }, doc.docId, doc.epoch);
    const message = { id: "answer", role: "assistant" as const, text, citations, createdAt: 1 };
    for (const change of [{ pageIndex: 1 }, { anchorId: "other" }, { textFingerprint: "1".repeat(64) }, { quote: "tes" }]) {
      const forged = structuredClone(message);
      Object.assign(forged.citations[0]!.snapshot!, change);
      vi.mocked(invoke).mockResolvedValueOnce([false]);
      const { note, source } = await answerNote(doc, 0, forged);
      expect(source).toBeUndefined();
      expect(note.manual).toBe(true);
      expect(note.anchors[0]!.citation).toBeUndefined();
      expect(note.body).toContain("[未核实]");
      expect(note.body).not.toMatch(/ctx_|p9_b4|cite:|private|secret|\[P/);
    }
    vi.mocked(invoke).mockRejectedValueOnce("NOT_FOUND");
    const { note } = await answerNote(doc, 1, message);
    expect(note.manual).toBe(true);
    const submission = { tabId: "alpha", requestId: "save" };
    const data = { docId: doc.docId, revision: 0, annotations: [note] };
    vi.mocked(invoke).mockResolvedValueOnce({ data: { ...data, revision: 1 }, submission });
    await annotations(doc, data, submission);
    expect(JSON.stringify(vi.mocked(invoke).mock.lastCall)).not.toMatch(/ctx_|p9_b4|cite:|private|secret/);
  });

  it("requires confirmation even for an answer with no markers or citations", async () => {
    const { note, source } = await answerNote(doc, 3, {
      id: "m", role: "assistant", text: "uncited [../private.pdf] 【/tmp/secret】", createdAt: 1,
    });
    expect(note.manual).toBe(true);
    expect(note.anchors).toEqual(pageNote(doc, 3).anchors);
    expect(note.body).toBe("uncited [未核实] [未核实]");
    expect(source).toBeUndefined();
  });

  it("rejects mismatched save acknowledgements even at the expected revision", async () => {
    const data = { docId: doc.docId, revision: 0, annotations: [] };
    const token = { tabId: "tab", requestId: "save" };
    for (const submission of [undefined, { ...token, tabId: "beta" }, { ...token, requestId: "other" }]) {
      vi.mocked(invoke).mockResolvedValueOnce({ data: { ...data, revision: 1 }, submission });
      await expect(annotations(doc, data, token)).rejects.toThrow("PROTOCOL_ERROR");
    }
  });

  it("rejects duplicate, flat, crossing and concave glyphs before write and after read in either winding", async () => {
    const note = selectionNote({ id: "s", geometryVersion, pageIndex: pageIndex(0, 4), text: "abc", bbox: [0,0,1,1] });
    const data = { docId: doc.docId, revision: 0, annotations: [note] };
    for (const points of [
      [[0,0],[0,0],[1,1],[0,1]], [[0,0],[.2,0],[.5,0],[1,0]], [[0,0],[.5,0],[1,0],[0,1]],
      [[0,0],[1,1],[1,0],[0,1]], [[0,0],[1,0],[.2,.2],[0,1]],
    ]) {
      Object.assign(note.anchors[0]!, { quads: [points] });
      vi.mocked(invoke).mockClear();
      await expect(annotations(doc, data, { tabId: "alpha", requestId: "save" })).rejects.toThrow();
      expect(invoke).not.toHaveBeenCalled();
      vi.mocked(invoke).mockResolvedValueOnce({ data });
      await expect(annotations(doc)).rejects.toThrow();
    }
    note.anchors[0]!.quads = [[[0,0],[0,1],[1,1],[1,0]],[[0,0],[1,0],[1,1],[0,1]]];
    vi.mocked(invoke).mockResolvedValueOnce({ data });
    expect((await annotations(doc)).data).toEqual(data);
  });

  it("rejects wrong identity, malformed anchors and unknown colors in native replies", async () => {
    const note = pageNote(doc, 0);
    const valid = { docId: doc.docId, revision: 1, annotations: [{ ...note, body: "note" }] };
    for (const color of Object.keys(palette)) {
      vi.mocked(invoke).mockResolvedValueOnce({ data: { ...valid, annotations: [{ ...note, body: "note", color }] } });
      expect((await annotations(doc)).data.annotations[0]!.color).toBe(color);
    }
    for (const data of [{ ...valid, docId: "other" }, { ...valid, annotations: {} },
      ...[{ color: "red" }, { anchors: [] }, { anchors: [null] },
        ...[-1, 4, .5, "0", [0]].map(pageIndex => ({ anchors: [{ ...note.anchors[0], pageIndex }] })),
      ].map(patch => ({ ...valid, annotations: [{ ...note, ...patch }] })),
    ]) {
      vi.mocked(invoke).mockResolvedValueOnce({ data });
      await expect(annotations(doc)).rejects.toThrow();
    }
  });

  it("renders offline GFM and KaTeX without executing HTML, loading images or trusting math commands", () => {
    const source = "**note** ~~old~~ $x^2$\n\n<script>alert(1)</script>\n\n[bad](javascript:alert) ![remote](https://example.invalid/a) $\\htmlClass{owned}{x}$";
    const html = renderToStaticMarkup(createElement(SafeMarkdown, { source }));
    expect(html).toContain("<strong>note</strong>");
    expect(html).toContain("<del>old</del>");
    expect(html).toContain('class="katex"');
    expect(html).not.toMatch(/<script|<img|javascript:|class="owned"|example\.invalid/i);
  });
});
