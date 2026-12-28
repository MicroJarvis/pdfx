import { useEffect, useRef } from "react";
import type { AcademicCitationMention, AcademicReference } from "../ipc/academic";

export interface CitationPopoverProps {
  mention: AcademicCitationMention;
  reference?: AcademicReference;
  reverseMentions?: readonly AcademicCitationMention[];
  ambiguous?: boolean;
  onClose: () => void;
  onJump: () => void;
  onKeepAlive?: () => void;
  onScheduleClose?: () => void;
  onReturn?: (() => void) | undefined;
}


export function citationCanJump(mention: AcademicCitationMention, references: readonly AcademicReference[]) {
  return mention.confirmed && mention.confidence >= .75 && references.length === 1 && references[0]!.confidence >= .75;
}

export function CitationHotspot({
  mention,
  canJump,
  onPreview,
  onCancelPreview,
  onOpen,
}: {
  mention: AcademicCitationMention;
  canJump: boolean;
  onPreview: () => void;
  onCancelPreview: () => void;
  onOpen: () => void;
}) {
  return <button type="button" className={`citation-hotspot${canJump ? " confirmed" : " unresolved"}`}
    aria-label={`${mention.text} 引用${canJump ? "，查看参考文献" : "，未确认"}`}
    title={canJump ? "查看参考文献" : "引用未确认，已阻止跳转"}
    onMouseEnter={onPreview} onMouseLeave={onCancelPreview} onFocus={onPreview} onClick={onOpen}
    style={{ left: `${mention.bbox[0] * 100}%`, top: `${mention.bbox[1] * 100}%`, width: `${(mention.bbox[2] - mention.bbox[0]) * 100}%`, height: `${(mention.bbox[3] - mention.bbox[1]) * 100}%` }}>
    <span aria-hidden="true">{mention.text}</span>
  </button>;
}

export function CitationPopover({ mention, reference, reverseMentions = [], ambiguous = false, onClose, onJump, onKeepAlive, onScheduleClose, onReturn }: CitationPopoverProps) {
  const root = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const escape = (event: KeyboardEvent) => { if (event.key === "Escape") { event.stopPropagation(); onClose(); } };
    const outside = (event: MouseEvent) => {
      if (root.current && !root.current.contains(event.target as Node)) onClose();
    };
    window.addEventListener("keydown", escape, true);
    document.addEventListener("click", outside, true);
    return () => { window.removeEventListener("keydown", escape, true); document.removeEventListener("click", outside, true); };
  }, [onClose]);
  const confirmed = Boolean(reference && mention.confirmed && mention.confidence >= .75 && reference.confidence >= .75 && !ambiguous);
  return <article ref={root} className="citation-popover" role="dialog" aria-label="引用预览"
    onMouseEnter={onKeepAlive} onMouseLeave={onScheduleClose}>
    <header><strong>引用预览</strong><button type="button" aria-label="关闭引用预览" onClick={onClose}>×</button></header>
    <div className="citation-popover-body">
      <small>{mention.text} · {mention.method} · 置信度 {(mention.confidence * 100).toFixed(0)}%</small>
      {reference ? <>
        <b>{reference.label}{reference.year ? ` · ${reference.year}` : ""}</b>
        <p>{reference.text}</p>
        <small>参考文献第 {reference.pageIndex + 1} 页 · {reference.mentions.length} 处反向出现</small>
        {reverseMentions.length > 0 && <ul>{reverseMentions.slice(0, 8).map(item => <li key={item.id}>第 {item.pageIndex + 1} 页 · {item.text}</li>)}</ul>}
      </> : <p className="citation-warning">未找到唯一参考文献目标，已阻止跳转。请使用手动框选。</p>}
      {(!mention.confirmed || mention.confidence < .75 || ambiguous) && <p className="citation-warning">此引用未确认或存在歧义，不能跳转。</p>}
      <div className="citation-actions">
        <button type="button" disabled={!confirmed} onClick={onJump}>前往参考文献</button>
        {onReturn && <button type="button" onClick={onReturn}>返回原位</button>}
        <button type="button" onClick={onClose}>关闭</button>
      </div>
    </div>
  </article>;
}
