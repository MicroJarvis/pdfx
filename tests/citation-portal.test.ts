import { describe, expect, it } from "vitest";
import { citationCanJump } from "../src/reader/CitationPopover";
import type { AcademicCitationMention, AcademicReference } from "../src/ipc/academic";

const mention = (confidence: number, confirmed = true): AcademicCitationMention => ({
  id: "mention-1", pageIndex: 0 as AcademicCitationMention["pageIndex"], text: "[1]", bbox: [.1, .1, .2, .2],
  referenceIds: ["ref-1"], confidence, confirmed, method: "exact-label",
});
const reference = (confidence: number): AcademicReference => ({
  id: "ref-1", label: "[1]", text: "Reference text", pageIndex: 1 as AcademicReference["pageIndex"], bbox: [.1, .1, .9, .2],
  authors: ["Author"], year: 2025, mentions: ["mention-1"], confidence,
});

describe("citation portal safety", () => {
  it("allows an exact unique citation at the 0.75 boundary", () => {
    expect(citationCanJump(mention(.75), [reference(.75)])).toBe(true);
  });
  it("blocks unconfirmed, below-boundary, missing, and ambiguous targets", () => {
    expect(citationCanJump(mention(.7499), [reference(.9)])).toBe(false);
    expect(citationCanJump(mention(.9, false), [reference(.9)])).toBe(false);
    expect(citationCanJump(mention(.9), [])).toBe(false);
    expect(citationCanJump(mention(.9), [reference(.9), { ...reference(.9), id: "ref-2" }])).toBe(false);
  });
});
