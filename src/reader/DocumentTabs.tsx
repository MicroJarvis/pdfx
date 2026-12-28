import { useLayoutEffect, useRef } from "react";
import type { PaperRecord } from "../ipc/library";
import type { Document } from "../ipc/pdf";
import type { readingPoint } from "./layout";
import type { ReaderMode } from "./selectionMode";
import type { AnnotationTab } from "./annotations/useAnnotations";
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
