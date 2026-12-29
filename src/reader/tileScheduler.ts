// Two in flight leaves room for transfer while the worker draws the next tile.
// Queued tiles disappear on unmount before crossing IPC.
export function scheduler() {
  let active = 0;
  const queue = new Map<HTMLCanvasElement, () => Promise<void>>();
  function pump(afterLongTask = false) {
    if (active >= 2 || !queue.size) return;
    // Read each candidate at most once. Prefer the actual scrollport, even
    // when the toolbar, dock or paired translation narrows the visible area.
    let canvas: HTMLCanvasElement | undefined;
    let best = Infinity;
    for (const candidate of queue.keys()) {
      const viewport = candidate.closest(".viewport");
      if (!viewport || !candidate.isConnected) {
        queue.delete(candidate);
        continue;
      }
      const r = candidate.getBoundingClientRect();
      const v = viewport.getBoundingClientRect();
      // A slow paint may finish after the scrollport has already moved
      // but before its scroll event and the next React commit. Do not
      // launch work beyond visible()'s maximum one-screen prefetch band.
      // Retain the queue entry until unmount or a new layout/scroll.
      if (!viewport.clientHeight || !viewport.clientWidth ||
          r.bottom < v.top - viewport.clientHeight - 1 ||
          r.top > v.top + 2 * viewport.clientHeight + 1) continue;
      const distance = Math.max(r.top - v.top - viewport.clientHeight, v.top - r.bottom,
        r.left - v.left - viewport.clientWidth, v.left - r.right);
      if (distance < best) {
        best = distance;
        canvas = candidate;
      }
    }
    // Keep one slot available for visible work while prefetching.
    if (!canvas || (active && best >= 0)) return;
    // A slow upload can leave input queued behind the promise reaction.
    // Yield one event-loop turn before speculative IPC, then measure again.
    // Visible work and normal completions never wait for this timer.
    if (afterLongTask && best >= 0) {
      setTimeout(pump, 0);
      return;
    }
    const run = queue.get(canvas)!;
    queue.delete(canvas);
    active++;
    const start = performance.now();
    void run().finally(() => { active--; pump(performance.now() - start >= 50); });
  }
  const enqueue = (canvas: HTMLCanvasElement, run: () => Promise<void>) => {
    queue.set(canvas, run);
    queueMicrotask(pump);
    return () => queue.delete(canvas);
  };
  return Object.assign(enqueue, {
    refresh() {
      if (queue.size) queueMicrotask(pump);
    },
  });
}

// Only blank, detached surfaces may be reused. The owning Viewer sets a
// budget after charging its active tiles. Never keep a document or a bitmap
// response in the queue, or share canvases between document handles.
export class TileSurfaces {
  private free: HTMLCanvasElement[] = [];
  private budget = 0;
  private used = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;

  limit(bytes: number) {
    this.budget = Math.max(0, Math.min(16 << 20, bytes));
    while (this.free.length > 8 || this.used > this.budget) {
      const canvas = this.free.shift()!;
      this.used -= canvas.width * canvas.height * 4;
      canvas.width = canvas.height = 0;
    }
    if (!this.free.length) clearTimeout(this.timer);
  }

  take(width: number, height: number) {
    const index = this.free.findIndex(c => c.width === width && c.height === height);
    if (index < 0) return document.createElement("canvas");
    const canvas = this.free.splice(index, 1)[0]!;
    this.used -= width * height * 4;
    if (!this.free.length) clearTimeout(this.timer);
    return canvas;
  }

  release(canvas: HTMLCanvasElement) {
    canvas.remove();
    const bytes = canvas.width * canvas.height * 4;
    if (!canvas.dataset.view || !bytes || bytes > this.budget) {
      canvas.width = canvas.height = 0;
      return;
    }
    delete canvas.dataset.view;
    canvas.getContext("2d")!.clearRect(0, 0, canvas.width, canvas.height);
    this.free.push(canvas);
    this.used += bytes;
    this.limit(this.budget);
    clearTimeout(this.timer);
    this.timer = setTimeout(() => {
      const previous = this.budget;
      this.limit(0);
      this.budget = previous;
    }, 3000);
  }
}
