import { answerBody } from "../evidenceText";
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
  manual?: true;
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

export interface AnswerSource {
  messageId: string;
  citations: GroundedCitation[];
}

export interface Submission {
  tabId: string;
  requestId: string;
  source?: AnswerSource | undefined;
}

interface Reply {
  submission?: Omit<Submission, "source">;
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

function convex(q: Quad, [l,t,r,b]: Rect) {
  if (!Array.isArray(q) || q.length !== 4 || !q.every(p => Array.isArray(p) && p.length === 2 &&
    p.every(Number.isFinite) && p[0] >= l && p[0] <= r && p[1] >= t && p[1] <= b)) return false;
  const turns = q.map((a, i) => {
    const b = q[(i+1)%4]!, c = q[(i+2)%4]!;
    return (b[0]-a[0])*(c[1]-a[1]) - (b[1]-a[1])*(c[0]-a[0]);
  });
  return turns.every(t => t > 0) || turns.every(t => t < 0);
}

function validate(anchor: Anchor, doc: Document) {
  parseRegion({ pageIndex: anchor.pageIndex, geometryVersion, bbox: anchor.bbox }, doc.pageCount);
  if (!Array.isArray(anchor.quads) || !anchor.quads.every(q => convex(q, anchor.bbox)) ||
    (anchor.citation !== undefined && !validCitation(anchor.citation, doc))) throw new Error("BAD_INPUT");
}

function checkSnapshot(doc: Document, data: Snapshot): Snapshot {
  if (data.docId !== doc.docId || !Number.isInteger(data.revision) || data.revision < 0 ||
    !Array.isArray(data.annotations)) throw new Error("PROTOCOL_ERROR");
  const seen = new Set<string>();
  const annotations = data.annotations.map(note => {
    if (!isValidEvidenceId(note.id) || seen.has(note.id) || !Object.hasOwn(palette, note.color) ||
      !Object.hasOwn(kinds, note.kind) || typeof note.body !== "string" || typeof note.excerpt !== "string" ||
      !Array.isArray(note.anchors) || !note.anchors.length) throw new Error("PROTOCOL_ERROR");
    seen.add(note.id);
    const answer = note.kind === "answer";
    if (note.manual !== undefined && (!answer || note.manual !== true || note.anchors.length !== 1 ||
      note.anchors[0]!.bbox.join() !== "0,0,1,1")) throw new Error("PROTOCOL_ERROR");
    for (const anchor of note.anchors) {
      validate(anchor, doc);
      if (Boolean(anchor.citation) !== (answer && !note.manual) ||
        (note.kind !== "highlight" && anchor.quads.length)) throw new Error("PROTOCOL_ERROR");
    }
    return answer ? { ...note, body: answerBody(note.body) } : note;
  });
  return { ...data, annotations };
}

export async function annotations(doc: Document, update?: Snapshot, submission?: Submission) {
  const checked = update ? checkSnapshot(doc, update) : null;
  if (Boolean(update) !== Boolean(submission)) throw new Error("BAD_INPUT");
  const reply = await invoke<Reply>("annotations", {
    docHandle: doc.docHandle, epoch: doc.epoch, update: checked, submission: submission ?? null,
  });
  if (submission && (reply.submission?.tabId !== submission.tabId ||
    reply.submission.requestId !== submission.requestId || reply.data.revision !== update!.revision + 1)) {
    throw new Error("PROTOCOL_ERROR");
  }
  return { ...reply, data: checkSnapshot(doc, reply.data) };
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
  if (citation.state !== "valid" || !s || s.epoch !== doc.epoch || s.docId !== doc.docId || s.geometryVersion !== geometryVersion ||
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

export async function answerNote(doc: Document, page: number, message: AgentStoredMessage) {
  const source = { messageId: message.id, citations: structuredClone(message.citations ?? []) };
  const text = message.text;
  const verified = source.citations.length ? await invoke<boolean[]>("verify_annotation_citations", {
    docHandle: doc.docHandle, epoch: doc.epoch, source,
  }).catch(() => []) : [];
  const anchors: Anchor[] = [];
  let index = 0;
  const body = groundingTextParts(text, []).map(part => {
    if (part.kind === "text") return part.text;
    const expected = part.citation;
    const actual = source.citations[index++];
    if (!Array.isArray(verified) || verified[index-1] !== true) return "[未核实]";
    if (!actual || actual.evidenceId !== expected.evidenceId || actual.quote !== expected.quote ||
      actual.startByte !== expected.startByte || actual.endByte !== expected.endByte) return "[未核实]";
    const target = snapshot(doc, actual);
    if (!target) return "[未核实]";
    anchors.push(target);
    return `[P${target.pageIndex + 1}]`;
  }).join("");
  const note: Annotation = { ...pageNote(doc, page), kind: "answer", body: answerBody(body), color: "blue" };
  if (anchors.length) return { note: { ...note, anchors }, source };
  // This is an unsaved proposal. Only the explicit page confirmation saves it.
  return { note: { ...note, manual: true as const }, source: undefined };
}

export function annotationPosition(pages: Layout, box: Bounds, { pageIndex, bbox }: Anchor) {
  // PDFium reports the already-rotated visual page. Project its center once.
  return project(pages, box, { index: pageIndex, x: (bbox[0] + bbox[2] - 1) / 2, y: (bbox[1] + bbox[3]) / 2 });
}
