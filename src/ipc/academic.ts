import { invoke } from "@tauri-apps/api/core";
import type { DocId, Envelope, PageIndex, Rect } from "../../contracts/bindings";
import type { Document } from "./pdf";
import { pageIndex } from "./region";

export type AcademicEntityKind = "figure" | "table" | "equation" | "algorithm";

export interface AcademicSection {
  id: string;
  title: string;
  level: number;
  startPage: PageIndex;
  endPage: PageIndex;
  estimatedTokens: number;
  bbox: Rect;
  source: string;
}

export interface AcademicReference {
  id: string;
  label: string;
  text: string;
  pageIndex: PageIndex;
  bbox: Rect;
  authors: string[];
  year?: number;
  mentions: string[];
  confidence: number;
}

export interface AcademicCitationMention {
  id: string;
  pageIndex: PageIndex;
  text: string;
  bbox: Rect;
  referenceIds: string[];
  confidence: number;
  confirmed: boolean;
  method: string;
}

export interface AcademicEntity {
  id: string;
  kind: AcademicEntityKind;
  label: string;
  number: string;
  caption: string;
  pageIndex: PageIndex;
  bbox: Rect;
  captionBBox: Rect;
  mentions: string[];
  confidence: number;
}

export interface AcademicOutline {
  docId: DocId;
  pageCount: number;
  pages: Array<{ pageIndex: PageIndex; displayPage: number }>;
  parserVersion: string;
  geometryVersion: "visual-normalized-v1";
  sections: AcademicSection[];
  entities: AcademicEntity[];
  references: AcademicReference[];
  mentions: AcademicCitationMention[];
}

function key(epoch: number): Envelope {
  return { v: 1, requestId: crypto.randomUUID(), streamId: crypto.randomUUID(), epoch, seq: 0 };
}

function protocol(condition: unknown): asserts condition {
  if (!condition) throw new Error("PROTOCOL_ERROR");
}

function validRect(value: unknown): value is Rect {
  return Array.isArray(value) && value.length === 4 && value.every(item => typeof item === "number" && Number.isFinite(item)) &&
    value[0] < value[2] && value[1] < value[3] && value.every(item => item >= 0 && item <= 1);
}

function parseReference(value: unknown, pageCount: number): AcademicReference {
  protocol(value && typeof value === "object" && !Array.isArray(value));
  const item = value as Record<string, unknown>;
  protocol(typeof item.id === "string" && typeof item.label === "string" && typeof item.text === "string" &&
    Number.isInteger(item.pageIndex) && (item.pageIndex as number) >= 0 && (item.pageIndex as number) < pageCount &&
    validRect(item.bbox) && Array.isArray(item.authors) && item.authors.every(author => typeof author === "string") &&
    Array.isArray(item.mentions) && item.mentions.every(mention => typeof mention === "string") &&
    (item.year === undefined || item.year === null || (Number.isInteger(item.year) && (item.year as number) >= 0 && (item.year as number) <= 9999)) &&
    typeof item.confidence === "number" && Number.isFinite(item.confidence));
  return item as unknown as AcademicReference;
}

function parseMention(value: unknown, pageCount: number): AcademicCitationMention {
  protocol(value && typeof value === "object" && !Array.isArray(value));
  const item = value as Record<string, unknown>;
  protocol(typeof item.id === "string" && typeof item.text === "string" && Number.isInteger(item.pageIndex) &&
    (item.pageIndex as number) >= 0 && (item.pageIndex as number) < pageCount && validRect(item.bbox) &&
    Array.isArray(item.referenceIds) && item.referenceIds.every(id => typeof id === "string") &&
    typeof item.confidence === "number" && Number.isFinite(item.confidence) && typeof item.confirmed === "boolean" &&
    typeof item.method === "string");
  return item as unknown as AcademicCitationMention;
}

function parseEntity(value: unknown, pageCount: number): AcademicEntity {
  protocol(value && typeof value === "object" && !Array.isArray(value));
  const item = value as Record<string, unknown>;
  // Rust's serde camelCase maps caption_bbox to captionBbox. Keep the
  // existing reader contract and reject ambiguous double declarations.
  protocol(item.captionBbox === undefined || item.captionBBox === undefined);
  const captionBBox = item.captionBbox === undefined ? item.captionBBox : item.captionBbox;
  protocol(typeof item.id === "string" && typeof item.label === "string" && typeof item.number === "string" &&
    typeof item.caption === "string" && ["figure", "table", "equation", "algorithm"].includes(item.kind as string) &&
    Number.isInteger(item.pageIndex) && (item.pageIndex as number) >= 0 && (item.pageIndex as number) < pageCount &&
    validRect(item.bbox) && validRect(captionBBox) && Array.isArray(item.mentions) && item.mentions.every(mention => typeof mention === "string") &&
    typeof item.confidence === "number" && Number.isFinite(item.confidence));
  return { ...item, captionBBox } as unknown as AcademicEntity;
}

export async function getDocumentOutline(doc: Pick<Document, "epoch" | "docHandle" | "pageCount" | "docId">, includeEntities = true): Promise<AcademicOutline> {
  const raw = await invoke<unknown>("get_document_outline", {
    key: key(doc.epoch),
    docHandle: doc.docHandle,
    includeEntities,
  });
  protocol(raw && typeof raw === "object" && !Array.isArray(raw));
  const value = raw as Record<string, unknown>;
  protocol(value.docId === doc.docId && value.pageCount === doc.pageCount && value.parserVersion === "academic-structure-v2" &&
    value.geometryVersion === "visual-normalized-v1" && Array.isArray(value.pages) && Array.isArray(value.sections) && Array.isArray(value.entities));
  const pages = value.pages.map(item => {
    protocol(item && typeof item === "object" && Number.isInteger((item as Record<string, unknown>).pageIndex) && Number.isInteger((item as Record<string, unknown>).displayPage));
    const page = (item as Record<string, unknown>).pageIndex as number;
    return { pageIndex: pageIndex(page, doc.pageCount), displayPage: (item as Record<string, unknown>).displayPage as number };
  });
  protocol(pages.length === doc.pageCount);
  const sections = value.sections as AcademicSection[];
  sections.forEach(section => protocol(section && typeof section.id === "string" && typeof section.title === "string" && validRect(section.bbox)));
  const entities = (value.entities as unknown[]).map(item => parseEntity(item, doc.pageCount));
  protocol(Array.isArray(value.references) && Array.isArray(value.mentions));
  const references = (value.references as unknown[]).map(item => parseReference(item, doc.pageCount));
  const mentions = (value.mentions as unknown[]).map(item => parseMention(item, doc.pageCount));
  return { docId: doc.docId, pageCount: doc.pageCount, pages, parserVersion: value.parserVersion as string,
    geometryVersion: value.geometryVersion as "visual-normalized-v1", sections, entities, references, mentions };
}

export async function getEntity(doc: Pick<Document, "epoch" | "docHandle" | "docId" | "pageCount">, entityId: string): Promise<AcademicEntity> {
  if (!/^[A-Za-z0-9_-]{1,128}$/.test(entityId)) throw new Error("PROTOCOL_ERROR");
  const raw = await invoke<unknown>("get_entity", { key: key(doc.epoch), docHandle: doc.docHandle, entityId });
  protocol(raw && typeof raw === "object" && !Array.isArray(raw));
  const value = raw as Record<string, unknown>;
  protocol(value.docId === doc.docId);
  return parseEntity(value.entity, doc.pageCount);
}
