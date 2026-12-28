import { useMemo, useState } from "react";
import { filterPapers, paperProgress, type PaperRecord } from "../ipc/library";

interface PaperLibraryListProps {
  records: PaperRecord[];
  busy: boolean;
  desktop: boolean;
  onOpen: (record?: PaperRecord) => void;
  onRename: (record: PaperRecord, title: string) => void;
  onRemove: (record: PaperRecord) => void;
  directories?: { id: number; name: string }[];
  onAddDirectory?: () => void;
  onRemoveDirectory?: (id: number) => void;
}

export function PaperLibraryList({ records, busy, desktop, onOpen, onRename, onRemove, directories = [], onAddDirectory, onRemoveDirectory }: PaperLibraryListProps) {
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState<string>();
  const [draft, setDraft] = useState("");
  const visible = useMemo(() => filterPapers(records, query), [records, query]);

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
      <input type="search" aria-label="搜索论文标题或文件名" value={query}
        onChange={event => { setQuery(event.target.value); setEditing(undefined); }} placeholder="搜索标题或文件名" />
    </div>
    {directories.length > 0 && <div className="library-directories" aria-label="已管理文件夹">{directories.map(directory =>
      <span key={directory.id}>{directory.name}<button disabled={busy} aria-label={`移除文件夹 ${directory.name}`} onClick={() => onRemoveDirectory?.(directory.id)}>×</button></span>)}
    </div>}
    <div className="library-items">
      <table>
        <thead><tr><th>标题</th><th>文件名</th><th>阅读进度</th><th>操作</th></tr></thead>
        <tbody>{visible.map(record => <tr key={record.docId}>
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
            </button>}</td>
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
      {!visible.length && <p className="paper-library-empty">{records.length ? "没有匹配的文献" : "打开本地 PDF 后，文献和阅读进度会显示在这里。"}</p>}
    </div>
  </main>;
}
