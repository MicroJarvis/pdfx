import { useEffect, useRef, useState } from "react";
import { filterPapers, paperProgress, searchPapers, displayAuthor, editMetadata, type MetadataEdit, type PaperRecord } from "../ipc/library";

import { ZoteroControls, ZoteroRows, type Source } from "./ZoteroLibrary";

interface PaperLibraryListProps {
  zotero: Source;
  onAttachment: (id: PaperRecord["docId"], key?: string) => void;
  records: PaperRecord[];
  busy: boolean;
  desktop: boolean;
  onOpen: (record?: PaperRecord) => void;
  onMetadataSaved: () => Promise<void>;
  onRemove: (record: PaperRecord) => void;
  directories?: { id: number; name: string }[];
  onAddDirectory?: () => void;
  onRemoveDirectory?: (id: number) => void;
}

const sourceLabels: Record<string, string> = { title: "标题", filename: "文件名", author: "作者", tag: "标签", venue: "期刊 / 会议", year: "年份", identifier: "标识符", body: "正文" };

const fields = { title: "标题", author: "作者", venue: "期刊 / 会议", publishedYear: "年份" } as const;
type Field = keyof typeof fields;

function MetadataEditor({ record, close, refresh }: {
  record: PaperRecord; close: () => void; refresh: () => Promise<void>;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [edit, setEdit] = useState<MetadataEdit>({});
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState(false);
  const tags = edit.tags ?? record.tags ?? [];
  const valid = !edit.publishedYear || /^(19|20)[0-9]{2}$/.test(edit.publishedYear);
  useEffect(() => {
    const node = dialog.current!;
    node.showModal();
    return () => node.close();
  }, []);

  async function save() {
    if (saving || !valid) return;
    setSaving(true);
    try {
      const patch = { ...edit };
      if (patch.tags) patch.tags = [...new Set(tags.map(t => t.trim()).filter(Boolean))];
      if (Object.keys(patch).length) {
        await editMetadata(record.docId, patch);
        await refresh();
      }
      close();
    } catch {
      setSaving(false);
      setFailed(true);
    }
  }

  return <dialog ref={dialog} aria-labelledby="metadata-heading" onCancel={event => {
    event.preventDefault();
    if (!saving) close();
  }}>
    <form onSubmit={event => { event.preventDefault(); void save(); }}>
      <h2 id="metadata-heading">编辑文献信息</h2>
      {(Object.keys(fields) as Field[]).map(key => {
        const year = key === "publishedYear";
        const update = (value: string) => setEdit({ ...edit, [key]: value });
        return <div key={key} className="metadata-field">
          <label htmlFor={"metadata-" + key}>{fields[key]}</label>
          <input id={"metadata-" + key} aria-label={fields[key]} disabled={saving}
            maxLength={year ? undefined : 512} inputMode={year ? "numeric" : "text"}
            aria-invalid={year && !valid} placeholder={year ? "1900–2099" : "—"}
            value={edit[key] ?? record[key] ?? ""} onChange={event => update(event.target.value)} />
          <button type="button" disabled={saving} aria-label={"清除" + fields[key]} onClick={() => update("")}>清除</button>
        </div>;
      })}
      {!valid && <small role="alert">请输入 1900 至 2099 之间的四位年份。</small>}
      <div className="metadata-tags">标签
        <button type="button" disabled={saving || tags.length >= 32}
          onClick={() => setEdit({ ...edit, tags: [...tags, ""] })}>添加标签</button>
      </div>
      {tags.map((value, index) => <div key={index} className="metadata-field">
        <input aria-label={`标签 ${index + 1}`} value={value} maxLength={64} disabled={saving}
          onChange={event => setEdit({ ...edit, tags: tags.map((tag, i) => i === index ? event.target.value : tag) })} />
        <button type="button" disabled={saving} aria-label={`删除标签 ${index + 1}`}
          onClick={() => setEdit({ ...edit, tags: tags.filter((_, i) => i !== index) })}>删除</button>
      </div>)}
      {failed && <small role="alert">保存失败，请检查文献信息后重试。</small>}
      <div className="metadata-actions">
        <button type="button" disabled={saving} onClick={close}>取消</button>
        <button className="open" disabled={saving || !valid}>保存信息</button>
      </div>
    </form>
  </dialog>;
}

export function PaperLibraryList({ zotero, onAttachment, records, busy, desktop, onOpen, onRemove, onMetadataSaved, directories = [], onAddDirectory, onRemoveDirectory }: PaperLibraryListProps) {
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState<PaperRecord>();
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
      <input type="search" aria-label="搜索标题、作者、期刊 / 会议、年份、标签、DOI、arXiv、文件名或正文" value={query}
        onChange={event => { setQuery(event.target.value); setEditing(undefined); }} placeholder="搜索标题、作者、期刊 / 会议、年份、标签、DOI、arXiv、文件名或正文" />
    </div>
    {directories.length > 0 && <div className="library-directories" aria-label="已管理文件夹">{directories.map(directory =>
      <span key={directory.id}>{directory.name}<button disabled={busy} aria-label={`移除文件夹 ${directory.name}`} onClick={() => onRemoveDirectory?.(directory.id)}>停止监视</button></span>)}
    </div>}
    <div className="library-items" tabIndex={0} role="region" aria-label="文献列表">
      <table>
        <thead><tr>{["标题", "作者", "期刊 / 会议", "年份", "阅读进度", "操作"].map(label =>
          <th scope="col" key={label}>{label}</th>)}</tr></thead>
        <tbody>
          <ZoteroRows source={zotero} records={records} visible={visible} query={query} busy={busy} open={onAttachment} />
          {!zotero.filter && visible.map(record => <tr key={record.docId} data-file-name={record.fileName}>
            <td>
              <button className="paper-library-open" title={record.title || "—"} disabled={busy} onClick={() => onOpen(record)}>
                <span>{record.title || "—"}</span>
                {!record.pathExists && <small>文件缺失，点击重新定位</small>}
              </button>
              {!!record.tags?.length && <small className="library-tags" title={record.tags.join(" · ")}>
                {record.tags.map(tag => "#" + tag).join("  ")}
              </small>}
              {query.trim() && record.matchSource && record.matchSource !== "author" && <div><small>{sourceLabels[record.matchSource]} · {record.matchSummary}</small></div>}
            </td>
            <td>{displayAuthor(record.author)}</td>
            <td>{record.venue || "—"}</td>
            <td>{record.publishedYear ?? "—"}</td>
            <td><progress value={record.pageIndex + 1} max={record.pageCount} aria-label={paperProgress(record)} />
              <small>{paperProgress(record)}</small></td>
            <td>
              <button disabled={busy} aria-label={`编辑文献信息 ${record.title || "—"}`} aria-haspopup="dialog"
                onClick={() => setEditing(record)}>编辑</button>
              <button disabled={busy} aria-label={`从文献库移除 ${record.title || "—"}`} onClick={() => onRemove(record)}>移除</button>
            </td>
          </tr>)}</tbody>
      </table>
      {!visible.length && !zotero.catalog && <p className="paper-library-empty">{records.length ? "没有匹配的文献" : "打开本地 PDF 后，文献和阅读进度会显示在这里。"}</p>}
    </div>
    {editing && <MetadataEditor record={editing} close={() => setEditing(undefined)} refresh={onMetadataSaved} />}
  </main>;
}
