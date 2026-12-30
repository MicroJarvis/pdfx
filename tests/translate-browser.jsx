import { mixedPage } from "./mixed-page";
import { pageFixture } from "./page-fixture";
import { loadAgentMessages, saveAgentMessages } from "../src/ipc/agent";
import { geometryVersion } from "../src/ipc/region";
import { Reader } from "../src/reader/Reader";
import { act } from "react";
import { createRoot } from "react-dom/client";
import "../src/reader/reader.css";
import "../src/reader/translate.css";
import "katex/dist/katex.min.css";

const docId = "sha256:" + "a".repeat(64);
const otherId = "sha256:" + "b".repeat(64);
const papers = [
  { docId, title: "Alpha", fileName: "first.pdf", pageCount: 3, pageIndex: 0, pathExists: true },
  { docId: otherId, title: "Beta", fileName: "second.pdf", pageCount: 4, pageIndex: 2, pathExists: true },
];
const anchorTest = location.search === "?anchors";
const anchors = Array.from({ length: 20 }, (_, i) => ({
  anchorId: (i % 2 ? "image" : "text") + i, docId, pageIndex: 1 + Math.floor(i / 2),
  geometryVersion, bbox: i % 2 ? [.6,.81,.72,.9] : [.2,.89,.32,.92],
  parserVersion: "paper", textFingerprint: "fixture", epoch: 7,
}));
let epoch = 6, pick = docId;
let lastBacklinks;

function newSnapshot(anchorId, epoch, pageIndex) {
  return { anchorId, docId, pageIndex, epoch, geometryVersion, bbox:[.2,.89,.32,.92],
    parserVersion:"paper", textFingerprint:"fixture" };
}

// Layout tests need an actual eligible message behind the page-zero badge.
function pageReply(id, epoch) {
  const snapshot = newSnapshot(id, epoch, 0);
  return { id, role:"assistant", text:"Reply", createdAt:1,
    citations:[{ evidenceId:id, state:"valid", snapshot, startByte:0, endByte:5 }] };
}
let mixed, cropCount = 0;
const diagnostic = ["?scan", "?corrupt"].includes(location.search);
let discovery = "ready", releaseCatalogue;
let endpoint = null, endpointProbe = "ready", endpointSaveCalls = [];
const discoveryCalls = [];
const opened = [], closed = [], turns = [], stopped = [], progress = [];
const cropBox = [0, 0, 450, 1000];
const page = { pageIndex: 0, geometryVersion, cropBox, mediaBox: cropBox, userUnit: 1, pdfRotate: 0, width: 450, height: 1000 };
const route = { origin: "http://127.0.0.1:3425", slot: "translation", modelId: "Mock", protocol: "open-ai-responses" };
const png = Uint8Array.from(atob("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="), c => c.charCodeAt(0));
const sends = [], cancellable = [], cancels = [], checks = [];
let finishStream;
let sourceText = "The proof follows.";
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

const full = location.search === "?pages" ? pageFixture(packet, geometryVersion, route) : undefined;
if (full) papers[0].pageCount = 73;
window.IS_REACT_ACT_ENVIRONMENT = true;
window.isTauri = true;
window.__TAURI_INTERNALS__ = {
  transformCallback: () => 1,
  async invoke(cmd, args = {}) {
    const { key, input, selection, onEvent } = args;
    if (mixed) {
      if (cmd === "render_page") return mixed.raster(key, args.args);
      if (cmd === "translation_page") return mixed.plan;
    }
    if (full) {
      if (cmd === "render_page") return full.raster(key, args.args);
      if (cmd === "document_glossary") return full.glossary(args);
      if (cmd === "translation_page") return full.plan(args);
      if (cmd === "translate_block") return full.stream(args);
      if (cmd === "cancel_translation") return full.cancel(key);
      if (["magpie_probe", "magpie_models"].includes(cmd)) full.probe();
    }
    switch (cmd) {
      case "annotations": return { data:{ docId:opened.at(-1).docId, revision:0, annotations:[] }, recovered:false, backupFailed:false };
      case "document_epoch": return epoch;
      case "open_document": {
        const record = papers.find(p => p.docId === (args.docId ?? pick));
        if (!record) throw new Error("CANCELLED");
        const doc = { docHandle: "doc-" + (++epoch), docId: record.docId, name: record.fileName,
          pageCount: record.pageCount, lastPageIndex: record.pageIndex,
          pages: Array.from({ length: record.pageCount }, (_, pageIndex) => ({ ...page, pageIndex })) };
        if (mixed) Object.assign(doc,mixed.doc);
        if (full && doc.docId === docId) {
          saveAgentMessages(docId, [...loadAgentMessages(docId), pageReply("layout-" + key.epoch, key.epoch)]);
        }
        opened.push({ ...doc, epoch: key.epoch });
        return packet(key, doc);
      }
      case "close_document": closed.push(args); epoch++; return;
      case "plugin:event|listen": return 1;
      case "paper_library_directories": return [];
      case "paper_library_save_state": localStorage.setItem(args.docId, JSON.stringify(args.state)); return;
      case "paper_library_load_state": return JSON.parse(localStorage.getItem(args.docId));
      case "paper_library_list": return structuredClone(papers);
      case "paper_library_archive_root": return "/tmp/pdfx-library";
      case "paper_library_open_archive": return;
      case "paper_library_edit_metadata": papers.find(p => p.docId === args.docId).title = args.edit.title.trim(); return;
      case "paper_library_remove": papers.splice(papers.findIndex(p => p.docId === args.docId), 1); return;
      case "paper_library_update_progress":
        progress.push(args);
        papers.find(p => p.docId === args.docId).pageIndex = args.pageIndex;
        return;
      case "cancel_stream": return;
      case "agent_stream": {
        const { streamId, epoch, requestId } = input;
        const delta = (seq, text) => onEvent.onmessage({ v: 1, streamId, epoch, requestId, seq, type: "delta", data: { text } });
        if (discovery === "disconnected") throw "OFFLINE";
        turns.push({ input, delta });
        if (anchorTest) {
          const anchorId = "current" + turns.length;
          const snapshot = newSnapshot(anchorId, epoch, 1);
          turns.at(-1).snapshot = snapshot;
          const marker = "[[cite:" + anchorId + "]]";
          delta(0, "New " + marker);
          onEvent.onmessage({ v:1, streamId, epoch, requestId, seq:1, type:"grounding", data:{ citations:[
            { evidenceId:anchorId, state:"valid", snapshot, startByte:4, endByte:4+marker.length },
          ] } });
          onEvent.onmessage({ v:1, streamId, epoch, requestId, seq:2, type:"terminal",
            data:{state:"completed", partial:false} });
          return;
        }
        if (discovery === "retry") {
          delta(0, "Partial");
          return new Promise(resolve => {
            turns.at(-1).stop = () => {
              onEvent.onmessage({ v:1, streamId, epoch, requestId, seq:1, type:"terminal",
                data:{state:"cancelled",code:"CANCELLED",partial:true} });
              resolve();
            };
          });
        }
        delta(0, "Only Alpha");
        return new Promise(() => {});
      }
      case "magpie_cancel_stream":
        stopped.push(args.streamId);
        turns.find(t => t.input.streamId === args.streamId)?.stop?.();
        return true;
      case "render_page": return new Promise(() => {});
      case "index_viewport": if (diagnostic) {
        const scan = location.search === "?scan";
        return { ready:true, pages:3, scannedPages:scan ? 3 : 0, error:null, diagnostics:{
          0:{ kind:scan ? "scan" : "corrupted", hint:scan ? "扫描页" : "corrupted · 文字层损坏", corrupted:scan ? 0 : 2, hidden:0,imagePercent:scan ? 100 : 0 }
        }};
      }
      return { ready: true, pages: 1, error: null };
      case "magpie_probe": {
        discoveryCalls.push(cmd);
        if (args.manual && endpointProbe === "offline") throw "OFFLINE";
        if (args.manual && endpointProbe === "wrong") throw "WRONG_SERVICE";
        const origin = args.manual ?? endpoint ?? "http://127.0.0.1:3425";
        return { origin, source: args.manual ? "Manual" : endpoint ? "Custom" : "Default", hello: { version: "mock" } };
      }
      case "magpie_models":
        discoveryCalls.push(cmd);
        if (discovery === "hold") await new Promise(resolve => { releaseCatalogue = resolve; });
        if (discovery === "offline") throw "OFFLINE";
        if (discovery === "empty") return { data: [] };
        if (discovery === "retry") return {data:[{id:"Mock"},{id:"Light"}]};
        if (endpoint === "localhost:4100") return { data: [{ id: "Fresh", native_endpoints: ["/v1/responses"] }] };
        return { data: [{ id: "Mock", ...(diagnostic ? {modalities:{input:["image","text"]}} : {}), native_endpoints: ["/v1/responses"] }] };
      case "magpie_load_settings": return discovery === "retry"
        ? { primary:{modelId:"Mock",protocol:"open-ai-responses"},translation:{modelId:"Light",protocol:"open-ai-chat-completions"},endpoint }
        : { primary: {}, translation: {}, endpoint };
      case "magpie_save_settings":
        endpoint = args.settings.endpoint ?? null;
        endpointSaveCalls.push(endpoint);
        return;
      case "resolve_anchor": {
        const snapshot = anchors.find(a => a.anchorId === args.anchorId) ??
          turns.find(t => t.snapshot?.anchorId === args.anchorId)?.snapshot;
        return snapshot?.epoch === key.epoch ? { state:"valid", snapshot } : { state:"stale" };
      }
      case "list_backlinks": if (anchorTest) {
        if (opened.at(-1).docId !== docId) return [];
        const ids = anchors.filter(a => a.pageIndex === args.pageIndex).map(a => a.anchorId);
        if (args.pageIndex === 1) {
          ids.push(...turns.map(t => t.input.messageId));
          lastBacklinks = { handle:args.docHandle, epoch:key.epoch, ids };
        }
        return ids;
      }
        return opened.at(-1).docId === docId && args.pageIndex === 0 ? [full ? "layout-" + key.epoch : "reply"] : [];
      case "select_text": return packet(key, { groupId: "group", evidence: [{ ordinal: 0, anchorId: "text_sample",
        pageIndex: 0, geometryVersion, bbox: [.2, .13, .34, .16], text: sourceText, quads: [] }] });
      case "crop_region":
        cropCount++;
        await pendingCrop;
        return packet(key, { pageIndex: 0, geometryVersion, binaryId: "crop_sample", mime: "image/png",
          width: 1, height: 1, byteLength: png.length, pixelRect: [0, 0, 1, 1], bbox: input.bbox }, png);
      case "translation_preview": return { route, context: "", ...(selection.anchors[0] === "crop_sample"
        ? { source: "", imageDigest: "digest" } : { source: sourceText, imageDigest: null }) };
      case "translation_vision": checks.push(args); return vision;
      case "document_glossary": {
        check(args.binding.docId === docId && args.binding.docHandle === opened[0].docHandle && args.binding.epoch === selectionEpoch,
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
        cancellable.push(input.key);
        return new Promise(resolve => {
          finishStream = () => {
            onEvent.onmessage({ v: 1, ...input.key, seq: 2, type: "delta", data: { text: "完成。" } });
            onEvent.onmessage({ v: 1, ...input.key, seq: 3, type: "terminal", data: { state: "completed", text: "证明如下。完成。" } });
            resolve();
          };
        });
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
// Chrome's virtual timers may advance before React's queued work runs.
// Flush the commits, effects and mock IPC microtasks at every interaction.
const wait = () => act(async () => { await new Promise(resolve => setTimeout(resolve, 90)); });
function check(value, message) { if (!value) throw new Error(message); }
async function click(el) {
  if (typeof el === "string") el = button(el) ?? find(el);
  await act(async () => el.click());
  await wait();
}
async function measure() {
  await act(async () => window.dispatchEvent(new Event("resize")));
  await wait();
}
async function escape() {
  await act(async () => window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" })));
  await wait();
  check(button("浏览").ariaPressed === "true" && !find(".translate-box"), "Escape did not restore browse");
}
function cancelled() {
  check(!find(".translate-box") && cancellable.length === cancels.length &&
    JSON.stringify(cancels) === JSON.stringify(cancellable), "wrong or missing cancellation");
}
async function pointer(region, distance) {
  const overlay = find(region ? ".page-overlay" : ".selection-strip-overlay");
  overlay.setPointerCapture = () => {}; // Synthetic pointers lack a UA capture target.
  const { left, top } = rect(".viewport");
  await act(async () => {
    for (const [type, d] of [["pointerdown", 0], ["pointerup", distance]]) {
      overlay.dispatchEvent(new PointerEvent(type, { bubbles: true, clientX: left + 90 + d, clientY: top + 90 + d }));
    }
    overlay.click();
  });
  await wait();
}
async function select(region) {
  await click(region ? "框选" : "划词");
  await pointer(region, 35);
  check(find(".translate-bubble.compact"), "no entry after " + (region ? "crop" : "text"));
  const entry = find(".translate-bubble .translate-primary");
  const box = entry.getBoundingClientRect();
  check(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2) === entry, "selection entry blocked");
  await click(entry);
  const bubble = rect(".translate-bubble"), pdf = rect(".pdf-pane");
  check(bubble.top >= pdf.top && bubble.bottom <= pdf.bottom && bubble.left >= pdf.left &&
    bubble.right <= pdf.right, "translation bubble escaped PDF pane");
}
function geometry() {
  const pdf = rect(".pdf-pane"), panel = rect(".translate-panel"), agent = rect(".agent-dock");
  check(pdf.width > 0 && panel.width > 0 && agent.width > 0 && Math.abs(pdf.right - panel.left) < 1 &&
    pdf.top === panel.top && pdf.bottom === panel.bottom, "PDF and translation must be adjacent");
  check(!find(".paper-library") && rect("nav").bottom <= panel.top && pdf.width >= 320 &&
    (innerWidth > 900 ? agent.right <= pdf.left : agent.top >= panel.bottom), "library, toolbar or Agent overlap");
  const link = rect(".page-backlink");
  check(link.right <= pdf.right && link.left >= pdf.left &&
    document.elementFromPoint(link.x + link.width / 2, link.y + link.height / 2) === find(".page-backlink"), `backlink obstructed link ${link.left},${link.top},${link.right} pdf ${pdf.left},${pdf.top},${pdf.right} hit ${document.elementFromPoint(link.x + link.width / 2, link.y + link.height / 2)?.className} top ${find(".viewport").scrollTop}`);
}

async function type(selector, value) {
  const field = find(selector);
  Object.getOwnPropertyDescriptor(Object.getPrototypeOf(field), "value").set.call(field, value);
  await act(async () => field.dispatchEvent(new Event("input", { bubbles: true })));
  await wait();
}

async function dock() {
  const separator = find(".pane-resizer");
  const width = () => rect(".agent-dock").width;
  const key = async key => {
    await act(async () => separator.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, key })));
    await wait();
  };
  const drag = async target => {
    let captured = false;
    separator.setPointerCapture = () => { captured = true; };
    for (const [type, x] of [["pointerdown", width()], ["pointermove", target], ["pointerup", target]]) {
      await act(async () => separator.dispatchEvent(new PointerEvent(type, { bubbles: true, clientX: x + 4 })));
      await wait();
    }
    check(captured, "resizer missed pointer capture");
  };
  const persisted = () => JSON.parse(localStorage.getItem("pdfx.agent-pane.width.v1"));
  check(rect(".tab-bar").bottom <= rect("nav").top && rect("nav").bottom <= rect(".viewport").top, "toolbar overlap");
  if (innerWidth <= 900) {
    check(width() === innerWidth && !separator.offsetWidth && rect(".viewport").bottom <= rect(".agent-dock").top &&
      !persisted(), "narrow layout or desktop preference overwritten");
  } else {
    check(width() === 390 && rect(".agent-dock").left === 0, "default left dock");
    await drag(430);
    check(width() === 430 && persisted().width === 430 && persisted().version === 1, "drag right");
    await drag(355);
    check(width() === 355, "drag left");
    await key("ArrowRight");
    check(width() === 371, "keyboard right");
    await key("ArrowLeft");
    check(width() === 355, "keyboard left");
    await drag(0);
    check(width() === 280, "min Agent");
    await drag(innerWidth);
    check(Math.abs(width() - Math.min(innerWidth * 0.65, innerWidth - 329)) < .1 &&
      rect(".viewport").width >= 320, "max Agent or min PDF");
    await act(async () => separator.dispatchEvent(new MouseEvent("dblclick", { bubbles: true })));
    await wait();
    check(width() === 390 && persisted().width === 390, "reset dock");
    await key("ArrowRight");
  }
  await click("配置");
  const settings = rect(".agent-settings-panel"), agent = rect(".agent-dock");
  document.body.dataset.geometry = [innerWidth,innerHeight,settings.top,settings.bottom,agent.top,agent.bottom,settings.width,find(".agent-settings-panel").scrollWidth].join(",");
  check(!find(".agent-compose") && settings.height > 0 && settings.left >= agent.left && settings.right <= agent.right &&
    settings.top >= rect(".agent-header").bottom && settings.bottom <= agent.bottom &&
    find(".agent-settings-panel").scrollWidth <= settings.width, `settings overflow settings ${settings.left},${settings.top},${settings.right},${settings.bottom} header ${rect(".agent-header").bottom} dock ${agent.top},${agent.bottom} scroll ${find(".agent-settings-panel").scrollWidth}`);
  await click("返回对话");
}

async function tabs() {
  const tabCount = () => document.querySelectorAll(".document-tabs [role=tab]").length;
  const current = () => find(".document-tabs [role=tab][aria-selected=true]").textContent;
  check(tabCount() === 2 && current() === "Alpha", "file open");
  await click("清空");
  await click('[title="原始大小"]');
  const viewport = find(".viewport");
  viewport.scrollTop = 1550;
  await measure();
  check(find("nav span").textContent === "2 / 3", "did not reach second page");
  await type("textarea", "Question A");
  await click("发送");
  await select(false);
  await click("确认翻译");
  const first = opened[0], turn = turns[0];
  check(turn.input.sessionId === "session-" + docId && turn.input.docHandle === first.docHandle &&
    turn.input.epoch === first.epoch && turn.input.autoTools === false, "wrong session grant");
  pick = otherId;
  await click(".open");
  await measure();
  cancelled();
  check(stopped.length === 1 && stopped[0] === turn.input.streamId, "Agent stream not cancelled");
  turn.delta(1, "late event");
  await wait();
  check(tabCount() === 3 && current() === "Renamed" && !find(".context-pill, .page-backlink, #agent-message-reply") &&
    !find(".agent-messages").textContent.includes("Alpha"), "leaked document state");
  check(find("nav span").textContent === "3 / 4" && button("适应页宽").ariaPressed === "true" &&
    progress.filter(p => p.docId === otherId).every(p => p.pageIndex === 2), "initial progress overwritten");
  if (innerWidth > 900) check(rect(".agent-dock").width === 406, "lost width after switch");
  await type("textarea", "Draft B");
  await click("配置");
  check(!find(".agent-toggle input").checked, "Beta inherited a tool grant");
  await click(".agent-toggle input");
  await click("返回对话");
  check(find(".agent-header").textContent.includes("仅当前文档"), "explicit Beta grant not active");
  await click("Alpha");
  await measure();
  check(current() === "Alpha" && find("nav span").textContent === "2 / 3" &&
    find(".viewport").scrollTop === 1550 && find(".viewport").dataset.zoom === "1" &&
    button("适应页宽").ariaPressed === "false" && button("划词").ariaPressed === "true", "lost reading state");
  check(find("#agent-message-reply") && find(".agent-messages").textContent.includes("Only Alpha") &&
    !find(".agent-messages").textContent.includes("late event") && !find("textarea").value &&
    !loadAgentMessages(otherId).length && !find(".context-pill"), "Agent transcript or evidence isolation");
  check(find(".agent-header").textContent.includes("工具读取关闭"), "other tab changed Alpha tool permission");
  check(opened.at(-1).epoch > first.epoch && opened.at(-1).docHandle !== first.docHandle, "grant reused");
  await click("Alpha");
  check(opened.length === 3, "active tab reopened");
  await click(".open");
  check(tabCount() === 3 && current() === "Renamed" && find("textarea").value === "Draft B" &&
    button("适应页宽").ariaPressed === "true", "picker duplicate or lost draft");
  check(find(".agent-header").textContent.includes("工具读取关闭"), "old grant survived a new native handle");
  pick = null;
  await click(".open");
  check(current() === "Renamed" && find("textarea").value === "Draft B", "picker cancellation");
  await click("文献库");
  check(!find(".viewport") && closed.at(-1).docHandle === opened.at(-1).docHandle &&
    find("tbody").textContent.includes("第 2 / 3 页"), "library release or page progress");
  await click("tbody .paper-library-open");
  check(tabCount() === 3 && current() === "Alpha" && find(".viewport").scrollTop === 1550, "library duplicate");
  await click('[aria-label="关闭 Renamed"]');
  check(tabCount() === 2 && current() === "Alpha", "inactive close");
  await click('[aria-label="关闭 Alpha"]');
  check(tabCount() === 1 && current() === "文献库" && !find(".close-tab") && papers.length === 2, "active close");
  await click("tbody .paper-library-open");
  await click("文献库");
  await click('[aria-label="从文献库移除 Alpha"]');
  check(papers.length === 1 && tabCount() === 1 && !find("tbody").textContent.includes("Alpha") &&
    find("tbody").textContent.includes("Renamed"), "remove record and stale tab");
}

// The separate pointer fixture drives the actual close buttons and splitter
// via Chromium input. Only document loading and translation IPC are mocked.
async function pointerFixture() {
  if (anchorTest) {
    papers[0].pageCount = 11;
    saveAgentMessages(docId, anchors.flatMap((snapshot,i) => [
      { id:"question"+i, role:"user", text:"Question " + i, createdAt:2*i+1 },
      { id:snapshot.anchorId, role:"assistant", createdAt:2*i+2,
      text:"Answer " + i + " [[cite:" + snapshot.anchorId + "]] [[cite:forged]]",
      citations:[{ evidenceId:snapshot.anchorId, state:"valid", snapshot, startByte:9, endByte:23+snapshot.anchorId.length },
        { evidenceId:"forged", state:"missing", startByte:24+snapshot.anchorId.length, endByte:39+snapshot.anchorId.length }],
    }]));
  }
  if (location.search === "?sidebar") saveAgentMessages(docId, [pageReply("reply", 7)]);
  await act(async () => createRoot(find("#root")).render(<Reader />));
  await click(".open");
  const closeEvents = [];
  for (const type of ["pointerdown", "pointerup", "click"]) {
    document.addEventListener(type, event => {
      if (event.isTrusted && event.target.closest(".close-tab")) closeEvents.push(type + ":" + event.target.tagName);
    }, true);
  }
  window.fixture = {
    closeEvents, dock, ...full?.controls,
    async translateSamples() {
      const viewport = find("main.viewport");
      viewport.scrollTop = 68;
      await measure();
      finish = vision = true;
      const position = () => [viewport.scrollTop, viewport.scrollLeft, viewport.dataset.zoom, find("nav span").textContent];
      const origin = position();
      for (const source of ["The proof follows.", "Compare the proof with measurements. ".repeat(40).trim(), ""]) {
        sourceText = source;
        await select(!source);
        if (!source) await click(".translate-consent input");
        else check(find(".translate-box").textContent.includes(source), "source mismatch");
        await click("确认翻译");
        const box = find(".translate-box");
        check(box.textContent.includes("证明如下。") && !box.textContent.includes("正在翻译") &&
          !box.querySelector('[role="alert"]'), "translation incomplete");
        await escape();
        await measure();
        check(viewport === find("main.viewport") && JSON.stringify(position()) === JSON.stringify(origin), "position changed");
      }
      return [sends.length, cancels.length, sends[2].confirmImage, origin[0]];
    },
    async crop() { await pointer(true, 35); },
    async discoverVision() { await click("配置"); await click("返回对话"); },
    crops: () => cropCount,
    async loadMixed(data, rgba) {
      const old = find("main.viewport");
      mixed = mixedPage(data, rgba, route, packet);
      // The mock progress writer looks up the opened document's digest.
      // A missing record raises a 33px error banner until the next refresh.
      pick=mixed.doc.docId;
      if (!papers.some(p=>p.docId===pick)) papers.push({
        docId:pick, title:"Raster", fileName:"raster.pdf", pageCount:1, pageIndex:0, pathExists:true,
      });
      await click(".open");
      check(find("main.viewport") !== old, "wrong raster document");
    },
    compare: (...images) => mixed.compare(...images),
    typeQuestion: value => type("textarea", value),
    async attach() { await select(false); await click("配置"); await click("检测 Magpie 连接与模型"); await click("返回对话"); },
    async changeSlot() {
      await click("配置");
      const slot = find(".agent-controls select");
      const disabled = slot.disabled;
      if (!disabled) {
        slot.value = "translation";
        await act(async () => slot.dispatchEvent(new Event("change",{bubbles:true})));
      }
      await click("返回对话");
      return disabled;
    },
    async endpointConfig(value, mode = "ready") {
      endpointProbe = mode;
      if (!find(".agent-settings-panel")) await click("配置");
      await type('[aria-label="Magpie 地址"]', value);
      await click("保存地址");
      return {
        endpoint,
        saves: [...endpointSaveCalls],
        models: [...( [...document.querySelectorAll(".agent-controls select")]
          .find(select => select.textContent.includes("请选择模型"))?.options ?? [])].map(option => option.value),
        source: [...document.querySelectorAll(".agent-config-section .agent-setting-row")]
          .find(row => row.textContent.includes("EndpointSource"))?.querySelector("strong")?.textContent,
        status: find(".agent-config-section .agent-setting-row strong")?.textContent,
        notice: find('[role="alert"]')?.textContent ?? find(".agent-status-notice")?.textContent ?? null,
      };
    },
    discovery(value) { discovery = value; },
    release() { releaseCatalogue(); },
    expireGrant() { epoch++; },
    agent() {
      const { docHandle, docId, epoch } = opened.at(-1);
      return { docHandle, docId, epoch, discoveryCalls, turns: turns.map(t => t.input),
        question: find("textarea")?.value, disabled: find(".agent-compose [type=submit]")?.disabled,
        notice: find(".agent-status-notice")?.textContent };
    },
    async editTerm() {
      await click("术语表");
      await click(".page-dialog[open] summary");
      fill("原词", "Learning");
      fill("译法", "学习");
      await wait();
      await click("添加术语");
      await click(".page-dialog[open] form button");
    },
    pageLinks() {
      const saved = loadAgentMessages(docId).flatMap(m => (m.citations ?? [])
        .filter(c => c.snapshot?.pageIndex === 1).map(c => [m.id, c.snapshot.epoch, c.snapshot.anchorId]));
      return { raw:lastBacklinks, saved };
    },
    async openPair() {
      pick = otherId;
      await click(".open");
      await click("Alpha");
    },
    async translate(panel) {
      closeEvents.length = 0;
      await click("浏览");
      await select(false);
      await click("确认翻译");
      if (panel) await click("对照翻译");
    },
    async finish() { await act(async () => finishStream()); },
    async toggle() { await click(find(".translate-panel") ? "返回气泡" : "对照翻译"); },
    status() {
      const key = sends.at(-1).key;
      return {
        active: find('[role="tab"][aria-selected="true"]').textContent,
        beta: Boolean(button("Beta")),
        view: find(".translate-panel") ? "panel" : find(".translate-bubble") ? "bubble" : "closed",
        completed: Boolean(button("复制译文") && find(".translate-box")?.textContent.includes("证明如下。完成。")),
        stream: key.streamId,
        count: cancels.length,
        cancels: cancels.filter(k => JSON.stringify(k) === JSON.stringify(key)).length,
      };
    },
    widths() {
      const slider = find(".pane-resizer");
      return [rect(".agent-dock").width, Number(slider.ariaValueNow), Number(slider.ariaValueMax),
        rect(".pdf-pane").width, JSON.parse(localStorage.getItem("pdfx.agent-pane.width.v1"))?.width];
    },
  };
}

async function run() {
  saveAgentMessages(docId, [pageReply("reply", 7)]);
  await act(async () => createRoot(find("#root")).render(<Reader />));
  await wait();
  check(find('[role=tab]').textContent === "文献库" && find('[role=tab]').ariaSelected === "true" &&
    !find(".close-tab") && rect(".paper-library").width === innerWidth, "library not fixed first or full width");
  check(find(".library-tools").textContent.includes("2 篇") && find("tbody").textContent.includes("第 3 / 4 页"), "missing library progress");
  await type("input[type=search]", "SECOND.PDF");
  check(document.querySelectorAll("tbody tr").length === 1 && button("Beta"), "search by basename");
  await click('[aria-label="编辑文献信息 Beta"]');
  await type('dialog input[aria-label="标题"]', "  Renamed  ");
  await click("保存信息");
  await type("input[type=search]", "renamed");
  check(button("Renamed") && !button("Alpha"), "saved title search");
  await click(".open");
  check(find(".agent-dock"), "missing persistent Agent");
  await measure();
  await dock();
  await measure();
  const viewport = find(".viewport");
  viewport.scrollTop = 16;
  await measure();
  check(viewport.scrollTop === 16, `before select ${viewport.scrollTop}`);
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
  await act(async () => release());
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
  await measure();
  finish = false;
  await tabs();
  document.body.dataset.result = "pass";
}
(anchorTest || full || diagnostic || ["?pointer","?sidebar"].includes(location.search) ? pointerFixture() : run()).catch(error => { document.body.dataset.result = String(error); });
