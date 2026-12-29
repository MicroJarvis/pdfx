import { expect, it } from "vitest";
import type { DocId } from "../contracts/bindings";
import { displayAuthor, editMetadata, filterPapers, type PaperRecord } from "../src/ipc/library";
import { matchesItem } from "../src/ipc/zotero";

const docId = ("sha256:" + "a".repeat(64)) as DocId;
const record: PaperRecord = { docId, title: "Methods", author: "Ada Doe", venue: "ICCV", publishedYear: 2025,
  tags: ["red,green"], identifiers: ["arXiv:1706.03762", "10.1234/DEMO"], fileName: "original.pdf",
  hasCustomTitle: false, pageCount: 5, pageIndex: 0, pathExists: true, firstOpened: 1, lastOpened: 1 };

it("matches all local bibliographic fields and retains filename lookup", () => {
  for (const term of ["methods", "doe", "iccv", "2025", "red,green", "1706.03762", "10.1234/demo", "original"]) {
    expect(filterPapers([record], term)).toEqual([record]);
  }
  expect(filterPapers([record], "2023")).toEqual([]);
});

it("shows the first byline while preserving custom and Zotero search data", () => {
  expect(displayAuthor("Jane Doe, John Doe")).toBe("Jane Doe");
  expect(displayAuthor("van der Maaten, Laurens; J. Smith")).toBe("Laurens van der Maaten");
  expect(displayAuthor("")).toBe("—");
  const item = { key: "a", title: "Title", authors: ["Jane Doe", "John Doe"], venue: "ICLR", year: "2020",
    tags: [], collections: [], doi: "", arxiv: "" };
  for (const term of ["John", "iclr", "2020"]) expect(matchesItem(item, term, [], new Set())).toBe(true);
});

it("rejects invalid years before invoking the desktop bridge", async () => {
  for (const publishedYear of ["100", "1899", "2100", "２０２５", "202x", " 2024"]) {
    await expect(editMetadata(docId, { publishedYear })).rejects.toThrow("1900");
  }
});
