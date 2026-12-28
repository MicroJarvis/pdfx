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
export function visible(layout: Layout, box: Bounds, view: View, panes: 1 | 2 = 1, margin = box.height) {
  const scale = pointsToCss * view.zoom;
  const extent = (points: number) => Math.max(1, Math.round(points * scale * view.dpr));
  // Keep the normal page/overlay window for keyboard and Portal navigation.
  // Only speculative raster work shrinks while a region is being selected.
  const first = pageAt(layout, box.top - box.height);
  const last = pageAt(layout, box.top + 2 * box.height);
  // Tile rounding can more than double the one-screen margin on small
  // scrollports. Charge exact pixels against three viewport areas (at most
  // 96 MiB across both panes), with room for at least two whole tiles.
  const viewportBytes = box.width * box.height * view.dpr ** 2 * 4;
  let remaining = Math.min((96 << 20) / panes, Math.max(8 << 20, 3 * viewportBytes));
  const rows = layout.rows.slice(first, last + 1).map(row => {
    const left = (layout.width - row.width) / 2;
    const w = extent(row.page.width);
    const h = extent(row.page.height);
    const start = (v: number) => Math.max(0, Math.floor(v / edge) * edge);
    const x0 = start((box.left - left - 64) * w / row.width);
    const x1 = Math.min(w, (box.left + box.width - left + 64) * w / row.width);
    const y0 = start((box.top - margin - row.top) * h / row.height);
    const y1 = Math.min(h, (box.top + box.height + margin - row.top) * h / row.height);
    const tiles: Tile[] = [];
    for (let y = y0; y < y1; y += edge) {
      for (let x = x0; x < x1; x += edge) {
        const tile = { pageIndex: row.page.pageIndex, tileOrigin: [x, y], fullSize: [w, h],
          width: Math.min(edge, w - x), height: Math.min(edge, h - y) } satisfies Tile;
        remaining -= tile.width * tile.height * 4;
        tiles.push(tile);
      }
    }
    return { ...row, left, tiles };
  });
  // Apply pressure only to speculative neighbors. Even if an unusually
  // large viewport alone exceeds the target, retain every intersecting tile.
  if (remaining < 0) {
    const candidates = rows.flatMap(row => row.tiles.map(tile => {
      const [x, y] = tile.tileOrigin, [w, h] = tile.fullSize;
      const distance = Math.max(
        box.left - (row.left + (x + tile.width) * row.width / w),
        row.left + x * row.width / w - box.left - box.width,
        box.top - (row.top + (y + tile.height) * row.height / h),
        row.top + y * row.height / h - box.top - box.height);
      return { tile, distance };
    })).sort((a,b) => b.distance - a.distance);
    const dropped = new Set<Tile>();
    for (const { tile, distance } of candidates) {
      if (remaining >= 0 || distance <= 1) break;
      remaining += tile.width * tile.height * 4;
      dropped.add(tile);
    }
    for (const row of rows) row.tiles = row.tiles.filter(t => !dropped.has(t));
  }
  return rows;
}

// A marked round trip may retain one adjacent page of already painted tiles.
// Replace speculative tiles on a wholly offscreen page with the return target.
// Even a partial intersection must preserve the entire normal viewport set.
export function withReturnTiles(rows: ReturnType<typeof visible>, previous: ReturnType<typeof visible>[number], box: Bounds) {
  if (!previous.tiles.length || (previous.top < box.top + box.height && previous.top + previous.height > box.top)) return rows;
  const cost = (row: typeof previous) => row.tiles.reduce((n, t) => n + t.width * t.height * 4, 0);
  const extra = cost(previous);
  const others = rows.filter(row => row.page !== previous.page);
  if (extra > (28 << 20) || others.reduce((n, row) => n + cost(row), extra) > (96 << 20)) return rows;
  return [...others, previous].sort((a, b) => a.top - b.top);
}
