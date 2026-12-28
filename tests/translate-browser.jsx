import { saveAgentMessages } from "../src/ipc/agent";
import { geometryVersion } from "../src/ipc/region";
import { Reader } from "../src/reader/Reader";
import { createRoot } from "react-dom/client";
import "../src/reader/reader.css";

const docId = "sha256:" + "a".repeat(64);
const cropBox = [0, 0, 450, 1000];
const page = { pageIndex: 0, geometryVersion, cropBox, mediaBox: cropBox, userUnit: 1, pdfRotate: 0, width: 450, height: 1000 };
const route = { origin: "http://127.0.0.1:3425", slot: "translation", modelId: "Mock", protocol: "open-ai-responses" };
const png = Uint8Array.from(atob("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="), c => c.charCodeAt(0));
const sends = [], cancels = [], checks = [];
let vision = false, pendingCrop, finish = false;
let glossaryVersion = 0;
let terms = [{ sourceTerm: "baseline", targetTerm: "基线", caseSensitive: false, wholeWord: true, origin: "builtin", updatedAt: 1 }];
const edits = [];

function packet(key, data, bytes = []) {
  const header = new TextEncoder().encode(JSON.stringify({ envelope: { ...key, seq: 1 },
    ok: true, error: null, terminal: { state: "completed", partial: false }, data }));
  const result = new Uint8Array(4 + header.length + bytes.length);
  new DataView(result.buffer).setUint32(0, header.length);
  result.set(header, 4);
  result.set(bytes, 4 + header.length);
  return result.buffer;
}

window.isTauri = true;
window.__TAURI_INTERNALS__ = {
  transformCallback: () => 1,
  async invoke(cmd, args = {}) {
    const { key, input, selection, onEvent } = args;
    switch (cmd) {
      case "document_epoch": return 6;
      case "open_document": return packet(key, { docHandle: "doc", docId, name: "Test", pageCount: 1, lastPageIndex: 0, pages: [page] });
      case "paper_library_list": return [];
      case "paper_library_update_progress": case "cancel_stream": return;
      case "render_page": return new Promise(() => {});
      case "index_viewport": return { ready: true, pages: 1, error: null };
      case "magpie_probe": return { hello: { version: "mock" } };
      case "magpie_models": return { data: [] };
      case "magpie_load_settings": return { primary: {}, translation: {} };
      case "list_backlinks": return ["reply"];
      case "select_text": return packet(key, { groupId: "group", evidence: [{ ordinal: 0, anchorId: "text_sample",
        pageIndex: 0, geometryVersion, bbox: [.2, .13, .34, .16], text: "The proof follows.", quads: [] }] });
      case "crop_region":
        await pendingCrop;
        return packet(key, { pageIndex: 0, geometryVersion, binaryId: "crop_sample", mime: "image/png",
          width: 1, height: 1, byteLength: png.length, pixelRect: [0, 0, 1, 1], bbox: input.bbox }, png);
      case "translation_preview": return { route, context: "", ...(selection.anchors[0] === "crop_sample"
        ? { source: "", imageDigest: "digest" } : { source: "The proof follows.", imageDigest: null }) };
      case "translation_vision": checks.push(args); return vision;
      case "document_glossary": {
        check(args.binding.docId === docId && args.binding.docHandle === "doc" && args.binding.epoch === selectionEpoch,
          "wrong glossary binding");
        const { edit } = args;
        if (edit) {
          check(edit.expectedVersion === glossaryVersion, "wrong glossary version");
          edits.push(edit);
          terms = terms.filter(term => term.sourceTerm !== edit.previous);
          if (edit.replacement) terms.unshift({ ...edit.replacement, origin: "user", updatedAt: 2 });
          glossaryVersion++;
        }
        const affected = glossaryVersion === 1 && edit?.visibleBlock === "hash";
        return { terms, glossaryVersion, invalidated: affected ? 1 : 0, visibleInvalidated: affected };
      }
      case "translate_stream":
        sends.push(input);
        onEvent.onmessage({ v: 1, ...input.key, seq: 0, type: "accepted", data: route });
        onEvent.onmessage({ v: 1, ...input.key, seq: 1, type: "delta", data: { text: "证明如下。" } });
        if (finish) {
          onEvent.onmessage({ v: 1, ...input.key, seq: 2, type: "terminal",
            data: { state: "completed", text: "证明如下。", blockHash: "hash", cacheHit: !input.force } });
          return;
        }
        return new Promise(() => {});
      case "cancel_translation": cancels.push(key); return true;
      default: throw new Error(cmd);
    }
  },
};

let selectionEpoch;
function fill(label, text) {
  const field = document.querySelector(`input[aria-label="${label}"]`);
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(field, text);
  field.dispatchEvent(new Event("input", { bubbles: true }));
}

const find = selector => document.querySelector(selector);
const rect = selector => find(selector).getBoundingClientRect();
const button = text => [...document.querySelectorAll("button")].find(el => el.textContent === text);
const wait = () => new Promise(resolve => setTimeout(resolve, 60));
function check(value, message) { if (!value) throw new Error(message); }
async function click(el) {
  if (typeof el === "string") el = button(el) ?? find(el);
  el.click();
  await wait();
}
async function measure() {
  window.dispatchEvent(new Event("resize"));
  await wait();
}
async function escape() {
  window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
  await wait();
  check(button("浏览").ariaPressed === "true" && !find(".translate-box"), "Escape did not restore browse");
}
function cancelled() {
  check(!find(".translate-box") && sends.length === cancels.length &&
    JSON.stringify(cancels) === JSON.stringify(sends.map(s => s.key)), "wrong or missing cancellation");
}
async function pointer(region, distance) {
  const overlay = find(region ? ".page-overlay" : ".selection-strip-overlay");
  overlay.setPointerCapture = () => {}; // Synthetic pointers lack a UA capture target.
  const { left, top } = rect(".viewport");
  for (const [type, d] of [["pointerdown", 0], ["pointerup", distance]]) {
    overlay.dispatchEvent(new PointerEvent(type, { bubbles: true, clientX: left + 90 + d, clientY: top + 90 + d }));
  }
  await click(overlay);
}
async function select(region) {
  await click(region ? "框选" : "划词");
  await pointer(region, 35);
  check(find(".translate-bubble.compact"), "no entry after " + (region ? "crop" : "text"));
  const entry = find(".translate-bubble .translate-primary");
  const box = entry.getBoundingClientRect();
  check(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2) === entry, "selection entry blocked");
  await click(entry);
}
function geometry() {
  const pdf = rect(".pdf-pane"), panel = rect(".translate-panel"), agent = rect(".agent-dock");
  check(pdf.width > 0 && panel.width > 0 && agent.width > 0 && Math.abs(pdf.right - panel.left) < 1 &&
    pdf.top === panel.top && pdf.bottom === panel.bottom, "PDF and translation must be adjacent");
  check(rect(".paper-library").right <= pdf.left && rect("nav").bottom <= panel.top &&
    (agent.left >= panel.right || agent.top >= panel.bottom), "library, toolbar or Agent overlap");
  const link = rect(".page-backlink");
  check(link.right <= pdf.right && link.left >= pdf.left &&
    document.elementFromPoint(link.x + link.width / 2, link.y + link.height / 2) === find(".page-backlink"), "backlink obstructed");
}

async function run() {
  saveAgentMessages(docId, [{ id: "reply", role: "assistant", text: "Reply", createdAt: 1 }]);
  createRoot(find("#root")).render(<Reader />);
  await wait();
  await click(".open");
  await click("Agent");
  await measure();
  const viewport = find(".viewport");
  viewport.scrollTop = 16;
  await measure();
  const zoom = viewport.dataset.zoom, center = viewport.scrollLeft + viewport.clientWidth / 2;
  await select(false);
  await click("确认翻译");
  await click("对照翻译");
  await measure();
  geometry();
  check(viewport.dataset.zoom === zoom && viewport.scrollTop === 16 &&
    Math.abs(viewport.scrollLeft + viewport.clientWidth / 2 - center) <= 1, "changed zoom or reading point");
  check(find(".translate-panel").textContent.includes("证明如下。") && sends.length === 1, "lost stream");
  let focused = false;
  find("#agent-message-reply").scrollIntoView = () => { focused = true; };
  await click(".page-backlink");
  check(focused, "backlink did not focus Agent message");
  cancelled();
  await measure();
  check(viewport.dataset.zoom === zoom && viewport.scrollTop === 16, "position lost on close");
  await escape();
  await select(false);
  await click("确认翻译");
  await escape();
  cancelled();
  await select(true);
  check(find(".translate-box canvas") && find(".translate-box [role=alert]").textContent.includes("未确认") &&
    button("确认翻译").disabled, "unsupported crop not blocked");
  await escape();
  vision = true;
  await select(true);
  check(checks.length === 2 && checks.every(args => !JSON.stringify(args).includes("imagePng")) &&
    button("确认翻译").disabled && sends.length === 2, "unconfirmed image transmission");
  await click(".translate-consent input");
  await click("确认翻译");
  check(sends.length === 3 && sends[2].confirmImage && sends[2].imagePng.join() === png.join(), "wrong image");
  await click("取消翻译");
  check(button("重新翻译").disabled && !find(".translate-consent input").checked, "reused image consent");
  await click(".translate-consent input");
  await click("重新翻译");
  await click("对照翻译");
  await escape();
  cancelled();
  await click(".translate-pill");
  await click("确认翻译");
  await escape();
  cancelled();
  await select(false);
  await click("确认翻译");
  await pointer(false, 0);
  cancelled();
  check(sends.length === 6 && cancels.length === 6, "missing stream");
  await click("框选");
  let release;
  pendingCrop = new Promise(resolve => { release = resolve; });
  await pointer(true, 35);
  await escape();
  release();
  await wait();
  check(!find(".translate-box"), "late crop reopened a dismissed translation");
  finish = true;
  await select(false);
  await click("确认翻译");
  selectionEpoch = sends.at(-1).selection.epoch;
  check(find(".translate-cache").textContent.includes("缓存命中") && !sends.at(-1).force, "missing cache badge");
  await click("对照翻译");
  await click(".translate-glossary summary");
  await measure();
  geometry();
  check(find(".translate-glossary").textContent.includes("内置"), "missing builtins");
  fill("原词", "proof");
  fill("译法", "证明");
  await wait();
  await click("添加术语");
  check(edits.length === 1 && edits[0].previous === null && edits[0].replacement.targetTerm === "证明" &&
    find(".translate-glossary").textContent.includes("1 条关联缓存已失效") &&
    find(".translate-cache").textContent.includes("待刷新") && sends.length === 7, "bad invalidation or unsolicited refresh");
  await click("刷新关联段落");
  check(sends.length === 8 && sends.at(-1).force && find(".translate-cache").textContent.includes("新译文"), "refresh missed");
  await click('[aria-label="编辑 proof"]');
  fill("原词", "Test");
  fill("译法", "测试");
  await click(".term-controls input");
  await click("保存修改");
  check(edits[1].previous === "proof" && edits[1].replacement.caseSensitive && edits[1].replacement.sourceTerm === "Test",
    "editing lost match options");
  await click('[aria-label="删除 Test"]');
  check(edits[2].previous === "Test" && !edits[2].replacement && !find('[aria-label="编辑 Test"]') &&
    find(".translate-glossary").textContent.includes("0 条关联缓存已失效") && sends.length === 8, "delete triggered inference");
  await click("重新翻译");
  check(sends.length === 9 && sends.at(-1).force && sends.at(-1).key.streamId !== sends[7].key.streamId, "did not force new stream");
  await escape();
  document.body.dataset.result = "pass";
}
run().catch(error => { document.body.dataset.result = String(error); });
