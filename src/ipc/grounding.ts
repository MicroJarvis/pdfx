import { invoke } from "@tauri-apps/api/core";
import type { Envelope, GeometryVersion, PageIndex, Rect } from "../../contracts/bindings";
import { geometryVersion, pageIndex } from "./region";

export type GroundingState = "valid" | "unverified" | "ambiguous" | "missing" | "stale";

export interface GroundingSnapshot {
  anchorId: string;
  docId: string;
  epoch: number;
  pageIndex: PageIndex;
  geometryVersion: GeometryVersion;
  bbox: Rect;
  parserVersion: string;
  textFingerprint: string;
  quote?: string;
}

export interface GroundedCitation {
  evidenceId: string;
  quote: string | undefined;
  startByte: number;
  endByte: number;
  state: GroundingState;
  reason?: string;
  tier?: number;
  snapshot?: GroundingSnapshot;
}

export interface GroundingEvidence {
  evidenceId: string;
  anchorId: string;
  docId: string;
  epoch: number;
  pageIndex: PageIndex;
  geometryVersion: GeometryVersion;
  bbox: Rect;
  text: string;
  neighbors?: string[];
}

export interface GroundingResolution {
  state: GroundingState;
  reason?: string;
  snapshot?: GroundingSnapshot;
}

export interface GroundingParse {
  renderedText: string;
  citations: GroundedCitation[];
}

interface Marker {
  ids: string[];
  quote?: string;
  startOffset: number;
  endOffset: number;
  startByte: number;
  endByte: number;
}

const MAX_MARKER_SCALARS = 120;
const MAX_IDS = 8;
const MAX_EVIDENCE_ID_LENGTH = 64;

export function isValidEvidenceId(id: string) {
  return id.length > 0 && id.length <= MAX_EVIDENCE_ID_LENGTH &&
    /^[A-Za-z0-9_-]+$/.test(id) &&
    /^[A-Za-z0-9]/.test(id) && /[A-Za-z0-9]$/.test(id);
}

export class CitationStreamParser {
  private text = "";

  push(chunk: string) {
    this.text += chunk;
    if (this.text.length > 2 * 1024 * 1024) this.text = this.text.slice(-2 * 1024 * 1024);
  }

  finish(evidence: ReadonlyMap<string, GroundingEvidence> | Record<string, GroundingEvidence>, docId: string, epoch: number) {
    return parseGroundingCitations(this.text, evidence, docId, epoch);
  }
}

export function parseGroundingCitations(
  text: string,
  evidence: ReadonlyMap<string, GroundingEvidence> | Record<string, GroundingEvidence>,
  docId: string,
  epoch: number,
): GroundingParse {
  const records = evidence instanceof Map ? evidence : new Map(Object.entries(evidence));
  const citations: GroundedCitation[] = [];
  for (const marker of scanMarkers(text)) {
    for (const evidenceId of marker.ids) {
      citations.push(resolveCitation(marker, evidenceId, records, docId, epoch));
    }
  }
  return { renderedText: text, citations };
}

export function groundingTextParts(text: string, citations: readonly GroundedCitation[]) {
  const markers = scanMarkers(text);
  const parts: Array<{ kind: "text"; text: string } | { kind: "citation"; citation: GroundedCitation; label: string }> = [];
  let cursor = 0;
  let citationIndex = 0;
  for (const marker of markers) {
    if (marker.startOffset > cursor) {
      parts.push({ kind: "text", text: text.slice(cursor, marker.startOffset) });
    }
    for (const id of marker.ids) {
      const supplied = citations[citationIndex++];
      const citation: GroundedCitation = supplied?.evidenceId === id &&
        (supplied.state !== "valid" || supplied.snapshot) ? supplied : {
          evidenceId: id, quote: marker.quote, startByte: marker.startByte, endByte: marker.endByte, state: "unverified",
        };
      parts.push({
        kind: "citation",
        citation,
        label: citation.state === "valid" && citation.snapshot ? `P${citation.snapshot.pageIndex + 1}` : "未核实",
      });
    }
    cursor = marker.endOffset;
  }
  if (cursor < text.length) parts.push({ kind: "text", text: text.slice(cursor) });
  if (!parts.length) parts.push({ kind: "text", text });
  return parts;
}

function resolveCitation(
  marker: Marker,
  evidenceId: string,
  records: ReadonlyMap<string, GroundingEvidence>,
  docId: string,
  epoch: number,
): GroundedCitation {
  const base = { evidenceId, quote: marker.quote, startByte: marker.startByte, endByte: marker.endByte };
  const record = records.get(evidenceId);
  if (!record) return { ...base, state: "unverified", reason: "evidence was not disclosed in this turn" };
  if (record.docId !== docId || record.epoch !== epoch) {
    return { ...base, state: "unverified", reason: "evidence belongs to another document or epoch" };
  }
  if (marker.quote === undefined) return accepted(record, base, 3, "block or region evidence");
  if (!marker.quote) return { ...base, state: "unverified", reason: "empty quote" };

  const exact = occurrences(record.text, marker.quote);
  if (exact.length === 1) return accepted(record, base, 1, "exact substring");
  if (exact.length > 1) return { ...base, state: "ambiguous", reason: "quote occurs more than once" };

  const normalizedQuote = normalizeText(marker.quote);
  const normalizedText = normalizeText(record.text);
  const normalized = occurrences(normalizedText, normalizedQuote);
  if (normalized.length === 1) return accepted(record, base, 1, "normalized exact substring");
  if (normalized.length > 1) return { ...base, state: "ambiguous", reason: "normalized quote occurs more than once" };

  const matches = (record.neighbors ?? []).map(neighbor => similarity(normalizedQuote, normalizeText(neighbor)))
    .filter(score => score >= 0.72)
    .sort((left, right) => right - left);
  const top = matches[0] ?? 0;
  const second = matches[1] ?? -1;
  if (matches.length === 1 || (matches.length > 1 && top > second)) {
    return accepted(record, base, 2, "neighboring block fuzzy match");
  }
  return { ...base, state: "unverified", reason: "quote could not be located uniquely" };
}

function accepted(record: GroundingEvidence, base: Omit<GroundedCitation, "state">, tier: number, reason: string): GroundedCitation {
  return {
    ...base,
    state: "valid",
    reason,
    tier,
    snapshot: {
      anchorId: record.anchorId,
      docId: record.docId,
      epoch: record.epoch,
      pageIndex: pageIndex(record.pageIndex, 0xffff_ffff),
      geometryVersion: geometryVersion,
      bbox: record.bbox,
      parserVersion: "grounding-v1",
      textFingerprint: fingerprintText(record.text),
      ...(base.quote === undefined ? {} : { quote: base.quote }),
    },
  };
}

function scanMarkers(text: string): Marker[] {
  const markers: Marker[] = [];
  let cursor = 0;
  let codeDelimiter: number | undefined;
  let tildeFence = 0;
  while (cursor < text.length) {
    if (codeDelimiter === undefined && (cursor === 0 || text[cursor - 1] === "\n")) {
      const lineEnd = text.indexOf("\n", cursor);
      const line = text.slice(cursor, lineEnd < 0 ? text.length : lineEnd);
      const fence = /^ *(~{3,})/.exec(line);
      if (tildeFence || fence) {
        const run = fence?.[1]?.length ?? 0;
        if (!tildeFence) tildeFence = run;
        else if (run >= tildeFence && line.trim().length === run) tildeFence = 0;
        cursor += line.length + 1;
        continue;
      }
    }
    if (text[cursor] === "`") {
      const runStart = cursor;
      while (cursor < text.length && text[cursor] === "`") cursor++;
      const runLength = cursor - runStart;
      if (codeDelimiter === runLength) codeDelimiter = undefined;
      else if (codeDelimiter === undefined) codeDelimiter = runLength;
      continue;
    }
    if (codeDelimiter === undefined && text.startsWith("[[cite:", cursor)) {
      const startOffset = cursor;
      const startByte = utf8ByteLength(text.slice(0, cursor));
      let endByte: number | undefined;
      let scalars = 0;
      for (let offset = cursor; offset < text.length;) {
        const codePoint = text.codePointAt(offset);
        if (codePoint === undefined) break;
        scalars++;
        if (scalars > MAX_MARKER_SCALARS) break;
        if (text.startsWith("]]", offset)) {
          endByte = offset + 2;
          break;
        }
        offset += codePoint > 0xffff ? 2 : 1;
      }
      if (endByte !== undefined) {
        const body = text.slice(startOffset + "[[cite:".length, endByte - 2);
        const parsed = parseMarkerBody(body);
        if (parsed) {
          markers.push({
            ...parsed,
            startOffset,
            endOffset: endByte,
            startByte,
            endByte: utf8ByteLength(text.slice(0, endByte)),
          });
          cursor = endByte;
          continue;
        }
      }
    }
    const codePoint = text.codePointAt(cursor);
    cursor += codePoint !== undefined && codePoint > 0xffff ? 2 : 1;
  }
  return markers;
}

function utf8ByteLength(value: string) {
  return new TextEncoder().encode(value).byteLength;
}

type ParsedMarkerBody = Pick<Marker, "ids" | "quote">;

function parseMarkerBody(raw: string): ParsedMarkerBody | undefined {
  const separator = raw.indexOf("|");
  const idsRaw = separator < 0 ? raw : raw.slice(0, separator);
  const quoteRaw = separator < 0 ? undefined : raw.slice(separator + 1);
  const ids = idsRaw.split(",").map(id => id.trim());
  if (!ids.length || ids.length > MAX_IDS || ids.some(id => !validId(id))) return undefined;
  if (quoteRaw === undefined) return { ids };
  try {
    const quote = JSON.parse(quoteRaw);
    return typeof quote === "string" ? { ids, quote } : undefined;
  } catch {
    return undefined;
  }
}

function validId(id: string) {
  return isValidEvidenceId(id);
}

function occurrences(haystack: string, needle: string) {
  if (!needle) return [] as number[];
  const result: number[] = [];
  let start = 0;
  while (start < haystack.length) {
    const index = haystack.indexOf(needle, start);
    if (index < 0) break;
    result.push(index);
    start = index + Math.max(1, needle.length);
  }
  return result;
}

function normalizeText(value: string) {
  return value.replace(/\u00ad/g, "").replace(/-\s+/g, "")
    .replace(/[‐–—]/g, "-").replace(/\s+/g, " ").trim().toLocaleLowerCase();
}

function similarity(left: string, right: string) {
  if (!left || !right) return 0;
  const leftTokens = new Set(left.split(/\s+/));
  const rightTokens = new Set(right.split(/\s+/));
  let intersection = 0;
  for (const token of leftTokens) if (rightTokens.has(token)) intersection++;
  const union = new Set([...leftTokens, ...rightTokens]).size;
  const jaccard = union ? intersection / union : 0;
  const distance = levenshtein(left, right);
  const longest = Math.max([...left].length, [...right].length);
  return (jaccard + (longest ? 1 - distance / longest : 1)) / 2;
}

function levenshtein(left: string, right: string) {
  const chars = [...right];
  let previous = Array.from({ length: chars.length + 1 }, (_, index) => index);
  for (const [row, leftChar] of [...left].entries()) {
    const current = [row + 1];
    for (const [column, rightChar] of chars.entries()) {
      current.push(leftChar === rightChar ? previous[column]! : 1 + Math.min(previous[column]!, previous[column + 1]!, current[column]!));
    }
    previous = current;
  }
  return previous[chars.length]!;
}

function fingerprintText(value: string) {
  let first = 2166136261;
  let second = 0x9e3779b9;
  for (let index = 0; index < value.length; index++) {
    const code = value.charCodeAt(index);
    first = Math.imul(first ^ code, 16777619) >>> 0;
    second = Math.imul(second ^ (code + index), 2246822519) >>> 0;
  }
  return `${first.toString(16).padStart(8, "0")}${second.toString(16).padStart(8, "0")}`;
}

function key(epoch: number): Envelope {
  return { v: 1, requestId: crypto.randomUUID(), streamId: crypto.randomUUID(), epoch, seq: 0 };
}

export async function resolveAnchor(doc: { epoch: number; docHandle: string }, anchorId: string): Promise<GroundingResolution> {
  if (!isValidEvidenceId(anchorId)) throw new Error("PROTOCOL_ERROR");
  return invoke<GroundingResolution>("resolve_anchor", { key: key(doc.epoch), docHandle: doc.docHandle, anchorId });
}

export async function listBacklinks(doc: { epoch: number; docHandle: string; pageCount: number }, page: number): Promise<string[]> {
  if (!Number.isInteger(page) || page < 0 || page >= doc.pageCount) throw new Error("PROTOCOL_ERROR");
  const turns = await invoke<unknown>("list_backlinks", { key: key(doc.epoch), docHandle: doc.docHandle, pageIndex: page });
  if (!Array.isArray(turns) || !turns.every(turn => typeof turn === "string")) throw new Error("PROTOCOL_ERROR");
  return turns;
}
