import { useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { DocId } from "../../contracts/bindings";
import { displayAuthor, paperProgress, type PaperRecord } from "../ipc/library";
import { candidateIndex, matchesItem, zoteroError, type Attachment, type Catalog } from "../ipc/zotero";

export function useZotero() {
  const [catalog, setCatalog] = useState<Catalog>();
  const [files, setFiles] = useState<Record<string, Attachment[]>>({});
  const [filter, select] = useState("");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  async function run(task: () => Promise<void>) {
    if (loading) return;
    setLoading(true);
    setError("");
    try { await task(); }
    catch (e) {
      if (e === "CHANGED") { setCatalog(undefined); setFiles({}); select(""); }
      setError(zoteroError(e) ?? "");
    } finally { setLoading(false); }
  }
  const refresh = () => run(async () => {
    const next = await invoke<Catalog>("zotero_refresh");
    if (filter && filter !== "zotero" && !next.collections.some(c => c.key === filter)) select("");
    setCatalog(next);
    setFiles({});
  });
  async function grant() {
    await invoke("zotero_storage");
    setCatalog(old => old && { ...old, authorized: true });
    setFiles({});
  }
  const inspect = (key: string) => run(async () => {
    if (!catalog?.authorized) await grant();
    const result = await invoke<Attachment[]>("zotero_files", { key });
    setFiles(old => ({ ...old, [key]: result }));
  });
  return { catalog, filter, select, files, loading, error, refresh, inspect, grant: () => run(grant) };
}

export type Source = ReturnType<typeof useZotero>;

export function ZoteroControls({ source, busy }: { source: Source; busy: boolean }) {
  const { catalog, filter, select, loading, error } = source;
  return <>
    <button disabled={busy || loading} onClick={source.refresh}>{loading ? "读取中…" : catalog ? "刷新 Zotero" : "连接 Zotero"}</button>
    {catalog && <>
      <select aria-label="筛选集合" value={filter} onChange={event => select(event.target.value)}>
        <option value="">所有来源</option>
        <option value="zotero">仅 Zotero · {catalog.items.length}</option>
        {catalog.collections.map(c => <option key={c.key} value={c.key}>{c.name}</option>)}
      </select>
      <button disabled={busy || loading} onClick={source.grant}>{catalog.authorized ? "更换 storage" : "授权 storage"}</button>
    </>}
    {error && <small role="alert">Zotero · {error}</small>}
  </>;
}

// A confirmed relation is just a shortcut between two digests. Neither
// snapshots nor session data are read through this relation.
function Relation({ id, other, open }: { id: DocId; other: PaperRecord; open: (id: DocId) => void }) {
  const key = "pdfx.related." + [id, other.docId].sort().join(".");
  const [linked, setLinked] = useState(() => {
    try { return localStorage.getItem(key) === "1"; } catch { return false; }
  });
  const [failed, setFailed] = useState(false);
  function toggle() {
    try {
      if (linked) localStorage.removeItem(key);
      else localStorage.setItem(key, "1");
      setLinked(!linked);
      setFailed(false);
    } catch { setFailed(true); }
  }
  return <>
    <button onClick={toggle}>{linked ? "解除关联" : "仅关联题录"}</button>
    {linked && <button onClick={() => open(other.docId)}>打开关联版本</button>}
    {failed && <small role="alert">关联保存失败</small>}
  </>;
}

export function ZoteroRows({ source, records, visible, query, busy, open }: {
  source: Source; records: PaperRecord[]; visible: PaperRecord[]; query: string; busy: boolean;
  open: (id: DocId, key?: string) => void;
}) {
  const { catalog, filter, files, inspect, loading } = source;
  const candidate = useMemo(() => candidateIndex(records), [records]);
  if (!catalog) return null;
  const hits = new Map(visible.map(p => [p.docId, p]));
  const known = new Map(records.map(p => [p.docId, p]));
  const ids = new Set(hits.keys());
  const items = catalog.items.filter(item =>
    (!filter || filter === "zotero" || item.collections.includes(filter)) && matchesItem(item, query, files[item.key] ?? [], ids));
  return <>
    {!items.length && filter && <tr><td colSpan={6}>此集合没有匹配的文献</td></tr>}
    {items.map(item => {
      const hint = !files[item.key] && candidate(item);
      return <tr className="zotero-item" key={item.key}>
        <td>
          <button className="paper-library-open" disabled={loading || busy} onClick={() => inspect(item.key)}>{item.title}</button>
          <small>Zotero</small>
          <small>{item.tags.map(tag => "#" + tag).join(" ")}</small>
          <small>{[item.doi, item.arxiv].filter(Boolean).join(" · ")}</small>
          {hint && <small>{hint.reason} 候选 · {hint.match.title}（待核验）</small>}
        </td>
        <td>{displayAuthor(item.firstAuthor === undefined ? item.authors[0] : item.firstAuthor ?? "")}</td>
        <td>{item.venue || "—"}</td>
        <td>{item.year || "—"}</td>
        <td>{files[item.key]?.map(file => {
          const id = file.docId;
          const exact = id && known.get(id);
          const related = id && candidate(item, id);
          const hit = id && hits.get(id);
          return <div key={file.key}>
            {id ? <button disabled={busy || loading} onClick={() => open(id, file.key)}>{file.name}</button> : file.name}
            {file.error && <small>{zoteroError(file.error)}</small>}
            {exact && <small>SHA-256 一致 · {paperProgress(exact)}</small>}
            {hit && hit.matchSource === "body" && <small>正文 · {hit.matchSummary}</small>}
            {id && related && <small>{related.reason} 候选 · {related.match.title}，字节不同，笔记和会话独立
              <Relation key={id + related.match.docId} id={id} other={related.match} open={open} />
            </small>}
          </div>;
        }) ?? "选择后核验本地 PDF"}</td>
        <td><button disabled={loading || busy} onClick={() => inspect(item.key)}>{files[item.key] ? "重新核验" : "查看 PDF"}</button></td>
      </tr>;
    })}
  </>;
}
