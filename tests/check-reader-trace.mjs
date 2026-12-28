// Synthetic event records, not a WK visibility or input test.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import vm from "node:vm";

const rows = [];
const handlers = {};
const on = (kind, handler) => { handlers[kind] = handler; };
const invoke = async (name, { action, data }) => {
  assert.equal(name, "reader_trace");
  assert.ok(["row", "install", "clock"].includes(action));
  if (action === "row") rows.push(data);
  return performance.now() + 500;
};
class Element {
  scrollTo({ top }) { this.scrollTop = top; }
}
const el = Object.assign(new Element(), {
  scrollTop: 15999329, scrollHeight: 16000000, clientHeight: 671, clientWidth: 1120,
  dataset: { zoom: "3.29", height: "34977951" },
});
const install = vm.runInNewContext(readFileSync(new URL("reader-trace.js", import.meta.url), "utf8"), {
  Element, performance, queueMicrotask,
  window: { addEventListener: on, __TAURI_INTERNALS__: { invoke } },
  document: {
    addEventListener: on, hasFocus: () => true,
    querySelector: selector => selector === ".viewport" ? el : { textContent: "9999 / 10000" },
  },
});
await install(false);
const target = { closest: () => ({ ariaLabel: "上一页" }) };
handlers.click({ target, isTrusted: false });
el.scrollTo({ top: 15996427, behavior: "instant" });
handlers.scroll({ target: el });
await new Promise(resolve => setImmediate(resolve));
handlers.wheel({ target, deltaY: -17, deltaMode: 0 });
el.scrollTop -= 17;
handlers.scroll({ target: el });
el.scrollTop -= 20;
handlers.scroll({ target: el });
handlers.click({ target, isTrusted: true });
assert.equal(el.scrollTop, 15996390);
assert.equal(rows.filter(r => r.kind === "button").length, 1);
assert.equal(rows.filter(r => r.kind === "clock").length, 10);
assert.equal(rows.find(r => r.kind === "sync").top, 15996427);
assert.deepEqual(rows.filter(r => r.kind === "scroll").map(r => r.first), [false, true, false]);
assert.deepEqual(rows.slice(-4).map(r => r.kind), ["wheel", "scroll", "scroll", "click"]);
assert.ok(rows.slice(-4).every(r => r.turn === 1 && r.lost === 0));
console.log("Synthetic turn streamed through first deviation without exit or correction");

// Drive the injected smoke script itself with a virtual clock. Folding the
// dock changes CSS width immediately, before the reader's resize callback.
const smoke = new vm.Script(readFileSync(new URL("reader-smoke.js", import.meta.url), "utf8"));
async function preflight(width, oldZoom, fitted, height, fault) {
  const dataset = { view: "1", zoom: String(oldZoom), renderZoom: String(oldZoom), height: width === 1120 ? "9012961" : "8792961" };
  const rect = () => ({ left: 0, top: 0, right: 1120, bottom: 638, width, height: 638 });
  const viewport = {
    dataset, getBoundingClientRect: rect, offsetWidth: 721, clientWidth: width - 399,
    clientHeight: 638, scrollWidth: width, closest() { return this; },
  };
  viewport.parentElement = viewport;
  const canvas = {
    dataset: { view: "1" }, getBoundingClientRect: rect, width, height: 638,
    getContext: () => ({ getImageData: () => ({ data: [0, 0, 255, 255] }) }),
  };
  let time = 0, resize, clicked = false;
  const reports = [];
  const elements = {
    ".open": { click() {} },
    ".viewport": viewport,
    'nav [aria-expanded="true"]': { click() {
      viewport.offsetWidth = 1120;
      viewport.clientWidth = width;
      resize = () => {
        dataset.zoom = String(fault === "zoom" ? oldZoom : fitted);
        dataset.height = String(height + (fault === "height" ? 2 : 0));
      };
    } },
    "nav span": { textContent: "1 / 10000" },
    'section[aria-label="第 1 页"]': { querySelectorAll: () => [canvas] },
    '.paper-tab [aria-selected="true"]': { dataset: { fileName: "reader-long.pdf" } },
    "footer code": { title: "sha256:" + "a".repeat(64), textContent: "SHA-256　" + "a".repeat(16) + "…" },
    '[aria-label="放大"]': { click() { clicked = true; throw Error("stop after step zero"); } },
  };
  await smoke.runInNewContext({
    innerWidth: 1120, innerHeight: 760, devicePixelRatio: 2, getComputedStyle: () => ({}),
    document: { body: {}, querySelector: selector => elements[selector] },
    window: { __TAURI_INTERNALS__: { invoke: async (_, { report }) => { reports.push(report); } } },
    performance: { now: () => time },
    setTimeout(resolve, ms) {
      time += ms;
      if (time === 120 && fault !== "stale") resize();
      if (time === 200 && fault !== "render") dataset.renderZoom = dataset.zoom;
      if (time === 240 && fault !== "view") dataset.view = "2";
      if (time === 280 && fault !== "canvas") canvas.dataset.view = dataset.view;
      resolve();
    },
  });
  const steps = reports.filter(r => r.startsWith("fit ")).map(r => JSON.parse(r.slice(4)));
  if (fault) {
    assert.match(reports.at(-1), /^Error: full width/);
    assert.equal(time, 18000);
    assert.equal(clicked, false);
    assert.deepEqual(steps, []);
  } else {
    assert.match(reports.at(-1), /^Error: stop after step zero/);
    assert.equal(clicked, true);
    assert.deepEqual(steps.map(s => [s.step, s.t, s.zoom, s.renderZoom, s.logical, s.view]),
      [[0, 280, fitted, fitted, height, 2]]);
  }
  console.log("Delayed ResizeObserver", width, fault ?? "ready", time, "ms, step 0 records", steps.length);
}

for (const [width, oldZoom, fitted, height] of [
  [1120, 681 / 816, 1080 / 816, 14176490.588235293],
  [1103, 664 / 816, 1063 / 816, 13956490.588235294],
]) {
  for (const fault of [null, "stale", "zoom", "height", "render", "view", "canvas"]) {
    await preflight(width, oldZoom, fitted, height, fault);
  }
}
