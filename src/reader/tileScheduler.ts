// Two in flight leaves room for transfer while the worker draws the next tile.
// Queued tiles disappear on unmount before crossing IPC.
export function scheduler() {
  let active = 0;
  const queue = new Map<HTMLCanvasElement, () => Promise<void>>();
  function pump() {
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
    const run = queue.get(canvas)!;
    queue.delete(canvas);
    active++;
    void run().finally(() => { active--; pump(); });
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
