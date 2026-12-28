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

  it("copies verified UTF-8 answer anchors, discards invalid spans and never copies tool or image data", () => {
    const text = '证明 [[cite:e1|"test"]] [[cite:e2]] [[cite:fake]]';
    const e1: GroundingEvidence = { evidenceId: "e1", anchorId: "src1", epoch: 2, docId: doc.docId, geometryVersion,
      pageIndex: pageIndex(1, 4), bbox: [.1, .3, .7, .4], text: "test" };
    const e2 = { ...e1, evidenceId: "e2", anchorId: "src2", pageIndex: pageIndex(3, 4) };
    const { citations } = parseGroundingCitations(text, { e1, e2 }, doc.docId, doc.epoch);
    const message = { id: "m", role: "assistant" as const, text, citations, createdAt: 1, imageBytes: [0,1],
      process: [{ id: "thought", kind: "thinking" as const, text: "private" }] };
    const note = answerNote(doc, 0, message);
    expect(note.anchors.map(a => a.pageIndex)).toEqual([1, 3]);
    expect(note.anchors[0]?.citation).toMatchObject({ anchorId: "src1", evidenceId: "e1", quote: "test", startByte: 7 });
    expect(note.body).toBe("证明 [P2] [P4] [未核实]");
    expect(JSON.stringify(note)).not.toMatch(/private|imageBytes|fake/);
    expect(answerNote({ ...doc, docId: `sha256:${"b".repeat(64)}` }, 0, message).anchors[0]!.citation).toBeUndefined();
    citations[0]!.snapshot!.bbox[0] = -1;
    expect(note.anchors[0]!.bbox[0]).toBe(.1);
    citations[1]!.startByte++;
    const fallback = answerNote(doc, 2, message);
    expect(fallback.anchors).toEqual(pageNote(doc, 2).anchors);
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
