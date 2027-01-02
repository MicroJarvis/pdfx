import { useEffect, useMemo, useRef, useState } from "react";
import type { AcademicEntity } from "../ipc/academic";

export interface PortalTarget {
  pageIndex: number;
  bbox: [number, number, number, number];
  title: string;
  subtitle?: string;
  image?: { bytes: Uint8Array; width: number; height: number; bbox: [number, number, number, number]; pageIndex: number };
  entity?: AcademicEntity;
  error?: string;
}

export function EntityHotspot({ entity, onPreview, onLeave, onOpen }: {
  entity: AcademicEntity;
  onPreview: () => void;
  onLeave: () => void;
  onOpen: () => void;
}) {
  return <button type="button" className="entity-hotspot" aria-label={`固定 ${entity.label} ${entity.number}`}
    title={`固定 ${entity.label} ${entity.number}`} onMouseEnter={onPreview} onMouseLeave={onLeave}
    onFocus={onPreview} onBlur={onLeave} onClick={onOpen}
    style={{ left: `${entity.bbox[0] * 100}%`, top: `${entity.bbox[1] * 100}%`, width: `${(entity.bbox[2] - entity.bbox[0]) * 100}%`, height: `${(entity.bbox[3] - entity.bbox[1]) * 100}%` }} />;
}

export function EntityPortal({ target, onClose, onJump, onKeepAlive, onScheduleClose, pinned = true }: {
  target: PortalTarget;
  onClose: () => void;
  onJump: (pageIndex: number, bbox: [number, number, number, number]) => void;
  onKeepAlive?: () => void;
  onScheduleClose?: () => void;
  pinned?: boolean;
}) {
  const root = useRef<HTMLDivElement>(null);
  const [zoom, setZoom] = useState(1);
  const [position, setPosition] = useState({ x: 16, y: 56 });
  const drag = useRef<{ x: number; y: number; left: number; top: number } | undefined>(undefined);
  const url = useMemo(() => target.image?.bytes ? URL.createObjectURL(new Blob([new Uint8Array(target.image.bytes)], { type: "image/png" })) : undefined, [target.image?.bytes]);
  useEffect(() => () => { if (url) URL.revokeObjectURL(url); }, [url]);
  useEffect(() => { setZoom(1); setPosition({ x: 16, y: 56 }); }, [target]);
  useEffect(() => {
    const escape = (event: KeyboardEvent) => { if (event.key === "Escape") { event.stopPropagation(); onClose(); } };
    window.addEventListener("keydown", escape, true);
    return () => window.removeEventListener("keydown", escape, true);
  }, [onClose]);
  const move = (event: React.PointerEvent) => {
    const parent = root.current?.parentElement?.getBoundingClientRect();
    const own = root.current?.getBoundingClientRect();
    if (!parent || !own || !drag.current) return;
    const width = own.width, height = own.height;
    setPosition({
      x: Math.max(8, Math.min(parent.width - width - 8, drag.current.left + event.clientX - drag.current.x)),
      y: Math.max(44, Math.min(parent.height - height - 8, drag.current.top + event.clientY - drag.current.y)),
    });
  };
  const end = () => { drag.current = undefined; };
  return <section ref={root} className={`entity-portal${pinned ? " pinned" : " hover-preview"}`} role="dialog"
    aria-label={pinned ? "固定图表或公式 Portal" : "图表或公式悬停预览"}
    style={{ left: position.x, top: position.y }} onMouseEnter={onKeepAlive} onMouseLeave={onScheduleClose}
    onPointerMove={move} onPointerUp={end} onPointerCancel={end}>
    <header onPointerDown={event => {
      if (event.button !== 0 || !root.current) return;
      const box = root.current.getBoundingClientRect();
      drag.current = { x: event.clientX, y: event.clientY, left: box.left - (root.current.parentElement?.getBoundingClientRect().left ?? 0), top: box.top - (root.current.parentElement?.getBoundingClientRect().top ?? 0) };
      event.currentTarget.setPointerCapture(event.pointerId);
    }}><div><strong>{target.title}</strong><small>{target.subtitle ?? `第 ${target.pageIndex + 1} 页`}</small></div><button type="button" aria-label="关闭固定 Portal" onClick={onClose}>×</button></header>
    <div className="entity-portal-body">
      {url ? <div className="entity-portal-image-wrap"><img src={url} alt={`${target.title} 第 ${target.pageIndex + 1} 页裁区`} style={{ transform: `scale(${zoom})` }} /></div> : <p>{target.error ?? "正在读取高清裁区…"}</p>}
      {target.image && <small>{target.image.width} × {target.image.height} px · visual-normalized-v1</small>}
      <div className="entity-portal-actions">
        <button type="button" onClick={() => setZoom(value => Math.min(4, value * 1.25))}>放大</button>
        <button type="button" onClick={() => setZoom(value => Math.max(.5, value / 1.25))}>缩小</button>
        <button type="button" onClick={() => setZoom(1)}>重置</button>
        <button type="button" onClick={() => onJump(target.pageIndex, target.bbox)}>回到来源页</button>
      </div>
    </div>
  </section>;
}
