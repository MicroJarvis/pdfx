import { invoke } from "@tauri-apps/api/core";
import type { DocId } from "../../contracts/bindings";

export interface PaperRecord {
  docId: DocId;
  fileName: string;
  title: string;
  hasCustomTitle: boolean;
  pageIndex: number;
  pageCount: number;
  firstOpened: number;
  lastOpened: number;
  pathExists: boolean;
}

export async function listPapers(): Promise<PaperRecord[]> {
  return invoke<PaperRecord[]>("paper_library_list");
}

export async function setPaperTitle(docId: DocId, title: string): Promise<void> {
  await invoke("paper_library_set_title", { docId, title });
}

export async function updatePaperProgress(docId: DocId, pageIndex: number): Promise<void> {
  await invoke("paper_library_update_progress", { docId, pageIndex });
}

export async function removePaper(docId: DocId): Promise<void> {
  await invoke("paper_library_remove", { docId });
}

export function filterPapers(records: PaperRecord[], query: string): PaperRecord[] {
  const needle = query.trim().toLocaleLowerCase();
  if (!needle) return records;
  return records.filter(record =>
    record.title.toLocaleLowerCase().includes(needle) ||
    record.fileName.toLocaleLowerCase().includes(needle));
}

export function paperProgress(record: Pick<PaperRecord, "pageIndex" | "pageCount">): string {
  return `第 ${Math.min(record.pageIndex + 1, record.pageCount)} / ${record.pageCount} 页`;
}
