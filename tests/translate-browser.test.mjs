import { execFile, spawn } from "node:child_process";
import { once } from "node:events";
import { existsSync } from "node:fs";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { promisify } from "node:util";
import { build } from "vite";
import { expect, it } from "vitest";

const chrome = [process.env.CHROME_BIN, "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  "/usr/bin/google-chrome", "/usr/bin/chromium"].find(path => path && existsSync(path));

// Use real CSS geometry and hit testing. Small synthetic documents, isolated profiles, no web server.
async function withFixture(run) {
  const dir = await mkdtemp(join(tmpdir(), "pdfx-translate-"));
  try {
    await build({
      define: { "process.env.NODE_ENV": '"development"' },
      configFile: false, logLevel: "error",
      build: {
        outDir: dir, cssCodeSplit: false,
        lib: { entry: resolve("tests/translate-browser.jsx"), formats: ["iife"], name: "Fixture", fileName: () => "app.js" },
        rollupOptions: { output: { assetFileNames: "style.css" } },
      },
    });
    const page = join(dir, "index.html");
    await writeFile(page, '<!doctype html><meta charset="utf-8"><link rel="stylesheet" href="style.css"><div id="root"></div><script src="app.js"></script>');
    await run(dir, page);
  } finally {
    await rm(dir, { recursive: true, force: true, maxRetries: 3 });
  }
}

it.runIf(chrome)("keeps tabs isolated, resizes the left dock and preserves translation, consent and backlinks", () =>
  withFixture(async (dir, page) => {
    for (const width of [901, 640, 900, 1360, 1024, 840]) {
      const { stdout } = await promisify(execFile)(chrome, [
        "--headless", "--no-first-run", "--disable-background-networking",
        "--user-data-dir=" + join(dir, String(width)), "--window-size=" + width + (width === 640 ? ",480" : ",800"),
        "--dump-dom", "--virtual-time-budget=14000", pathToFileURL(page).href,
      ], { timeout: 15000 });
      expect(stdout.match(/data-result="([^"]+)"/)?.[1], "width " + width + " " + stdout.slice(0, 400)).toEqual("pass");
    }
  }), 60000);

// A private pipe lets Chrome generate trusted pointerdown/up/click and capture
// events in browser order without a network listener or a driver dependency.
async function withPointerPage(dir, page, run, query = "?pointer") {
  const child = spawn(chrome, ["--headless", "--no-first-run", "--disable-background-networking",
    "--user-data-dir=" + dir, "--remote-debugging-pipe", "about:blank"], { stdio: ["ignore", "ignore", "ignore", "pipe", "pipe"] });
  const exited = once(child, "exit");
  let id = 0, sessionId, buffer = "";
  const pending = new Map();
  child.stdio[4].setEncoding("utf8").on("data", chunk => {
    const packets = (buffer + chunk).split("\0");
    buffer = packets.pop();
    for (const packet of packets) {
      const message = JSON.parse(packet);
      pending.get(message.id)?.(message);
      pending.delete(message.id);
    }
  });
  function send(method, params = {}) {
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => { reject(new Error(method + " timed out")); }, 5000);
      pending.set(++id, message => {
        clearTimeout(timer);
        if (message.error) reject(new Error(message.error.message));
        else resolve(message.result);
      });
      child.stdio[3].write(JSON.stringify({ id, sessionId, method, params }) + "\0");
    });
  }
  async function evaluate(expression) {
    const { result, exceptionDetails } = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  }
  const settle = () => evaluate("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve())))");
  const resize = async width => {
    await send("Emulation.setDeviceMetricsOverride", { width, height: 800, deviceScaleFactor: 1, mobile: false });
    await settle();
  };
  const pointer = async (selector, endX, inset) => {
    const { x, y } = await evaluate(`(() => {
      const r = document.querySelector(${JSON.stringify(selector)}).getBoundingClientRect();
      return { x: r.x + (${inset ?? "r.width / 2"}), y: r.y + r.height / 2 };
    })()`);
    const mouse = (type, clientX, buttons) => send("Input.dispatchMouseEvent", { type, x: clientX, y, button: "left", buttons, clickCount: 1 });
    await mouse("mousePressed", x, 1);
    if (endX !== undefined) await mouse("mouseMoved", endX, 1);
    await mouse("mouseReleased", endX ?? x, 0);
    await settle();
  };
  const arrow = async key => {
    await evaluate('document.querySelector(".pane-resizer").focus()');
    for (const type of ["keyDown", "keyUp"]) await send("Input.dispatchKeyEvent", { type, key });
    await settle();
  };
  try {
    const { targetId } = await send("Target.createTarget", { url: "about:blank" });
    ({ sessionId } = await send("Target.attachToTarget", { targetId, flatten: true }));
    await resize(1024);
    await send("Page.navigate", { url: pathToFileURL(page).href + query });
    for (let i = 0; i < 100 && !await evaluate("Boolean(window.fixture)"); i++) await settle();
    const screenshot = async name => {
      if (!process.env.PDFX_TEST_SCREENSHOTS) return;
      const { data } = await send("Page.captureScreenshot");
      await writeFile(join(process.env.PDFX_TEST_SCREENSHOTS, name + ".png"), Buffer.from(data, "base64"));
    };
    await run({ evaluate, resize, pointer, arrow, screenshot });
  } finally {
    child.kill();
    await exited;
  }
}

it.runIf(chrome)("keeps the active translation during background close and clamps the comparison splitter", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async ({ evaluate, resize, pointer, arrow }) => {
    const status = () => evaluate("fixture.status()");
    const widths = () => evaluate("fixture.widths()");
    const divider = ".pane-resizer";
    for (const panel of [false, true]) {
      await evaluate("fixture.openPair()");
      await evaluate(`fixture.translate(${panel})`);
      const live = await status();
      expect(live).toMatchObject({ active: "Alpha", beta: true, view: panel ? "panel" : "bubble", count: 0 });
      // Hit the padding in bubble mode, then the nested × in panel mode.
      await pointer('[aria-label="关闭 Beta"]', undefined, panel ? undefined : 3);
      const target = panel ? "SPAN" : "BUTTON";
      expect(await evaluate("fixture.closeEvents")).toEqual(["pointerdown", "pointerup", "click"].map(type => type + ":" + target));
      expect(await status()).toEqual({ ...live, beta: false });
      await evaluate("fixture.finish()");
      expect(await status()).toEqual({ ...live, beta: false, completed: true });
    }
    // Switching away and closing the active tab each cancel exactly the live
    // key, even when a delta and terminal are delivered after cancellation.
    await evaluate("fixture.openPair()");
    for (const close of [false, true]) {
      await evaluate(`fixture.translate(${close})`);
      const live = await status();
      await pointer(close ? '[aria-label="关闭 Alpha"] span' : '[role="tab"][title="Beta"]');
      const stopped = await status();
      expect(stopped).toMatchObject({ active: close ? "文献库" : "Beta", view: "closed",
        stream: live.stream, cancels: 1, count: live.count + 1 });
      await evaluate("fixture.finish()");
      expect(await status()).toEqual(stopped);
      await pointer(close ? '[title="Alpha"].paper-library-open' : '[role="tab"][title="Alpha"]');
    }

    function checkWidths([actual, now, max, pdf, saved], expected, limit, stored = expected) {
      expect(actual).toBeCloseTo(expected, 1); // Chromium lays out fractional CSS pixels in 1/64px units.
      expect(now).toBe(expected);
      expect(max).toBe(limit);
      expect(pdf).toBeGreaterThanOrEqual(320);
      expect(saved).toBe(Math.round(stored));
    }
    for (const width of [901, 940, 1024, 1120, 1360]) {
      await resize(width);
      await pointer(divider, width - 2);
      const normal = Math.min(width * .65, width - 9 - 320);
      const limit = width - 9 - 320 - 200;
      const before = await widths();
      checkWidths(before, normal, normal);
      await evaluate("fixture.translate(true)");
      const opened = await widths();
      checkWidths(opened, limit, limit, normal);
      await evaluate("fixture.toggle()");
      checkWidths(await widths(), normal, normal);
      await evaluate("fixture.toggle()");
      await arrow("ArrowLeft");
      const left = await widths();
      checkWidths(left, limit - 16, limit);
      console.log(width, "[actual, now, max, PDF, stored]", before, opened, left);
      await arrow("ArrowRight");
      checkWidths(await widths(), limit, limit);
      await pointer(divider, 10);
      checkWidths(await widths(), 280, limit);
      await pointer(divider, width - 2);
      checkWidths(await widths(), limit, limit);
      expect(await status()).toMatchObject({ view: "panel", cancels: 0 });
      await evaluate("fixture.toggle()");
      checkWidths(await widths(), limit, normal);
      await pointer('[aria-label="关闭翻译"]');
    }
    await evaluate("fixture.translate(true)");
    await resize(1024);
    checkWidths(await widths(), 495, 495, 831);
    await resize(900);
    expect(await evaluate('document.querySelector(".pane-resizer").offsetWidth')).toBe(0);
    expect((await widths())[0]).toBe(900);
    await resize(1360);
    checkWidths(await widths(), 831, 831);
    await pointer(divider);
    expect(await status()).toMatchObject({ view: "closed", cancels: 1 });
    checkWidths(await widths(), 831, 884);
  })), 60000);

it.runIf(chrome)("lays out real browser page overlays, synchronizes panes and cancels only visible translations", () =>
  withFixture((dir,page) => withPointerPage(dir,page,async ({evaluate,resize,pointer,arrow,screenshot}) => {
    const wait = () => evaluate("new Promise(resolve => setTimeout(resolve, 240))");
    const log = () => evaluate("fixture.log()");
    const geometry = () => evaluate("fixture.geometry()");
    const select = async n => {await pointer('.translation-modes button:nth-child(' + n + ')'); await wait();};
    const scroll = async (top, mirror=false) => {
      await evaluate('document.querySelectorAll(".viewport")[' + Number(mirror) + '].scrollTop = ' + top);
      await wait();
    };
    const aligned = async () => {
      const g=await geometry();
      const [a,b]=g.panes;
      expect(g.toolbar).toBe(true);
      expect(await evaluate('document.querySelector("aside[role=alert]")?.textContent')).toBeUndefined();
      for(const p of g.panes) expect(p).toMatchObject({invalid:0,hits:true,clear:true});
      expect(a.ink).toBe(0);
      expect(b.ink).toBeGreaterThan(0);
      expect(b).toMatchObject({top:a.top,zoom:a.zoom,page:a.page,center:a.center,width:a.width,height:a.height});
      return g;
    };
    await resize(1360);
    await evaluate("fixture.openPair()");
    expect((await log()).plans).toEqual([]);
    await scroll(0);
    await select(2);
    console.log("inplace", JSON.stringify(await geometry()));
    expect((await log()).plans).toEqual([0]);
    expect(await evaluate('document.querySelector(".page-route").textContent')).toContain("回退主力");
    expect((await geometry()).panes[0]).toMatchObject({ink:3,invalid:0,links:1,hits:true,clear:true});
    await pointer(".page-retry"); await wait();
    expect((await log()).requests).toEqual([[0,0],[0,1],[0,2],[0,3],[0,2]]);
    await screenshot("inplace");
    await pointer('[data-overflow=true] button');
    expect(await evaluate('document.querySelector("dialog[open] p").textContent')).toBe((await log()).overflow);
    await pointer('dialog[open] button');
    await select(3);
    expect(await evaluate('document.querySelector(".translation-progress").textContent')).toContain("缓存 4");
    expect((await log()).requests).toHaveLength(5);
    await evaluate("fixture.editTerm()"); await wait();
    expect((await log()).requests.slice(5)).toEqual([[0,0]]);
    await select(1); await select(2); await select(3);
    expect((await log()).requests).toHaveLength(6);
    for (const width of [1360,901,900,640,1024]) {
      await resize(width); await scroll(0);
      const g=await aligned();
      console.log("paired",width,JSON.stringify(g));
      expect(g.panes[0].links).toBeGreaterThan(0);
      await screenshot("dual-"+width);
    }
    expect((await log()).probes).toBe(0);
    await scroll(1290,true);
    const before=(await aligned()).panes[0];
    await pointer('[aria-label="放大"]'); await wait();
    const after=(await aligned()).panes[0];
    expect(+after.zoom).toBeGreaterThan(+before.zoom);
    expect(after.page).toBe(before.page);
    expect(Math.abs(before.center-after.center)).toBeLessThan(.003);
    for (const width of [900,901,1024]) {
      await resize(width); await wait();
      const projected=(await aligned()).panes[0];
      expect(projected.page).toBe(before.page);
      expect(Math.abs(projected.center-before.center)).toBeLessThan(.003);
    }
    await pointer('[title="原始大小"]');
    await pointer(".pane-resizer", 463); await wait();
    const wide=await aligned();
    await arrow("ArrowLeft"); await wait();
    const narrow=await aligned();
    expect(narrow.dock).toBe(wide.dock-16);
    expect(narrow.panes[0].page).toBe(before.page);
    expect(Math.abs(before.center-narrow.panes[0].center)).toBeLessThan(.003);
    console.log("anchor",JSON.stringify([before,after,narrow.panes[0]]));
    await select(1);
    await evaluate("fixture.hold()");
    await select(3);
    const live=await log();
    expect(live.active.length).toBe(2);
    await scroll(22000);
    const far=await log();
    expect(far.cancelled).toEqual(live.active);
    expect(far.active.length).toBe(2);
    const farPosition=(await aligned()).panes[0];
    await pointer('[role="tab"][title="Beta"]'); await wait();
    expect((await log()).cancelled.slice(-2)).toEqual(far.active);
    expect(await evaluate('document.querySelector(".translation-modes button[aria-pressed=true]").textContent')).toBe("原文");
    await pointer('[role="tab"][title="Alpha"]'); await wait();
    await evaluate("fixture.late()");
    expect(await evaluate('document.body.textContent.includes("迟到")')).toBe(false);
    expect((await aligned()).panes[0].top).toBe(farPosition.top);
    const restored=await log();
    expect(restored.active[0].epoch).toBeGreaterThan(far.active[0].epoch);
    await pointer('[aria-label="关闭 Beta"] span');
    expect((await log()).active).toEqual(restored.active);
    await select(1);
    expect((await log()).cancelled.slice(-2)).toEqual(restored.active);
    await select(2);
    const final=await log();
    expect(final.active.length).toBe(2);
    await pointer('[aria-label="关闭 Alpha"] span'); await wait();
    const end=await log();
    expect(end.cancelled.slice(-2)).toEqual(final.active);
    expect(end.active).toHaveLength(0);
    expect(end.peak).toBe(2);
    expect([...new Set(end.plans)]).toEqual([0,1,2,16]);
    expect(end.probes).toBe(0);
    console.log("73 pages", JSON.stringify({plans:end.plans,peak:end.peak,cancelled:end.cancelled.length}));
  }, "?pages")), 60000);
