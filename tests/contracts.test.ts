import { isDocId, shortDigest } from "../src/ipc/pdf";
import { describe, expect, it } from "vitest";
import type { IpcError, Terminal } from "../contracts/bindings";
import { geometryVersion, pageIndex, parseRegion } from "../src/ipc/region";
import vectors from "./contracts.json";

describe("physical pages", () => {
  it("accepts the first and last representable pages", () => {
    expect(pageIndex(0, 1)).toBe(0);
    expect(pageIndex(0xffff_fffe, 0xffff_ffff)).toBe(0xffff_fffe);
  });

  it.each([[0, 0], [1, 1], [-1, 1], [0.5, 1], [0, 1.5], [0, 2 ** 32], [NaN, 2]])(
    "rejects index %s for count %s",
    (index, count) => expect(() => pageIndex(index, count)).toThrow(RangeError),
  );
});

describe("shared wire vectors", () => {
  it("round-trips valid regions including G1", () => {
    for (const region of vectors.validRegions) {
      expect(parseRegion(region, region.pageIndex + 1)).toEqual(region);
    }
  });

  it("rejects positional regions and object versions even on page zero", () => {
    const malformed = vectors.invalidRegions.filter(
      (region) => Array.isArray(region) || typeof region.geometryVersion !== "string",
    );
    expect(malformed).toHaveLength(2);
    for (const region of malformed) expect(() => parseRegion(region, 1)).toThrow(TypeError);
  });

  it("rejects invalid pages, versions, view fields and rectangles", () => {
    for (const region of vectors.invalidRegions) expect(() => parseRegion(region, 3)).toThrow();
    for (const v of [NaN, Infinity, -Infinity, "1"]) {
      expect(() => parseRegion({ pageIndex: 0, geometryVersion, bbox: [0, 0, 1, v] }, 1)).toThrow();
    }
  });

  it("matches Rust IPC errors and cancellation terminal data", () => {
    const error: IpcError = {
      code: "RATE_LIMITED", phase: "start_agent", retryable: true, retryAfterMs: 1500,
    };
    const terminal: Terminal = { state: "cancelled", code: "CANCELLED", partial: true };
    expect(error).toEqual(vectors.error);
    expect(terminal).toEqual(vectors.cancelled);
  });
});

import { cursor, isEnvelope, isTerminal } from "../src/ipc/stream";

it("keeps the exact next frame pending across all rejected envelopes", () => {
  const first = vectors.first;
  if (!isEnvelope(first)) throw new Error();
  const accept = cursor(first);
  expect(accept(first)).toBe(true);
  for (const frame of vectors.rejected) expect(accept(frame)).toBe(false);
  expect(accept({ ...first, seq: 1 })).toBe(true);
});

it("rejects impossible terminal records", () => {
  for (const record of vectors.invalidTerminals) expect(isTerminal(record)).toBe(false);
  expect(isTerminal(vectors.cancelled)).toBe(true);
  // @ts-expect-error cancellation cannot be a failure
  const invalid: Terminal = { state: "failed", code: "CANCELLED", partial: false };
  expect(isTerminal(invalid)).toBe(false);
});

it("requires the canonical wire identity and displays only the digest prefix", () => {
  const id = vectors.docId;
  if (!isDocId(id)) throw new Error("invalid fixture");
  expect(shortDigest(id)).toBe("426377988a1ac61f");
  for (const invalid of vectors.invalidDocIds) expect(isDocId(invalid)).toBe(false);
});

it("forbids codes on completed records even through a variable", () => {
  const extra = { state: "completed", partial: false, code: "TIMEOUT" } as const;
  // @ts-expect-error completed records never carry a code
  const invalid: Terminal = extra;
  expect(isTerminal(invalid)).toBe(false);
});

import { validateSlotSelection, visualCapability } from "../src/ipc/magpie";

it("keeps the two Magpie slots independent and preserves unknown vision", () => {
  const catalogue = { data: [{ id: "primary", modalities: { input: ["text", "image"] } }, { id: "quick" }] };
  const settings = { primary: { modelId: "primary", protocol: "open-ai-responses" as const }, translation: { modelId: "quick", protocol: null } };
  validateSlotSelection(settings, catalogue);
  expect(visualCapability(catalogue.data[0]!)).toBe("supported");
  expect(visualCapability({ id: "output-only", modalities: { input: ["text"], output: ["image"] } })).toBe("unsupported");
  expect(visualCapability(catalogue.data[1]!)).toBe("unknown");
  expect(visualCapability({ id: "null-modalities", modalities: null })).toBe("unknown");
  expect(() => validateSlotSelection({ ...settings, translation: { modelId: "missing", protocol: null } }, catalogue)).toThrow(TypeError);
});
