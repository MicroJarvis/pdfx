import { invoke } from "@tauri-apps/api/core";
import type { DocId, PageIndex, Quad, Rect } from "../../../contracts/bindings";
import type { AgentStoredMessage } from "../../ipc/agent";
import { groundingTextParts, isValidEvidenceId, type GroundedCitation } from "../../ipc/grounding";
import type { Document } from "../../ipc/pdf";
import { geometryVersion, pageIndex, parseRegion } from "../../ipc/region";
import type { EvidencePill } from "../../ipc/selection";
import { project, type Bounds, type Layout } from "../layout";

export const palette = {
  yellow: ["黄", "#f4be22"], mint: ["绿", "#37bd86"], blue: ["蓝", "#479bf5"], pink: ["粉", "#ee77a2"],
} as const;
export type Color = keyof typeof palette;
export const kinds = { highlight: "高亮", region: "区域", note: "笔记", answer: "Agent 回答" };

interface Citation {
  docId: DocId;
  anchorId: string;
  evidenceId: string;
  epoch: number;
  parserVersion: string;
  textFingerprint: string;
  startByte: number;
  endByte: number;
  tier?: number;
  quote?: string;
}

export interface Anchor {
  pageIndex: PageIndex;
  bbox: Rect;
  quads: Quad[];
  citation?: Citation;
}

export interface Annotation {
  id: string;
  kind: keyof typeof kinds;
  color: Color;
  anchors: Anchor[];
  excerpt: string;
  body: string;
}

export interface AnnotationView {
  docId: DocId;
  selected?: string | undefined;
  draft?: Annotation | undefined;
  page?: number | undefined;
  color?: Color | undefined;
}

interface Snapshot {
  docId: DocId;
  revision: number;
  annotations: Annotation[];
}

interface Reply {
  data: Snapshot;
  recovered: boolean;
  backupFailed: boolean;
}

function validCitation(c: Citation, doc: Document) {
  return c.docId === doc.docId && isValidEvidenceId(c.anchorId) && isValidEvidenceId(c.evidenceId) &&
    Number.isInteger(c.epoch) && c.epoch > 0 && c.epoch <= 0xffff_ffff &&
    c.parserVersion === "grounding-v1" && /^(?:[\da-f]{16}|[\da-f]{64})$/i.test(c.textFingerprint) &&
    Number.isInteger(c.startByte) && Number.isInteger(c.endByte) && c.startByte >= 0 && c.startByte < c.endByte &&
    (c.tier === undefined || [1, 2, 3, 4].includes(c.tier)) &&
    (c.quote === undefined || typeof c.quote === "string");
}

function validate(anchor: Anchor, doc: Document) {
  parseRegion({ pageIndex: anchor.pageIndex, geometryVersion, bbox: anchor.bbox }, doc.pageCount);
  if (!Array.isArray(anchor.quads) || !anchor.quads.every(q => Array.isArray(q) && q.length === 4 &&
    q.every(p => Array.isArray(p) && p.length === 2 && p.every(n => Number.isFinite(n) && n >= 0 && n <= 1))) ||
    (anchor.citation !== undefined && !validCitation(anchor.citation, doc))) throw new Error("BAD_INPUT");
}

export async function annotations(doc: Document, update?: Snapshot) {
  const reply = await invoke<Reply>("annotations", { docHandle: doc.docHandle, epoch: doc.epoch, update: update ?? null });
  const { data } = reply;
  if (data.docId !== doc.docId || !Number.isInteger(data.revision) || data.revision < 0 ||
    (update && data.revision !== update.revision + 1) || !Array.isArray(data.annotations)) throw new Error("PROTOCOL_ERROR");
  const seen = new Set<string>();
  for (const note of data.annotations) {
    if (!isValidEvidenceId(note.id) || seen.has(note.id) || !Object.hasOwn(palette, note.color) ||
      !Object.hasOwn(kinds, note.kind) || typeof note.body !== "string" || typeof note.excerpt !== "string" ||
      !Array.isArray(note.anchors) || !note.anchors.length) throw new Error("PROTOCOL_ERROR");
    seen.add(note.id);
    note.anchors.forEach(anchor => validate(anchor, doc));
  }
  return reply;
}

export function pageNote(doc: Document, page: number): Annotation {
  return { id: crypto.randomUUID(), kind: "note", body: "", color: "yellow", excerpt: "",
    anchors: [{ pageIndex: pageIndex(page, doc.pageCount), bbox: [0, 0, 1, 1], quads: [] }] };
}

export function selectionNote(pill: EvidencePill): Annotation {
  return { id: crypto.randomUUID(), kind: pill.image ? "region" : "highlight", body: "",
    excerpt: pill.text ?? "", color: "yellow",
    anchors: [{ pageIndex: pill.pageIndex, bbox: pill.bbox, quads: pill.quads ?? [] }] };
}

// Only copy allowlisted fields from a verified marker. A stored snapshot
// outlives the originating epoch but cannot authorize a new Agent request.
function snapshot(doc: Document, citation: GroundedCitation): Anchor | undefined {
  const s = citation.snapshot;
  if (citation.state !== "valid" || !s || s.docId !== doc.docId || s.geometryVersion !== geometryVersion ||
    !Array.isArray(s.bbox) || s.quote !== citation.quote) return;
  const anchor: Anchor = {
    pageIndex: s.pageIndex, bbox: [...s.bbox], quads: [],
    citation: {
      docId: doc.docId, anchorId: s.anchorId, evidenceId: citation.evidenceId, epoch: s.epoch,
      parserVersion: s.parserVersion, textFingerprint: s.textFingerprint,
      startByte: citation.startByte, endByte: citation.endByte,
      ...(citation.tier === undefined ? {} : { tier: citation.tier }),
      ...(s.quote === undefined ? {} : { quote: s.quote }),
    },
  };
  try { validate(anchor, doc); return anchor; } catch { return; }
}

export function answerNote(doc: Document, page: number, message: AgentStoredMessage): Annotation {
  const anchors: Anchor[] = [];
  let index = 0;
  const body = groundingTextParts(message.text, []).map(part => {
    if (part.kind === "text") return part.text;
    const expected = part.citation;
    const actual = message.citations?.[index++];
    if (!actual || actual.evidenceId !== expected.evidenceId || actual.quote !== expected.quote ||
      actual.startByte !== expected.startByte || actual.endByte !== expected.endByte) return "[未核实]";
    const target = snapshot(doc, actual);
    if (!target) return "[未核实]";
    anchors.push(target);
    return `[P${target.pageIndex + 1}]`;
  }).join("");
  const fallback = pageNote(doc, page);
  return { ...fallback, kind: "answer", body, color: "blue", anchors: anchors.length ? anchors : fallback.anchors };
}

export function annotationPosition(pages: Layout, box: Bounds, { pageIndex, bbox }: Anchor) {
  // PDFium reports the already-rotated visual page. Project its center once.
  return project(pages, box, { index: pageIndex, x: (bbox[0] + bbox[2] - 1) / 2, y: (bbox[1] + bbox[3]) / 2 });
}
