import type { Page, Tile, View } from "../ipc/pdf";

const gap = 20;
const edge = 1024;
export const pointsToCss = 96 / 72;

export interface Bounds {
  width: number;
  height: number;
  left: number;
  top: number;
}

export function layout(pages: Page[], zoom: number, viewportWidth: number) {
  const scale = pointsToCss * zoom;
  let top = gap;
  let width = viewportWidth;
  const rows = pages.map(page => {
    const row = { page, top, height: page.height * scale, width: page.width * scale };
    width = Math.max(width, row.width + gap * 2);
    top += row.height + gap;
    return row;
  });
  return { rows, width, height: top };
}

export type Layout = ReturnType<typeof layout>;

export function pageAt({ rows }: Layout, y: number) {
  let low = 0, high = rows.length - 1;
  while (low < high) {
    const middle = (low + high) >>> 1;
    const row = rows[middle]!;
    if (row.top + row.height + gap / 2 < y) low = middle + 1;
    else high = middle;
  }
  return low;
}

// Only materialize the viewport and nearby tiles. Scroll offsets and zoom
// are display inputs and never become part of a persistent region.
export function visible(layout: Layout, box: Bounds, view: View) {
  const scale = pointsToCss * view.zoom * view.dpr;
  const first = pageAt(layout, box.top - box.height);
  const last = pageAt(layout, box.top + 2 * box.height);
  return layout.rows.slice(first, last + 1).map(row => {
    const left = (layout.width - row.width) / 2;
    // Match Rust across decimal IPC round trips near integral dimensions.
    const extent = (points: number) => Math.max(1, Math.ceil(points * scale - 1e-7));
    const w = extent(row.page.width);
    const h = extent(row.page.height);
    const start = (v: number) => Math.max(0, Math.floor(v / edge) * edge);
    const x0 = start((box.left - left - 64) * w / row.width);
    const x1 = Math.min(w, (box.left + box.width - left + 64) * w / row.width);
    const y0 = start((box.top - box.height - row.top) * h / row.height);
    const y1 = Math.min(h, (box.top + 2 * box.height - row.top) * h / row.height);
    const tiles: Tile[] = [];
    for (let y = y0; y < y1; y += edge) {
      for (let x = x0; x < x1; x += edge) {
        tiles.push({ pageIndex: row.page.pageIndex, tileOrigin: [x, y], fullSize: [w, h],
          width: Math.min(edge, w - x), height: Math.min(edge, h - y) });
      }
    }
    return { ...row, left, tiles };
  });
}
