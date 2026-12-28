import { useEffect, useReducer, useRef, useState } from "react";
import { cancelMagpieStream } from "../ipc/magpie";
import type { Document } from "../ipc/pdf";
import type { EvidencePill } from "../ipc/selection";
import {
  initialTranslation, previewTranslation, selectionFor, streamTranslation, updateTranslation,
  type Preview, type Target,
} from "../ipc/translate";
import type { Bounds, Layout } from "./layout";
import { CropOriginal, TranslatePanel } from "./TranslatePanel";
import "./translate.css";

function problem(code: string) {
  switch (code) {
    case "PLACEHOLDER_MISMATCH": return "公式或引用校验失败，已丢弃译文。请核对原文。";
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
  const width = compact ? 96 : 356;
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
}

export function TranslateBubble({ doc, pills, pages, box, close, openPreview }: Props) {
  const anchor = pills[0]!;
  const selection = selectionFor(doc, pills);
  const [loading, setLoading] = useState(false);
  const [preview, setPreview] = useState<Preview>();
  const [error, setError] = useState("");
  const [target, setTarget] = useState<Target>("zh");
  const [copied, setCopied] = useState("");
  const [state, dispatch] = useReducer(updateTranslation, initialTranslation);
  const active = useRef<string | null>(null);
  const streaming = state.phase === "streaming";
  const panel = state.view === "panel";
  const compact = !loading && !preview && !error;
  const cancel = () => {
    const id = active.current;
    active.current = null;
    if (id) void cancelMagpieStream(id).catch(() => setError("无法确认停止，请检查连接。"));
  };
  useEffect(() => {
    if (openPreview) void prepare();
    return cancel;
  }, []);

  async function prepare() {
    setLoading(true);
    setError("");
    try { setPreview(await previewTranslation(selection)); }
    catch (e) { setError(problem(String(e))); }
    finally { setLoading(false); }
  }

  async function send() {
    if (!preview || active.current) return;
    const key = { requestId: crypto.randomUUID(), streamId: crypto.randomUUID(), epoch: doc.epoch };
    active.current = key.streamId;
    dispatch({ type: "start", key });
    try {
      await streamTranslation(selection, preview, target, key, anchor.bytes, dispatch);
    } catch (e) {
      dispatch({ type: "failure", streamId: key.streamId, error: e instanceof Error ? e.message : String(e) });
    } finally {
      if (active.current === key.streamId) active.current = null;
    }
  }

  const original = preview?.imageDigest && anchor.bytes
    ? <><small>无文字层 · 仅在确认视觉能力后发送裁图</small><CropOriginal bytes={anchor.bytes} /></>
    : <p>{preview?.source ?? anchor.text}</p>;
  const result = <>
    {state.phase === "ready" && <small>确认后开始翻译</small>}
    {streaming && <small role="status">正在翻译…</small>}
    {state.phase === "cancelled" && <small role="status">已取消翻译</small>}
    {state.error && <p role="alert">{problem(state.error)}</p>}
    {state.text && <p>{state.text}</p>}
  </>;
  return <div className={`translate-box ${panel ? "translate-panel" : "translate-bubble"}${compact ? " compact" : ""}`}
    role="region" aria-label={panel ? "翻译对照" : "选区翻译"}
    style={panel ? undefined : bubblePosition(anchor, pages, box, compact)}>
    <div className="translate-heading">
      {compact ? <button className="translate-primary" onClick={prepare}>翻译</button>
        : <b>第 {anchor.pageIndex + 1} 页 · {panel ? "原文对照" : "选区翻译"}</b>}
      {preview && <button onClick={() => dispatch({ type: "toggle" })}>{panel ? "返回气泡" : "对照翻译"}</button>}
      <button aria-label="关闭翻译" onClick={close}>×</button>
    </div>
    {loading && <small>正在读取选区…</small>}
    {error && <p role="alert">{error}</p>}
    {error && !preview && <button onClick={prepare}>重新读取</button>}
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
        <small>本机 Magpie 可能将选区及上下文转发至远端模型并消耗额度。无对话历史。</small>
      </>}
      <div className="translate-actions">
        {state.phase === "ready" && <>
          <select aria-label="目标语言" value={target} onChange={e => setTarget(e.target.value as Target)}>
            <option value="zh">简体中文</option><option value="en">English</option>
          </select>
          <button className="translate-primary" onClick={send}>确认翻译</button>
        </>}
        {streaming && <button onClick={() => { cancel(); dispatch({ type: "cancel" }); }}>取消翻译</button>}
        {state.phase === "completed" && <button onClick={async () => {
          try { await navigator.clipboard.writeText(state.text); setCopied("已复制"); }
          catch { setCopied("复制失败，请手动选择译文"); }
        }}>{copied || "复制译文"}</button>}
        {(state.phase === "failed" || state.phase === "cancelled") &&
          <button onClick={send}>重新翻译</button>}
      </div>
    </>}
  </div>;
}
