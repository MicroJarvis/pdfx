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
  identifiers?: string[];
  author?: string;
  venue?: string;
  publishedYear?: number | null;
  tags?: string[];
  matchSummary?: string | null;
  matchSource?: string | null;
}

export interface WatchedDirectory { id: number; name: string }
export interface LibraryChange { added: string[]; changed: string[]; removed: string[] }

export async function listPapers(): Promise<PaperRecord[]> {
  return invoke<PaperRecord[]>("paper_library_list");
}

export async function libraryArchiveRoot(): Promise<string> {
  return invoke<string>("paper_library_archive_root");
}

export async function openLibraryArchive(): Promise<void> {
  await invoke("paper_library_open_archive");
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

export async function listWatchedDirectories(): Promise<WatchedDirectory[]> {
  return invoke<WatchedDirectory[]>("paper_library_directories");
}

export async function searchPapers(query: string): Promise<PaperRecord[]> {
  return invoke<PaperRecord[]>("paper_library_search", { query });
}

export async function pickWatchedDirectory(): Promise<PaperRecord[]> {
  return invoke<PaperRecord[]>("paper_library_pick_directory");
}

export async function removeWatchedDirectory(id: number): Promise<PaperRecord[]> {
  return invoke<PaperRecord[]>("paper_library_remove_directory", { id });
}

export async function setPaperTags(docId: DocId, tags: string[]): Promise<void> {
  await invoke("paper_library_set_tags", { docId, tags });
}

export async function setPaperAuthor(docId: DocId, author: string): Promise<void> {
  await invoke("paper_library_set_author", { docId, author });
}

export async function saveReadingState(docId: DocId, state: unknown): Promise<void> {
  await invoke("paper_library_save_state", { docId, state });
}

export async function loadReadingState<T>(docId: DocId): Promise<T | null> {
  return invoke<T | null>("paper_library_load_state", { docId });
}

export function filterPapers(records: PaperRecord[], query: string): PaperRecord[] {
  const needle = query.trim().toLocaleLowerCase();
  if (!needle) return records;
  return records.filter(record =>
    record.title.toLocaleLowerCase().includes(needle) ||
    record.fileName.toLocaleLowerCase().includes(needle) ||
    (record.author ?? "").toLocaleLowerCase().includes(needle) ||
    (record.venue ?? "").toLocaleLowerCase().includes(needle) ||
    String(record.publishedYear ?? "").includes(needle) ||
    record.identifiers?.some(id => id.toLowerCase().includes(needle)) ||
    (record.tags ?? []).some(tag => tag.toLocaleLowerCase().includes(needle)) ||
    (record.matchSummary ?? "").toLocaleLowerCase().includes(needle));
}

export function paperProgress(record: Pick<PaperRecord, "pageIndex" | "pageCount">): string {
  return `第 ${Math.min(record.pageIndex + 1, record.pageCount)} / ${record.pageCount} 页`;
}

export type MetadataEdit = Partial<{
  title: string;
  author: string;
  venue: string;
  publishedYear: string;
  tags: string[];
}>;

export async function editMetadata(docId: DocId, edit: MetadataEdit): Promise<void> {
  if (edit.publishedYear && !/^(19|20)[0-9]{2}$/.test(edit.publishedYear)) throw new Error("年份应为 1900 至 2099");
  await invoke("paper_library_edit_metadata", { docId, edit });
}

// Legacy custom bylines remain editable verbatim. Only shorten the table cell.
export function displayAuthor(value?: string) {
  const first = value?.split(/;|；|\s+and\s+|&|\n/i)[0]?.trim() ?? "";
  const [left = "", right] = first.split(/[,，]/).map(part => part.trim());
  if (right && /^(?:(?:van|von|der|de|den|la|del|da|di|du) )*\S+$/i.test(left) &&
      !/[㐀-鿿]/.test(left) && !/^\d/.test(right)) return right + " " + left;
  return left || "—";
}
