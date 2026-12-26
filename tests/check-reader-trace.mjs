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
