import { useEffect, useState } from "react";
import type { AgentStoredMessage } from "../../ipc/agent";
import type { Document } from "../../ipc/pdf";
import type { EvidencePill } from "../../ipc/selection";
import { annotations, answerNote, selectionNote, type Annotation, type AnnotationView } from "./model";

type Reply = Awaited<ReturnType<typeof annotations>>;

// Viewer is keyed by the native grant. Keep only local editing/navigation
// state in the tab. Reload committed annotations on every new grant.
export function useAnnotations(doc: Document, initial: AnnotationView | undefined, show: () => void) {
  const [view, setView] = useState<AnnotationView>(initial?.docId === doc.docId ? initial : { docId: doc.docId });
  const [reply, setReply] = useState<Reply>();
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [revision, refresh] = useState(0);
  const patch = (changes: Partial<AnnotationView>) => setView(old => ({ ...old, ...changes }));
  const items = reply?.data.annotations ?? [];

  useEffect(() => {
    let active = true;
    setError("");
    setReply(undefined);
    void annotations(doc).then(result => {
      if (active) setReply(result);
    }).catch(() => {
      if (active) setError("无法读取本地批注，仍可阅读 PDF。");
    });
    return () => { active = false; };
  }, [doc, revision]);

  async function commit(note: Annotation, remove = false) {
    if (!reply || saving) return;
    setSaving(true);
    setError("");
    const remaining = items.filter(item => item.id !== note.id);
    try {
      const result = await annotations(doc, {
        ...reply.data, annotations: remove ? remaining : [note, ...remaining],
      });
      setReply(result);
      if (remove) {
        const page = remaining.some(item => item.anchors.some(a => a.pageIndex === view.page)) ? view.page : undefined;
        patch({ page, selected: view.selected === note.id ? undefined : view.selected });
      } else {
        patch({ draft: undefined, selected: note.id, page: undefined, color: undefined });
      }
    } catch (reason) {
      setError(String(reason) === "CONFLICT" ? "批注已更改，请重新加载后核对草稿。" : "未能保存批注，请重试。");
    } finally {
      setSaving(false);
    }
  }

  const canAdd = Boolean(reply && !saving && !view.draft);
  return {
    doc, view, patch, items, saving, canAdd, commit, error, ready: !!reply,
    retry: () => refresh(n => n + 1),
    notice: reply?.backupFailed ? "批注已保存，但备份未更新。" :
      reply?.recovered ? "已恢复可用批注，请核对内容。" : "",
    selection(pill: EvidencePill) {
      patch({ draft: selectionNote(pill) });
      show();
    },
    answer(message: AgentStoredMessage, page: number) {
      const note = answerNote(doc, page, message);
      patch({ draft: note });
      show();
      void commit(note);
    },
  };
}

export type AnnotationController = ReturnType<typeof useAnnotations>;
