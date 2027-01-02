import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { loadReadingState, saveReadingState, type PaperRecord } from "../ipc/library";
import type { Document } from "../ipc/pdf";
import type { readingPoint } from "./layout";
import type { ReaderMode } from "./selectionMode";
import type { AnnotationTab } from "./annotations/useAnnotations";
import { geometryVersion, parseRegion } from "../ipc/region";
import { cropRegion } from "../ipc/selection";
import type { PortalTarget } from "./EntityPortal";

export interface AgentDraft {
  question: string;
  autoTools: boolean;
}

// Only the active Viewer owns a native grant. Never cache a handle, epoch,
// selection, crop, or translation consent in a background tab.
export interface ReadingState {
  point: ReturnType<typeof readingPoint>;
  manual: number | null;
  mode: ReaderMode;
  translationMode?: "original" | "inplace" | "dual";
  sidebarMode?: "agent" | "outline" | "entities" | "annotations";
  annotations?: AnnotationTab;
  portal?: PortalTarget;
  agentOpen: boolean;
  draft: AgentDraft;
}

// Durable state contains only coordinates and scale. Crops must be requested
// again under the active grant, even when returning to a live tab.
export function portalSource({ pageIndex, bbox, title, subtitle }: PortalTarget): PortalTarget {
  return { pageIndex, bbox, title, ...(subtitle ? { subtitle } : {}) };
}

type Position = Pick<ReadingState, "point" | "manual" | "portal" | "translationMode">;

export function snapshotOf({ point, manual, portal, translationMode }: Position) {
  return { version: 1, point, manual, zoomMode: manual === null ? "fit" : "custom",
    ...(translationMode ? { translationMode } : {}),
    ...(portal ? { portal: portalSource(portal) } : {}) };
}

export function parseSnapshot(value: unknown, count: number): Position | undefined {
  if (!value || typeof value !== "object") return;
  const { version, point, manual, zoomMode, portal, translationMode } = value as ReturnType<typeof snapshotOf>;
  if (version !== 1 || !point || !Number.isInteger(point.index) || point.index < 0 || point.index >= count ||
      !Number.isFinite(point.x) || !Number.isFinite(point.y) || point.y < 0 || point.y > 1) return;
  const position: Position = { point, manual: zoomMode === "custom" && typeof manual === "number" &&
    manual >= .01 && manual <= 8 ? manual : null,
    ...(translationMode === "original" || translationMode === "inplace" || translationMode === "dual" ? { translationMode } : {}) };
  if (portal && typeof portal.title === "string") {
    try {
      const { pageIndex, bbox } = parseRegion({ geometryVersion, pageIndex: portal.pageIndex, bbox: portal.bbox }, count);
      position.portal = { pageIndex, bbox: [...bbox], title: portal.title,
        ...(typeof portal.subtitle === "string" ? { subtitle: portal.subtitle } : {}) };
    } catch { /* A bad crop must not discard a valid position. */ }
  }
  return position;
}

const writes = new Map<Document["docId"], Promise<void>>();

export function persistPosition(id: Document["docId"], position: Position, onError: () => void) {
  const state = snapshotOf(position);
  const next = (writes.get(id) ?? Promise.resolve()).then(() => saveReadingState(id, state)).catch(onError);
  writes.set(id, next);
  void next.finally(() => { if (writes.get(id) === next) writes.delete(id); });
}

export function useReopen(doc: Document, initial: ReadingState | undefined,
  setManual: (value: number | null) => void, setPortal: (value: PortalTarget | undefined) => void,
  setTranslationMode: (value: NonNullable<ReadingState["translationMode"]>) => void,
  revision: React.MutableRefObject<number>) {
  const [loaded, setLoaded] = useState<{ point?: Position["point"] } | null>(initial ? {} : null);
  useEffect(() => {
    let active = true;
    const abort = new AbortController();
    let touched = false;
    const touch = () => { touched = true; };
    const events = ["pointerdown", "keydown", "wheel"];
    events.forEach(event => window.addEventListener(event, touch, true));
    const restore = async () => {
      let source = initial?.portal;
      if (!initial) {
        await writes.get(doc.docId);
        const raw = await loadReadingState<unknown>(doc.docId).catch(() => null);
        if (!active) return;
        const state = parseSnapshot(raw, doc.pageCount);
        if (state && !touched) {
          setManual(state.manual);
          if (state.translationMode) setTranslationMode(state.translationMode);
          setLoaded({ point: state.point });
          source = state.portal;
        } else setLoaded({});
      }
      if (!source || revision.current) return;
      const target = portalSource(source);
      setPortal(target);
      try {
        const image = await cropRegion(doc, target.pageIndex, target.bbox, 288, abort.signal);
        if (active && !abort.signal.aborted && !revision.current) setPortal({ ...target, image });
      } catch {
        if (active && !revision.current) setPortal(undefined);
      }
    };
    void restore();
    return () => {
      active = false;
      abort.abort();
      events.forEach(event => window.removeEventListener(event, touch, true));
    };
  }, [doc]);
  return loaded;
}

export interface PaperTab {
  docId: Document["docId"];
  name: string;
  reading?: ReadingState;
}

export function openTab(tabs: PaperTab[], { docId, name }: Pick<Document, "docId" | "name">): PaperTab[] {
  if (tabs.some(tab => tab.docId === docId)) {
    return tabs.map(tab => tab.docId === docId ? { ...tab, name } : tab);
  }
  return [...tabs, { docId, name }];
}

interface Props {
  tabs: PaperTab[];
  papers: PaperRecord[];
  active: Document["docId"] | undefined;
  disabled: boolean;
  activate: (id?: Document["docId"]) => void;
  close: (id: Document["docId"]) => void;
}

export function DocumentTabs({ tabs, papers, active, disabled, activate, close }: Props) {
  const selected = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    selected.current?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [active]);
  return <div className="document-tabs" role="tablist" aria-label="文档">
    <button role="tab" className="library-tab" aria-selected={!active} disabled={disabled}
      onClick={() => activate()}>文献库</button>
    <div className="paper-tabs">
      {tabs.map(tab => {
        const title = papers.find(record => record.docId === tab.docId)?.title ?? tab.name;
        const current = active === tab.docId;
        return <div className="paper-tab" key={tab.docId} ref={current ? selected : null}>
          <button role="tab" aria-selected={current} title={title} data-file-name={tab.name} disabled={disabled}
            onClick={() => activate(tab.docId)}><span>{title}</span></button>
          <button className="close-tab" data-background-close={current ? undefined : ""}
            aria-label={`关闭 ${title}`} disabled={disabled}
            onClick={() => close(tab.docId)}><span aria-hidden="true">×</span></button>
        </div>;
      })}
    </div>
  </div>;
}
