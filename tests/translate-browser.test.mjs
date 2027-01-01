import { deflateSync } from "node:zlib";
import { ruledPages, regions } from "./mask-regions.js";
import { execFile } from "node:child_process";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { promisify } from "node:util";
import { build } from "vite";
import { expect, it } from "vitest";
import { chrome, dumpDom, launchBrowser } from "./browser.mjs";
import { renderToString } from "katex";

// Use real CSS geometry and hit testing. Small synthetic documents, isolated profiles, no web server.
async function withFixture(run, entry = "tests/translate-browser.jsx") {
  const dir = await mkdtemp(join(tmpdir(), "pdfx-translate-"));
  try {
    await build({
      define: { "process.env.NODE_ENV": '"development"' },
      configFile: false, logLevel: "error",
      build: {
        outDir: dir, cssCodeSplit: false,
        lib: { entry: resolve(entry), formats: ["iife"], name: "Fixture", fileName: () => "app.js" },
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
      const { stdout } = await dumpDom([
        "--user-data-dir=" + join(dir, String(width)), "--window-size=" + width + (width === 640 ? ",480" : ",800"),
        "--dump-dom", "--virtual-time-budget=14000", pathToFileURL(page).href,
      ]);
      console.log("settings geometry",stdout.match(/data-geometry="([^"]+)"/)?.[1]);
      expect(stdout.match(/data-result="([^"]+)"/)?.[1], "width " + width + " " + stdout.slice(0, 400)).toEqual("pass");
    }
    // Window decorations vary. Reproduce the short content area directly.
    await withPointerPage(dir,page,async ({resize,evaluate}) => {
      await resize(640,337);
      await evaluate("fixture.dock()");
      const sizes=await evaluate("document.body.dataset.geometry.split(',').map(Number)");
      console.log("settings geometry",sizes.join(","));
      expect(sizes.slice(0,2)).toEqual([640,337]);
      expect(sizes[3]).toBeGreaterThan(sizes[2]);
      expect(sizes[3]).toBeLessThanOrEqual(sizes[5]);
    });
  }), 60000);

it.runIf(chrome)("uses one accessible sidebar switch and four dock views", () =>
  withFixture(async (dir, page) => {
    for (const width of [1360,640]) await withPointerPage(dir,page,async ({evaluate,resize,pointer,press}) => {
      await resize(width,960);
      const toggle="nav button[aria-expanded]";
      const tab = i => ".agent-dock-tab:nth-child("+i+")";
      const state = () => evaluate(`(() => {
        const toolbar=document.querySelector("nav button[aria-expanded]");
        const dock=document.querySelector(".agent-dock");
        return { name:toolbar.textContent, open:[toolbar.ariaPressed,toolbar.ariaExpanded,!!dock],
          toggles:document.querySelectorAll("nav button[aria-expanded]").length,
          modes:document.querySelectorAll(".sidebar-modes button").length,
          tabs:document.querySelectorAll('.agent-dock [role=tab]').length,
          close:[...document.querySelectorAll(".agent-dock button")].filter(b=>b.textContent==="收起").length,
          active:document.querySelector('.agent-dock [aria-selected=true]')?.textContent,
          panel:document.querySelector('#reader-sidebar-panel')?.ariaLabel,
          draft:document.querySelector(".annotation-editor textarea")?.value,
          agent:!!document.querySelector("#agent-message-reply"),
          stacked:dock?.getBoundingClientRect().top>=document.querySelector(".viewport").getBoundingClientRect().bottom };
      })()`);
      const opened={name:"侧栏",open:["true","true",true],toggles:1,modes:0,tabs:4,close:1,stacked:width<=900};
      const closed={open:["false","false",false],tabs:0,close:0};
      console.log("sidebar",width,JSON.stringify(await state()));
      expect(await state()).toMatchObject(opened);
      const labels=["AI 问答","目录","图表与公式","批注"];
      for (const [i,label] of labels.entries()) {
        await pointer(tab(i+1));
        expect(await state()).toMatchObject({...opened,active:label,panel:label});
      }
      for (const [key,index] of [["ArrowRight",0],["ArrowLeft",3],["Home",0],["ArrowRight",1],["End",3]]) {
        await press(key);
        expect(await state()).toMatchObject({active:labels[index],panel:labels[index]});
      }
      await pointer('[aria-label="收起侧栏"]');
      expect(await state()).toMatchObject(closed);
      await pointer(toggle);
      expect(await state()).toMatchObject({...opened,active:"批注"});
      await pointer(toggle);
      expect(await state()).toMatchObject(closed);
      await evaluate('document.querySelector(".page-backlink").scrollIntoView({block:"center"})');
      await pointer(".page-backlink");
      expect(await evaluate('document.activeElement.id')).toBe("agent-message-reply");
      expect(await state()).toMatchObject({...opened,active:"AI 问答",agent:true});
      await pointer(".annotate-answer");
      expect(await state()).toMatchObject({...opened,active:"批注",draft:"Reply"});
      console.log("sidebar routes",width,JSON.stringify(await state()));
      await evaluate('document.querySelector(".page-backlink").scrollIntoView({block:"center"})');
      await pointer(".page-backlink");
      expect(await state()).toMatchObject({...opened,active:"AI 问答",agent:true});
    },"?sidebar");
  }),30000);

it.runIf(chrome)("refuses unreachable or impostor Magpie endpoints and clears state on switch", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async ({ evaluate }) => {
    const offline = await evaluate('fixture.endpointConfig("localhost:4100", "offline")');
    expect(offline).toMatchObject({ endpoint: null, saves: [], models: [""], status: expect.stringContaining("不可达") });

    const wrong = await evaluate('fixture.endpointConfig("localhost:4100", "wrong")');
    expect(wrong).toMatchObject({ endpoint: null, saves: [], models: [""], status: expect.stringContaining("非 Magpie") });

    const connected = await evaluate('fixture.endpointConfig("localhost:4100")');
    expect(connected).toMatchObject({ endpoint: "localhost:4100", saves: ["localhost:4100"], models: ["", "Fresh"], source: "自定义配置", status: expect.stringContaining("已连接") });

    const cleared = await evaluate('fixture.endpointConfig("")');
    expect(cleared).toMatchObject({ endpoint: null, saves: ["localhost:4100", null], models: ["", "Mock"], source: "默认", status: expect.stringContaining("已连接") });
  }, "?pointer")),30000);

it.runIf(chrome)("D1 completes a sentence, long passage and image without moving the source", () =>
  withFixture((dir,page) => withPointerPage(dir,page,async ({evaluate}) => {
    expect(await evaluate("fixture.translateSamples()")).toEqual([3,0,true,68]);
  })),15000);

it.runIf(chrome)("B2 chooses either answer directly from the page before any forward jump", () =>
  withFixture((dir,page) => withPointerPage(dir,page,async ({evaluate, pointer, resize}) => {
    await evaluate('document.querySelector("main.viewport").scrollTop = 1500');
    await resize(1024);
    const link = 'section[data-page="1"] .page-backlink';
    const dialog = 'dialog.backlink-chooser[open]';
    for (const id of ["image1", "text0"]) {
      await pointer(link);
      expect(await evaluate(`Array.from(document.querySelectorAll('${dialog} [data-answer]'), b => b.innerText)`))
        .toEqual([expect.stringMatching(/Question 0.*Answer 0.*证据 · text0/s), expect.stringMatching(/Question 1.*Answer 1.*证据 · image1/s)]);
      await pointer(dialog + ' [data-answer="' + id + '"]');
      expect(await evaluate(`(() => {
        const article = document.activeElement;
        const token = article.querySelector("button.grounding-citation");
        const frame = document.querySelector(".agent-messages").getBoundingClientRect();
        const r = token?.getBoundingClientRect();
        return [article.id, token?.textContent, r?.top >= frame.top && r?.bottom <= frame.bottom,
          document.querySelector("main.viewport").scrollTop, !!document.querySelector("dialog[open],.agent-return,.grounding-highlight")];
      })()`)).toEqual(["agent-message-" + id, "[P2]", true, 1500, false]);
    }
  },"?anchors")),15000);

it.runIf(chrome)("B2 hides expired backlinks after reopening and counts only current answers", () =>
  withFixture((dir,page) => withPointerPage(dir,page,async ({evaluate, pointer, resize}) => {
    const link = 'section[data-page="1"] .page-backlink';
    const scroll = async () => {
      await evaluate('document.querySelector("main.viewport").scrollTop = 1500');
      await resize(1024);
    };
    const status = () => evaluate(`({
      ...fixture.pageLinks(), badge:document.querySelector('${link}')?.textContent ?? null,
      top:document.querySelector("main.viewport").scrollTop,
      dialog:!!document.querySelector("dialog[open]"),
      forward:!!document.querySelector(".agent-return,.grounding-highlight")
    })`);
    const history = [["text0",7,"text0"], ["image1",7,"image1"]];
    const old = ["text0","image1"];
    await scroll();
    expect(await status()).toEqual({ raw:{handle:"doc-7",epoch:7,ids:old}, saved:history,
      badge:"2 条 Agent 反查", top:1500, dialog:false, forward:false });
    await evaluate("fixture.openPair()");
    await scroll();
    const fresh = [];
    for (let count=0; count<=2; count++) {
      if (count) {
        await evaluate('fixture.typeQuestion("Current ' + count + '")');
        await pointer(".agent-compose [type=submit]");
        const turn = await evaluate("fixture.agent().turns.at(-1)");
        expect(turn).toMatchObject({docHandle:"doc-9",epoch:9,question:"Current " + count});
        fresh.push(turn.messageId);
      }
      const expected = {raw:{handle:"doc-9",epoch:9,ids:[...old,...fresh]},
        saved:[...history,...fresh.map((id,i) => [id,9,"current"+(i+1)])],
        badge:count ? count + " 条 Agent 反查" : null, top:1500, dialog:false, forward:false};
      expect(await status()).toEqual(expected);
      if (!count) {
        expect(await evaluate('document.querySelectorAll(".page-backlink,dialog[open]").length')).toBe(0);
      }
      for (const id of [...fresh].reverse()) {
        await pointer(link);
        if (count === 2) {
          expect(await evaluate('Array.from(document.querySelectorAll("dialog[open] [data-answer]"), b => b.dataset.answer)'))
            .toEqual(fresh);
          await pointer('dialog[open] [data-answer="' + id + '"]');
        }
        expect(await status()).toEqual(expected);
        expect(await evaluate(`(() => {
          const a = document.activeElement;
          const r = a.querySelector("button.grounding-citation")?.getBoundingClientRect();
          const frame = document.querySelector(".agent-messages").getBoundingClientRect();
          return [a.id, r?.top >= frame.top && r?.bottom <= frame.bottom];
        })()`)).toEqual(["agent-message-" + id,true]);
      }
    }
  },"?anchors")),15000);

it.runIf(chrome)("B2 follows 20 low anchors, finds the right answer among siblings and returns", () =>
  withFixture((dir,page) => withPointerPage(dir,page,async ({evaluate}) => {
    expect(await evaluate(`(async () => {
      const pane = document.querySelector("main.viewport");
      const settle = () => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
      pane.scrollTop = 121;
      await settle();
      const start = pane.scrollTop;
      const focused = [];
      const scroll = Element.prototype.scrollIntoView;
      Element.prototype.scrollIntoView = function(options) {
        if (this.id.startsWith("agent-message-")) focused.push(this.id);
        scroll.call(this, options);
      };
      for (let i=0; i<20; i++) {
        const id = "agent-message-" + (i%2 ? "image" : "text") + i;
        const article = document.getElementById(id);
        article.querySelector("span.grounding-citation").click();
        if (pane.scrollTop !== start) return "forged " + i;
        article.querySelector("button.grounding-citation").click();
        await settle();
        const section = pane.querySelector('section[data-page="' + (1+Math.floor(i/2)) + '"]');
        const mark = section?.querySelector(".grounding-highlight")?.getBoundingClientRect();
        const frame = pane.getBoundingClientRect();
        if (!mark || mark.bottom>frame.bottom || mark.top<frame.top || mark.left<frame.left || mark.right>frame.right)
          return "offscreen " + i;
        focused.length = 0;
        const link = section.querySelector(".page-backlink");
        const r = link.getBoundingClientRect();
        if (r.top<frame.top || r.bottom>frame.bottom) return "backlink offscreen " + i;
        link.click();
        await settle();
        const choice = document.querySelector('dialog[open] [data-answer="' + id.slice("agent-message-".length) + '"]');
        if (!choice) return "missing choice " + i;
        choice.click();
        await settle();
        if (focused.at(-1)!==id) return "wrong answer " + i;
        document.querySelector(".agent-return").click();
        await settle();
        if (pane.scrollTop!==start) return "return " + i;
      }
      return "20/20";
    })()`)).toBe("20/20");
  },"?anchors")),15000);

// A private pipe lets Chrome generate trusted pointerdown/up/click and capture
// events in browser order without a network listener or a driver dependency.
async function withPointerPage(dir, page, run, query = "?pointer") {
  const browser = launchBrowser(dir, 5000);
  let sessionId;
  const send = (method, params) => browser.send(method, params, sessionId);
  async function evaluate(expression) {
    const { result, exceptionDetails } = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? exceptionDetails.text);
    return result.value;
  }
  const settle = () => evaluate("new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve())))");
  const resize = async (width, height = 800) => {
    await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false });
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
  const press = async key => {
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
      const { data } = await send("Page.captureScreenshot");
      if (process.env.PDFX_TEST_SCREENSHOTS) await writeFile(join(process.env.PDFX_TEST_SCREENSHOTS, name + ".png"), Buffer.from(data, "base64"));
      return data;
    };
    const arrow = async key => {
      await evaluate('document.querySelector(".pane-resizer").focus()');
      await press(key);
    };
    await run({ evaluate, resize, pointer, arrow, press, screenshot });
  } finally {
    await browser.close();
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
      if (g.style) {
        expect(g.style).toMatchObject({
          fontSize: g.style.parentFontSize,
          color: g.style.parentColor,
          letterSpacing: "normal",
        });
        expect(g.style.fontSize).not.toBe("18px");
        expect(g.style.color).not.toBe("rgb(21, 89, 73)");
        expect(g.style.fontWeight).toBeGreaterThanOrEqual(600);
      }
      for(const p of g.panes) expect(p).toMatchObject({invalid:0,rightOverflow:0,verticalOverlap:0,hits:true,clear:true});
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
    const lanes=6;
    const cancelledAll=(all, expected)=>expected.every(item=>all.some(value=>JSON.stringify(value)===JSON.stringify(item)));
    expect(live.active.length).toBe(lanes);
    await scroll(22000);
    const far=await log();
    expect(far.cancelled).toEqual(live.active);
    expect(far.active.length).toBeGreaterThan(0);
    expect(far.active.length).toBeLessThanOrEqual(lanes);
    const farPosition=(await aligned()).panes[0];
    await pointer('[role="tab"][title="Beta"]'); await wait();
    expect(cancelledAll((await log()).cancelled, far.active)).toBe(true);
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
    expect(cancelledAll((await log()).cancelled, restored.active)).toBe(true);
    await select(2);
    const final=await log();
    expect(final.active.length).toBeGreaterThan(0);
    expect(final.active.length).toBeLessThanOrEqual(lanes);
    await pointer('[aria-label="关闭 Alpha"] span'); await wait();
    const end=await log();
    expect(cancelledAll(end.cancelled, final.active)).toBe(true);
    expect(end.active).toHaveLength(0);
    expect(end.peak).toBe(lanes);
    expect([...new Set(end.plans)]).toEqual([0,1,2,16]);
    expect(end.probes).toBe(0);
    console.log("73 pages", JSON.stringify({plans:end.plans,peak:end.peak,cancelled:end.cancelled.length}));
  }, "?pages")), 60000);

for (const [query, label] of [["?scan","扫描文档"],["?corrupt","文字层损坏"]]) {
  it.runIf(chrome)("requires an explicit crop and separate image consent " + label, () =>
    withFixture((dir,page) => withPointerPage(dir,page, async ({ evaluate,pointer }) => {
      expect(await evaluate("document.querySelector('footer button').textContent")).toContain(label);
      expect(await evaluate("document.querySelector('.agent-sidebar').textContent")).toContain(label);
      await pointer("footer button");
      expect(await evaluate("fixture.crops()")).toBe(0);
      expect((await evaluate("fixture.agent()")).turns).toHaveLength(0);
      await evaluate("fixture.crop()");
      expect(await evaluate("fixture.crops()")).toBe(1);
      expect(await evaluate("document.querySelector('.agent-pills').textContent")).toContain("仅本地预览");
      await evaluate("fixture.discoverVision()");
      expect(await evaluate("document.querySelector('.agent-pills input').checked")).toBe(false);
      if (query === "?corrupt") await pointer(".agent-pills input");
      await evaluate('fixture.typeQuestion("What is visible?")');
      await pointer(".agent-compose [type=submit]");
      const {turns}=await evaluate("fixture.agent()");
      expect(turns).toHaveLength(1);
      expect(turns[0].contextPills.filter(p => p.imagePng)).toHaveLength(query === "?scan" ? 0 : 1);
      expect(turns[0].confirmedImages).toEqual(query === "?scan" ? [] : ["crop_sample"]);
    },query)),30000);
}
it.runIf(chrome)("sends the first question exactly once by clicking with both slots unset", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async ({ evaluate, pointer }) => {
    const prompt = "What does the current paper measure?";
    expect((await evaluate("fixture.agent()")).discoveryCalls).toEqual([]);
    await evaluate('fixture.typeQuestion(' + JSON.stringify(prompt) + ')');
    const before = await evaluate("fixture.agent()");
    expect(before).toMatchObject({ discoveryCalls: [], disabled: false, turns: [] });
    await pointer(".agent-compose [type=submit]");
    const after = await evaluate("fixture.agent()");
    console.log("empty-slot first click", after);
    expect(after.discoveryCalls).toEqual(["magpie_models"]);
    expect(after.turns).toHaveLength(1);
    expect(after.turns[0]).toMatchObject({ question: prompt, docHandle: before.docHandle, epoch: before.epoch,
      sessionId: "session-" + before.docId, modelId: "Mock", protocol: "open-ai-responses" });
  })), 30000);

it.runIf(chrome)("preserves question and cards on stop and switches routes only for the retry", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async ({ evaluate, pointer }) => {
    await evaluate('fixture.discovery("retry"); fixture.attach()');
    await evaluate('fixture.typeQuestion("Verify this claim")');
    await pointer(".agent-compose [type=submit]");
    expect(await evaluate("fixture.changeSlot()")).toBe(true);
    await pointer(".agent-compose [type=button]");
    const stopped = await evaluate("fixture.agent()");
    expect(stopped.question).toBe("Verify this claim");
    expect(stopped.turns).toHaveLength(1);
    const first = stopped.turns[0];
    expect(first.modelId).toBe("Mock");
    expect(first.contextPills).toHaveLength(1);
    expect(await evaluate("fixture.changeSlot()")).toBe(false);
    await pointer(".agent-compose [type=submit]");
    const retried = await evaluate("fixture.agent()");
    expect(retried.turns).toHaveLength(2);
    expect(retried.turns[1]).toMatchObject({ question:first.question, contextPills:first.contextPills,
      modelId:"Light", protocol:"open-ai-chat-completions" });
    expect(retried.turns[1].requestId).not.toBe(first.requestId);
  })), 30000);

it.runIf(chrome)("keeps the draft across stopped discovery and rejects an expired native epoch before dispatch", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async ({ evaluate, pointer }) => {
    await evaluate('fixture.typeQuestion("Which dataset?")');
    await evaluate('fixture.discovery("hold")');
    await pointer(".agent-compose [type=submit]");
    await pointer(".agent-compose [type=button]");
    await evaluate('fixture.release()');
    expect(await evaluate("fixture.agent()")).toMatchObject({ turns: [], disabled: false, question: "Which dataset?" });
    await pointer(".agent-compose [type=submit]");
    await evaluate('fixture.expireGrant(); fixture.release()');
    await evaluate('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))');
    const stale = await evaluate("fixture.agent()");
    expect(stale).toMatchObject({ discoveryCalls: ["magpie_models", "magpie_models"], turns: [], disabled: false,
      question: "Which dataset?" });
    expect(stale.notice).toContain("文档已切换");
  })), 30000);

it.runIf(chrome)("discovers a model only on an empty-slot submission and retires it with the old grant", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async ({ evaluate, pointer }) => {
    const status = () => evaluate("fixture.agent()");
    const prompt = "What does the current paper measure?";
    const submit = () => pointer(".agent-compose [type=submit]");
    await evaluate('fixture.typeQuestion(' + JSON.stringify(prompt) + ')');
    const initial = await status();
    await evaluate('fixture.discovery("offline")');
    await submit();
    const offline = await status();
    console.log("empty slots", initial, "first click", offline);
    expect(initial).toMatchObject({ question: prompt, disabled: false, discoveryCalls: [], turns: [] });
    expect(offline).toMatchObject({ question: prompt, disabled: false, turns: [] });
    expect(offline.notice).toMatch(/Magpie.*打开配置/);
    await evaluate('fixture.discovery("empty")');
    await submit();
    const empty = await status();
    expect(empty).toMatchObject({ question: prompt, disabled: false, turns: [] });
    expect(empty.notice).toMatch(/无可用模型.*打开配置/);
    await evaluate('fixture.discovery("disconnected")');
    await submit();
    const disconnected = await status();
    expect(disconnected).toMatchObject({ question: prompt, disabled: false, turns: [] });
    expect(disconnected.notice).toMatch(/不可达.*打开配置/);
    await evaluate('fixture.discovery("hold")');
    await submit();
    await evaluate('document.querySelector(".agent-compose").requestSubmit()');
    await evaluate('fixture.openPair()');
    await evaluate('fixture.release()');
    const restored = await status();
    expect(restored.epoch).toBeGreaterThan(initial.epoch);
    expect(restored).toMatchObject({ question: prompt, turns: [], docId: initial.docId });
    await evaluate('fixture.discovery("ready")');
    await evaluate('const form = document.querySelector(".agent-compose"); form.requestSubmit(); form.requestSubmit()');
    await evaluate('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))');
    const sent = await status();
    console.log("empty catalogue", empty.notice, "direct submission", sent);
    expect(sent.discoveryCalls).toEqual(Array(5).fill("magpie_models"));
    expect(sent.turns).toHaveLength(1);
    expect(sent.turns[0]).toMatchObject({ question: prompt, docHandle: restored.docHandle, epoch: restored.epoch,
      sessionId: "session-" + restored.docId, modelId: "Mock", protocol: "open-ai-responses" });
  })), 30000);

// Exercise the fallback for a background hidden in an opaque page-sized form.
it.runIf(chrome)("leaves a run spanning two background colors uncovered even without object metadata", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async ({ evaluate, pointer }) => {
    await pointer(".translation-modes button:nth-child(2)");
    await evaluate("new Promise(resolve => setTimeout(resolve, 300))");
    const count = () => evaluate('document.querySelector("section").querySelectorAll(".page-ink").length');
    const before = await count();
    expect(before).toBeGreaterThan(1);
    await evaluate('(' + function () {
      const section = document.querySelector("section");
      const tile = section.querySelector("canvas[data-view]");
      const r = tile.getBoundingClientRect();
      const ink = section.querySelector(".page-ink").getBoundingClientRect();
      const ctx = tile.getContext("2d");
      ctx.fillStyle = "#468bad";
      ctx.fillRect((ink.left-r.left)*tile.width/r.width, (ink.top-r.top)*tile.height/r.height-3,
        ink.width*tile.width/r.width/2, ink.height*tile.height/r.height+6);
      tile.dataset.view = tile.dataset.view;
    }.toString() + ')()');
    await evaluate('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))');
    expect(await count()).toBe(before-1);
  }, "?pages")), 30000);

it.runIf(chrome)("v1 UX7 stage three keeps live markup, math and masks stable through three zooms", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async ({ evaluate, resize, pointer }) => {
    await resize(1360, 900);
    await pointer(".translation-modes button:nth-child(2)");
    await evaluate("new Promise(resolve => setTimeout(resolve, 420))");
    const inspect = () => evaluate(`(() => {
      const page = document.querySelector('main.viewport section[data-page="0"]');
      const inks = [...page.querySelectorAll('.page-ink')];
      const masks = [...page.querySelectorAll('.page-mask')];
      const covered = inks.every(ink => {
        const r = ink.getBoundingClientRect();
        return masks.some(mask => { const m = mask.getBoundingClientRect();
          return m.left <= (r.left+r.right)/2 && m.right >= (r.left+r.right)/2 &&
            m.top <= (r.top+r.bottom)/2 && m.bottom >= (r.top+r.bottom)/2 &&
            getComputedStyle(mask).backgroundColor !== 'rgba(0, 0, 0, 0)'; });
      });
      return { zoom:+document.querySelector('main.viewport').dataset.zoom,
        raw:[...document.querySelectorAll('.page-ink')].some(n => /\\\\[()]/.test(n.textContent)),
        strong:page.querySelectorAll('.page-ink strong').length,
        em:page.querySelectorAll('.page-ink em').length,
        math:page.querySelectorAll('.page-ink .katex').length,
        masks:masks.length, covered,
        overflow:[...inks].filter(n => { const r=n.getBoundingClientRect(), p=page.getBoundingClientRect();
          return r.left<p.left-1 || r.right>p.right+1 || r.top<p.top-1 || r.bottom>p.bottom+1; }).length };
    })()`);
    const initial = await inspect();
    expect(initial.strong).toBeGreaterThan(0);
    expect(initial.em).toBeGreaterThan(0);
    expect(initial.math).toBeGreaterThan(0);
    expect(initial.raw).toBe(false);
    expect(initial.masks).toBeGreaterThan(0);
    expect(initial.covered).toBe(true);
    expect(initial.overflow).toBe(0);
    for (let i=0; i<5; i++) { await pointer('[aria-label="缩小"]'); await evaluate('new Promise(resolve => setTimeout(resolve, 80))'); }
    for (const state of [await inspect()]) {
      expect(state.zoom).toBeGreaterThan(0.2);
      expect(state.overflow).toBe(0);
      expect(state.raw).toBe(false);
      expect(state.covered).toBe(true);
    }
    await pointer('.translation-modes button:nth-child(3)');
    await evaluate("new Promise(resolve => setTimeout(resolve, 420))");
    const dual = await evaluate(`(() => [...document.querySelectorAll('.viewport')].map(view => ({
      label:view.getAttribute('aria-label'), masks:view.querySelectorAll('.page-mask').length,
      ink:view.querySelectorAll('.page-ink').length,
      opaque:[...view.querySelectorAll('.page-mask')].every(n => getComputedStyle(n).backgroundColor !== 'rgba(0, 0, 0, 0)')
    })) )()`);
    expect(dual.filter(p => p.label === 'PDF 原址译文').every(p => p.ink > 0 && p.masks > 0 && p.opaque)).toBe(true);
  }, "?pages")), 60000);

it.runIf(chrome)("renders Atlas pages 3 and 4 with live markup, math fragments and no raw delimiters", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async ({ evaluate, pointer, resize }) => {
    await resize(1360, 900);
    const waitForInk = pageIndex => evaluate(`new Promise(resolve => {
      const deadline = performance.now() + 3000;
      const check = () => {
        const page = document.querySelector('section[data-page="${pageIndex}"]');
        if (page?.querySelector('.page-ink') || performance.now() >= deadline) resolve();
        else requestAnimationFrame(check);
      };
      check();
    })`);
    await pointer(".translation-modes button:nth-child(2)");
    const next = async pageIndex => {
      await pointer('nav button[aria-label="下一页"]');
      await evaluate(`new Promise(resolve => {
        const target = ${pageIndex + 1};
        const deadline = performance.now() + 3000;
        const check = () => {
          const label = document.querySelector('nav span')?.textContent ?? '';
          if (Number(label.split('/')[0].trim()) === target || performance.now() >= deadline) resolve();
          else requestAnimationFrame(check);
        };
        check();
      })`);
    };
    await waitForInk(0);
    await next(1);
    await next(2);
    await waitForInk(2);
    const inspect = pageIndex => evaluate(`(() => {
      const page = document.querySelector('section[data-page="${pageIndex}"]');
      const text = page?.textContent ?? "";
      const inks = [...(page?.querySelectorAll('.page-ink') ?? [])];
      const raw = /\\\\[()]/.test(text);
      const xss = [...(page?.querySelectorAll('.page-ink script,.page-ink img,.page-ink iframe,.page-ink svg') ?? [])].length;
      const ranges = inks.map(node => { const range=document.createRange(); range.selectNodeContents(node); return [...range.getClientRects()]; }).flat();
      const box = page?.getBoundingClientRect();
      return { text, raw, xss, strong:page?.querySelectorAll('strong').length ?? 0,
        em:page?.querySelectorAll('em').length ?? 0, math:page?.querySelectorAll('.katex,.page-math').length ?? 0,
        visible:ranges.every(r => !box || (r.left >= box.left - 1 && r.right <= box.right + 1 && r.top >= box.top - 1 && r.bottom <= box.bottom + 1)) };
    })()`);
    const atlas3 = await inspect(2);
    expect(atlas3.raw).toBe(false);
    expect(atlas3.xss).toBe(0);
    expect(atlas3.strong).toBeGreaterThan(0);
    expect(atlas3.em).toBeGreaterThan(0);
    expect(atlas3.math).toBeGreaterThan(0);
    expect(atlas3.text).toContain("0 < t < 1");
    expect(atlas3.visible).toBe(true);
    await next(3);
    await waitForInk(3);
    const atlas4 = await inspect(3);
    expect(atlas4.raw).toBe(false);
    expect(atlas4.xss).toBe(0);
    expect(atlas4.math).toBeGreaterThan(0);
    expect(atlas4.text).toContain("通过反射");
    expect(atlas4.visible).toBe(true);
  }, "?pages")), 30000);

// Rebuild native evidence each run. No checked-in PDF, bitmap or expected block list.
const nativeBrowser = it.runIf(chrome && process.platform === "darwin" && process.arch === "arm64");
nativeBrowser("keeps blue rectangles and isolated formulas beside spanning tails intact even with a narrowed flow limit",
  () => checkPages("tail", "mixed::spanning_tail_protected_pixels", "PDFX_TAIL_DIR"), 120000);
nativeBrowser("preserves real PDFium chart pixels in both translation modes at all four rotations",
  () => checkPages("mixed", "mixed_page_graphics", "PDFX_MIXED_DIR"), 240000);
nativeBrowser("preserves every PDFium review number next to large headings on cold and warm opens",
  () => checkPages("gutter", "hard::gutter_heading", "PDFX_GUTTER_DIR"), 45000);
nativeBrowser("protects both halves of a PDFium continued table through all rotations",
  () => checkPages("continued", "hard::continued_tables", "PDFX_CONTINUED_DIR"), 75000);
nativeBrowser("protects a PDFium booktabs table and translates both outside columns",
  () => checkPages("booktabs", "mixed::booktabs_graphics", "PDFX_BOOKTABS_DIR"), 30000);
nativeBrowser("protects a tall PDFium booktabs table and translates both outside columns",
  () => checkPages("tall", "tall_booktabs_graphics", "PDFX_TALL_DIR"), 30000);
nativeBrowser("protects a sparse PDFium booktabs table with whitespace below the last row",
  () => checkPages("sparse", "sparse_booktabs_graphics", "PDFX_SPARSE_DIR"), 30000);
nativeBrowser("translates prose between PDFium header and footer separators",
  () => checkPages("separators", "separators_graphics", "PDFX_SEPARATORS_DIR"), 30000);

// Observe both columns and every PDFium tile. A mode switch can leave
// one old column, or a new layout with the last committed raster zoom.
async function settlePage(width,height,dual,page) {
  const deadline=performance.now()+3000;
  const frame=()=>new Promise(requestAnimationFrame);
  let last;
  await document.fonts.ready;
  do {
    await frame();
    const m=document.querySelector("main.viewport");
    const target=document.querySelector('[aria-label="PDF 原址译文"]');
    const panes=[...document.querySelectorAll(".pdf-pane .viewport")];
    if (document.querySelector(".library-notice")) throw Error("Unexpected progress error during raster capture");
    if (!target || (target!==m)!==dual || panes.length!==(dual?2:1) ||
        innerWidth!==width || innerHeight!==height || devicePixelRatio!==1 ||
        !target.querySelector(".page-ink") || !+m.dataset.view || m.dataset.zoom!==m.dataset.renderZoom) continue;
    const column=document.querySelector(".reading-split").clientWidth;
    const fit=(dual?(column-1)/2:column)-(m.offsetWidth-m.clientWidth)-40;
    const zoom=fit/(page.width*(4/3));
    if (+m.dataset.zoom!==zoom) continue;
    const [w,h]=[page.width,page.height].map(n=>Math.round(n*(4/3*zoom)));
    const centered=Math.round((m.scrollHeight-m.clientHeight)/2);
    if (m.scrollTop!==centered) { m.scrollTop=centered; continue; }
    const geometry=[];
    const complete=panes.every(pane=>{
      const section=pane.querySelector('section[data-page="0"]');
      if (!section || section.closest("[inert]") || pane.scrollTop!==centered ||
          pane.scrollLeft!==m.scrollLeft || +pane.dataset.zoom!==zoom) return false;
      const r=section.getBoundingClientRect();
      geometry.push([pane.clientWidth,pane.clientHeight,r.left,r.top,r.width,r.height]);
      if (Math.round(r.width)!==w || Math.round(r.height)!==h) return false;
      for (let y=0;y<h;y+=1024) for (let x=0;x<w;x+=1024) {
        const c=section.querySelector('canvas[data-origin="'+x+'-'+y+'"]');
        if (!c || c.dataset.view!==m.dataset.view || c.width!==Math.min(w-x,1024) ||
          c.height!==Math.min(h-y,1024)) return false;
      }
      return section.querySelectorAll("canvas").length===Math.ceil(w/1024)*Math.ceil(h/1024);
    });
    const current=JSON.stringify([m.dataset.view,zoom,geometry]);
    if (complete && last===current && document.fonts.status==="loaded") return current;
    last=complete ? current : undefined;
  } while (performance.now()<deadline);
  throw Error("Translation view did not paint: "+JSON.stringify([innerWidth,innerHeight,last,document.querySelector("main.viewport")?.dataset]));
}

// Force layout before waiting for fonts, then allow a paint after each
// stylesheet change. Record line geometry to separate reflow from clipping.
async function paintState() {
  const section = document.querySelector('[aria-label="PDF 原址译文"] section');
  section.getBoundingClientRect();
  await document.fonts.ready;
  await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  const rect = el => {
    const { left, top, right, bottom } = el.getBoundingClientRect();
    return [left, top, right, bottom];
  };
  const inks = [...section.querySelectorAll(".page-ink")];
  const geometry = [];
  for (const ink of inks) {
    const box = ink.getBoundingClientRect();
    const scroll = [ink.scrollWidth <= ink.clientWidth + 1, ink.scrollHeight <= ink.clientHeight + 1];
    const children = [...ink.querySelectorAll("strong, em, .katex, .page-math")];
    const clipped = children.filter(child => {
      const childBox = child.getBoundingClientRect();
        return childBox.left < box.left - 3 || childBox.top < box.top - 3 ||
        childBox.right > box.right + 3 || childBox.bottom > box.bottom + 3;
    }).length;
    geometry.push({ scroll, clipped, children: children.length });
  }
  const lines = inks.map(ink => {
    const span = ink.querySelector("span");
    const style = getComputedStyle(span);
    const range = document.createRange();
    range.selectNodeContents(span);
    return { box:rect(ink), textBox:rect(span), glyphRange:rect(range), size:style.fontSize,
      spacing:style.lineHeight, wrap:style.whiteSpace, chars:span.textContent.length };
  });
  const m=document.querySelector("main.viewport");
  const overlap = inks.flatMap((a, i) => inks.slice(i + 1).map(b => {
    const x = a.getBoundingClientRect(), y = b.getBoundingClientRect();
    const area = Math.max(0, Math.min(x.right, y.right) - Math.max(x.left, y.left)) *
      Math.max(0, Math.min(x.bottom, y.bottom) - Math.max(x.top, y.top));
    return area > 100;
  })).filter(Boolean).length;
  return { lines, geometryAssertions:{ items:geometry, overlap }, geometry:[innerWidth,innerHeight,m.dataset.view,m.dataset.zoom,m.dataset.renderZoom,rect(section),m.scrollTop],
    overflow:[...new Set(inks.map(ink => getComputedStyle(ink).overflow))] };
}

it.runIf(chrome)("keeps inline KaTeX and rich text inside the page ink clip rect", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async ({ evaluate }) => {
    const formula = renderToString("E=mc^2+\\frac{\\alpha_1}{\\beta^2}", {
      displayMode: false, throwOnError: false, strict: false, trust: false,
    });
    const metrics = await evaluate(`(async () => {
      const host = document.createElement("div");
      host.innerHTML = ${JSON.stringify(`
        <div class="page-paragraph" data-flow="true" style="position:fixed;left:24px;top:24px;width:520px;height:80px;display:block">
          <button class="page-ink page-flow" style="left:0;top:0;width:520px;height:80px;min-height:80px;font:16px/18px system-ui,sans-serif">
            <span class="page-flow-text" style="box-sizing:border-box;width:520px;height:80px;min-height:80px;padding-top:4px;font:16px/18px system-ui,sans-serif">
              <span class="page-flow-line" style="display:block;width:520px;min-height:24px;font:16px/24px system-ui,sans-serif">
                <strong>Bold head</strong> ordinary <em>italic</em> ${formula} <span class="page-math" aria-label="\\gamma_1">γ₁</span>
              </span>
            </span>
          </button>
        </div>`)};
      document.body.append(host);
      const ink = host.querySelector(".page-ink");
      const clip = () => ink.getBoundingClientRect();
      const outside = box => {
        const r = clip();
        return box.left < r.left - 1 || box.top < r.top - 1 || box.right > r.right + 1 || box.bottom > r.bottom + 1;
      };
      const inspect = () => {
        const r = clip();
        const nodes = [...ink.querySelectorAll("strong, em, .katex, .page-math")];
        const nodeOutside = nodes.filter(node => outside(node.getBoundingClientRect())).length;
        const walker = document.createTreeWalker(ink, NodeFilter.SHOW_TEXT);
        let textOutside = 0;
        for (let node = walker.nextNode(); node; node = walker.nextNode()) {
          if (!node.nodeValue?.trim()) continue;
          const range = document.createRange();
          range.selectNodeContents(node);
          for (const box of range.getClientRects()) {
            if (box.width > 0 && box.height > 0) {
              const bad = outside(box);
              if (bad) textOutside++;
            }
          }
        }
        const line = ink.querySelector(".page-flow-line");
        const range = document.createRange();
        range.selectNodeContents(line);
        const ranges = [...range.getClientRects()];
        const katex = ink.querySelector(".katex");
        return {
          scrollHeight: ink.scrollHeight, clientHeight: ink.clientHeight,
          scrollWidth: ink.scrollWidth, clientWidth: ink.clientWidth,
          nodeOutside, textOutside, rangeOutside: ranges.filter(outside).length,
          katexDisplay: getComputedStyle(katex).display,
          katexLineHeight: getComputedStyle(katex).lineHeight,
          katexBaseDisplay: getComputedStyle(katex.querySelector(".katex-base")).display,
          vlistDisplay: getComputedStyle(katex.querySelector(".vlist-t")).display,
          vlistVerticalAlign: getComputedStyle(katex.querySelector(".vlist")).verticalAlign,
          childSpanDisplay: getComputedStyle(ink.querySelector(".page-flow-text")).display,
          clip: [r.left, r.top, r.right, r.bottom],
        };
      };
      const oldStyle = document.createElement("style");
      oldStyle.textContent = [".page-ink", "span"].join(" ") + " { display:block; position:relative; white-space:normal; overflow:visible; overflow-wrap:anywhere; line-height:1.12; }";
      document.head.append(oldStyle);
      await document.fonts.ready;
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      const before = inspect();
      oldStyle.remove();
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      const after = inspect();
      host.remove();
      return { before, after };
    })()`);
    console.log("inline KaTeX geometry", JSON.stringify(metrics));
    expect(metrics.before).toMatchObject({ scrollHeight: 198, clientHeight: 80, scrollWidth: 520, clientWidth: 520 });
    expect(metrics.after).toMatchObject({ scrollHeight: 80, clientHeight: 80, scrollWidth: 520, clientWidth: 520 });
    expect(metrics.before.scrollHeight).toBeGreaterThan(metrics.before.clientHeight + 1);
    expect(metrics.after.scrollHeight).toBeLessThanOrEqual(metrics.after.clientHeight + 1);
    expect(metrics.after.scrollWidth).toBeLessThanOrEqual(metrics.after.clientWidth + 1);
    expect(metrics.after.nodeOutside).toBe(0);
    expect(metrics.after.textOutside).toBe(0);
    expect(metrics.after.rangeOutside).toBe(0);
    expect(metrics.after.katexBaseDisplay).toBe("inline-block");
    expect(metrics.after.vlistDisplay).toBe("inline-table");
    expect(metrics.after.vlistVerticalAlign).toBe("bottom");
  })), 30000);

// Independent PDF-point regions, including antialiasing around the blue
// rectangle and italic x=y. Each appears beside both a first and second tail.
const points = ([l,t,r,b]) => [l*1000/612,t*1000/792,r*1000/612,b*1000/792];
const tailRegions = {
  // Check element intersection against object bounds. The pixel check
  // extends into the surrounding whitespace to include all AA fringes.
  objects: [118,206,308,396].map((y,i) => points([380,y-8,i%2 ? 402 : 444,y+2])),
  protected: [118,206,308,396].map((y,i) => points([375,y-10,i%2 ? 405 : 450,y+5])),
  text: [[50,92,540,109],[50,109,180,125],[50,180,540,197],[50,197,180,213],
    [50,268,540,285],[50,285,230,315],[50,356,540,373],[50,373,230,404],
    [50,665,270,718],[320,665,540,718]].map(points),
};

// Simulate a previously grouped paragraph with a narrow limit on just its
// last row. Test the painter independently of the new worker's veto.
function joinedTails(blocks) {
  const result = [];
  for (const block of blocks) {
    if (block.source !== "independent generation.") {
      result.push(block);
      continue;
    }
    const prev = result.at(-1);
    prev.source += " " + block.source;
    prev.lines.push(...block.lines);
    prev.limits.push(...block.limits);
    prev.bbox = prev.bbox.map((x,i) => (i < 2 ? Math.min : Math.max)(x,block.bbox[i]));
  }
  return result;
}

function checkPages(fixture, test, variable) {
  return withFixture(async (dir,page) => {
    const exported = process.env.PDFX_RASTER_DIR;
    const root = exported ?? dir;
    if (!exported) await promisify(execFile)("cargo", ["test","--offline","--locked","-p","pdfx-pdf-worker","--test","index",
      test,"--","--nocapture"], { env:{...process.env,[variable]:join(root,fixture)} });
    const gutter = fixture === "gutter";
    const review = { review:true, text:[[120,45,470,74],[120,265,470,283],[520,265,880,283]] };
    const samples = fixture === "tail" ? {tail:tailRegions,tailLimits:tailRegions}
      : gutter ? { tight0:review, tight1:review, wide0:review, wide1:review }
      : fixture === "continued" ? { opening: ruledPages.opening, longOpening: ruledPages.longOpening, continued: ruledPages.continued }
      : ruledPages[fixture] ? { [fixture]:ruledPages[fixture] }
      : exported ? regions : { mixed:regions.mixed };
    for (const [sample, areas] of Object.entries(samples)) {
      const source=join(root, gutter || fixture === "continued" || fixture === "tail" ? fixture : sample);
      await withPointerPage(dir,page,async ({evaluate,resize,pointer,screenshot}) => {
        let stamp=0;
        for (let turn=0;turn<(gutter ? 1 : 4);turn++) {
          const file = gutter ? sample : fixture === "continued" ? sample+"-"+turn : turn;
          const metadata = JSON.parse(await readFile(join(source,file+".json"),"utf8"));
          if (sample === "tailLimits") {
            metadata.blocks = joinedTails(metadata.blocks);
            expect(metadata.blocks.slice(0,4).map(b => b.lines.length)).toEqual([2,2,3,3]);
            const right = rect => [rect[2],rect[3],1-rect[0],1-rect[1]][turn];
            for (const block of metadata.blocks.slice(0,4)) {
              // Remove every other restriction, so only the tail's right
              // limit can stop an otherwise uniform full-width eraser.
              const edge = right(block.limits.at(-1));
              block.limits = block.lines.map(() => [0,0,1,1]);
              block.limits[block.lines.length-1] = [
                [0,0,edge,1], [0,0,1,edge], [1-edge,0,1,1], [0,1-edge,1,1],
              ][turn];
              expect(right(block.limits.at(-1))).toBeLessThan(right(block.lines[0]));
              expect(right(block.limits.at(-1))).toBeGreaterThan(right(block.lines.at(-1)));
            }
          }
          const rgba = (await readFile(join(source,file+".rgba"))).toString("base64");
          const letterSize=sample!=="mixed";
          let width=letterSize ? (turn%2 ? 1261 : 1073) : (turn%2 ? 1139 : 989);
          const height=letterSize ? 1320 : 1000;
          await resize(width,height);
          await evaluate('fixture.loadMixed('+JSON.stringify({...metadata,regions:areas})+',"'+rgba+'")');
          for (const mode of [2,3]) {
            if (mode===3) { width=letterSize ? 1650 : 1420; await resize(width,height); }
            await pointer(".translation-modes button:nth-child("+mode+")");
            const layout=await evaluate("("+settlePage.toString()+")(..."+JSON.stringify([width,height,mode===3,metadata.page])+")");
            const name=sample+"-"+(90*turn)+(mode===2 ? "-inplace" : "-dual");
            // Alternate text and text-free frames so Chrome repaints the
            // rotated glyphs instead of reusing a previously clipped layer.
            const frame = async (suffix, css) => {
              // The witness is outside the paper. A stale compositor frame
              // cannot satisfy this style's unique code, even at equal size.
              const style=css+" #capture-witness{background:rgb("+(++stamp)+",123,187)}";
              await evaluate('document.getElementById("capture-style").textContent='+JSON.stringify(style));
              const state = await evaluate("("+paintState.toString()+")()");
              const png=await screenshot(name+suffix);
              const fresh=await evaluate("("+settlePage.toString()+")(..."+JSON.stringify([width,height,mode===3,metadata.page])+")");
              expect(fresh,name+suffix).toEqual(layout);
              return { state, png:{png,stamp} };
            };
            await evaluate('Object.assign(document.body.appendChild(document.createElement("div")), {id:"capture-witness",style:"position:fixed;top:0;left:0;width:6px;height:6px;z-index:9999;pointer-events:none"});void 0');
            await evaluate('document.head.appendChild(document.createElement("style")).id="capture-style"');
            const { state:normal, png:painted } = await frame("", "");
            const { png:original } = await frame("-original", ".page-paragraph { visibility:hidden }");
            const { state:free, png:unclipped } = await frame("-unclipped", ".page-ink { overflow:visible !important }");
            const { png:masked } = await frame("-mask", ".page-ink > span,.page-ink::after { visibility:hidden }");
            const { state:back, png:restored } = await frame("-restored", "");
            await evaluate('document.getElementById("capture-style").remove();document.getElementById("capture-witness").remove()');
            const frames = [original, masked, painted, unclipped, restored];
            const metrics = await evaluate('fixture.compare(...'+JSON.stringify(frames)+')');
            expect.soft(normal.overflow,name).toEqual(["visible"]);
            expect.soft(free.overflow,name).toEqual(["visible"]);
            expect.soft(free.geometry,name).toEqual(normal.geometry);
            expect.soft(free.lines,name).toEqual(normal.lines);
            expect.soft(normal.geometryAssertions.items.every(item => item.children === 0 || (item.scroll.every(Boolean) && item.clipped === 0)),name).toBe(true);
            expect.soft(back,name).toEqual(normal);
            metrics.geometry=normal.geometry;
            metrics.rightmost = normal.lines.sort((a,b) => b.box[2]-a.box[2])[0];
            console.log(name, JSON.stringify(metrics));
            if (exported) await writeFile(join(root,name+".json"), JSON.stringify(metrics));
            // The narrowed-limit replay deliberately joins four independent
            // tails into one text flow. Its ink container may overlap the
            // object bounds, while the per-row mask must still leave every
            // protected pixel untouched. The normal fixture keeps the
            // stronger no-container-overlap assertion.
            const chartInk = sample === "tailLimits" ? 4 : 0;
            expect.soft(metrics,name).toMatchObject({visible:true,angle:turn*90,chartInk,chartMasks:0,changed:0,clipped:0,unstable:0,ruleDamage:0,residual:0,orphan:0});
            if (fixture === "tail" && sample === "tail") {
              expect.soft(metrics.protectedInk.every(n => n>10),name).toBe(true);
              expect.soft(metrics.damage,name).toEqual([0,0,0,0]);
              expect.soft(metrics.completeText,name).toBe(true);
              expect.soft(metrics.textInk.every(n => n>0),name).toBe(true);
            }
            if (gutter) {
              expect.soft(metrics.review,name).toMatchObject({covered:50,changed:0,changed026:0});
              expect.soft(metrics.review.ink026,name).toBeGreaterThan(0);
              expect.soft(metrics.textInk.every(n => n>0),name).toBe(true);
            }
            if (areas.rules) expect.soft(metrics.ruleInk,name).toBeGreaterThan(60);
            expect.soft(metrics.rendered,name).toBe(metrics.candidates);
            expect.soft(metrics.lines,name).toBeLessThanOrEqual(metrics.expected);
            expect.soft(metrics.translatedInk,name).toBeGreaterThan(100);
            expect.soft(metrics.source,name).toBeGreaterThan(500);
            if (ruledPages[sample]) {
              expect.soft(metrics.rendered,name).toBe(areas.text.length);
              expect.soft(metrics.area,name).toBeGreaterThan(sample==="separators" ? 20000 : 40000);
              expect.soft(metrics.textInk.every(n => n>100),name).toBe(true);
            }
            if (sample==="mixed") {
              expect.soft(metrics.translated).toEqual([true,true,true]);
              expect.soft(metrics.area).toBeGreaterThan(40000);
            }
          }
        }
      });
    }
  });
}

it.runIf(chrome)("fits dense Chinese within independent PDF ink and guard bounds after streaming, remounts and zooms", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async ({ evaluate, resize }) => {
    await resize(1360,960);
    for (const [mode,zoom] of [["inplace",.53], ["inplace",.92], ["inplace",1.32], ["dual",.53], ["dual",.92], ["dual",1.32]]) {
      if (mode === "inplace") expect(await evaluate('fixture("original",1)')).toBe(0);
        if (mode === "dual" && zoom === .92) await resize(1140,850);
        const partial = zoom === .53;
        const metrics = await evaluate('fixture("'+mode+'",'+zoom+','+partial+')');
        expect(metrics).toHaveLength(2);
        for (const [p,{rects,...m}] of metrics.entries()) {
          const label = mode+" "+zoom+" p"+(p+3);
          console.log(label,JSON.stringify(m));
          if (m.ratio>1.3 || m.issues.length || m.scroll>1 || m.bottom>.5 || m.overlap || m.guard) console.log("details",JSON.stringify(rects));
          expect.soft(m.issues,label).toEqual([]);
          expect.soft(m.lengths,label).toHaveLength(p ? 8 : 13);
          expect.soft(m.lengths.reduce((a,b) => a+b),label).toBeGreaterThan(p ? 600 : 1300);
          expect.soft(m.math,label).toBeGreaterThan(0);
          expect.soft(m.ranges,label).toBeGreaterThan(25);
          expect.soft(m.scroll,label).toBeLessThanOrEqual(1);
          expect.soft(m.bottom,label).toBe(0);
          expect.soft(m.right,label).toBe(0);
          expect.soft(m.overlap,label).toBe(0);
          expect.soft(m.guard,label).toBe(0);
          expect.soft(m.max,label).toBeLessThanOrEqual(m.cap);
          expect.soft(m.min,label).toBeGreaterThan(m.cap*.65);
          expect.soft(m.max,label).toBeGreaterThan(m.cap*.9);
          expect.soft(m.ratio,label).toBeLessThan(1.55);
          for (const item of m.alignment) {
            expect.soft(item.textAlignLast,label).toBe("left");
            if (item.heading) expect.soft(item.justify,label).toBe(false);
            else {
              expect.soft(item.justify,label).toBe(true);
              if (item.rows > 1 && item.textIndent === "0px") {
                expect.soft(item.nonLastRightError,label).toBeLessThanOrEqual(1);
                expect.soft(item.lastLeft,label).toBeLessThanOrEqual(item.left + 1);
              }
            }
          }
          for (const item of m.alignment) {
            expect.soft(Math.abs(item.flowLeft - item.origInkLeft),label).toBeLessThanOrEqual(1);
            expect.soft(Math.abs(item.flowRight - item.origInkRight),label).toBeLessThanOrEqual(1);
            expect.soft(Math.abs(item.flowWidth - item.origInkWidth),label).toBeLessThanOrEqual(1);
            expect.soft(Math.abs(item.textLeft - item.origInkLeft),label).toBeLessThanOrEqual(1);
            expect.soft(Math.abs(item.textRight - item.origInkRight),label).toBeLessThanOrEqual(1);
            expect.soft(Math.abs(item.textWidth - item.origInkWidth),label).toBeLessThanOrEqual(1);
          }
        }
    }
  }), "tests/fontfit-browser.jsx"), 30000);

it.runIf(chrome)("fits complete paragraphs, captions and math in reading coordinates at every page rotation", () =>
  withFixture((dir, page) => withPointerPage(dir, page, async ({ evaluate, resize }) => {
    await resize(3080,1540);
    for (const mode of ["inplace","dual"]) for (const zoom of [.53,.92,1.32]) for (const turn of [0,1,2,3]) {
      const metrics = await evaluate('fixture("'+mode+'",'+zoom+',false,'+turn+')');
      expect(metrics.map(m => m.lengths.length)).toEqual([13,8,3]);
      for (const [p,m] of metrics.entries()) {
        const label = [mode,zoom,turn*90,[3,4,"single"][p]].join(" ");
        expect.soft(m.issues,label).toEqual([]);
        expect.soft([m.bottom,m.right,m.scroll,m.overlap,m.guard],label).toEqual([0,0,0,0,0]);
        expect.soft(m.min,label).toBeGreaterThan(m.cap*.65);
        expect.soft(m.max,label).toBeLessThanOrEqual(m.cap);
        expect.soft(m.max,label).toBeGreaterThan(m.cap*.9);
        expect.soft(m.ratio,label).toBeLessThan(1.55);
        expect.soft(m.math,label).toBeGreaterThan(0);
        expect.soft(m.alignment.map(a => a.column),label).toEqual(p === 2 ? [0,0,0] :
          [...Array(p ? 5 : 8).fill(0), ...Array(p ? 3 : 5).fill(1)]);
        for (const [i,a] of m.alignment.entries()) {
          const block = label+" block "+(i+1);
          expect.soft(a.interval,block).toEqual(p === 2 ? [0,1] : a.column ? [.5008,1] : [0,.5008]);
          expect.soft(a.origInkLeft,block).toBeGreaterThan(a.interval[0]*816*zoom + 1);
          expect.soft(a.origInkRight,block).toBeLessThan(a.interval[1]*816*zoom - 1);
          for (const kind of ["flow","text"]) for (const dim of ["Left","Right","Width"]) {
            expect.soft(Math.abs(a[kind+dim]-a["origInk"+dim]),block).toBeLessThanOrEqual(1);
          }
          expect.soft(a.justify,block).toBe(!a.heading);
          if (a.heading) continue;
          expect.soft(a.rows,block).toBeGreaterThan(p === 2 ? 1 : 0);
          expect.soft(a.textAlignLast,block).toBe("left");
          if (a.textIndent === "0px") {
            expect.soft(a.nonLastRightError,block).toBeLessThanOrEqual(1);
            expect.soft(Math.abs(a.lastLeft-a.origInkLeft),block).toBeLessThanOrEqual(1);
          }
        }
      }
    }
  }), "tests/fontfit-browser.jsx"), 30000);

it.runIf(chrome)("justifies a six-line spanning caption with bold labels, math and a natural short tail", () =>
  withFixture((dir,page) => withPointerPage(dir,page,async ({evaluate,resize}) => {
    await resize(1800,960);
    for (const mode of ["inplace","dual"]) {
      const metrics = await evaluate('spanningCaption("'+mode+'")');
      console.log("spanning caption",mode,JSON.stringify(metrics));
      expect(metrics).toMatchObject({streaming:1,paragraphs:1,inks:1,weight:"400",align:"justify",lastAlign:"left",
        strong:["Figure 5.","Top:","Middle:","Bottom:"].map(label => [label,"700"]),math:"G_\\Omega",
        tail:"采用独立生成。",tailRuns:1,overflow:false});
      expect(metrics.rows).toBeGreaterThan(2);
      expect(metrics.rightError).toBeLessThanOrEqual(1);
      expect(metrics.lastLeft).toBeLessThanOrEqual(1);
      expect(metrics.lastGap).toBeGreaterThan(12);
    }
  }), "tests/fontfit-browser.jsx"), 30000);

it.runIf(chrome)("uses the full Atlas ink width across a short row with a narrow eraser midpoint", () =>
  withFixture((dir,page) => withPointerPage(dir,page,async ({evaluate,resize}) => {
    await resize(2500,1600);
    for (const mode of ["inplace","dual"]) for (const zoom of [.8,1,1.25,1.5]) {
      const row = await evaluate('atlasShortRow("'+mode+'",'+zoom+')');
      console.log("atlas-width",mode,zoom,JSON.stringify(row));
      expect.soft(row.hull).toBe(0);
      expect.soft(await evaluate('atlasShortRow("'+mode+'",'+zoom+',true)')).toEqual(row);
      for (const edges of [row.flow,row.text]) for (const [i,x] of edges.entries())
        expect.soft(Math.abs(x-row.expected[i])).toBeLessThanOrEqual(.03);
    }
  }), "tests/fontfit-browser.jsx"), 30000);

it.runIf(chrome)("clips row masks to real neighboring glyph pixels in both Elon layouts", () =>
  withFixture((dir,page) => withPointerPage(dir,page,async ({evaluate,resize,screenshot}) => {
    await resize(1600,1000);
    for (const rightStart of [340,343]) for (const mode of ["inplace","dual"]) for (const turn of [0,1,2,3]) {
      const probe=await evaluate('elonRowMaskProbe('+JSON.stringify(mode)+','+turn+','+rightStart+')');
      const pixels=await evaluate('elonRowMaskPixels('+JSON.stringify(await screenshot(`elon-${rightStart}-${mode}-${turn}`))+','+JSON.stringify(probe)+')');
      const name=`elon-${rightStart}-${mode}-${turn}`;
      console.log(name,JSON.stringify(pixels));
      expect(pixels,name).toMatchObject({upperBlue:false,rightRed:true,visible:true});
      expect(pixels.maskCount,name).toBeGreaterThan(0);
    }
  }), "tests/fontfit-browser.jsx"), 120000);

nativeBrowser("preserves every pending right glyph beside a close spanning row and its tail", () =>
  withFixture(async (dir,page) => {
    const out = join(dir,"peers");
    await promisify(execFile)("cargo", ["test","--locked","-p","pdfx-pdf-worker","--test","index","mixed::pending_right_peer_limits"],
      {env:{...process.env,PDFX_PEER_DIR:out}});
    await withPointerPage(dir,page,async ({evaluate,resize,screenshot}) => {
      await resize(2000,1000);
      for (let i=0;i<9;i++) for (let turn=0;turn<4;turn++) {
        const base = join(out,i+"-"+turn);
        const meta = JSON.parse(await readFile(base+".json","utf8"));
        const pixels = deflateSync(await readFile(base+".rgba")).toString("base64");
        for (const mode of ["inplace","dual"]) {
          const name = "peer-"+i+"-"+turn+"-"+mode;
          const n = await evaluate('peerPage(...'+JSON.stringify([meta,pixels,mode])+')');
          expect(n,name).toBe(meta.blocks.filter(b => b.columnId!==1).length);
          const painted = await screenshot(name);
          await evaluate('document.querySelectorAll(".page-ink").forEach(el=>el.style.visibility="hidden")');
          const masked = await screenshot(name+"-mask");
          await evaluate('document.querySelectorAll(".page-ink").forEach(el=>el.style.visibility="")');
          const result = await evaluate('peerPixels(...'+JSON.stringify([masked,painted,turn])+')');
          console.log(name,JSON.stringify(result));
          expect.soft(result,name).toMatchObject({damage:0,upperResidual:0,tailResidual:0});
          for (const key of ["peer","upper","tail","translated"]) expect.soft(result[key],name).toBeGreaterThan(100);
        }
      }
    });
  }, "tests/fontfit-browser.jsx"), 120000);
