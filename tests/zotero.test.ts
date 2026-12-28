import { expect, it } from "vitest";
import type { DocId } from "../contracts/bindings";
import type { PaperRecord } from "../src/ipc/library";
import { arxiv, candidateIndex, doi, matchesItem, zoteroError, type ZoteroItem } from "../src/ipc/zotero";

const id = ("sha256:" + "1".repeat(64)) as DocId;
const other = ("sha256:" + "2".repeat(64)) as DocId;
const local: PaperRecord = { docId: id, title: "Ｑuantum—  Study", tags: ["DOI: 10.1234/X.Y"],
  fileName: "2103.12345v2.pdf", pageCount: 5, pageIndex: 2, hasCustomTitle: true, pathExists: true, firstOpened: 1, lastOpened: 2 };
const item: ZoteroItem = { key: "TEST0001", title: "quantum study!", arxiv: "https://arxiv.org/pdf/2103.12345v2.pdf",
  doi: "https://doi.org/10.1234/x.y", authors: ["Ada Doe"], year: "2021", tags: ["Physics"], collections: [] };

it("normalizes DOI resolver and label, rejecting lookalikes and partial identifiers", () => {
  expect(doi(" DOI: https://dx.doi.org/10.1234/ABC ")).toBe("10.1234/abc");
  for (const input of ["https://doi.org.example/10.1234/abc", "10.1234/", "x10.1234/abc"]) expect(doi(input)).toBe("");
});
it("preserves arXiv revisions and legacy categories", () => {
  expect(arxiv("arXiv: hep-th/9901001V3")).toBe("hep-th/9901001v3");
  expect(arxiv(item.arxiv)).toBe(arxiv("HTTP://ARXIV.ORG/abs/2103.12345V2"));
  for (const input of ["2103.12345", "2103.12345v1", "https://example.invalid/abs/2103.12345v2"]) {
    expect(arxiv(input)).not.toBe(arxiv(item.arxiv));
  }
});
it("orders metadata hints, leaves both digests and user edits untouched", () => {
  const saved = structuredClone(local);
  const hint = candidateIndex([local]);
  expect(hint(item)?.reason).toBe("DOI");
  expect(hint(item, id)).toBeUndefined();
  expect(hint({ ...item, doi: "" }, other)?.reason).toBe("arXiv");
  expect(hint({ ...item, doi: "", arxiv: "" }, other)?.reason).toBe("标题");
  expect(hint({ ...item, doi: "10.1234/X", arxiv: "2103.12345v1", title: "Quantum studies" }, other)).toBeUndefined();
  expect(local).toEqual(saved);
});
it("only joins indexed full-text hits by exact digest", () => {
  const file = { key: "FILE0001", name: "a.pdf", docId: id, error: null };
  for (const query of ["Quantum", "DOE", "physics", "10.1234/x.y", "arXiv:2103.12345V2"]) {
    expect(matchesItem(item, query, [], new Set())).toBe(true);
  }
  expect(matchesItem(item, "rare body", [file], new Set([id]))).toBe(true);
  expect(matchesItem(item, "rare body", [file], new Set([other]))).toBe(false);
});
it("does not echo untrusted diagnostics", () => {
  expect(zoteroError("file:///secret/report.pdf")).not.toContain("secret");
  expect(zoteroError("DISABLED")).toContain("高级");
});
