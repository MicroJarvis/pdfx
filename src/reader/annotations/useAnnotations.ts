import { useEffect, useState, useSyncExternalStore } from "react";
import type { AgentStoredMessage } from "../../ipc/agent";
import type { Document } from "../../ipc/pdf";
import type { EvidencePill } from "../../ipc/selection";
import { annotations, answerNote, selectionNote, type Annotation, type AnnotationView, type AnswerSource } from "./model";

interface State extends AnnotationView {
  reply?: Awaited<ReturnType<typeof annotations>> | undefined;
  pending?: string | undefined;
  source?: AnswerSource | undefined;
  error?: string;
}

// The tab outlives its Viewer and native grant. A completion updates this
// particular session even if another tab is mounted or this tab was closed.
export class AnnotationTab {
  readonly id = crypto.randomUUID();
  private state: State;
  private listeners = new Set<() => void>();

  constructor(docId: Document["docId"]) { this.state = { docId }; }
  read = () => this.state;
  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  };
  patch = (changes: Partial<State>) => {
    this.state = { ...this.state, ...changes };
    if ("draft" in changes && !changes.draft) delete this.state.source;
    this.listeners.forEach(notify => notify());
  };
}

export function useAnnotations(doc: Document, initial: AnnotationTab | undefined, show: () => void) {
  const [tab] = useState(() => initial?.read().docId === doc.docId ? initial : new AnnotationTab(doc.docId));
  const view = useSyncExternalStore(tab.subscribe, tab.read);
  const { reply, error, pending } = view;
  const [revision, refresh] = useState(0);
  const items = reply?.data.annotations ?? [];
  const patch = tab.patch;

  useEffect(() => {
    if (tab.read().pending) return;
    let active = true;
    patch({ error: "", reply: undefined });
    void annotations(doc).then(result => {
      if (active) patch({ reply: result });
    }).catch(() => {
      if (active) patch({ error: "无法读取本地批注，仍可阅读 PDF。" });
    });
    return () => { active = false; };
  }, [doc, revision, tab, patch]);

  async function commit(note: Annotation, remove = false) {
    const state = tab.read();
    if (!state.reply || state.pending || (!remove && state.draft !== note)) return;
    const requestId = crypto.randomUUID();
    patch({ pending: requestId, error: "" });
    const remaining = state.reply.data.annotations.filter(item => item.id !== note.id);
    try {
      const result = await annotations(doc, {
        ...state.reply.data, annotations: remove ? remaining : [note, ...remaining],
      }, { tabId: tab.id, requestId, source: state.source });
      const current = tab.read();
      if (current.pending !== requestId || current.docId !== result.data.docId) return;
      if (remove) {
        const page = remaining.some(item => item.anchors.some(a => a.pageIndex === current.page)) ? current.page : undefined;
        patch({ reply: result, page, selected: current.selected === note.id ? undefined : current.selected });
      } else if (current.draft === note) {
        patch({ reply: result, draft: undefined, selected: note.id, page: undefined, color: undefined });
      } else {
        patch({ reply: result });
      }
    } catch (reason) {
      if (tab.read().pending === requestId) patch({ error: String(reason) === "CONFLICT"
        ? "批注已更改，请重新加载后核对草稿。" : "未能保存批注，请重试。" });
    } finally {
      if (tab.read().pending === requestId) patch({ pending: undefined });
    }
  }

  const canAdd = Boolean(reply && !pending && !view.draft);
  return {
    tab, doc, view, patch, items, saving: !!pending, canAdd, commit, error, ready: !!reply,
    retry: () => refresh(n => n + 1),
    notice: reply?.backupFailed ? "批注已保存，但备份未更新。" :
      reply?.recovered ? "已恢复可用批注，请核对内容。" : "",
    selection(pill: EvidencePill) {
      patch({ draft: selectionNote(pill) });
      show();
    },
    async answer(message: AgentStoredMessage, page: number) {
      if (tab.read().pending || tab.read().draft) return;
      const requestId = crypto.randomUUID();
      patch({ pending: requestId });
      show();
      const { note, source } = await answerNote(doc, page, message);
      if (tab.read().pending !== requestId) return;
      patch({ draft: note, source, pending: undefined });
      if (!note.manual) void commit(note);
    },
  };
}

export type AnnotationController = ReturnType<typeof useAnnotations>;
