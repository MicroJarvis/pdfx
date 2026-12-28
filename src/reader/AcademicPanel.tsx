import { useEffect, useState } from "react";
import { getDocumentOutline, type AcademicOutline } from "../ipc/academic";
import type { Document } from "../ipc/pdf";

export function AcademicPanel({ doc, jump, onClose }: { doc: Document; jump: (page: number) => void; onClose: () => void }) {
  const [outline, setOutline] = useState<AcademicOutline>();
  const [error, setError] = useState("");
  useEffect(() => { let live=true; void getDocumentOutline(doc).then(v=>live&&setOutline(v)).catch(e=>live&&setError(String(e))); return ()=>{live=false}; },[doc]);
  return <section className="academic-panel" aria-label="目录、图表与公式">
    <div className="academic-panel-head"><strong>目录与实体</strong><button onClick={onClose} aria-label="返回 Agent">AI 问答</button></div>
    {error && <p>{error}</p>}
    {!outline && !error && <p>正在读取结构…</p>}
    {outline && <><h3>目录</h3><ol>{outline.sections.map(s=><li key={s.id}><button onClick={()=>jump(s.startPage)}>{s.title}<small> · 第 {s.startPage+1} 页</small></button></li>)}</ol><h3>图表与公式</h3><ul>{outline.entities.filter(e=>e.confidence>=.75).map(e=><li key={e.id}><button onClick={()=>jump(e.pageIndex)}>{e.label} {e.number}<small> · 第 {e.pageIndex+1} 页</small></button></li>)}</ul></>}
  </section>;
}
