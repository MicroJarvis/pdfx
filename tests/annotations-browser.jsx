import { act } from "react";
import { createRoot } from "react-dom/client";
import { saveAgentMessages } from "../src/ipc/agent";
import { geometryVersion } from "../src/ipc/region";
import { Reader } from "../src/reader/Reader";
import "../src/reader/reader.css";

const alpha = "sha256:" + "a".repeat(64), beta = "sha256:" + "b".repeat(64);
const papers = [alpha, beta].map((docId, i) => ({ docId, title: i ? "Beta" : "Alpha",
  fileName: i ? "B.pdf" : "A.pdf", pageCount: 4, pageIndex: 0, pathExists: true }));
const pages = [0, 90, 180, 270].map((pdfRotate, pageIndex) => ({
  pageIndex, pdfRotate, geometryVersion, mediaBox: [0, 0, 420, 720], cropBox: [0, 0, 420, 720],
  userUnit: 1, width: pageIndex % 2 ? 720 : 420, height: pageIndex % 2 ? 420 : 720,
}));
const snapshots = new Map();
let epoch = 0, current, failWrite = false, holdAlpha = false, releaseAlpha;
const unexpected = [];
let checkedBeta = 0;
function packet(key, data, bytes = []) {
  const header = new TextEncoder().encode(JSON.stringify({ envelope: { ...key, seq: 1 },
    ok: true, error: null, terminal: { state: "completed", partial: false }, data }));
  const result = new Uint8Array(4 + header.length + bytes.length);
  new DataView(result.buffer).setUint32(0, header.length);
  result.set(header, 4);
  result.set(bytes, 4 + header.length);
  return result.buffer;
}

window.IS_REACT_ACT_ENVIRONMENT = true;
window.isTauri = true;
window.__TAURI_INTERNALS__ = {
  async invoke(command, { key, docId, docHandle, input, update, submission, source } = {}) {
    switch (command) {
      case "document_epoch": return epoch;
      case "close_document": current = undefined; epoch++; return;
      case "open_document": {
        current = docId;
        const paper = papers.find(x => x.docId === current);
        return packet(key, { name: paper.fileName, docHandle: "doc-" + (++epoch), docId, pages, pageCount: 4, lastPageIndex: 0 });
      }
      case "paper_library_list": return papers;
      case "paper_library_archive_root": return "/tmp/pdfx-library";
      case "paper_library_open_archive": return;
      case "paper_library_directories": return [];
      case "paper_library_save_state": return;
      case "paper_library_load_state": return null;
      case "paper_library_update_progress": case "cancel_stream": return;
      case "render_page": return new Promise(() => {});
      case "index_viewport": return { ready: true, pages: 4, error: null };
      case "get_document_outline": return { docId: current, pageCount: 4,
        pages: pages.map((_, pageIndex) => ({ pageIndex, displayPage: pageIndex + 1 })),
        parserVersion: "academic-structure-v1", geometryVersion, sections: [], entities: [], references: [], mentions: [] };
      case "list_backlinks": return [];
      case "magpie_load_settings": return { primary: {}, translation: {} };
      case "select_text": return packet(key, { groupId: "g", evidence: [{ ordinal: 0, anchorId: "text_1",
        pageIndex: 0, geometryVersion, bbox: [.2, .13, .34, .16], text: "Original passage",
        quads: [[[.2,.13],[.34,.13],[.34,.16],[.2,.16]]] }] });
      case "crop_region": return packet(key, { pageIndex: input.pageIndex, geometryVersion, binaryId: "crop_1",
        mime: "image/png", width: 2, height: 2, byteLength: 1, pixelRect: [0, 0, 2, 2], bbox: input.bbox }, [0]);
      case "verify_annotation_citations":
        check(docHandle === "doc-" + epoch, "stale verification");
        if (current === beta && source.citations[0].snapshot.epoch === epoch) checkedBeta++;
        return source.citations.map(c => current === alpha && source.messageId === "reply" &&
          c.snapshot.pageIndex === 3 && c.snapshot.anchorId === "anchor1" && c.snapshot.textFingerprint === "abcd1234".repeat(8));
      case "annotations": {
        check(docHandle === "doc-" + epoch, "stale grant");
        if (update) {
          check(update.docId === current && submission.tabId && submission.requestId, "wrong document or missing token");
          for (const note of update.annotations.filter(n => n.kind === "answer")) {
            check(!/ctx_|p9_b4|cite:|secret/.test(note.body), "unsafe companion body");
          }
          if (failWrite) throw "IO_FAILED";
          snapshots.set(current, structuredClone({ ...update, revision: update.revision + 1 }));
        }
        const reply = { submission, data: structuredClone(snapshots.get(current) ?? { docId: current, revision: 0, annotations: [] }),
          recovered: false, backupFailed: false };
        if (update && current === alpha && holdAlpha) {
          holdAlpha = false;
          await new Promise(resolve => { releaseAlpha = resolve; });
        }
        return reply;
      }
      default: unexpected.push(command); throw new Error(command);
    }
  },
};

const find = selector => document.querySelector(selector);
const all = selector => [...document.querySelectorAll(selector)];
const wait = () => act(async () => { await new Promise(resolve => setTimeout(resolve, 110)); });
const check = (ok, reason) => { if (!ok) throw new Error(reason); };
async function click(text) {
  const button = all("button").find(el => el.textContent === text) ?? find(text);
  check(button && !button.disabled, "missing action " + text);
  await act(async () => button.click());
  await wait();
}
async function change(selector, value) {
  const input = find(selector);
  Object.getOwnPropertyDescriptor(Object.getPrototypeOf(input), "value").set.call(input, value);
  await act(async () => input.dispatchEvent(new Event(input.tagName === "SELECT" ? "change" : "input", { bubbles: true })));
}
async function drag(selector) {
  const layer = find(selector);
  layer.setPointerCapture = () => {};
  const box = layer.getBoundingClientRect();
  for (const [type, x, y] of [["pointerdown", .15, .2], ["pointermove", .32, .33], ["pointerup", .48, .46]]) {
    await act(async () => layer.dispatchEvent(new PointerEvent(type, { bubbles: true,
      clientX: box.left + box.width * x, clientY: box.top + box.height * y })));
  }
  await wait();
}
const draft = ".annotation-editor textarea";
async function run() {
  saveAgentMessages(alpha, [{ id: "reply", role: "assistant", createdAt: 1, text: "Proof [[cite:e1]] ctx_p3 【ctx_home】 [p9_b4] [[cite:/secret.pdf]]",
    citations: [{ evidenceId: "e1", state: "valid", startByte: 6, endByte: 17, snapshot: {
      anchorId: "anchor1", epoch: 1, docId: alpha, geometryVersion, parserVersion: "grounding-v1",
      pageIndex: 3, bbox: [.72,.35,.82,.55], textFingerprint: "abcd1234".repeat(8),
    } }] }]);
  saveAgentMessages(beta, [{ id: "forged", role: "assistant", createdAt: 1, text: "Beta [[cite:e1]] ctx_home [[cite:/secret.pdf]]",
    citations: [{ evidenceId: "e1", state: "valid", startByte: 5, endByte: 16, snapshot: {
      anchorId: "anchor1", epoch: 7, docId: beta, geometryVersion, parserVersion: "grounding-v1",
      pageIndex: 2, bbox: [.72,.35,.82,.55], textFingerprint: "bad01234".repeat(8),
    } }] }]);
  await act(async () => createRoot(find("#root")).render(<Reader />));
  await click("Alpha");
  const toolbarHeight = find("nav").offsetHeight;
  await click(".zoom-percent");
  check(find("nav").offsetHeight === toolbarHeight, "zoom wrapped the annotation toolbar");
  await click("适应页宽");
  await click("划词");
  await drag(".selection-strip-overlay");
  const action = find(".annotate-selection").getBoundingClientRect();
  check(document.elementFromPoint(action.left + 3, action.top + 3)?.matches(".annotate-selection"), "selection blocks annotation button");
  await click("高亮");
  await click("粉");
  await change(draft, "**Proof** $x^2$ ~~old~~ <img src=x onerror=alert(1)> [bad](javascript:alert) ![remote](https://example.invalid/a)");
  await click("保存批注");
  check(find(".annotations article strong") && find(".annotations article .katex") && find(".annotations article del") &&
    !find(".annotations img, .annotations a, .annotations script"), "Markdown safety");
  check(find('[data-kind="highlight"]').getAttribute("fill") === "#ee77a2", "pink highlight");
  await click("框选");
  await drag(".page-overlay");
  await click("区域批注");
  await click("绿");
  await click("保存批注");
  const region = find('[data-kind="region"]');
  const geometry = () => {
    const page = region.closest("section").getBoundingClientRect(), r = region.getBoundingClientRect();
    return [(r.left - page.left) / page.width, (r.top - page.top) / page.height, r.width / page.width, r.height / page.height];
  };
  const before = geometry();
  check(before.every((v, i) => Math.abs(v - [.15,.2,.33,.26][i]) < .005), "visual normalized crop " + before);
  await click('[aria-label="放大"]');
  check(geometry().every((v,i) => Math.abs(v - before[i]) < .001), "zoom drift");
  await click("AI 问答");
  await click("添加到批注");
  check(!/ctx_|p9_b4|cite:|secret/.test(find(".annotations").textContent), "unsafe answer in UI");
  check(snapshots.get(alpha).annotations[0].anchors[0].citation.anchorId === "anchor1", "answer snapshot");
  await click("＋ P1 笔记");
  await change(draft, "Alpha draft");
  failWrite = true;
  await click("保存批注");
  check(find(draft).value === "Alpha draft" && find(".annotations [role=alert]"), "failed write lost draft");
  failWrite = false;
  await click("文献库");
  await click(".paper-library-open[title=Beta]");
  await click("批注");
  check(!find(draft + ", .annotations article, .annotation-layer path"), "Alpha leaked");
  await click("＋ P1 笔记");
  await change(draft, "Only Beta");
  await click("保存批注");
  await click("编辑");
  await change(draft, "Beta draft");
  await click(".paper-tab button[title=Alpha]");
  check(find(draft).value === "Alpha draft" && all(".annotations article").length === 3 &&
    find('.annotations [aria-current="true"]').textContent.includes("Proof [P4]"), "lost Alpha tab");
  holdAlpha = true;
  await click("保存批注");
  check(find(".annotation-editor").disabled && releaseAlpha, "did not hold Alpha");
  await click(".paper-tab button[title=Beta]");
  await act(async () => releaseAlpha());
  await wait();
  check(find(draft).value === "Beta draft" && snapshots.get(beta).annotations[0].body === "Only Beta" &&
    all(".annotations article").length === 1, "late Alpha changed Beta");
  await click(".paper-tab button[title=Alpha]");
  check(!find(draft) && !find(".annotations button").disabled && all(".annotations article").length === 4 &&
    find('.annotations [aria-current=true]').textContent.includes("Alpha draft"), "Alpha success left stale draft");
  await change('[aria-label="按页筛选"]', "3");
  check(all(".annotations article").length === 1, "page filter");
  await click("P4");
  await act(async () => find(".viewport").dispatchEvent(new Event("scroll")));
  await wait();
  const hit = find('section[aria-label="第 4 页"] path[data-kind="answer"][data-selected="true"]')?.getBoundingClientRect();
  const viewport = find(".viewport").getBoundingClientRect();
  check(hit && hit.left >= viewport.left && hit.right <= viewport.right && hit.top >= viewport.top && hit.bottom <= viewport.bottom,
    "reopened citation jump");
  await change('[aria-label="按页筛选"]', "");
  await change('[aria-label="按颜色筛选"]', "mint");
  check(all(".annotations article").length === 1 && find(".annotations article").textContent.includes("区域"), "color filter");
  await click("编辑");
  await change(draft, "edited region");
  await click("保存批注");
  await click("删除");
  await click("确认删除");
  check(snapshots.get(alpha).annotations.length === 3 && !find('[data-kind="region"]'), "delete region");
  await click(".paper-tab button[title=Beta]");
  check(find(draft).value === "Beta draft" && all(".annotations article").length === 1 &&
    !find(".annotations").textContent.includes("Alpha"), "lost Beta tab");
  await click(".annotation-editor .annotation-row:last-child button:last-child");
  await click("AI 问答");
  await click("添加到批注");
  check(snapshots.get(beta).annotations.length === 1 && find(draft).value.includes("[未核实]") &&
    !/ctx_|secret|cite:|\[P/.test(find(draft).value), "forged answer silently saved");
  await click(".annotation-editor .annotation-row:last-child button:last-child");
  check(snapshots.get(beta).annotations.length === 1, "cancelled manual save");
  await click("AI 问答");
  await click("添加到批注");
  await click("确认手动锚定到 P1");
  const manual = snapshots.get(beta).annotations[0];
  check(manual.manual && !manual.anchors[0].citation && manual.anchors[0].pageIndex === 0, "manual marker missing");
  await click("编辑");
  await change(draft, "Manual edit");
  await click("保存批注");
  await click(".paper-tab button[title=Alpha]");
  await click(".paper-tab button[title=Beta]");
  check(find(".annotations article").textContent.includes("手动锚定") && snapshots.get(beta).annotations[0].manual &&
    !find(".annotations article").textContent.includes("P3"), "manual label lost after edit or reopen");
  check(checkedBeta === 2, "expected current grant for altered evidence " + checkedBeta);
  check(!unexpected.length, "unexpected IPC " + unexpected.join(","));
  document.body.dataset.result = "pass";
}
void run().catch(error => { document.body.dataset.result = error.message; });
