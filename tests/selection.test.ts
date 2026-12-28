import { describe, expect, it } from "vitest";
import type { CropInput, TextSelection } from "../contracts/bindings";
import { geometryVersion, pageIndex } from "../src/ipc/region";
import { parseCropPreview, parseTextSelection } from "../src/ipc/selection";

const doc = { pageCount: 3 };
const bbox = [0.1, 0.2, 0.8, 0.9] as [number, number, number, number];
const quad = [[0.1, 0.2], [0.8, 0.2], [0.8, 0.9], [0.1, 0.9]] as [[number, number], [number, number], [number, number], [number, number]];

function selection(): TextSelection {
  return {
    groupId: "group-1",
    evidence: [{
      ordinal: 0,
      anchorId: "anchor-1",
      pageIndex: pageIndex(1, doc.pageCount),
      geometryVersion,
      bbox,
      quads: [quad],
      text: "selected",
    }],
  };
}

describe("selection wire parsing", () => {
  it("accepts complete text evidence and rejects malformed geometry", () => {
    expect(parseTextSelection(selection(), doc)).toEqual(selection());
    expect(() => parseTextSelection({ ...selection(), extra: true }, doc)).toThrow("PROTOCOL_ERROR");
    expect(() => parseTextSelection({
      ...selection(), evidence: [{ ...selection().evidence[0]!, bbox: [0, -1, 1, 1] }],
    }, doc)).toThrow("PROTOCOL_ERROR");
  });

  it("requires a complete crop bbox from the wire", () => {
    const input: CropInput = {
      pageIndex: pageIndex(1, doc.pageCount), geometryVersion, bbox, dpi: 288,
    };
    const data = {
      binaryId: "crop-1", mime: "image/png", byteLength: 4, width: 2, height: 2,
      pixelRect: [10, 20, 12, 22], pageIndex: input.pageIndex, geometryVersion, bbox,
    };
    expect(parseCropPreview(data, new Uint8ClampedArray(4), input, doc)).toMatchObject({
      binaryId: "crop-1", pageIndex: input.pageIndex, geometryVersion, bbox,
    });
    const { bbox: _missing, ...withoutBbox } = data;
    const rounded = [bbox[0] + Number.EPSILON, ...bbox.slice(1)];
    expect(parseCropPreview({ ...data, bbox: rounded }, new Uint8ClampedArray(4), input, doc).bbox).toEqual(rounded);
    expect(() => parseCropPreview({ ...data, bbox: [0.12, ...bbox.slice(1)] }, new Uint8ClampedArray(4), input, doc))
      .toThrow("PROTOCOL_ERROR");
    expect(() => parseCropPreview(withoutBbox, new Uint8ClampedArray(4), input, doc))
      .toThrow("PROTOCOL_ERROR");
    expect(() => parseCropPreview({ ...data, bbox: [0, 0, 0, 1] }, new Uint8ClampedArray(4), input, doc))
      .toThrow("PROTOCOL_ERROR");
  });
});
