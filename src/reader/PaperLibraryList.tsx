import { useEffect, useState } from "react";
import { filterPapers, paperProgress, searchPapers, setPaperAuthor, setPaperTags, type PaperRecord } from "../ipc/library";

import { ZoteroControls, ZoteroRows, type Source } from "./ZoteroLibrary";

interface PaperLibraryListProps {
  zotero: Source;
  onAttachment: (id: PaperRecord["docId"], key?: string) => void;
  records: PaperRecord[];
  busy: boolean;
  desktop: boolean;
  onOpen: (record?: PaperRecord) => void;
  onRename: (record: PaperRecord, title: string) => void;
  onMetadataSaved: () => Promise<void>;
  onRemove: (record: PaperRecord) => void;
  directories?: { id: number; name: string }[];
  onAddDirectory?: () => void;
  onRemoveDirectory?: (id: number) => void;
}

const sourceLabels: Record<string, string> = { title: "标题", filename: "文件名", author: "作者", tag: "标签", identifier: "标识符", body: "正文" };

function Metadata({ record, disabled, refresh }: {
  record: PaperRecord; disabled: boolean; refresh: () => Promise<void>;
}) {
  const [draft, setDraft] = useState<{ author: string; authorEdited?: boolean; tags: string[] }>();
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState(false);
  if (!draft) return <div>
    <small>作者 · {record.author || "未填写"}</small>
    <div>{record.tags?.map((tag, i) => <small key={i}>#{tag} </small>)}</div>
    <button disabled={disabled} aria-label={`编辑作者和标签 ${record.title}`}
      onClick={() => setDraft({ author: record.author ?? "", tags: record.tags ?? [] })}>作者和标签</button>
  </div>;
  async function save() {
    if (!draft || saving) return;
    setSaving(true);
    setFailed(false);
    try {
      if (draft.authorEdited) await setPaperAuthor(record.docId, draft.author.trim());
      const tags = [...new Set(draft.tags.map(tag => tag.trim()).filter(Boolean))];
      if (JSON.stringify(tags) !== JSON.stringify(record.tags ?? [])) await setPaperTags(record.docId, tags);
      await refresh();
      setDraft(undefined);
    } catch { setFailed(true); }
    finally { setSaving(false); }
  }
  return <form onSubmit={event => { event.preventDefault(); void save(); }}>
    <input aria-label="作者" placeholder="作者" value={draft.author} maxLength={512} disabled={saving}
      onChange={event => setDraft({ ...draft, authorEdited: true, author: event.target.value })} />
    <button type="button" disabled={saving} onClick={() => setDraft({ ...draft, authorEdited: true, author: "" })}>清除作者</button>
    {draft.tags.map((value, index) => <div key={index} style={{ display: "flex", width: "100%" }}>
      <input aria-label={`标签 ${index + 1}`} value={value} maxLength={64} disabled={saving}
        onChange={event => setDraft({ ...draft, tags: draft.tags.map((tag, i) => i === index ? event.target.value : tag) })} />
      <button type="button" disabled={saving} aria-label={`删除标签 ${index + 1}`}
        onClick={() => setDraft({ ...draft, tags: draft.tags.filter((_, i) => i !== index) })}>×</button>
    </div>)}
    <button type="button" disabled={saving || draft.tags.length >= 32}
      onClick={() => setDraft({ ...draft, tags: [...draft.tags, ""] })}>添加标签</button>
    <button disabled={saving || disabled}>保存信息</button>
    <button type="button" disabled={saving} onClick={() => { setDraft(undefined); setFailed(false); }}>取消</button>
    {failed && <small role="alert">保存失败，请检查作者和标签后重试。</small>}
  </form>;
}

export function PaperLibraryList({ zotero, onAttachment, records, busy, desktop, onOpen, onRename, onRemove, onMetadataSaved, directories = [], onAddDirectory, onRemoveDirectory }: PaperLibraryListProps) {
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState<string>();
  const [draft, setDraft] = useState("");
  const [matches, setMatches] = useState<{ query: string; records: PaperRecord[]; hits: PaperRecord[] }>();
  useEffect(() => {
    if (!desktop || !query.trim()) return;
    let active = true;
    const timer = window.setTimeout(() => {
      void searchPapers(query).then(hits => {
        if (active) setMatches({ query, records, hits });
      }).catch(() => { /* Retain local metadata matches if the catalog is offline. */ });
    }, 120);
    return () => { active = false; window.clearTimeout(timer); };
  }, [desktop, query, records]);
  const visible = matches?.query === query && matches.records === records ? matches.hits : filterPapers(records, query);

  return <main className="paper-library" aria-label="文献库">
    <div className="library-heading">
      <h1>文献库</h1>
      <button className="open" disabled={busy || !desktop} onClick={() => onOpen()}>
        {busy ? "请稍候…" : "打开 PDF"}</button>
    </div>
    <div className="library-tools">
      <span>共 {records.length} 篇文献</span>
      <small>{desktop ? "仅移除文献库记录，原 PDF 始终只读。" : "请在桌面应用中打开 PDF。"}</small>
      {desktop && onAddDirectory && <button disabled={busy} onClick={onAddDirectory}>添加文件夹</button>}
      {desktop && <ZoteroControls source={zotero} busy={busy} />}
      <input type="search" aria-label="搜索标题、文件名、作者、标签、DOI、arXiv 或正文" value={query}
        onChange={event => { setQuery(event.target.value); setEditing(undefined); }} placeholder="搜索标题、文件名、作者、标签、DOI、arXiv 或正文" />
    </div>
    {directories.length > 0 && <div className="library-directories" aria-label="已管理文件夹">{directories.map(directory =>
      <span key={directory.id}>{directory.name}<button disabled={busy} aria-label={`移除文件夹 ${directory.name}`} onClick={() => onRemoveDirectory?.(directory.id)}>停止监视</button></span>)}
    </div>}
    <div className="library-items">
      <table>
        <thead><tr><th>标题</th><th>文件名</th><th>阅读进度</th><th>操作</th></tr></thead>
        <tbody>
          <ZoteroRows source={zotero} records={records} visible={visible} query={query} busy={busy} open={onAttachment} />
          {!zotero.filter && visible.map(record => <tr key={record.docId}>
          <td>{editing === record.docId
            ? <form onSubmit={event => {
              event.preventDefault();
              const title = draft.trim();
              if (title && title !== record.title) onRename(record, title);
              setEditing(undefined);
            }}>
              <input autoFocus aria-label={`编辑 ${record.title}`} value={draft} maxLength={512}
                onChange={event => setDraft(event.target.value)}
                onKeyDown={event => { if (event.key === "Escape") setEditing(undefined); }} />
              <button disabled={busy || !draft.trim()}>保存</button>
              <button type="button" onClick={() => setEditing(undefined)}>取消</button>
            </form>
            : <button className="paper-library-open" title={record.title} disabled={busy} onClick={() => onOpen(record)}>
              {record.title}
              {!record.pathExists && <small>文件缺失，点击重新定位</small>}
            </button>}
            {query.trim() && record.matchSource && <div><small>{sourceLabels[record.matchSource]} · {record.matchSummary}</small></div>}
            <Metadata record={record} disabled={busy} refresh={onMetadataSaved} />
          </td>
          <td title={record.fileName}>{record.fileName}</td>
          <td><progress value={record.pageIndex + 1} max={record.pageCount} aria-label={paperProgress(record)} />
            <small>{paperProgress(record)}</small></td>
          <td>
            <button disabled={busy} aria-label={`重命名 ${record.title}`}
              onClick={() => { setEditing(record.docId); setDraft(record.title); }}>改名</button>
            <button disabled={busy} aria-label={`从文献库移除 ${record.title}`} onClick={() => onRemove(record)}>移除</button>
          </td>
        </tr>)}</tbody>
      </table>
      {!visible.length && !zotero.catalog && <p className="paper-library-empty">{records.length ? "没有匹配的文献" : "打开本地 PDF 后，文献和阅读进度会显示在这里。"}</p>}
    </div>
  </main>;
}
