import type { GeometryVersion, PageIndex, Rect, Region } from "../../contracts/bindings";

export const geometryVersion = "visual-normalized-v1" satisfies GeometryVersion;

export function pageIndex(index: number, pageCount: number): PageIndex {
  if (
    !Number.isInteger(pageCount) || pageCount < 1 || pageCount > 0xffff_ffff ||
    !Number.isInteger(index) || index < 0 || index >= pageCount
  ) {
    throw new RangeError("Page outside document");
  }
  return index as PageIndex;
}

function isRect(value: unknown): value is Rect {
  if (!Array.isArray(value) || value.length !== 4) return false;
  const [left, top, right, bottom] = value;
  return left < right && top < bottom &&
    value.every((v) => Number.isFinite(v) && v >= 0 && v <= 1);
}

export function parseRegion(raw: unknown, pageCount: number): Region {
  if (
    !raw || typeof raw !== "object" || Object.keys(raw).length !== 3 ||
    !("geometryVersion" in raw) || raw.geometryVersion !== geometryVersion ||
    !("pageIndex" in raw) || typeof raw.pageIndex !== "number" ||
    !("bbox" in raw) || !isRect(raw.bbox)
  ) {
    throw new TypeError("Invalid normalized region");
  }
  return { pageIndex: pageIndex(raw.pageIndex, pageCount), geometryVersion, bbox: raw.bbox };
}
