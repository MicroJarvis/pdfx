import { useEffect, useLayoutEffect, useReducer, useRef, useState } from "react";
import type { Document } from "../ipc/pdf";
import type { EvidencePill } from "../ipc/selection";
import {
  cancelTranslation, initialTranslation, previewTranslation, sameStream, selectionFor,
  streamTranslation, updateTranslation, verifyTranslationVision,
  type Preview, type StreamKey, type Target,
} from "../ipc/translate";
import type { Bounds, Layout } from "./layout";
import { CropOriginal, DocumentGlossary, TranslatePanel } from "./TranslatePanel";
import "./translate.css";

function problem(code: string) {
  switch (code) {
    case "PLACEHOLDER_MISMATCH": return "公式或引用校验失败，已丢弃译文。请核对原文。";
    case "IO_FAILED": return "无法读写本地翻译缓存，请检查磁盘空间和权限。";
    case "BUSY": return "当前页文字索引尚未就绪，请稍后重试。";
    case "DENIED": return "框选区域无文字层，当前模型未确认支持图片。请在 Agent 设置中验证视觉能力。";
    case "NOT_FOUND": return "未找到可用模型或选区。请检查 Agent 模型设置并重新选择。";
    case "STALE_HANDLE": case "CONFLICT": return "文档或模型设置已改变，请关闭后重新翻译。";
    case "LIMIT": return "所选内容过大，请缩小选区。";
    case "UNSUPPORTED": return "所选模型不支持此协议，请检查 Agent 设置。";
    case "STREAM_BROKEN": return "翻译中断，未自动重发。";
    default: return "翻译失败，请检查本机 Magpie 连接和模型设置。";
  }
}

export function bubblePosition(pill: EvidencePill, pages: Layout, box: Bounds, compact: boolean): React.CSSProperties {
  const row = pages.rows[pill.pageIndex]!;
  const [x, y, , bottom] = pill.bbox;
  const left = (pages.width - row.width) / 2 + row.width * x - box.left;
  const top = row.top - pages.logical(box.top);
  const above = top + y * row.height - 8;
  const below = top + bottom * row.height + 8;
  const width = compact ? 124 : 356;
  const height = compact ? 42 : 320;
  const placeAbove = box.height - below < height && above > box.height - below;
  const space = placeAbove ? above : box.height - below;
  const maxHeight = Math.min(box.height - 16, Math.max(compact ? height : 190, space - 8));
  const edge = Math.min(box.height - maxHeight - 8, Math.max(8, placeAbove ? box.height - above : below));
  return { left: Math.max(8, Math.min(left, box.width - width - 8)), maxHeight,
    ...(placeAbove ? { bottom: edge } : { top: edge }) };
}

interface Props {
  doc: Document;
  pills: EvidencePill[];
  openPreview: boolean;
  pages: Layout;
  box: Bounds;
  close: () => void;
  onPanelChange: (panel: boolean) => void;
  onPin?: (pill: EvidencePill) => void;
}

export function TranslateBubble({ doc, pills, pages, box, close, openPreview, onPanelChange, onPin }: Props) {
  const anchor = pills[0]!;
  const selection = selectionFor(doc, pills);
  const [loading, setLoading] = useState(false);
  const [preview, setPreview] = useState<Preview>();
  const [error, setError] = useState("");
  const [target, setTarget] = useState<Target>("zh");
  const [copied, setCopied] = useState("");
  const [glossaryBusy, setGlossaryBusy] = useState(false);
  const [stale, setStale] = useState(false);
  const [state, dispatch] = useReducer(updateTranslation, initialTranslation);
  const root = useRef<HTMLDivElement>(null);
  const active = useRef<StreamKey | null>(null);
  const [vision, setVision] = useState<"checking" | "supported" | "unavailable">("checking");
  const [confirmImage, setConfirmImage] = useState(false);
  const streaming = state.phase === "streaming";
  const panel = state.view === "panel";
  useLayoutEffect(() => {
    if (!panel) return;
    onPanelChange(true);
    return () => onPanelChange(false);
  }, [panel, onPanelChange]);
  const compact = !loading && !preview && !error;
  const cancel = () => {
    const key = active.current;
    active.current = null;
    if (key) void cancelTranslation(key).catch(() => setError("无法确认停止，请检查连接。"));
  };
  useEffect(() => {
    if (openPreview) void prepare();
    return cancel;
  }, []);

  useEffect(() => {
    // Dismiss on click, after pointer-up, so the split does not move a backlink
    // or toolbar target out from under the pointer. Preserve reader shortcuts.
    let resizeStart: number | undefined;
    const pointerDown = (event: PointerEvent) => {
      resizeStart = panel && event.target instanceof Element && event.target.matches(".pane-resizer")
        ? event.clientX : undefined;
    };
    const outside = (event: MouseEvent) => {
      const path = event.composedPath();
      if (!root.current || path.includes(root.current)) return;
      if (path.some(node => node instanceof Element && node.hasAttribute("data-background-close"))) return;
      // Pointer capture generates a click after dragging the divider. An
      // ordinary click without a drag still dismisses the comparison.
      if (resizeStart !== undefined && Math.abs(event.clientX - resizeStart) >= 1 &&
        event.target instanceof Element && event.target.matches(".pane-resizer")) return;
      close();
    };
    document.addEventListener("pointerdown", pointerDown, true);
    document.addEventListener("click", outside, true);
    return () => {
      document.removeEventListener("pointerdown", pointerDown, true);
      document.removeEventListener("click", outside, true);
    };
  }, [close, panel]);

  async function prepare() {
    setLoading(true);
    setError("");
    setConfirmImage(false);
    setVision("checking");
    try {
      const next = await previewTranslation(selection);
      setPreview(next);
      if (next.imageDigest) {
        setVision(await verifyTranslationVision(selection, next) ? "supported" : "unavailable");
      }
    }
    catch (e) { setError(problem(String(e))); }
    finally { setLoading(false); }
  }

  async function send() {
    if (!preview || glossaryBusy || active.current || (preview.imageDigest && (!confirmImage || vision !== "supported"))) return;
    const key = { requestId: crypto.randomUUID(), streamId: crypto.randomUUID(), epoch: doc.epoch };
    active.current = key;
    setCopied("");
    setStale(false);
    setConfirmImage(false);
    dispatch({ type: "start", key });
    try {
      await streamTranslation(selection, preview, target, key, anchor.bytes, dispatch, confirmImage, state.phase !== "ready");
    } catch (e) {
      dispatch({ type: "failure", key, error: e instanceof Error ? e.message : String(e) });
    } finally {
      if (active.current && sameStream(active.current, key)) active.current = null;
    }
  }

  const original = preview?.imageDigest && anchor.bytes
    ? <><small>框选区域无可用文字层 · 本地裁图预览</small><CropOriginal bytes={anchor.bytes} /></>
    : <p>{preview?.source ?? anchor.text}</p>;
  const result = <>
    {state.phase === "ready" && <small>确认后开始翻译</small>}
    {streaming && <small role="status">正在翻译…</small>}
    {state.phase === "cancelled" && <small role="status">已取消翻译</small>}
    {state.error && <p role="alert">{problem(state.error)}</p>}
    {state.phase === "completed" && !preview?.imageDigest && <small className="translate-cache" role="status">
      {stale ? "术语已更新 · 当前译文待刷新" : state.cacheHit ? "缓存命中 · 未请求模型" : "新译文 · 已缓存"}
    </small>}
    {state.text && <p>{state.text}</p>}
  </>;
  const canSend = !streaming;
  return <div ref={root} className={`translate-box ${panel ? "translate-panel" : "translate-bubble"}${compact ? " compact" : ""}`}
    role="region" aria-label={panel ? "翻译对照" : "选区翻译"}
    style={panel ? undefined : bubblePosition(anchor, pages, box, compact)}>
    <div className="translate-heading">
      {compact ? <button className="translate-primary" onClick={prepare}>{anchor.image ? "框选翻译" : "翻译"}</button>
        : <b>第 {anchor.pageIndex + 1} 页 · {panel ? "原文对照" : "选区翻译"}</b>}
      {anchor.image && onPin && <button type="button" onClick={() => onPin(anchor)}>固定</button>}
      {preview && <button onClick={() => dispatch({ type: "toggle" })}>{panel ? "返回气泡" : "对照翻译"}</button>}
      <button aria-label="关闭翻译" onClick={close}>×</button>
    </div>
    {loading && <small>{preview?.imageDigest ? "正在核验模型的图片输入能力…" : "正在读取选区…"}</small>}
    {error && <p role="alert">{error}</p>}
    {error && <button onClick={prepare}>重新读取</button>}
    {preview && <>
      <small className="translate-route">
        {preview.route.slot === "primary" ? "轻量槽未配置，使用主力槽" : "轻量翻译槽"}
        {" · "}{preview.route.modelId} · {preview.route.protocol} · {preview.route.origin}
      </small>
      {panel ? <TranslatePanel original={original} result={result} /> : <>
        <div className={`translate-original${state.phase === "ready" ? "" : " summary"}`}>{original}</div>
        <div className="translate-result">{result}</div>
      </>}
      {state.phase === "ready" && <>
        {preview.context && <details><summary>随选区发送的完整句子</summary><p>{preview.context}</p></details>}
        <small>本机 Magpie 可能将选区、上下文和命中术语转发至远端模型并消耗额度。无对话历史。</small>
        {!preview.imageDigest && <small>原文与译文保存在本机，命中缓存时不发送。</small>}
      </>}
      {!preview.imageDigest && <DocumentGlossary doc={doc} block={state.blockHash ?? null}
        streaming={streaming} onBusy={setGlossaryBusy} onInvalidate={() => setStale(true)} />}
      {preview.imageDigest && canSend && <>
        {vision === "unavailable" && <p role="alert">{problem("DENIED")}</p>}
        {vision === "supported" && <label className="translate-consent">
          <input type="checkbox" checked={confirmImage} onChange={e => setConfirmImage(e.target.checked)} />
          同意本次将此裁图经 Magpie 发送给上述模型
        </label>}
      </>}
      <div className="translate-actions">
        {state.phase === "ready" && <>
          <select aria-label="目标语言" value={target} onChange={e => setTarget(e.target.value as Target)}>
            <option value="zh">简体中文</option><option value="en">English</option>
          </select>
        </>}

        {streaming && state.key && <button onClick={() => { cancel(); dispatch({ type: "cancel", key: state.key! }); }}>取消翻译</button>}
        {state.phase === "completed" && <button onClick={async () => {
          try { await navigator.clipboard.writeText(state.text); setCopied("已复制"); }
          catch { setCopied("复制失败，请手动选择译文"); }
        }}>{copied || "复制译文"}</button>}
        {canSend && <button className="translate-primary" onClick={send}
          title={state.phase === "completed" ? "重新请求模型，可能消耗额度" : undefined}
          disabled={glossaryBusy || Boolean(preview.imageDigest && (vision !== "supported" || !confirmImage))}>
          {state.phase === "ready" ? "确认翻译" : stale ? "刷新关联段落" : "重新翻译"}
        </button>}
      </div>
    </>}
  </div>;
}
