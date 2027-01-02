import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { build } from "vite";
import { expect, it } from "vitest";
import { chrome, launchBrowser } from "./browser.mjs";

async function withFixture(run) {
  const dir = await mkdtemp(join(tmpdir(), "pdfx-citation-portal-"));
  try {
    await build({ define: { "process.env.NODE_ENV": '"development"' }, configFile: false, logLevel: "error", build: {
      outDir: dir, cssCodeSplit: false,
      lib: { entry: resolve("tests/citation-portal-browser.jsx"), formats: ["iife"], name: "CitationPortalFixture", fileName: () => "app.js" },
      rollupOptions: { output: { assetFileNames: "style.css" } },
    } });
    const page = join(dir, "index.html");
    await writeFile(page, '<!doctype html><meta charset="utf-8"><link rel="stylesheet" href="style.css"><div id="root"></div><script src="app.js"></script>');
    await run(dir, page);
  } finally {
    await rm(dir, { recursive: true, force: true, maxRetries: 3 });
  }
}

async function withPointerPage(dir, page, run) {
  const browser = launchBrowser(dir, 8000);
  let sessionId;
  const send = (method, params) => browser.send(method, params, sessionId);
  async function evaluate(expression) {
    const result = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
    return result.result?.value;
  }
  const resize = async (width, height = 850) => { await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false }); await settle(); };
  const settle = () => evaluate("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(resolve, 40))))");
  const waitFor = async selector => {
    for (let i = 0; i < 100; i++) {
      if (await evaluate("Boolean(document.querySelector(" + JSON.stringify(selector) + "))")) return;
      await settle();
    }
    throw new Error("timed out waiting for " + selector);
  };
  const point = async (selector, inset = "r.width / 2") => evaluate("(() => { const r = document.querySelector(" + JSON.stringify(selector) + ").getBoundingClientRect(); return { x: r.x + (" + inset + "), y: r.y + r.height / 2 }; })()");
  const move = async (selector, inset) => {
    const p = await point(selector, inset);
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: p.x, y: p.y, button: "none", buttons: 0 });
  };
  const click = async (selector, inset) => {
    const p = await point(selector, inset);
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: p.x, y: p.y, button: "none", buttons: 0 });
    await send("Input.dispatchMouseEvent", { type: "mousePressed", x: p.x, y: p.y, button: "left", buttons: 1, clickCount: 1 });
    await send("Input.dispatchMouseEvent", { type: "mouseReleased", x: p.x, y: p.y, button: "left", buttons: 0, clickCount: 1 });
    await settle();
  };
  const clickText = async (text, root = "body") => {
    const expression = "(() => { const root = document.querySelector(" + JSON.stringify(root) + "); const item = [...root.querySelectorAll('button')].find(button => button.textContent.trim() === " + JSON.stringify(text) + "); if (!item) throw new Error('button not found: ' + " + JSON.stringify(text) + "); const r = item.getBoundingClientRect(); return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; })()";
    const p = await evaluate(expression);
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: p.x, y: p.y, button: "none", buttons: 0 });
    await send("Input.dispatchMouseEvent", { type: "mousePressed", x: p.x, y: p.y, button: "left", buttons: 1, clickCount: 1 });
    await send("Input.dispatchMouseEvent", { type: "mouseReleased", x: p.x, y: p.y, button: "left", buttons: 0, clickCount: 1 });
    await settle();
  };
  const key = async value => {
    await send("Input.dispatchKeyEvent", { type: "keyDown", key: value, code: value, ...(value === "Enter" ? { text: "\r", windowsVirtualKeyCode: 13 } : value === "Escape" ? { windowsVirtualKeyCode: 27 } : {}) });
    await send("Input.dispatchKeyEvent", { type: "keyUp", key: value, code: value === "Escape" ? "Escape" : value });
    await settle();
  };
  const dragRegion = async (selector, startX, startY, endX, endY) => {
    const start = await evaluate("(() => { const r = document.querySelector(" + JSON.stringify(selector) + ").getBoundingClientRect(); return {x:r.x + (" + startX + "), y:r.y + (" + startY + ")}; })()");
    const end = await evaluate("(() => { const r = document.querySelector(" + JSON.stringify(selector) + ").getBoundingClientRect(); return {x:r.x + (" + endX + "), y:r.y + (" + endY + ")}; })()");
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: start.x, y: start.y, button: "none", buttons: 0 });
    await send("Input.dispatchMouseEvent", { type: "mousePressed", x: start.x, y: start.y, button: "left", buttons: 1, clickCount: 1 });
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: end.x, y: end.y, button: "left", buttons: 1 });
    await send("Input.dispatchMouseEvent", { type: "mouseReleased", x: end.x, y: end.y, button: "left", buttons: 0, clickCount: 1 });
    await settle();
  };
  const dragWithin = async (selector, startInset, endInset) => {
    const start = await point(selector, startInset);
    const end = await point(selector, endInset);
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: start.x, y: start.y, button: "none", buttons: 0 });
    await send("Input.dispatchMouseEvent", { type: "mousePressed", x: start.x, y: start.y, button: "left", buttons: 1, clickCount: 1 });
    await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: end.x, y: end.y, button: "left", buttons: 1 });
    await send("Input.dispatchMouseEvent", { type: "mouseReleased", x: end.x, y: end.y, button: "left", buttons: 0, clickCount: 1 });
    await settle();
  };
  try {
    const target = await send("Target.createTarget", { url: "about:blank" });
    ({ sessionId } = await send("Target.attachToTarget", { targetId: target.targetId, flatten: true }));
    await send("Emulation.setDeviceMetricsOverride", { width: 1200, height: 850, deviceScaleFactor: 1, mobile: false });
    await send("Page.navigate", { url: pathToFileURL(page).href });
    await waitFor(".paper-library");
    await run({ reduceMotion: () => send("Emulation.setEmulatedMedia", {
      features:[{ name:"prefers-reduced-motion", value:"reduce" }],
    }), insertText: text => send("Input.insertText", { text }), evaluate, settle, resize, waitFor, move, click, clickText, key, dragWithin, dragRegion });
  } finally {
    await browser.close();
  }
}

it.runIf(chrome)("C1 keeps one equation across three page turns and returns to the original page and offset", () =>
  withFixture((dir,page) => withPointerPage(dir,page,async ({click,clickText,waitFor,evaluate,reduceMotion}) => {
    await reduceMotion();
    await evaluate("window.coldIndex = true");
    await click('[title="Alpha"]');
    await waitFor(".citation-hotspot");
    await clickText("图表与公式");
    await waitFor(".academic-panel li:nth-child(3)");
    await click('.academic-panel li:nth-child(3) button[title="固定到 Portal"]');
    await waitFor(".entity-portal img");
    const portal = () => evaluate(`Array.from(document.querySelectorAll(".entity-portal img"), i=>i.alt)`);
    const source = () => clickText("回到来源页", ".entity-portal");
    const position = () => evaluate(`[document.querySelector("nav span").textContent,document.querySelector(".viewport").scrollTop]`);
    await source();
    const start = await position();
    expect(start[0]).toBe("3 / 5");
    for (const [button,n] of [["上一页",2],["上一页",1],["下一页",2],["下一页",3],["下一页",4],["下一页",5]]) {
      await click('[aria-label="' + button + '"]');
      expect((await position())[0]).toBe(n+" / 5");
      expect(await portal()).toEqual([expect.stringContaining("Equation 3")]);
    }
    await source();
    expect(await position()).toEqual(start);
  })),15000);

it.runIf(chrome)("keeps entity hotspots invisible and inside the page at 132 percent", () =>
  withFixture((dir,page) => withPointerPage(dir,page,async ({click,clickText,waitFor,evaluate,resize,settle}) => {
    await waitFor('[title="Alpha"]');
    await click('[title="Alpha"]');
    await waitFor('.entity-hotspot');
    await resize(1230, 850);
    await clickText("适应页宽");
    await waitFor('.entity-hotspot');
    const state = await evaluate(`(() => {
      const page = document.querySelector('section[data-page="0"]');
      const hotspots = [...document.querySelectorAll('.entity-hotspot')];
      const pageBox = page.getBoundingClientRect();
      const boxes = hotspots.map(node => {
        node.focus();
        const box = node.getBoundingClientRect();
        const style = getComputedStyle(node);
        return { left:box.left, top:box.top, right:box.right, bottom:box.bottom,
          outside:box.left < pageBox.left - .5 || box.top < pageBox.top - .5 ||
            box.right > pageBox.right + .5 || box.bottom > pageBox.bottom + .5,
          border:style.borderStyle, borderColor:style.borderColor,
          background:style.backgroundColor, outline:style.outlineStyle };
      });
      return { zoom:Number(document.querySelector('main.viewport').dataset.zoom), boxes };
    })()`);
    expect(state.zoom).toBeGreaterThan(1.25);
    expect(state.zoom).toBeLessThan(1.4);
    expect(state.boxes.length).toBeGreaterThan(0);
    expect(state.boxes.every(box => !box.outside)).toBe(true);
    expect(state.boxes.every(box => box.border === 'none' && box.outline === 'none' &&
      (box.background === 'rgba(0, 0, 0, 0)' || box.background === 'transparent'))).toBe(true);
    await settle();
  })), 30000);

it.runIf(chrome)("previews figure table and equation hotspots across all reading views", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async ({ click, clickText, waitFor, move, evaluate, settle }) => {
    const wait = milliseconds => evaluate(`new Promise(resolve => setTimeout(resolve, ${milliseconds}))`);
    const closeHover = async () => {
      await move(".pdf-pane", "r.width * .98");
      await wait(240);
      expect(await evaluate("document.querySelectorAll('.entity-portal').length")).toBe(0);
    };
    const hover = async selector => {
      await evaluate(`document.querySelector(${JSON.stringify(selector)}).scrollIntoView({block:'center'})`);
      await settle();
      await move(selector);
      await wait(190);
      await waitFor(".entity-portal img");
      expect(await evaluate("document.querySelector('.entity-portal').getAttribute('aria-label')")).toBe("图表或公式悬停预览");
      expect(await evaluate("document.querySelector('.entity-portal').textContent")).toContain("放大");
    };

    await click('[title="Alpha"]');
    await waitFor('[aria-label="固定 Figure 1"]');
    await hover('[aria-label="固定 Figure 1"]');
    const hotspotStyle = await evaluate("(() => { const s=getComputedStyle(document.querySelector('[aria-label=\\\"固定 Figure 1\\\"]')); return { border:s.borderStyle, outline:s.outlineStyle, background:s.backgroundColor }; })()");
    expect(hotspotStyle.border).toBe("none");
    expect(hotspotStyle.outline).toBe("none");
    expect(["rgba(0, 0, 0, 0)", "transparent"]).toContain(hotspotStyle.background);
    await move(".entity-portal");
    await wait(240);
    expect(await evaluate("document.querySelectorAll('.entity-portal').length")).toBe(1);
    await closeHover();

    await evaluate("window.fixture.holdCrop();");
    await move('[aria-label="固定 Figure 1"]');
    await wait(180);
    await closeHover();
    await evaluate("window.fixture.releaseCrop();");
    await wait(100);
    expect(await evaluate("document.querySelectorAll('.entity-portal').length")).toBe(0);
    expect(await evaluate("window.fixture.cancelRequests().length")).toBeGreaterThan(0);

    await clickText("全文原址译文");
    await settle();
    await click('[aria-label="下一页"]');
    await waitFor('[aria-label="固定 Table 2"]');
    expect(await evaluate("document.querySelectorAll('.viewport[aria-label=\\\"PDF 原址译文\\\"] .citation-hotspot').length")).toBeGreaterThan(0);
    await hover('[aria-label="固定 Table 2"]');
    expect(await evaluate("document.querySelector('.entity-portal').textContent")).toContain("Table 2");
    await closeHover();

    await clickText("原文·译文双栏对照");
    await settle();
    expect(await evaluate("document.querySelectorAll('.viewport').length")).toBe(2);
    await click('[aria-label="下一页"]');
    await waitFor('[aria-label="固定 Equation 3"]');
    expect(await evaluate("document.querySelectorAll('.page-pair .entity-hotspot').length")).toBeGreaterThanOrEqual(2);
    await hover('[aria-label="固定 Equation 3"]');
    expect(await evaluate("document.querySelector('.entity-portal').textContent")).toContain("Equation 3");
    await closeHover();
  })), 60000);

it.runIf(chrome)("clears failed restored Portal state and aborts stale restore crops", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async ({ click, clickText, waitFor, move, evaluate, settle }) => {
    const wait = milliseconds => evaluate(`new Promise(resolve => setTimeout(resolve, ${milliseconds}))`);
    const waitForNoPortal = async () => {
      for (let i = 0; i < 100; i++) {
        if (await evaluate("document.querySelectorAll('.entity-portal').length === 0")) return;
        await settle();
      }
      throw new Error("timed out waiting for Portal to close");
    };
    const hover = async selector => {
      await evaluate(`document.querySelector(${JSON.stringify(selector)}).scrollIntoView({block:'center'})`);
      await settle();
      await move(selector);
      await wait(190);
      await waitFor(".entity-portal img");
      expect(await evaluate("document.querySelector('.entity-portal').classList.contains('hover-preview')")).toBe(true);
    };
    const leave = async () => {
      await move(".pdf-pane", "r.width * .98");
      await wait(240);
      await waitForNoPortal();
    };

    await click('[title="Alpha"]');
    await waitFor('[aria-label="固定 Figure 1"]');
    await clickText("图表与公式");
    await waitFor(".academic-panel");
    await click('.academic-panel li:nth-child(1) button[title="固定到 Portal"]');
    await waitFor(".entity-portal img");
    await click('[aria-label="关闭 Alpha"]');
    await waitFor(".paper-library");

    await evaluate("window.fixture.failNextCrop()");
    const restoreCropCount = await evaluate("window.fixture.cropRequests().length");
    await click('[title="Alpha"]');
    for (let i = 0; i < 100; i++) {
      if (await evaluate("window.fixture.cropRequests().length > " + restoreCropCount)) break;
      await settle();
    }
    expect(await evaluate("window.fixture.cropRequests().length > " + restoreCropCount)).toBe(true);
    await waitForNoPortal();
    expect(await evaluate("document.querySelectorAll('.entity-portal').length")).toBe(0);

    await hover('[aria-label="固定 Figure 1"]');
    expect(await evaluate("document.querySelector('.entity-portal').textContent")).toContain("Figure 1");
    await leave();
    await click('[aria-label="下一页"]');
    await waitFor('[aria-label="固定 Table 2"]');
    await hover('[aria-label="固定 Table 2"]');
    expect(await evaluate("document.querySelector('.entity-portal').textContent")).toContain("Table 2");
    await leave();
    await click('[aria-label="下一页"]');
    await waitFor('[aria-label="固定 Equation 3"]');
    await hover('[aria-label="固定 Equation 3"]');
    expect(await evaluate("document.querySelector('.entity-portal').textContent")).toContain("Equation 3");
    await leave();

    await clickText("图表与公式");
    await waitFor(".academic-panel");
    await click('.academic-panel li:nth-child(3) button[title="固定到 Portal"]');
    await waitFor(".entity-portal img");
    await click('[aria-label="关闭 Alpha"]');
    await waitFor(".paper-library");
    const cancelCount = await evaluate("window.fixture.cancelRequests().length");
    await evaluate("window.fixture.holdCrop(); window.fixture.setPick('sha256:" + "b".repeat(64) + "')");
    await click('[title="Alpha"]');
    await waitFor(".entity-portal");
    await click(".open");
    await waitFor('[title="Beta"]');
    expect(await evaluate("window.fixture.cancelRequests().length")).toBeGreaterThan(cancelCount);
    await evaluate("window.fixture.releaseCrop()");
    await wait(100);
    expect(await evaluate("document.querySelectorAll('.entity-portal').length")).toBe(0);
  })), 60000);

it.runIf(chrome)("exercises citation popovers and one fixed Portal with real Chrome pointer and keyboard input", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async tools => {
    const { evaluate, settle, resize, waitFor, move, click, clickText, key, dragWithin, dragRegion } = tools;
    const viewport = ".viewport";
    const evidence = { citation: {}, portal: {}, isolation: {}, layout: {} };

    await waitFor('[title="Alpha"]');
    await click('[title="Alpha"]');
    await waitFor(".citation-hotspot");
    await waitFor(".page-backlink");
    const beforePreview = await evaluate("(() => { const v = document.querySelector(" + JSON.stringify(viewport) + "); return { scroll: v.scrollTop, zoom: v.dataset.zoom, page: document.querySelector('nav span').textContent }; })()");
    await evaluate("window.__citationSamples = []; window.__citationSampleTimer = setInterval(() => window.__citationSamples.push({ t: performance.now(), count: document.querySelectorAll('.citation-popover').length }), 2)");
    await move('.citation-hotspot[aria-label^="[1]"]');
    const shortEnteredAt = await evaluate("performance.now()");
    await evaluate("new Promise(resolve => setTimeout(resolve, 70))");
    const shortLeftAt = await evaluate("performance.now()");
    await move('.pdf-pane', 'r.width * .98');
    await evaluate("new Promise(resolve => setTimeout(resolve, 220))");
    const shortObservation = await evaluate("(() => { clearInterval(window.__citationSampleTimer); const samples = window.__citationSamples; const positive = samples.filter(sample => sample.count > 0); return { samples: samples.length, enteredAt: " + shortEnteredAt + ", leftAt: " + shortLeftAt + ", observedAt: performance.now(), maxCount: Math.max(0, ...samples.map(sample => sample.count)), firstPositive: positive[0] ?? null, lastPositive: positive.at(-1) ?? null }; })()");
    expect(shortObservation.samples).toBeGreaterThan(20);
    expect(shortObservation.maxCount).toBe(0);
    expect(shortObservation.firstPositive).toBeNull();
    expect(await evaluate('document.querySelectorAll(".citation-popover").length')).toBe(0);
    const normalEnteredAt = await evaluate("performance.now()");
    await move('.citation-hotspot[aria-label^="[1]"]');
    await evaluate("new Promise(resolve => setTimeout(resolve, 145))");
    const normalObservedAt = await evaluate("performance.now()");
    await waitFor(".citation-popover");
    await move(".citation-popover");
    await evaluate("new Promise(resolve => setTimeout(resolve, 240))");
    expect(await evaluate('document.querySelectorAll(".citation-popover").length')).toBe(1);
    const popoverText = await evaluate('document.querySelector(".citation-popover").textContent');
    expect(popoverText).toContain("Ada Lovelace");
    expect(popoverText).toContain("第 1 页");
    const afterHover = await evaluate("(() => { const v = document.querySelector(" + JSON.stringify(viewport) + "); return { scroll: v.scrollTop, page: document.querySelector('nav span').textContent }; })()");
    expect(afterHover).toEqual({ scroll: beforePreview.scroll, page: beforePreview.page });
    await click('.citation-hotspot[aria-label^="[1]"]');
    expect(await evaluate('document.querySelector(".citation-popover").textContent')).toContain("第 5 页");
    evidence.citation.preview = { shortHoverMs: shortObservation.leftAt - shortObservation.enteredAt, shortObservationMs: shortObservation.observedAt - shortObservation.leftAt, shortSamples: shortObservation.samples, shortMaxPopoverCount: shortObservation.maxCount, shortFirstPositive: shortObservation.firstPositive, normalHoverMs: normalObservedAt - normalEnteredAt, keptAfterCardMs: 240, text: popoverText, noScroll: true };
    await key("Escape");
    expect(await evaluate('document.querySelectorAll(".citation-popover").length')).toBe(0);

    await move('.citation-hotspot[aria-label^="[1]"]');
    await evaluate("new Promise(resolve => setTimeout(resolve, 40))");
    await move('.citation-hotspot[aria-label^="[low]"]');
    await evaluate("new Promise(resolve => setTimeout(resolve, 100))");
    expect(await evaluate('document.querySelectorAll(".citation-popover").length')).toBe(0);
    await evaluate("new Promise(resolve => setTimeout(resolve, 40))");
    await waitFor(".citation-popover");
    expect(await evaluate('document.querySelector(".citation-popover").textContent')).toContain("[low]");
    await key("Escape");

    await move('.citation-hotspot[aria-label^="[1]"]');
    await evaluate("new Promise(resolve => setTimeout(resolve, 40))");
    await click('[aria-label="下一页"]');
    await evaluate("new Promise(resolve => setTimeout(resolve, 150))");
    expect(await evaluate('document.querySelectorAll(".citation-popover").length')).toBe(0);
    await click('[aria-label="上一页"]');
    await evaluate("(() => { const v = document.querySelector('.viewport'); v.scrollTop = 0; v.dispatchEvent(new Event('scroll')); })()");
    await settle();
    expect(await evaluate("document.querySelector('nav span').textContent")).toBe("1 / 5");
    await waitFor(".citation-hotspot");
    evidence.citation.pendingCleanup = { switchedHotspot: true, changedPage: true, noLatePopover: true };

    const blocked = [];
    for (const label of ["[low]", "[?]", "[1,2]", "[?missing]"]) {
      await click('.citation-hotspot[aria-label^="' + label + '"]');
      await waitFor(".citation-popover");
      const nav = await evaluate("document.querySelector('nav span').textContent");
      const disabled = await evaluate('document.querySelector(".citation-popover .citation-actions button").disabled');
      blocked.push({ label, nav, disabled });
      expect(disabled).toBe(true);
      expect(nav).toBe("1 / 5");
      await key("Escape");
    }
    evidence.citation.blocked = blocked;

    await click('[aria-label="放大"]');
    await evaluate("(() => { const v = document.querySelector(" + JSON.stringify(viewport) + "); v.scrollTop = 260; v.dispatchEvent(new Event('scroll')); })()");
    await settle();
    const source = await evaluate("(() => { const v = document.querySelector(" + JSON.stringify(viewport) + "); return { scroll: v.scrollTop, zoom: v.dataset.zoom, page: document.querySelector('nav span').textContent }; })()");
    await click('.citation-hotspot[aria-label^="[1]"]');
    await clickText("前往参考文献", ".citation-popover");
    for (let i = 0; i < 20 && await evaluate("document.querySelector(\'nav span\').textContent") !== "5 / 5"; i++) await settle();
    const jumped = await evaluate("(() => { const v = document.querySelector(" + JSON.stringify(viewport) + "); return { scroll: v.scrollTop, zoom: v.dataset.zoom, page: document.querySelector('nav span').textContent }; })()");
    expect(jumped.page).toBe("5 / 5");
    await evaluate("window.__scrollLog = []; document.querySelector(\'.viewport\').addEventListener(\'scroll\', e => window.__scrollLog.push(e.target.scrollTop));");
    await clickText("返回原位", ".citation-popover");
    const returned = await evaluate("(() => { const v = document.querySelector(" + JSON.stringify(viewport) + "); return { scroll: v.scrollTop, zoom: v.dataset.zoom, page: document.querySelector('nav span').textContent }; })()");
    expect(returned.page).toBe(source.page);
    expect(returned.zoom).toBe(source.zoom);
    expect(returned.scroll).toBe(source.scroll);
    evidence.citation.navigation = { before: source, jumped, returned, exact: true };

    // New input between the return commit and the next paint must win.
    await clickText("前往参考文献", ".citation-popover");
    await evaluate(`(() => {
      const button = [...document.querySelectorAll(".citation-popover button")].find(b => b.textContent === "返回原位");
      button.click();
      requestAnimationFrame(() => { document.querySelector(".viewport").scrollTop = 312; });
    })()`);
    await settle();
    expect(await evaluate("document.querySelector('.viewport').scrollTop")).toBe(312);

    await evaluate("window.fixture.setPick('sha256:" + "b".repeat(64) + "')");
    await click(".open");
    await waitFor('[title="Beta"]');
    expect(await evaluate('document.querySelectorAll(".citation-popover").length')).toBe(0);
    await click('[title="Alpha"]');
    await waitFor(".citation-hotspot");
    await move('.citation-hotspot[aria-label^="[1]"]');
    await evaluate("new Promise(resolve => setTimeout(resolve, 40))");
    await click('[aria-label="关闭 Alpha"]');
    await waitFor(".paper-library");
    await evaluate("new Promise(resolve => setTimeout(resolve, 150))");
    expect(await evaluate('document.querySelectorAll(".citation-popover, .entity-portal").length')).toBe(0);
    evidence.citation.tabCleanup = { pendingHoverCanceled: true, noLatePopover: true };

    await click('[title="Alpha"]');
    await waitFor(".citation-hotspot");
    await clickText("图表与公式");
    await waitFor(".academic-panel");
    const fixed = ".academic-panel li";
    await evaluate("window.fixture.holdCrop()");
    await clickText("固定", ".academic-panel");
    await click('.academic-panel li:nth-child(2) button[title="固定到 Portal"]');
    await waitFor(".entity-portal");
    expect(await evaluate('document.querySelectorAll(".entity-portal").length')).toBe(1);
    expect(await evaluate('document.querySelector(".entity-portal").textContent')).toContain("Table 2");
    await evaluate("window.fixture.releaseCrop()");
    await settle();
    expect(await evaluate('document.querySelector(".entity-portal").textContent')).toContain("Table 2");
    const marker = await evaluate("(async () => { const image = document.querySelector('.entity-portal img'); await image.decode(); const canvas = document.createElement('canvas'); canvas.width = image.naturalWidth; canvas.height = image.naturalHeight; const context = canvas.getContext('2d'); context.drawImage(image, 0, 0); return { natural: [image.naturalWidth, image.naturalHeight], pixel: [...context.getImageData(0, 0, 1, 1).data] }; })()");
    expect(marker.natural).toEqual([6, 4]);
    expect(marker.pixel[1]).toBeGreaterThan(marker.pixel[0]);
    evidence.portal.replacement = { oneWindow: 1, target: "Table 2", cropPixel: marker.pixel, staleARejected: true };

    const pdf = await evaluate("(() => { const r = document.querySelector('.pdf-pane').getBoundingClientRect(); return { left: r.left, top: r.top, right: r.right, bottom: r.bottom }; })()");
    await dragWithin(".entity-portal > header", "r.width * .5", "r.width * .1");
    const dragged = await evaluate("(() => { const p = document.querySelector('.entity-portal').getBoundingClientRect(); return { left: p.left, top: p.top, right: p.right, bottom: p.bottom }; })()");
    expect(dragged.left).toBeGreaterThanOrEqual(pdf.left);
    expect(dragged.right).toBeLessThanOrEqual(pdf.right);
    expect(dragged.top).toBeGreaterThanOrEqual(pdf.top);
    expect(dragged.bottom).toBeLessThanOrEqual(pdf.bottom);
    const portalZoom = await evaluate("document.querySelector('.entity-portal img').style.transform");
    const mainZoom = await evaluate("document.querySelector('.viewport').dataset.zoom");
    await clickText("放大", ".entity-portal");
    const enlarged = await evaluate("document.querySelector('.entity-portal img').style.transform");
    expect(enlarged).not.toBe(portalZoom);
    await click('[aria-label="放大"]');
    expect(await evaluate("document.querySelector('.entity-portal img').style.transform")).toBe(enlarged);
    expect(await evaluate("document.querySelector('.viewport').dataset.zoom")).not.toBe(mainZoom);
    await clickText("重置", ".entity-portal");
    expect(await evaluate("document.querySelector('.entity-portal img').style.transform")).toBe("scale(1)");
    await click('[aria-label="下一页"]');
    expect(await evaluate('document.querySelectorAll(".entity-portal").length')).toBe(1);
    await clickText("回到来源页", ".entity-portal");
    for (let i = 0; i < 20 && await evaluate("document.querySelector(\'nav span\').textContent") !== "2 / 5"; i++) await settle();
    expect(await evaluate("document.querySelector('nav span').textContent")).toBe("2 / 5");
    evidence.portal.geometry = { dragged, pdf, independentZoom: true, survivesPageChange: true, reset: true, sourcePage: "2 / 5" };
    await key("Escape");
    expect(await evaluate('document.querySelectorAll(".entity-portal").length')).toBe(0);

    await clickText("浏览");
    await waitFor('[aria-label="固定 Table 2"]');
    await evaluate("document.querySelector('[aria-label=\"固定 Table 2\"]').scrollIntoView({block: \"center\"})");
    await settle();
    await click('[aria-label="固定 Table 2"]');
    await waitFor(".entity-portal");
    expect(await evaluate("document.querySelector('.entity-portal').textContent")).toContain("Table 2");
    await key("Escape");
    await clickText("框选");
    // Virtualization can change the first mounted section during the scroll.
    const overlay = 'section[aria-label="第 1 页"] .page-overlay';
    await waitFor(overlay);
    await evaluate("document.querySelector('" + overlay + "').scrollIntoView({block: 'center'})");
    await settle();
    await dragRegion(overlay, "r.width * .22", "r.height * .42", "r.width * .42", "r.height * .5");
    await waitFor(".context-pill .translate-pill");
    await click(".context-pill .translate-pill");
    await waitFor(".translate-bubble");
    await clickText("固定", ".translate-bubble");
    await waitFor(".entity-portal");
    expect(await evaluate("document.querySelector('.entity-portal').textContent")).toContain("框选区域");
    expect(await evaluate('document.querySelectorAll(".entity-portal").length')).toBe(1);
    evidence.portal.entrances = { leftList: true, bodyHotspot: true, regionSelection: true, oneWindow: true, bubbleCoexists: await evaluate('Boolean(document.querySelector(".translate-bubble"))') };
    await key("Escape");

    await clickText("浏览");
    await clickText("原文·译文双栏对照");
    await settle();
    expect(await evaluate('document.querySelectorAll(".viewport").length')).toBe(2);
    await clickText("全文原址译文");
    await settle();
    expect(await evaluate('document.querySelectorAll(".viewport").length')).toBe(1);
    const dockBefore = await evaluate("document.querySelector('.agent-dock').getBoundingClientRect().width");
    await dragWithin(".pane-resizer", "r.width / 2", "r.width * .7");
    const dockAfter = await evaluate("document.querySelector('.agent-dock').getBoundingClientRect().width");
    expect(dockAfter).not.toBe(dockBefore);
    expect(await evaluate('Boolean(document.querySelector(".page-backlink"))')).toBe(true);
    await resize(640, 480);
    const narrow = await evaluate("({ width: innerWidth, divider: document.querySelector('.pane-resizer').offsetWidth, dock: document.querySelector('.agent-dock').getBoundingClientRect().width, pdf: document.querySelector('.viewport').getBoundingClientRect().width })");
    expect(narrow.divider).toBe(0);
    expect(narrow.dock).toBe(640);
    await resize(1200, 850);
    evidence.layout = { wide: 1200, narrow, dualViewCount: 2, inplaceViewCount: 1, agentDockBefore: dockBefore, agentDockAfter: dockAfter, backlinkVisible: true };

    await clickText("文献库");
    await settle();
    await evaluate("window.fixture.setPick('sha256:" + "b".repeat(64) + "')");
    await click('[title="Alpha"]');
    await waitFor(".citation-hotspot");
    await evaluate("window.fixture.holdCrop(); document.querySelector('.entity-hotspot').click()");
    await click(".open");
    await waitFor('[title="Beta"]');
    await evaluate("window.fixture.releaseCrop()");
    expect(await evaluate('document.querySelectorAll(".entity-portal").length')).toBe(0);
    evidence.isolation = { aToBDelayedCropRejected: true, betaPortalCount: 0, lateEvents: 0 };
    console.log("citation-portal evidence " + JSON.stringify(evidence));
  })), 120000);

it.runIf(chrome)("restores page, zoom, source Portal, notes and Agent by digest after move and a Chrome restart", () =>
  withFixture(async (dir, page) => {
    await withPointerPage(dir, page, async ({ click, clickText, evaluate, waitFor, settle }) => {
      await waitFor('[title="Alpha"]');
      await evaluate("fixture.seed()");
      await click('[title="Alpha"]');
      await click(".zoom-percent");
      await click('[aria-label="放大"]');
      await clickText("图表与公式");
      await waitFor(".academic-panel li:nth-child(2)");
      await click('.academic-panel li:nth-child(2) button[title="固定到 Portal"]');
      await waitFor(".entity-portal img");
      await evaluate("document.querySelector('.viewport').scrollTop = 3500");
      await settle();
      expect(await evaluate("document.querySelector('nav span').textContent")).toBe("3 / 5");
      await click('[aria-label="关闭 Alpha"]');
      await waitFor(".paper-library");
      const state = await evaluate("fixture.state()");
      expect(state).toMatchObject({ point: { index: 2 }, manual: 1.2, zoomMode: "custom",
        portal: { pageIndex: 1, bbox: [.15, .24, .7, .45] } });
      expect(state.portal).not.toHaveProperty("image");
      await evaluate("fixture.move('rebound.pdf')");
      await waitFor('tr[data-file-name="rebound.pdf"]');
      await click('.paper-library-open[title="Alpha"]');
      await waitFor(".entity-portal img");
      expect(await evaluate("document.querySelector('.viewport').dataset.zoom")).toBe("1.2");
      expect(await evaluate("fixture.cropRequests().at(-1).docHandle")).not.toBe(await evaluate("fixture.cropRequests()[0].docHandle"));
      await click('[aria-label="关闭 Alpha"]');
      await waitFor(".paper-library");
    });
    // Same profile and file URL, fresh Chrome process and fresh Reader instance.
    await withPointerPage(dir, page, async ({ click, clickText, evaluate, waitFor, settle }) => {
      await waitFor('tr[data-file-name="rebound.pdf"]');
      await click('[title="Alpha"]');
      await waitFor(".entity-portal img");
      expect(await evaluate("document.querySelector('nav span').textContent")).toBe("3 / 5");
      expect(await evaluate("document.querySelector('.viewport').dataset.zoom")).toBe("1.2");
      expect(await evaluate("fixture.cropRequests()[0].input")).toMatchObject({ pageIndex: 1, bbox: [.15, .24, .7, .45] });
      expect(await evaluate("document.querySelector('.agent-messages').textContent")).toContain("Earlier answer");
      await clickText("批注");
      await waitFor(".annotations article");
      expect(await evaluate("document.querySelector('.annotations').textContent")).toContain("Earlier annotation");
      await clickText("适应页宽");
      await click('[aria-label="关闭 Alpha"]');
      expect(await evaluate("fixture.state().zoomMode")).toBe("fit");
      await evaluate("fixture.holdCrop()");
      await click('[title="Alpha"]');
      await waitFor(".entity-portal");
      expect(await evaluate("[...document.querySelectorAll('nav button')].find(b => b.textContent === '适应页宽').ariaPressed")).toBe("true");
      await click('[aria-label="关闭固定 Portal"]');
      expect(await evaluate("document.querySelectorAll('.entity-portal').length")).toBe(0);
      await evaluate("fixture.releaseCrop()");
      await settle();
      expect(await evaluate("document.querySelectorAll('.entity-portal').length")).toBe(0);
    });
  }), 60000);

it.runIf(chrome)("loads watched roots, stops one, edits author and comma tags, opens a later body match", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async ({ click, clickText, waitFor, evaluate, settle }) => {
    const type = async (selector, value) => {
      await evaluate(`(() => { const el = document.querySelector('${selector}');
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(el, '${value}');
        el.dispatchEvent(new Event('input', { bubbles: true })); })()`);
      await settle();
    };
    await waitFor('[aria-label="移除文件夹 Reading"]');
    await click('[aria-label="移除文件夹 Reading"]');
    expect(await evaluate("document.querySelector('.library-directories').textContent")).toBe("Archive停止监视");
    await click('[aria-label="编辑文献信息 Alpha"]');
    await type('input[aria-label="作者"]', "Ada");
    await clickText("添加标签");
    await type('input[aria-label="标签 1"]', "red,green");
    await clickText("保存信息");
    expect(await evaluate("fixture.record()")).toMatchObject({ author: "Ada", tags: ["red,green"] });
    expect(await evaluate("document.querySelector('tbody').textContent")).toContain("#red,green");
    await click('[aria-label="编辑文献信息 Alpha"]');
    await type('input[aria-label="标签 1"]', "edited");
    await clickText("保存信息");
    expect(await evaluate("fixture.record().tags")).toEqual(["edited"]);
    await click('[aria-label="编辑文献信息 Alpha"]');
    await click('[aria-label="清除作者"]');
    await click('[aria-label="删除标签 1"]');
    await clickText("保存信息");
    expect(await evaluate("fixture.record()")).toMatchObject({ author: "", tags: [] });
    await type("input[type=search]", "quasar");
    await waitFor(".paper-library-open");
    expect(await evaluate("document.querySelector('tbody').textContent")).toContain("正文 · Late page quasar result");
    await click(".paper-library-open");
    await waitFor(".viewport");
  })), 60000);

it.runIf(chrome)("renders a PDF while state loading hangs and annotation data is missing", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async ({ click, waitFor, evaluate }) => {
    await waitFor('[title="Beta"]');
    await evaluate("fixture.missing()");
    await click('[title="Beta"]');
    await waitFor('.viewport canvas');
    expect(await evaluate("document.querySelector('nav span').textContent")).toBe("1 / 3");
    expect(await evaluate("document.querySelectorAll('.entity-portal, .annotations article').length")).toBe(0);
  })), 30000);

it.runIf(chrome)("keeps the bottom anchor when fit removes a horizontal scrollbar before resize delivery", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async ({ click, clickText, waitFor, evaluate, settle }) => {
    await waitFor('[title="Alpha"]');
    await click('[title="Alpha"]');
    await waitFor(".viewport canvas");
    // Match classic scrollbar geometry even on an overlay-only host. CSS
    // changes the scrollport in the same commit as zoom, before the next RO.
    await evaluate(`(() => {
      const style = document.createElement("style");
      style.textContent = '.page-single > .viewport { height: 638px; scrollbar-width: none }' +
        '.page-single > .viewport[data-zoom="8"] { height: 621px }';
      document.head.append(style);
    })()`);
    await settle();
    const height = () => evaluate("document.querySelector('.viewport').clientHeight");
    expect(await height()).toBe(638);
    await evaluate(`(() => {
      const v = document.querySelector(".viewport");
      v.dispatchEvent(new Event("gesturestart", { bubbles: true }));
      v.dispatchEvent(Object.assign(new Event("gesturechange", { bubbles: true }), { scale: 12 }));
    })()`);
    await waitFor('.viewport[data-render-zoom="8"]');
    expect(await height()).toBe(621);
    await evaluate("document.querySelector('.viewport').scrollTop = 1e6");
    await waitFor('section[aria-label="第 5 页"] canvas');
    await clickText("适应页宽", "nav");
    await waitFor('.viewport:not([data-render-zoom="8"])');
    await settle();
    expect(await height()).toBe(638);
    expect(await evaluate("document.querySelector('nav span').textContent")).toBe("5 / 5");
    expect(await evaluate(`(() => {
      const v = document.querySelector(".viewport");
      return Math.abs(v.scrollHeight - v.clientHeight - v.scrollTop);
    })()`)).toBeLessThan(1.25);
  })), 30000);

it.runIf(chrome)("holds the scan notice height while the next viewport has no diagnostics", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async ({ click, waitFor, evaluate, settle }) => {
    await waitFor('[title="Alpha"]');
    await evaluate(`(() => {
      const api = window.__TAURI_INTERNALS__, invoke = api.invoke.bind(api);
      api.invoke = async (command, args) => {
        if (command !== 'index_viewport') return invoke(command, args);
        return { ready: true, pages: 5, error: null, scannedPages: 1,
          diagnostics: args.first === 0 ? { 0: { kind: 'scan', hint: '扫描页', hidden: 0,
            corrupted: 0, imagePercent: 100 } } : {} };
      };
    })()`);
    await click('[title="Alpha"]');
    await waitFor('footer button[title="扫描页"]');
    const height = await evaluate("document.querySelector('.viewport').clientHeight");
    await evaluate("document.querySelector('.viewport').scrollTop = 999999");
    await settle();
    expect(await evaluate("document.querySelector('nav span').textContent")).toBe("5 / 5");
    expect(await evaluate("!!document.querySelector('footer button[title]')")).toBe(false);
    expect(await evaluate("document.querySelector('.viewport').clientHeight")).toBe(height);
  })), 30000);

it.runIf(chrome)("shows six library columns and saves only edited metadata, including explicit blanks", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async ({ click, clickText, evaluate, insertText, key, resize, settle, waitFor }) => {
    const cells = () => evaluate("[...document.querySelectorAll('tbody tr:first-child td')].map(c => c.innerText)");
    const edit = "tbody tr:first-child [aria-haspopup=dialog]";
    await waitFor(edit);
    expect(await evaluate("[...document.querySelectorAll('th')].map(t => t.innerText)"))
      .toEqual(["标题", "作者", "期刊 / 会议", "年份", "阅读进度", "操作"]);
    expect((await cells()).slice(0, 4)).toEqual(["Alpha", "—", "—", "—"]);
    await evaluate('fixture.update({ title: "Long title ".repeat(30), author: "Jane Doe, John Doe", venue: "ICCV", publishedYear: 2025, tags: ["a,b"] })');
    await settle();
    const row = await cells();
    expect(row).toHaveLength(6);
    expect(row[0]).toContain("#a,b");
    expect(row.join(" ")).not.toMatch(/alpha.pdf|未填写|John Doe|作者 ·/);
    expect(row.slice(1, 4)).toEqual(["Jane Doe", "ICCV", "2025"]);
    await resize(640, 480);
    expect(await evaluate("document.body.scrollWidth === innerWidth && document.querySelector('.library-items').scrollWidth > innerWidth")).toBe(true);
    await evaluate("document.querySelector('[aria-haspopup=dialog]').focus()");
    await key("Enter");
    await waitFor("dialog[open]");
    await key("Escape");
    expect(await evaluate("!!document.querySelector('dialog')")).toBe(false);
    await resize(1200);
    await click(edit);
    // Use Chrome's editing path. Assigning .value bypasses maxlength.
    const input = async year => {
      await evaluate('document.querySelector("#metadata-publishedYear").select()');
      await insertText(year);
      await settle();
      expect(await evaluate('document.querySelector("#metadata-publishedYear").value')).toBe(year);
    };
    for (const year of ["20000", "1899", "2100", "199", "20a0", "２０２２"]) {
      await input(year);
      expect(await evaluate("document.querySelector('dialog .open').disabled")).toBe(true);
      expect(await evaluate("document.querySelector('dialog [role=alert]').innerText")).toContain("1900");
      await key("Enter");
      expect(await evaluate("fixture.metadataPatch()")).toBeUndefined();
    }
    await input("1900");
    await evaluate('fixture.update({venue:"Updated", author:"Updated Name"})');
    await settle();
    await clickText("保存信息");
    expect(await evaluate("fixture.metadataPatch()")).toEqual({ publishedYear: "1900" });
    expect((await cells()).slice(1, 4)).toEqual(["Updated Name", "Updated", "1900"]);
    await click(edit);
    for (const name of ["标题", "作者", "期刊 / 会议", "年份"]) await click('[aria-label="清除' + name + '"]');
    await click('[aria-label="删除标签 1"]');
    await clickText("保存信息");
    expect(await evaluate("fixture.metadataPatch()")).toEqual({ title: "", author: "", venue: "", publishedYear: "", tags: [] });
    expect((await cells()).slice(0, 4)).toEqual(["—", "—", "—", "—"]);
  })), 60000);
