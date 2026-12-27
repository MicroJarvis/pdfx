import { useMemo, useState } from "react";
import { filterPapers, paperProgress, type PaperRecord } from "../ipc/library";

interface PaperLibraryListProps {
  records: PaperRecord[];
  currentDocId: string | undefined;
  onOpen: (record: PaperRecord) => void;
  onRename: (record: PaperRecord, title: string) => void;
  onRemove: (record: PaperRecord) => void;
}

export function PaperLibraryList({ records, currentDocId, onOpen, onRename, onRemove }: PaperLibraryListProps) {
  const [collapsed, setCollapsed] = useState(false);
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState<string>();
  const [draft, setDraft] = useState("");
  const visible = useMemo(() => filterPapers(records, query), [records, query]);

  const beginRename = (record: PaperRecord) => {
    setEditing(record.docId);
    setDraft(record.title);
  };
  const finishRename = (record: PaperRecord) => {
    setEditing(undefined);
    const title = draft.trim();
    if (title && title !== record.title) onRename(record, title);
  };

  return <aside className={`paper-library${collapsed ? " collapsed" : ""}`} aria-label="论文列表">
    <header className="paper-library-header">
      {!collapsed && <strong>论文列表</strong>}
      <button type="button" aria-label={collapsed ? "展开论文列表" : "折叠论文列表"}
        onClick={() => setCollapsed(value => !value)}>{collapsed ? "›" : "‹"}</button>
    </header>
    {!collapsed && <>
      <div className="paper-library-search">
        <input aria-label="搜索论文标题或文件名" value={query} onChange={event => setQuery(event.target.value)} placeholder="搜索标题或文件名" />
      </div>
      <div className="paper-library-items">
        {visible.length === 0 && <p className="paper-library-empty">暂无已浏览论文</p>}
        {visible.map(record => <article key={record.docId} className={`paper-library-item${record.docId === currentDocId ? " current" : ""}${record.pathExists ? "" : " missing"}`}>
          <button type="button" className="paper-library-open" onClick={() => onOpen(record)}>
            <strong>{record.title}</strong>
            <small>{record.fileName} · {paperProgress(record)}{record.pathExists ? "" : " · 文件缺失，点击重新定位"}</small>
          </button>
          <div className="paper-library-actions">
            {editing === record.docId ? <input autoFocus aria-label={`编辑 ${record.title}`} value={draft}
              onChange={event => setDraft(event.target.value)}
              onBlur={() => finishRename(record)}
              onKeyDown={event => { if (event.key === "Enter") finishRename(record); if (event.key === "Escape") setEditing(undefined); }} /> :
              <button type="button" aria-label={`重命名 ${record.title}`} onClick={() => beginRename(record)}>改名</button>}
            <button type="button" aria-label={`移除 ${record.title}`} onClick={() => onRemove(record)}>移除</button>
          </div>
        </article>)}
      </div>
    </>}
  </aside>;
}
