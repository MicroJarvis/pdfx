import type { DocId } from "../../contracts/bindings";
import type { PaperRecord } from "./library";

export interface ZoteroItem {
  key: string;
  title: string;
  authors: string[];
  firstAuthor?: string | null;
  venue?: string;
  year: string;
  doi: string;
  arxiv: string;
  tags: string[];
  collections: string[];
}
export interface Catalog {
  collections: { key: string; name: string }[];
  items: ZoteroItem[];
  authorized: boolean;
}
export interface Attachment {
  key: string;
  name: string;
  docId: DocId | null;
  error: string | null;
}

export function doi(value: string) {
  const id = value.trim().toLowerCase().replace(/^doi:\s*/, "").replace(/^https?:\/\/(?:dx\.)?doi\.org\//, "");
  return /^10\.\d{4,9}\/\S+$/.test(id) ? id : "";
}
export function arxiv(value: string) {
  const id = value.trim().toLowerCase().replace(/^arxiv:\s*/, "")
    .replace(/^https?:\/\/(?:www\.)?arxiv\.org\/(?:abs|pdf)\//, "").replace(/[?#].*$/, "").replace(/\.pdf$/, "");
  return /^(?:\d{4}\.\d{4,5}|[a-z.-]+\/\d{7})(?:v[1-9]\d*)?$/.test(id) ? id : "";
}
function title(value: string) {
  return value.normalize("NFKC").toLowerCase().replace(/[\p{P}\s]+/gu, " ").trim();
}

// Keep the lookup linear in catalog size. A candidate never supplies an open ID.
export function candidateIndex(records: PaperRecord[]) {
  const keys = new Map<string, PaperRecord[]>();
  function add(kind: string, value: string, paper: PaperRecord) {
    if (!value) return;
    const key = kind + value;
    const entries = keys.get(key) ?? [];
    if (entries.at(-1) !== paper) entries.push(paper);
    keys.set(key, entries);
  }
  for (const paper of records) {
    add("标题", title(paper.title), paper);
    for (const field of [paper.title, paper.fileName.replace(/\.pdf$/i, ""), ...paper.tags ?? [], ...paper.identifiers ?? []]) {
      add("DOI", doi(field), paper);
      add("arXiv", arxiv(field), paper);
    }
  }
  return (item: ZoteroItem, id?: DocId | null) => {
    const hints = [["DOI", doi(item.doi)], ["arXiv", arxiv(item.arxiv)], ["标题", title(item.title)]] as const;
    for (const [reason, value] of hints) {
      const match = keys.get(reason + value)?.find(paper => paper.docId !== id);
      if (match) return { reason, match };
    }
  };
}
export function matchesItem(item: ZoteroItem, query: string, files: Attachment[], hits: Set<DocId>) {
  const needle = query.trim().toLowerCase();
  return !needle || [item.title, ...item.authors, item.firstAuthor ?? "", item.venue ?? "", item.year, ...item.tags, item.doi, item.arxiv]
    .some(field => field.toLowerCase().includes(needle)) ||
    (!!doi(needle) && doi(needle) === doi(item.doi)) || (!!arxiv(needle) && arxiv(needle) === arxiv(item.arxiv)) ||
    files.some(file => file.name.toLowerCase().includes(needle) || (!!file.docId && hits.has(file.docId)));
}
const errors: Record<string, string> = {
  OFFLINE: "无法连接，请启动 Zotero 7 并检查本机通信后刷新。",
  DISABLED: "请在 Zotero 设置 → 高级中打开「允许本机其他应用与 Zotero 通信」，再刷新。",
  TIMEOUT: "连接超时，请检查 Zotero 是否响应后重试。",
  PROTOCOL: "未收到本地 API v3 数据，请检查 Zotero 版本。",
  REDIRECT: "已拒绝重定向，请手选本地 PDF。",
  UNSAFE: "链接或文件不在授权范围内，请核对 storage 目录或手选 PDF。",
  REQUEST: "本地 API 拒绝了读取，请检查版本和通信设置后刷新。",
  SERVER: "Zotero 服务异常，请重启 Zotero 后刷新。",
  CHANGED: "资料库已变化，请刷新后重新核对附件。",
  STORAGE: "请选择 Zotero 数据目录中的 storage 文件夹。",
  MISSING: "未找到本地 PDF，请在 Zotero 下载附件后刷新，或手选 PDF。",
  INVALID_PDF: "文件缺少 PDF 文件头，请重新下载。",
  SIZE: "附件超过 256 MiB，请选择其他 PDF。",
  LIMIT: "响应或附件数量超过上限，请手选本地 PDF。",
  BUSY: "正在读取 Zotero，请稍后重试。",
  CANCELLED: "",
};
export function zoteroError(error: unknown) {
  return typeof error === "string" && Object.hasOwn(errors, error) ? errors[error] : "读取失败，请刷新或手选本地 PDF。";
}
