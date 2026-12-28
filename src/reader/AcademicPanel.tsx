import { useEffect, useState } from "react";
import { getDocumentOutline, type AcademicEntity, type AcademicOutline } from "../ipc/academic";
import type { Document } from "../ipc/pdf";

export type AcademicPanelMode = "outline" | "entities";
type AcademicTarget = { pageIndex: number; bbox?: [number, number, number, number]; entityId?: string };

export function AcademicPanel({ doc, mode, jump, onModeChange, onPin }: {
  doc: Document;
  mode: AcademicPanelMode;
  jump: (target: AcademicTarget) => void;
  onModeChange: (mode: AcademicPanelMode) => void;
  onPin?: (entity: AcademicEntity) => void;
}) {
  const [outline, setOutline] = useState<AcademicOutline>();
  const [error, setError] = useState("");
  useEffect(() => {
    let live = true;
    setOutline(undefined);
    setError("");
    void getDocumentOutline(doc).then(value => live && setOutline(value)).catch(reason => live && setError(String(reason)));
    return () => { live = false; };
  }, [doc]);
  return <section className="academic-panel" aria-label={mode === "outline" ? "目录" : "图表与公式"}>
    <div className="academic-panel-head"><div className="academic-panel-tabs" role="tablist" aria-label="学术结构">
      <button role="tab" aria-selected={mode === "outline"} onClick={() => onModeChange("outline")}>目录</button>
      <button role="tab" aria-selected={mode === "entities"} onClick={() => onModeChange("entities")}>图表与公式</button>
    </div></div>
    {error && <p role="alert">{error}</p>}
    {!outline && !error && <p>正在读取结构…</p>}
    {outline && mode === "outline" && <ol>{outline.sections.map(section => <li key={section.id}><button onClick={() => jump({ pageIndex: section.startPage, bbox: section.bbox })}>{section.title}<small> · 第 {section.startPage + 1} 页</small></button></li>)}</ol>}
    {outline && mode === "entities" && <ul>{outline.entities.map((entity: AcademicEntity) => {
      const confirmed = entity.confidence >= .75;
      return <li key={entity.id}><div className="academic-entity-row"><button disabled={!confirmed} aria-disabled={!confirmed} title={confirmed ? undefined : "定位未确认，已阻止跳转"} onClick={() => confirmed && jump({ pageIndex: entity.pageIndex, bbox: entity.bbox, entityId: entity.id })}>{entity.label} {entity.number}<small> · 第 {entity.pageIndex + 1} 页{confirmed ? "" : " · 未确认"}</small></button>{onPin && <button type="button" disabled={!confirmed} title={confirmed ? "固定到 Portal" : "未确认，已阻止固定"} onClick={() => confirmed && onPin(entity)}>固定</button>}</div>{entity.caption && <p className="academic-caption">{entity.caption}</p>}</li>;
    })}</ul>}
  </section>;
}
