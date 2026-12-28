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

export function layout(pages: Page[], zoom: number, viewportWidth: number, viewportHeight = 0) {
  const scale = pointsToCss * zoom;
  // Short end pages need room to reach the viewport center.
  const padding = (page: Page) => {
    const height = page.height * scale;
    return height < viewportHeight ? Math.max(gap, viewportHeight / 2 - Math.min(gap, height / 2)) : gap;
  };
  let top = padding(pages[0]!);
  let width = viewportWidth;
  const rows = pages.map(page => {
    const row = { page, top, height: page.height * scale, width: page.width * scale };
    width = Math.max(width, row.width + gap * 2);
    top += row.height + gap;
    return row;
  });
  const height = top - gap + padding(pages.at(-1)!);
  // Keep the native track below WebKit's layout limit. Only scroll travel
  // is compressed. Visible page sizes and tile offsets stay in CSS pixels.
  const track = Math.min(16_000_000, Math.ceil(height));
  const travel = Math.max(0, height - viewportHeight);
  const ratio = Math.max(1, travel / Math.max(1, track - viewportHeight));
  const logical = (scroll: number) => Math.max(0, Math.min(travel, scroll * ratio));
  const physical = (y: number) => Math.max(0, Math.min(travel, y)) / ratio;
  return { rows, width, height, track, logical, physical };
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

export function readingPoint(pages: Layout, box: Bounds) {
  const y = pages.logical(box.top) + box.height / 2;
  const index = pageAt(pages, y);
  const row = pages.rows[index]!;
  return {
    index,
    x: (box.left + (box.width - pages.width) / 2) / row.width,
    y: Math.max(0, Math.min(1, (y - row.top) / row.height)),
  };
}

export function project(pages: Layout, box: Bounds, point: ReturnType<typeof readingPoint>) {
  const row = pages.rows[point.index]!;
  return {
    top: pages.physical(row.top + point.y * row.height - box.height / 2),
    left: (pages.width - box.width) / 2 + point.x * row.width,
  };
}

// Integer scrollTop rounds in track pixels. A single step can span several
// logical pixels, so keep the exact center only when the native readback
// matches the requested projection and that center was reachable.
export function projectedPoint(pages: Layout, box: Bounds, point?: ReturnType<typeof readingPoint>) {
  const actual = readingPoint(pages, box);
  if (point && actual.index === point.index) {
    const row = pages.rows[point.index]!;
    if (Math.abs(point.x - actual.x) * row.width < 1) actual.x = point.x;
    const y = row.top + point.y * row.height - box.height / 2;
    if (y >= 0 && y <= pages.height - box.height && Math.round(pages.physical(y)) === box.top) {
      actual.y = point.y;
    }
  }
  return actual;
}

// Only materialize the viewport and nearby tiles. Scroll offsets and zoom
// are display inputs and never become part of a persistent region.
export function visible(layout: Layout, box: Bounds, view: View) {
  const scale = pointsToCss * view.zoom;
  const extent = (points: number) => Math.max(1, Math.round(points * scale * view.dpr));
  const first = pageAt(layout, box.top - box.height);
  const last = pageAt(layout, box.top + 2 * box.height);
  return layout.rows.slice(first, last + 1).map(row => {
    const left = (layout.width - row.width) / 2;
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
