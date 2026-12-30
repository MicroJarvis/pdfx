import { invoke } from "@tauri-apps/api/core";
import type { Rect } from "../../contracts/bindings";
import type { Document } from "../ipc/pdf";
import { geometryVersion } from "../ipc/region";
import { cancelTranslation, initialTranslation, streamPackets, updateTranslation,
  type Action, type Route, type StreamKey, type Translation } from "../ipc/translate";
import type { Bounds, visible } from "./layout";

export type Block = {
  bbox: Rect; lines: Rect[]; limits?: Rect[]; turn: number; columnId?: number; columnInterval?: [number, number]; heading: boolean;
  hash: string; terms: string; cached: string | null;
};
type Plan = { geometryVersion: string; parserVersion?: string; geometryDigest?: string; pageIndex: number; route?: Route; blocks: Block[] };
type Task = { pageIndex: number; ordinal: number; route?: Route; block: Block; state: Translation };
type Binding = Pick<Document, "docId" | "docHandle" | "epoch">;

// Translation requests are independent after the page plan has been built.
// Keep enough slots occupied to hide the latency of the local Magpie gateway,
// while allowing tests and constrained devices to inject a smaller limit.
export const DEFAULT_TRANSLATION_CONCURRENCY = 6;

export function viewportPages(rows: ReturnType<typeof visible>, box: Bounds) {
  return rows.filter(r => r.top < box.top + box.height && r.top + r.height > box.top &&
    r.left < box.left + box.width && r.left + r.width > box.left).map(r => r.page.pageIndex);
}

const native = {
  plan: (binding: Binding, pageIndex: number) => invoke<Plan>("translation_page", { binding, pageIndex }),
  stream: (binding: Binding, { pageIndex, ordinal, route, block }: Task, key: StreamKey, dispatch: (a: Action) => void, retired: () => boolean) =>
    streamPackets("translate_block", { binding, pageIndex, ordinal, route, hash: block.hash, key }, key, dispatch, retired),
  cancel: cancelTranslation,
};

const identity = (block: Block, route?: Route, generation?: Pick<Plan, "parserVersion" | "geometryDigest">) =>
  JSON.stringify([route, block.hash, block.terms, generation?.parserVersion ?? "", generation?.geometryDigest ?? ""]);

// Own exactly one live grant. No pre-render row, background tab, indexed neighbour
// or superseded plan is allowed to enqueue work. SQLite is the only durable state.
export class PageQueue {
  readonly binding: Binding;
  readonly pages = new Map<number, Plan>();
  readonly errors = new Map<number, string>();
  private wanted = new Set<number>();
  private tasks = new Map<string, Task>();
  private revision = 0;
  private running = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  constructor({ docId, docHandle, epoch }: Binding, private notify: () => void, private api = native,
    private readonly concurrency = DEFAULT_TRANSLATION_CONCURRENCY) {
    this.binding = { docId, docHandle, epoch };
  }

  setViewport(indices: number[], refresh = false) {
    const revision = ++this.revision;
    clearTimeout(this.timer);
    this.wanted = new Set(indices);
    for (const page of this.pages.keys()) if (!this.wanted.has(page)) this.pages.delete(page);
    this.errors.clear();
    this.reconcile();
    const missing = indices.filter(page => refresh || !this.pages.has(page));
    if (!missing.length) return;
    // Let projection/resize settle before issuing new work. Departure is synchronous.
    const load = async (pending: number[], attempt: number) => {
      const busy: number[] = [];
      for (const index of pending) {
        if (revision !== this.revision) return;
        try {
          const plan = await this.api.plan(this.binding, index);
          if (revision !== this.revision) return;
          if (plan.geometryVersion !== geometryVersion || plan.pageIndex !== index) throw Error("PROTOCOL_ERROR");
          this.pages.set(index, plan);
        } catch (error) {
          if (revision !== this.revision) return;
          if (String(error) === "BUSY" && attempt < 80) busy.push(index);
          else this.errors.set(index, String(error));
        }
        this.reconcile();
      }
      if (busy.length) this.timer = setTimeout(() => void load(busy, attempt + 1), 125);
    };
    this.timer = setTimeout(() => void load(missing, 0), 65);
  }

  private reconcile() {
    const next = new Map<string, Task>();
    for (const pageIndex of this.wanted) {
      const plan = this.pages.get(pageIndex);
      if (!plan) continue;
      const { blocks, route } = plan;
      blocks.forEach((block, ordinal) => {
        const id = identity(block, route, plan);
        if (next.has(id)) return;
        const old = this.tasks.get(id);
        if (old && !(block.cached && old.state.phase !== "streaming") && (old.pageIndex === pageIndex || old.state.phase === "completed")) {
          next.set(id, old);
        } else {
          const state: Translation = block.cached
            ? { ...initialTranslation, phase: "completed", text: block.cached, cacheHit: true }
            : !route ? { ...initialTranslation, phase: "failed", error: "OFFLINE" } : initialTranslation;
          next.set(id, { pageIndex, ordinal, ...(route ? { route } : {}), block, state });
        }
      });
    }
    for (const [id, task] of this.tasks) {
      if (next.get(id) !== task && task.state.phase === "streaming" && task.state.key) {
        void this.api.cancel(task.state.key).catch(() => {});
      }
    }
    this.tasks = next;
    this.pump();
  }

  private pump() {
    for (const [id, task] of this.tasks) {
      if (this.running >= this.concurrency) break;
      if (task.state.phase !== "ready" || !task.route) continue;
      const key = { requestId: crypto.randomUUID(), epoch: this.binding.epoch, streamId: crypto.randomUUID() };
      task.state = updateTranslation(initialTranslation, { type: "start", key });
      this.running++;
      const dispatch = (action: Action) => {
        if (this.tasks.get(id) !== task) return;
        task.state = updateTranslation(task.state, action);
        this.notify();
      };
      void this.api.stream(this.binding, task, key, dispatch, () => this.tasks.get(id) !== task)
        .catch(e => dispatch({ type: "failure", key, error: String(e) }))
        .finally(() => { this.running--; this.pump(); });
    }
    this.notify();
  }

  entries(pageIndex: number) {
    const plan = this.pages.get(pageIndex);
    return plan?.blocks.map(block => {
      const task = this.tasks.get(identity(block, plan.route, plan))!;
      return { block, state: task.state, retry: () => { task.state = initialTranslation; this.pump(); } };
    }) ?? [];
  }

  progress() {
    const states = [...this.tasks.values()].map(t => t.state);
    return { total: states.length, done: states.filter(s => s.phase === "completed").length,
      cached: states.filter(s => s.cacheHit).length, failed: states.filter(s => s.phase === "failed").length,
      pending: this.wanted.size - this.pages.size, route: this.pages.values().next().value?.route };
  }
}
