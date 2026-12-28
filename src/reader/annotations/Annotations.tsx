import { useState } from "react";
import { answerBody } from "../evidenceText";
import { SafeMarkdown } from "../AgentSidebar";
import { kinds, pageNote, palette, type Anchor, type Annotation, type Color } from "./model";
import type { AnnotationController } from "./useAnnotations";
import "./annotations.css";

const colors = Object.keys(palette) as Color[];

function Editor({ state, note }: { state: AnnotationController; note: Annotation }) {
  const change = (value: Partial<Annotation>) => state.patch({ draft: { ...note, ...value } });
  const confirm = note.manual && !state.items.some(item => item.id === note.id);
  const requiresText = note.kind === "note" || note.kind === "answer";
  return <fieldset className="annotation-editor" disabled={state.saving}>
    <legend>{kinds[note.kind]}{note.manual && " · 手动锚定"} · P{note.anchors[0]!.pageIndex + 1}</legend>
    {confirm && <p>没有可核实的引用。请确认将此回答手动锚定到第 {note.anchors[0]!.pageIndex + 1} 页，或取消保存。</p>}
    <div className="annotation-row" role="group" aria-label="批注颜色">
      {colors.map(color => <button key={color} aria-pressed={note.color === color}
        onClick={() => change({ color })}><i style={{ backgroundColor: palette[color][1] }} />{palette[color][0]}</button>)}
    </div>
    {note.excerpt && <blockquote>{note.excerpt}</blockquote>}
    <textarea aria-label="Markdown 笔记" autoFocus rows={4} value={note.body} placeholder="Markdown 笔记"
      onChange={event => change({ body: event.target.value })} />
    {note.body && <SafeMarkdown source={note.body} />}
    <div className="annotation-row">
      <button className="open" disabled={!state.ready || (requiresText && !note.body.trim())}
        onClick={() => void state.commit(note)}>{state.saving ? "保存中…" : confirm ? `确认手动锚定到 P${note.anchors[0]!.pageIndex + 1}` : "保存批注"}</button>
      <button onClick={() => state.patch({ draft: undefined })}>取消</button>
    </div>
  </fieldset>;
}

export function AnnotationPanel({ state, current, jump }: {
  state: AnnotationController; current: number; jump: (anchor: Anchor) => void;
}) {
  const { view, items, patch } = state;
  const [deleting, setDeleting] = useState<string>();
  const pages = [...new Set(items.flatMap(item => item.anchors.map(anchor => anchor.pageIndex)))].sort((a, b) => a - b);
  const visible = items.filter(item => (!view.color || item.color === view.color) &&
    (view.page === undefined || item.anchors.some(anchor => anchor.pageIndex === view.page)));
  return <div className="annotations" aria-label="本地批注">
    <div className="annotation-row">
      <strong>批注</strong><small>{visible.length} / {items.length}</small>
      <button disabled={!state.canAdd} onClick={() => patch({ draft: pageNote(state.doc, current) })}>＋ P{current + 1} 笔记</button>
    </div>
    {state.error && <div role="alert">{state.error}<button disabled={state.saving} onClick={state.retry}>重新加载</button></div>}
    {state.notice && <p role="status">{state.notice}</p>}
    {view.draft && <Editor state={state} note={view.draft} />}
    <div className="annotation-row">
      <select aria-label="按页筛选" value={view.page ?? ""}
        onChange={event => patch({ page: event.target.value ? Number(event.target.value) : undefined })}>
        <option value="">全部页面</option>
        {pages.map(index => <option key={index} value={index}>第 {index + 1} 页</option>)}
      </select>
      <select aria-label="按颜色筛选" value={view.color ?? ""}
        onChange={event => patch({ color: event.target.value as Color || undefined })}>
        <option value="">全部颜色</option>
        {colors.map(color => <option key={color} value={color}>{palette[color][0]}色</option>)}
      </select>
    </div>
    {state.ready && !visible.length && <p>{items.length ? "没有匹配的批注。" : "划词或框选后，在材料卡片中添加批注。也可直接为当前页写笔记。"}</p>}
    {visible.map(item => <article key={item.id} aria-current={view.selected === item.id}
      style={{ borderLeftColor: palette[item.color][1] }}>
      <div className="annotation-row">
        <b>{kinds[item.kind]}{item.manual && " · 手动锚定"}</b>
        {item.anchors.map((anchor, i) => <button key={i} title={answerBody(anchor.citation?.quote ?? "") || "定位到原文"}
          onClick={() => { patch({ selected: item.id }); jump(anchor); }}>P{anchor.pageIndex + 1}</button>)}
      </div>
      {item.excerpt && <blockquote>{item.excerpt}</blockquote>}
      {item.body && <SafeMarkdown source={item.body} />}
      <div className="annotation-row">
        <button disabled={!state.canAdd} onClick={() => { setDeleting(undefined); patch({ draft: item, selected: item.id }); }}>编辑</button>
        {deleting === item.id
          ? <><button disabled={!state.canAdd} onClick={() => { setDeleting(undefined); void state.commit(item, true); }}>确认删除</button>
            <button onClick={() => setDeleting(undefined)}>取消</button></>
          : <button disabled={!state.canAdd} onClick={() => setDeleting(item.id)}>删除</button>}
      </div>
    </article>)}
  </div>;
}

// The viewBox spans the visual page in normalized coordinates. Glyph quads
// keep their native winding at all four PDF rotations, including vertical text.
function pathFor({ bbox: [l, t, r, b], quads }: Anchor) {
  return quads.length ? quads.map(quad => "M" + quad.map(p => p.join(",")).join("L") + "Z").join("")
    : `M${l},${t}H${r}V${b}H${l}Z`;
}

export function AnnotationLayer({ state, page }: { state: AnnotationController; page: number }) {
  const { draft, selected } = state.view;
  const marks = draft ? [draft, ...state.items.filter(note => note.id !== draft.id)] : state.items;
  return <svg className="annotation-layer" aria-hidden="true" viewBox="0 0 1 1" preserveAspectRatio="none">
    {marks.map(note => {
      const active = note.id === selected || note.id === draft?.id;
      const color = palette[note.color][1];
      const text = note.kind === "highlight";
      return note.anchors.map((anchor, i) => {
        if (anchor.pageIndex !== page) return null;
        const wholePage = note.kind === "note" || (note.kind === "answer" && !anchor.citation);
        if (wholePage && !active) return null;
        return <path key={note.id + "-" + i} data-selected={active} data-kind={note.kind}
          d={pathFor(anchor)} fill={color} fillOpacity={text ? 0.43 : wholePage ? 0.04 : 0.14}
          stroke={active ? "#146250" : text ? "none" : color} strokeWidth={wholePage ? 6 : text ? 1 : 2}
          vectorEffect="non-scaling-stroke" />;
      });
    })}
  </svg>;
}
