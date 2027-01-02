import { describe, expect, it, vi } from "vitest";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { geometryVersion, pageIndex } from "../src/ipc/region";
import type { EvidencePill } from "../src/ipc/selection";
import {
  cancelTranslation, documentGlossary, initialTranslation, previewTranslation, selectionFor, streamTranslation, updateTranslation, verifyTranslationVision,
  type Action, type Preview,
} from "../src/ipc/translate";
import { TranslatePanel } from "../src/reader/TranslatePanel";
import { bubblePosition } from "../src/reader/TranslateBubble";
import { layout } from "../src/reader/layout";
import { parseInlineMarkup, plainInlineText, translationFailureText } from "../src/reader/PageTranslation";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({
  invoke,
  Channel: class {
    constructor(public onmessage: (event: unknown) => void) {}
  },
}));

const doc = { epoch: 7, docHandle: "paper" };
const key = { requestId: "request", streamId: "stream", epoch: 7 };
const pill: EvidencePill = {
  id: "text_123", text: "energy", pageIndex: pageIndex(0, 1), geometryVersion,
  bbox: [0.1, 0.12, 0.3, 0.15],
};
const preview: Preview = {
  source: "energy", context: "The energy is $E=mc^2$ [1].", imageDigest: null,
  route: { slot: "primary", origin: "http://127.0.0.1:3425", modelId: "fast", protocol: "open-ai-responses" },
};
const base = { ...key, v: 1 as const };
const accepted = { ...base, seq: 0, type: "accepted" as const, data: preview.route };
const delta = { ...base, seq: 1, type: "delta" as const, data: { text: "能量" } };
const terminal = { ...base, seq: 2, type: "terminal" as const, data: { state: "completed" as const, text: "能量" } };
const started = updateTranslation(initialTranslation, { type: "start", key });
const partial = updateTranslation(updateTranslation(started, { type: "event", event: accepted }), { type: "event", event: delta });

describe("controlled translation", () => {
  it("exposes a Chinese failure reason and code for retry controls", () => {
    expect(translationFailureText("PLACEHOLDER_MISMATCH")).toBe("公式或引用占位符校验失败（错误码：PLACEHOLDER_MISMATCH）");
    expect(translationFailureText("PROTOCOL_ERROR")).toBe("译文协议校验失败（错误码：PROTOCOL_ERROR）");
  });
  it("parses balanced bold, italic and combined markers and strips malformed controls", () => {
    const markup = renderToStaticMarkup(createElement("p", null,
      parseInlineMarkup("[[PDFX_BOLD_OPEN]]粗[[PDFX_ITALIC_OPEN]]斜[[PDFX_ITALIC_CLOSE]][[PDFX_BOLD_CLOSE]]")));
    expect(markup).toContain("<strong>粗<em>斜</em></strong>");
    expect(plainInlineText("[[PDFX_BOLD_OPEN]]文本[[PDFX_BOLD_CLOSE]]")).toBe("文本");
    expect(parseInlineMarkup("[[PDFX_BOLD_OPEN]]漏闭")).toBe("漏闭");
    expect(plainInlineText("尾部 \\(" )).toBe("尾部 ");
  });
  it("normalizes drifted markers, markdown and inline math without exposing HTML", () => {
    const markup = renderToStaticMarkup(createElement("p", null,
      parseInlineMarkup("**粗** <i>斜</i> PDF_BOLD_OPEN标记PDF_BOLD_CLOSE $x_i + α$ <script>alert(1)</script>")));
    expect(markup).toContain("<strong>粗</strong>");
    expect(markup).toContain("<em>斜</em>");
    expect(markup).toContain("标记");
    expect(markup).toContain('class="katex"');
    expect(markup).toContain("&lt;script&gt;alert(1)&lt;/script&gt;");
    expect(markup).not.toContain("PDF_BOLD");
    expect(markup).not.toContain("$x_i");
  });
  it("renders the live b/i protocol and keeps inequalities and math fragments in DOM nodes", () => {
    const markup = renderToStaticMarkup(createElement("p", null,
      parseInlineMarkup("<b>粗</b> <i>斜</i> x < y, 0 < t < 1 \\(,\\) \\(−\\) \\(S\\)\\(−\\)")));
    expect(markup).toContain("<strong>粗</strong>");
    expect(markup).toContain("<em>斜</em>");
    expect(markup.match(/class=\"katex\"/g)?.length).toBeGreaterThanOrEqual(2);
    expect(markup).not.toContain("\\(");
    expect(markup).not.toContain("\\)");
    expect(markup).toContain("x &lt; y");
    expect(markup).toContain("0 &lt; t &lt; 1");
  });
  it("previews only registered selection IDs and never sends on selection", async () => {
    const selection = selectionFor(doc, [pill, { ...pill, id: "text_2" }]);
    expect(invoke).not.toHaveBeenCalled();
    invoke.mockResolvedValueOnce(preview);
    expect(await previewTranslation(selection)).toEqual(preview);
    expect(invoke).toHaveBeenCalledWith("translation_preview", { selection: { ...doc, anchors: ["text_123", "text_2"] } });
  });

  it("binds glossary changes to the visible document and version without sending PDF data", async () => {
    const binding = { ...doc, docId: `sha256:${"b".repeat(64)}` as const };
    const document = { ...binding, pages: ["unrelated"], name: "private" };
    const edit = { expectedVersion: 3, previous: "energy", replacement: null, visibleBlock: "block" };
    await documentGlossary(document, edit);
    expect(invoke).toHaveBeenLastCalledWith("document_glossary", { binding, edit });
  });

  it("clears cache metadata before a forced stream and ignores a late hit", async () => {
    const hit = { ...terminal, data: { ...terminal.data, cacheHit: true, blockHash: "block" } };
    const cached = updateTranslation(partial, { type: "event", event: hit });
    expect(cached).toMatchObject({ phase: "completed", cacheHit: true, blockHash: "block" });
    const retryKey = { ...key, streamId: "fresh", requestId: "retry" };
    const retry = updateTranslation(cached, { type: "start", key: retryKey });
    expect(retry.cacheHit).toBeUndefined();
    expect(retry.blockHash).toBeUndefined();
    expect(updateTranslation(retry, { type: "event", event: hit })).toBe(retry);
    invoke.mockImplementationOnce(async (command, { input, onEvent }) => {
      expect(command).toBe("translate_stream");
      expect(input).toMatchObject({ force: true, key: retryKey, imagePng: null });
      for (const event of [accepted, delta, terminal]) onEvent.onmessage({ ...event, ...retryKey });
    });
    await streamTranslation(selectionFor(doc, [pill]), preview, "zh", retryKey, undefined, vi.fn(), false, true);
  });

  it.each(["text", "region", "image"])("streams a %s selection with no unrelated materials", async kind => {
    const crop = kind === "text" ? undefined : new Uint8Array([1, 2, 3]);
    const selection = selectionFor(doc, [kind === "text" ? pill : { ...pill, id: "crop_1" }]);
    const shown = kind === "image" ? { ...preview, source: "", context: "", imageDigest: "digest" } : preview;
    invoke.mockImplementationOnce(async (command, { input, onEvent }) => {
      expect(command).toBe("translate_stream");
      expect(input).toEqual({ selection, preview: shown, target: "zh", key, confirmImage: kind === "image",
        imagePng: kind === "image" ? [1, 2, 3] : null });
      for (const event of [accepted, { ...delta, epoch: 6 }, delta, terminal, terminal]) onEvent.onmessage(event);
    });
    const actions: Action[] = [];
    await streamTranslation(selection, shown, "zh", key, crop, a => actions.push(a), kind === "image");
    expect(actions).toHaveLength(3);
    expect(actions.reduce(updateTranslation, started)).toMatchObject({ phase: "completed", text: "能量" });
  });

  it("switches between the bubble and panel during one stream and isolates stale IDs and epochs", () => {
    const panel = updateTranslation(partial, { type: "toggle" });
    expect(panel).toMatchObject({ view: "panel", phase: "streaming", text: "能量" });
    for (const stale of [{ epoch: 6 }, { streamId: "other" }, { requestId: "other" }]) {
      expect(updateTranslation(panel, { type: "event", event: { ...terminal, ...stale } })).toBe(panel);
    }
    const done = updateTranslation(panel, { type: "event", event: terminal });
    expect(updateTranslation(done, { type: "toggle" })).toMatchObject({ view: "bubble", phase: "completed", text: "能量" });
    expect(updateTranslation(done, { type: "event", event: delta })).toBe(done);
  });

  it("never transfers a crop during capability verification or without explicit consent", async () => {
    const crop = new Uint8Array([1,2,3]);
    const selection = selectionFor(doc, [{ ...pill, id: "crop_1", bytes: crop }]);
    const shown = { ...preview, source: "", context: "", imageDigest: "digest" };
    invoke.mockClear().mockResolvedValueOnce(false);
    expect(await verifyTranslationVision(selection, shown)).toBe(false);
    expect(invoke).toHaveBeenCalledWith("translation_vision", { selection, preview: shown });
    await expect(streamTranslation(selection, shown, "zh", key, crop, vi.fn())).rejects.toThrow("DENIED");
    await expect(streamTranslation(selection, shown, "zh", { ...key, epoch: 4 }, crop, vi.fn(), true)).rejects.toThrow("STALE_HANDLE");
    expect(invoke).toHaveBeenCalledTimes(1);
  });

  it("binds cancellation, failures and late completions to the entire key", async () => {
    for (const stale of [{ epoch: 6 }, { requestId: "old" }, { streamId: "other" }]) {
      expect(updateTranslation(partial, { type: "cancel", key: { ...key, ...stale } })).toBe(partial);
      expect(updateTranslation(partial, { type: "failure", key: { ...key, ...stale }, error: "old" })).toBe(partial);
    }
    const state = updateTranslation(partial, { type: "cancel", key });
    await cancelTranslation(key);
    expect(invoke).toHaveBeenLastCalledWith("cancel_translation", { key });
    expect(state).toMatchObject({ phase: "cancelled", text: "" });
    expect(updateTranslation(state, { type: "event", event: terminal })).toBe(state);
    expect(updateTranslation(state, { type: "start", key })).toBe(state);
    const retry = updateTranslation(state, { type: "start", key: { ...key, requestId: "retry" } });
    expect(updateTranslation(retry, { type: "cancel", key })).toBe(retry);
    expect(updateTranslation(retry, { type: "event", event: terminal })).toBe(retry);
  });

  it("discards damaged or out-of-order translations", () => {
    const failed = updateTranslation(partial, { type: "event", event: { ...terminal,
      data: { state: "failed", code: "PLACEHOLDER_MISMATCH", fallback: preview.source } } });
    expect(failed).toMatchObject({ phase: "failed", text: "", error: "PLACEHOLDER_MISMATCH" });
    expect(updateTranslation(partial, { type: "event", event: { ...terminal, seq: 5 } }).phase).toBe("failed");
  });

  it("anchors above or below without moving the PDF and escapes model output", () => {
    const pages = layout([{ width: 450, height: 600, pageIndex: pill.pageIndex, geometryVersion,
      pdfRotate: 0, userUnit: 1, mediaBox: [0, 0, 450, 600], cropBox: [0, 0, 450, 600] }], 1, 640, 680);
    const box = { width: 640, height: 680, left: 0, top: 0 };
    const before = JSON.stringify({ pages, box });
    expect(bubblePosition(pill, pages, box, false).top).toBeGreaterThan(100);
    expect(bubblePosition({ ...pill, bbox: [0.8, 0.7, 0.9, 0.8] }, pages, box, false).bottom).toBeGreaterThan(0);
    const markup = renderToStaticMarkup(createElement(TranslatePanel, { original: "$x$", result: "<img src='remote'>" }));
    expect(markup).toContain("&lt;img");
    expect(markup).not.toContain("<img");
    expect(JSON.stringify({ pages, box })).toEqual(before);
  });
});
