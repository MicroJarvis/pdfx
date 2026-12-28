import { useEffect, useRef, useState, type ReactNode } from "react";
import type { Document } from "../ipc/pdf";
import { documentGlossary, type Glossary, type Rule } from "../ipc/translate";

// Decode verified PNG bytes locally. No remote image URLs or model-supplied HTML.
export function CropOriginal({ bytes }: { bytes: Uint8Array }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    let disposed = false;
    void createImageBitmap(new Blob([bytes.slice()], { type: "image/png" })).then(bitmap => {
      const canvas = ref.current;
      if (canvas && !disposed) {
        canvas.width = bitmap.width;
        canvas.height = bitmap.height;
        canvas.getContext("2d")?.drawImage(bitmap, 0, 0);
      }
      bitmap.close();
    }).catch(() => { /* the original region remains visible on the PDF */ });
    return () => { disposed = true; };
  }, [bytes]);
  return <canvas ref={ref} role="img" aria-label="框选原图" />;
}

export function TranslatePanel({ original, result }: { original: ReactNode; result: ReactNode }) {
  return <div className="translate-columns">
    <div><h3>原文</h3>{original}</div>
    <div><h3>译文</h3>{result}</div>
  </div>;
}

const empty: Rule = { sourceTerm: "", targetTerm: "", caseSensitive: false, wholeWord: true };

interface GlossaryProps {
  doc: Document;
  block: string | null;
  streaming: boolean;
  onBusy: (busy: boolean) => void;
  onInvalidate: () => void;
}

export function DocumentGlossary({ doc, block, streaming, onBusy, onInvalidate }: GlossaryProps) {
  const [book, setBook] = useState<Glossary>();
  const [draft, setDraft] = useState(empty);
  const [previous, setPrevious] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const [saved, setSaved] = useState(false);

  function reset() {
    setPrevious(null);
    setDraft(empty);
  }

  async function update(change?: { previous: string | null; replacement: Rule | null }) {
    if (pending || (change && streaming)) return;
    setPending(true);
    onBusy(true);
    setError("");
    try {
      const next = await documentGlossary(doc, change && book
        ? { ...change, expectedVersion: book.glossaryVersion, visibleBlock: block } : null);
      setBook(next);
      if (change) window.dispatchEvent(new Event("pdfx-translation-change"));
      setSaved(Boolean(change));
      if (next.visibleInvalidated) onInvalidate();
      reset();
    } catch (e) {
      setError(String(e) === "CONFLICT" ? "原词重复或术语表已更新，请检查后重试。"
        : String(e) === "BAD_INPUT" ? "术语须在 160 字节以内，且不含控制符或占位符。"
        : String(e) === "LIMIT" ? "每篇最多保存 512 条术语。"
        : "无法读写本篇术语表，请重新读取。");
    } finally {
      setPending(false);
      onBusy(false);
    }
  }

  return <details className="translate-glossary" onToggle={event => {
    if (event.currentTarget.open && !book) void update();
  }}>
    <summary>本篇术语表{book && ` · ${book.terms.length} 条 · v${book.glossaryVersion}`}</summary>
    {pending && <small role="status">正在同步本地术语…</small>}
    {error && <p role="alert">{error}<button onClick={() => update()}>重新读取</button></p>}
    {book && <fieldset disabled={streaming || pending}>
      <form onSubmit={event => {
        event.preventDefault();
        void update({ previous, replacement: draft });
      }}>
        <div className="term-fields">
          <input aria-label="原词" placeholder="原词" required value={draft.sourceTerm}
            onChange={e => setDraft({ ...draft, sourceTerm: e.target.value })} />
          <input aria-label="译法" placeholder="译法" required value={draft.targetTerm}
            onChange={e => setDraft({ ...draft, targetTerm: e.target.value })} />
        </div>
        <div className="term-controls">
          <label><input type="checkbox" checked={draft.caseSensitive}
            onChange={e => setDraft({ ...draft, caseSensitive: e.target.checked })} />区分大小写</label>
          <label><input type="checkbox" checked={draft.wholeWord}
            onChange={e => setDraft({ ...draft, wholeWord: e.target.checked })} />全词匹配</label>
          {previous && <button type="button" onClick={reset}>取消</button>}
          <button className="translate-primary" disabled={!draft.sourceTerm.trim() || !draft.targetTerm.trim()}>
            {previous ? "保存修改" : "添加术语"}
          </button>
        </div>
      </form>
      {saved && <small role="status">
        已保存 · {book.invalidated} 条关联缓存已失效
        {book.invalidated > 0 && "，再次翻译时按新术语刷新。"}
      </small>}
      <ul>{book.terms.map(({ sourceTerm, targetTerm, caseSensitive, wholeWord, origin, updatedAt }) =>
        <li key={sourceTerm}>
          <div>{sourceTerm} → {targetTerm}
            <small title={new Date(updatedAt).toLocaleString()}>
              {origin === "builtin" ? "内置" : "自定义"} · {caseSensitive ? "区分大小写" : "忽略大小写"} · {wholeWord ? "全词" : "部分匹配"}
            </small>
          </div>
          <button aria-label={`编辑 ${sourceTerm}`} onClick={() => {
            setPrevious(sourceTerm);
            setDraft({ sourceTerm, targetTerm, caseSensitive, wholeWord });
          }}>编辑</button>
          <button aria-label={`删除 ${sourceTerm}`} onClick={() => update({ previous: sourceTerm, replacement: null })}>删除</button>
        </li>)}</ul>
    </fieldset>}
  </details>;
}
