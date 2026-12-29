// Injected only into the debug reader-smoke build. Use the normal IPC path,
// with the native grant limited to fixed repository fixture names.
(async () => {
  const finish = (passed, report) => window.__TAURI_INTERNALS__.invoke("smoke_exit", { passed, report });
  const log = report => finish(null, report);
  const find = selector => document.querySelector(selector);
  const check = (ok, message) => { if (!ok) throw new Error(message); };
  const delay = ms => new Promise(resolve => setTimeout(resolve, ms));
  let el;
  async function wait(label, test, previousAlert) {
    const deadline = performance.now() + 18000;
    while (!test()) {
      const alert = find('[role="alert"]');
      check((!alert || alert === previousAlert) && performance.now() < deadline,
        label + " top=" + el?.scrollTop + " " + document.body.innerText);
      await delay(40);
    }
  }
  const page = n => find('section[aria-label="第 ' + n + ' 页"]');
  const click = label => find('[aria-label="' + label + '"]').click();
  const area = node => node.getBoundingClientRect();
  const zoom = () => Number(el.dataset.zoom);
  const revision = () => Number(el.dataset.view);
  const current = n => find("nav span").textContent.startsWith(n + " / ");
  const center = () => [area(el).left + el.clientWidth / 2, area(el).top + el.clientHeight / 2];
  function sample(n, [x,y] = center()) {
    const box = area(el);
    if (!page(n) || x < box.left || x >= box.right || y < box.top || y >= box.bottom) return;
    for (const canvas of page(n).querySelectorAll("canvas")) {
      const r = area(canvas);
      if (canvas.dataset.view === el.dataset.view && x >= r.left && x < r.right && y >= r.top && y < r.bottom) {
        const col = Math.floor((x-r.left) * canvas.width/r.width);
        const row = Math.floor((y-r.top) * canvas.height/r.height);
        return canvas.getContext("2d").getImageData(col,row,1,1).data.join();
      }
    }
  }
  const landed = (n, old = 0) => wait("visible page " + n,
    () => revision() > old && current(n) && sample(n)?.endsWith(",255"));
  const fit = () => find("nav [aria-pressed]").click();
  const actual = () => find('[title="原始大小"]').click();
  const pinch = target => {
    el.dispatchEvent(new Event("gesturestart", { bubbles: true }));
    el.dispatchEvent(Object.assign(new Event("gesturechange", { bubbles: true }), {scale: target / zoom()}));
  };
  async function turn(n, label, restored = () => true) {
    const compressed = Number(el.dataset.height) > el.scrollHeight;
    const trace = () => log("turn to " + n + " " + document.visibilityState +
      " scrollTop " + el.scrollTop + " current " + find("nav span").textContent);
    if (compressed) el.addEventListener("scroll", trace);
    click(label);
    await landed(n);
    // A single unchanged frame can occur mid-animation during tile redraw.
    // On a compressed track also verify the page reached the requested inset,
    // allowing one physical scroll pixel of rounding.
    let last = el.scrollTop;
    let since = performance.now();
    await wait("settled " + n, () => {
      if (el.scrollTop !== last) {
        last = el.scrollTop;
        since = performance.now();
      }
      if (!restored() || !current(n) || !sample(n) || performance.now() - since < 160) return false;
      const ratio = (Number(el.dataset.height) - el.clientHeight) / (el.scrollHeight - el.clientHeight);
      return ratio <= 1 || Math.abs(area(page(n)).top - area(el).top - 20) <= Math.ceil(ratio);
    });
    if (compressed) el.removeEventListener("scroll", trace);
  }
  async function bottom(n) {
    el.scrollTo({ top: el.scrollHeight, behavior: "instant" });
    await landed(n);
  }
  function location(n) {
    const r = area(page(n));
    const [x,y] = center();
    return [(x-r.left)/r.width, (y-r.top)/r.height];
  }
  // rotations.pdf alternates portrait and landscape crops. Use its geometry
  // independently of the landed scrollTop, including the short ends at 100%.
  function rotationRow(n, z, height) {
    const first = 320*z, last = 240*z;
    const padding = h => h < height ? height/2 - 20 : 20;
    const top = padding(first) + (n-1)*20 + [0,320,560,880][n-1]*z;
    const max = Math.ceil(padding(first) + 1120*z + 60 + padding(last)) - height;
    return {top, size:n%2 ? first : last, max};
  }
  async function preserve(n, label, change, anchorY) {
    const geometry = () => ({height:el.clientHeight, top:el.scrollTop, max:el.scrollHeight-el.clientHeight,
      pageTop:area(page(n)).top-area(el).top, pageHeight:area(page(n)).height});
    const start = geometry();
    const before = location(n);
    const old = revision();
    const from = zoom();
    await change();
    await wait("final zoom", () => el.dataset.renderZoom === el.dataset.zoom);
    await landed(n, old);
    const after = location(n);
    const r = area(page(n));
    const row = rotationRow(n, zoom(), el.clientHeight);
    const projected = row.top + (anchorY ?? before[1])*row.size - el.clientHeight/2;
    const expected = Math.max(0, Math.min(row.max, projected));
    const error = Math.abs(expected-el.scrollTop);
    const end = geometry();
    await log(label + " p" + n + " " + Math.round(from*100) + "% -> " + Math.round(zoom()*100) +
      "% center " + before.map(v => v.toFixed(4)) + " -> " + after.map(v => v.toFixed(4)) +
      " error " + error.toFixed(2) + " CSS px, visible RGBA " + sample(n));
    await log("projection " + JSON.stringify({label, start, end, before, after, anchorY, projected, expected, error}));
    check(error < 1.25 && Math.abs(end.pageTop - (row.top - expected)) < 1.25 &&
      Math.abs(before[0]-after[0])*r.width < 1.25, "reading point moved");
  }
  function continuous(n) {
    return preserve(n,"continuous",async () => {
      for (const deltaY of [-30,-45,-20,35,25,10]) {
        el.dispatchEvent(new WheelEvent("wheel",{ctrlKey:true,deltaY,cancelable:true,bubbles:true}));
        await delay(35);
        check(current(n), "continuous page changed");
      }
    });
  }
  async function rotations() {
    const width = el.clientWidth;
    const fitted = (width - 40) / 320; // Widest rotated crop is 240 pt.
    async function checkScale(label, expected) {
      const displayed = find(".zoom-percent").textContent;
      const actual = zoom();
      const renderZoom = Number(el.dataset.renderZoom);
      await log("rotation " + JSON.stringify({label, width, expected, zoom:actual, renderZoom, displayed}));
      check(Math.abs(actual - expected) < 1e-10 && Math.abs(renderZoom - expected) < 1e-10 &&
        displayed === Math.round(expected * 100) + "%", "unexpected " + label);
    }
    const r = area(page(1));
    const marker = [r.left+38*r.width/180, r.top+38*r.height/240];
    await wait("red marker", () => sample(1,marker) === "255,0,0,255");
    await checkScale("fit", fitted);
    await bottom(4);
    check(!page(1), "first page still mounted");
    await preserve(4, "bottom", () => click("缩小"));
    await checkScale("zoom out", fitted / 1.2);
    await preserve(4, "enlarge", () => pinch(8));
    await bottom(4);
    await preserve(4, "bottom fit", fit);
    // The 800% center clips at the fitted bottom. Preserve that logical
    // center through 100%, where integer scrollTop loses part of a pixel.
    const last = rotationRow(4, fitted, el.clientHeight);
    const fittedY = (last.max + el.clientHeight/2 - last.top) / last.size;
    await preserve(4, "last actual", actual, fittedY);
    await preserve(4, "last fit", fit, fittedY);
    await continuous(4);
    await preserve(4,"reset fit",fit);
    await turn(3, "上一页");
    const seek = async (n, fraction) => {
      const rect = area(page(n));
      el.scrollTo({top: el.scrollTop + rect.top + fraction * rect.height - center()[1], behavior:"instant"});
      await wait("seek " + n, () => current(n) && sample(n) && Math.abs(location(n)[1]-fraction)<.005);
    };
    await seek(3,.85);
    await preserve(3,"near end",() => click("缩小"));
    await preserve(3,"near end actual",actual);
    await preserve(3,"near end fit",fit);
    await continuous(3);
    await preserve(3,"reset fit",fit);
    await turn(2, "上一页");
    await seek(2,.43);
    await preserve(2,"middle",() => click("缩小"));
    await preserve(2,"middle actual",actual);
    await preserve(2,"middle fit",fit);
    await continuous(2);
    await turn(3, "下一页");
  }
  let turnId = 0;
  async function longTurn(n, label, cycle) {
    const mode = window.pdfxLongMode;
    if (!mode) return turn(n, label);
    check(!document.hidden && !matchMedia("(prefers-reduced-motion: reduce)").matches,
      "requires visible window and motion enabled");
    const id = ++turnId;
    await log("start " + JSON.stringify({id, cycle, target:n, t:performance.now()}));
    const changes = [];
    const start = performance.now();
    const record = () => changes.push([document.visibilityState, performance.now() - start]);
    document.addEventListener("visibilitychange", record);
    const hide = mode === "hide";
    if (hide) void window.__TAURI_INTERNALS__.invoke("smoke_hide");
    // turn() clicks synchronously before its first await. Even a WebKit
    // animation that happens to finish must not be needed to reach this Y.
    const finished = turn(n, label, () => !document.hidden && (!hide || changes.length >= 2));
    const initial = el.scrollTop;
    try {
      await finished;
    } finally {
      document.removeEventListener("visibilitychange", record);
      const actual = document.elementFromPoint(...center())?.closest("section");
      const actualPage = Number(actual?.ariaLabel?.split(" ")[1]);
      const result = {
        id, start, mode, cycle, percent: Math.round(zoom()*100), target: n, changes,
        elapsed: performance.now()-start, nav: find("nav span").textContent,
        actual: actual?.ariaLabel, initial, top: el.scrollTop,
        inset: page(n) && area(page(n)).top-area(el).top, rgba: sample(n),
        actualRgba: sample(actualPage),
      };
      window.pdfxTrace?.end(id);
      await log("landing " + JSON.stringify(result));
    }
    check(performance.now()-start < 18000, "turn exceeded 18s");
    check(initial === el.scrollTop, "compressed turn did not commit on click");
    check(document.elementFromPoint(...center())?.closest("section") === page(n), "wrong center page");
    check(changes.map(([state]) => state).join() === (hide ? "hidden,visible" : ""), "visibility sequence");
    if (hide) {
      const hiddenAt = changes[0][1];
      const duration = changes[1][1] - hiddenAt;
      check(Math.abs(hiddenAt-33) <= 15 && Math.abs(duration-650) <= 50, "hide timing");
    }
  }
  async function long() {
    if (window.pdfxLongMode === "reopen") {
      pinch(9); // Clamp at exactly 8 even with a fractional fit scale.
      await wait("800%", () => Number(el.dataset.renderZoom) === 8);
      await bottom(10000);
      click("上一页");
      await delay(10);
      check(current(9999), "expected a pending turn on the old handle");
      let stale = false;
      const alerts = new MutationObserver(records => {
        for (const record of records) for (const node of record.addedNodes) {
          if (node instanceof Element && node.matches('[role="alert"]')) stale = true;
        }
      });
      alerts.observe(document.body, {childList: true, subtree: true});
      find(".open").click();
      await wait("new handle", () => find(".viewport") && find(".viewport") !== el);
      el = find(".viewport");
      await landed(9999);
      await delay(900);
      alerts.disconnect();
      check(!stale && current(9999) && zoom() === 8 && sample(9999) === "0,0,255,255",
        "old turn interfered with reopen");
      await log("reopened at page 9999 without stale alerts, RGBA " + sample(9999));
      return;
    }
    const fitWidth = el.clientWidth;
    const fitSample = async step => {
      const css = getComputedStyle(el);
      const dimensions = node => ({
        rect: [area(node).width, area(node).height],
        offset: [node.offsetWidth, node.offsetHeight],
        client: [node.clientWidth, node.clientHeight],
        scroll: [node.scrollWidth, node.scrollHeight],
      });
      const expected = (fitWidth - 40) / 816 * 1.2 ** step;
      // The log IPC can yield to resize. Assert the very sample we recorded.
      const record = {step, t:performance.now(), inner:[innerWidth,innerHeight],
        parent:dimensions(el.parentElement), split:dimensions(el.closest(".reading-split")), viewport:dimensions(el),
        borders:[css.borderLeftWidth,css.borderRightWidth,css.borderTopWidth,css.borderBottomWidth],
        gutter:css.scrollbarGutter, overflow:[css.overflowX,css.overflowY],
        expected, zoom:zoom(), renderZoom:Number(el.dataset.renderZoom), view:revision(), logical:Number(el.dataset.height)};
      await log("fit " + JSON.stringify(record));
      check(Math.abs(record.zoom - expected) < 1e-10, "fit step " + step);
      check(Math.abs(record.logical - (1056 * expected + 20) * 10000 - 20) < 1, "fit height " + step);
      if (!step) {
        check(record.renderZoom === record.zoom, "fit redraw at step 0");
        check(record.viewport.scroll[0] === fitWidth, "horizontal overflow on fit");
      }
    };
    await fitSample(0);
    for (let i=0;i<5;i++) {
      const prior = zoom();
      click("放大");
      await wait("zoom in", () => zoom()>prior);
      await fitSample(i+1);
    }
    // Exercise the historical 329% independently, even on classic scrollbars.
    await wait("fit redraw", () => el.dataset.renderZoom === el.dataset.zoom);
    check(el.scrollHeight === 16000000, "fit track");
    const fixed = 1080 / 816 * 1.2 ** 5;
    if (fitWidth !== 1120) pinch(fixed);
    for (const [percent,height] of [[329,34977951],[800,84680020]]) {
      const old = revision();
      if (percent===800) pinch(8);
      await wait("scale " + percent, () => Math.round(zoom()*100) === percent);
      await wait("redraw", () => el.dataset.renderZoom === el.dataset.zoom && (percent !== 800 || revision() > old));
      for (let cycle=1; cycle <= (window.pdfxLongMode ? 3 : 1); cycle++) {
        await bottom(10000);
        check(Math.abs(Number(el.dataset.height)-height)<1 && el.scrollHeight <= 16000000, "track " + el.dataset.height);
        check(!page(1) && Math.abs(area(page(10000)).bottom-area(el).top-el.clientHeight+20)<2, "truncated end");
        const red = sample(10000);
        check(red === "255,0,0,255","last red " + red);
        await longTurn(9999, "上一页", cycle);
        const blue = sample(9999);
        check(blue === "0,0,255,255", "previous blue " + blue);
        await longTurn(10000, "下一页", cycle);
        check(sample(10000)===red, "next red");
        await log(percent + "% logical " + el.dataset.height + " scrollHeight " + el.scrollHeight +
          " 10000 -> 9999 -> 10000 RGBA " + red + " / " + blue + " / " + sample(10000));
      }
    }
    if (window.pdfxTrace) await window.pdfxTrace.stress(el, {pinch, bottom, delay, log, check, wait});
  }
  async function units() {
    for (const [z,dpr,w,h,edgeW,edgeH] of [[1.125,2,2400,1800,352,776],[1,1.25,1333,1000,309,1000]]) {
      const old = revision();
      if (dpr!==devicePixelRatio) {
        Object.defineProperty(window,"devicePixelRatio",{value:dpr});
        window.dispatchEvent(new Event("resize"));
      }
      if (z===1) actual();
      else pinch(z);
      await landed(1,old);
      const r = area(page(1));
      check(Math.abs(r.width-z*800*4/3)<.05 && Math.abs(r.height-z*600*4/3)<.05, "wrong CSS");
      const marker = [r.left+r.width*.65,r.top+r.height*.3];
      await wait("marker",() => sample(1,marker)==="255,0,0,255");
      const edge = () => [...page(1).querySelectorAll("canvas")].find(c =>
        c.dataset.view===el.dataset.view && c.width===edgeW && c.height===edgeH);
      await wait("edge tile", edge);
      const canvas = edge();
      const tiles = [...page(1).querySelectorAll("canvas")];
      await wait("full bitmap", () => tiles.every(c => c.dataset.view===el.dataset.view));
      const width = tiles.filter(c => c.style.top==="0%").reduce((sum,c) => sum + c.width, 0);
      const height = tiles.filter(c => c.style.left==="0%").reduce((sum,c) => sum + c.height, 0);
      check(width===w && height===h, "canvas raster " + width + "x" + height);
      const pixel = canvas.getContext("2d").getImageData(edgeW-1,edgeH-1,1,1).data;
      check(pixel.join()==="0,255,0,255", "edge pixel " + pixel);
      await log("DPR " + dpr + " CSS " + r.width + "x" + r.height + " bitmap " + w + "x" + h +
        " red " + sample(1,marker) + " edge " + edgeW + "x" + edgeH + " green " + pixel);
    }
    Object.defineProperty(window,"devicePixelRatio",{value:1});
    const rev = revision();
    window.dispatchEvent(new Event("resize"));
    await turn(2,"下一页");
    await landed(2,rev);
    const r = area(page(2));
    const tile = page(2).querySelector("canvas");
    check(Math.abs(r.width-400*4/3)<.05 && r.height===400 && tile.width===533 && tile.height===400,
      "U1 default or round mismatch");
    const red = sample(2,[r.left+.65*r.width,r.top+.3*r.height]);
    check(red==="255,0,0,255","U1 red " + red);
    await log("U1 DPR 1 CSS " + r.width + "x" + r.height + " bitmap " + tile.width + "x" + tile.height + " red " + red);
  }
  async function sharedImage(count, started) {
    check(find("nav span").textContent==="1 / "+count, "page count");
    async function screen(n, expected) {
      const clip = area(el);
      const r = area(page(n));
      const marker = [r.left+r.width*270/612, center()[1]];
      await wait("visible tiles p"+n, () => {
        const visible = [...page(n).querySelectorAll("canvas")].filter(canvas => {
          const rect = area(canvas);
          return rect.right>clip.left && rect.left<clip.right && rect.top<clip.bottom && rect.bottom>clip.top;
        });
        return visible.length===6 && visible.every(c => c.dataset.view===el.dataset.view);
      });
      check(sample(n)==="94,94,94,255", "gray image p"+n+" "+sample(n));
      check(sample(n,marker)===expected, "page marker p"+n+" "+sample(n,marker));
      const elapsed = performance.now()-started;
      check(elapsed<30000, "open through p"+n+" "+elapsed+" ms");
      await log("from open through p"+n+" "+elapsed.toFixed(1)+" ms, RGBA "+sample(n)+" / "+expected);
    }
    await screen(1,"255,0,0,255");
    await turn(2,"下一页");
    await screen(2,"0,255,0,255");
    await bottom(count);
    await screen(count,"0,0,255,255");
    check(Math.abs(area(page(count)).bottom-area(el).bottom+20)<2,"last page edge");
  }
  async function reject(name) {
    let canvases = 0;
    const observer = new MutationObserver(records => {
      for (const record of records) for (const node of record.addedNodes) {
        if (node instanceof Element) {
          canvases += Number(node.matches("canvas")) + node.querySelectorAll("canvas").length;
        }
      }
    });
    observer.observe(document.body, {childList: true, subtree: true});
    find(".open").click();
    await wait("encrypted document rejection", () => find('[role="alert"]') || find(".viewport"));
    await delay(150);
    observer.disconnect();
    const alert = find('[role="alert"]')?.textContent;
    check(alert === "此 PDF 已加密，无法打开。请选择未加密的文档。", "unexpected response " + alert);
    check(!canvases && !find("canvas, .viewport, footer code") && !find(".open").disabled,
      "rejected document published " + canvases + " canvases");
    await log(name + " PDF_LOCKED, mounted canvases " + canvases + ", " + alert);
  }
  try {
    await wait("opening", () => find(".open"));
    const access = window.pdfxAccessFixture;
    if (access) await reject(access);
    const previousAlert = find('[role="alert"]');
    const started = performance.now();
    find(".open").click();
    await wait("viewport", () => find(".viewport"), previousAlert);
    el = find(".viewport");
    // Pixel fixtures use the full 1120px viewport. The browser suite separately
    // measures the default left dock and its interaction with translation.
    const name = find('.paper-tab [aria-selected="true"]').dataset.fileName;
    const sidebar = find('nav [aria-expanded="true"]');
    const prior = sidebar ? revision() : 0;
    sidebar?.click();
    // Width can change before ResizeObserver runs. Matching zoom and renderZoom
    // may both describe the old dock. Require the new layout and painted view.
    const longDoc = name === "reader-long.pdf";
    const pageWidth = longDoc ? 816 : name === "rotations.pdf" ? 320 : 0;
    let first;
    const state = () => ({t:performance.now(), width:el.clientWidth, zoom:zoom(),
      renderZoom:Number(el.dataset.renderZoom), logical:Number(el.dataset.height), view:revision()});
    try {
      await wait("full width", () => {
        if (el.offsetWidth !== innerWidth) return false;
        first ??= state();
        if (el.dataset.renderZoom !== el.dataset.zoom) return false;
        if (!pageWidth) return true;
        const expected = (el.clientWidth - 40) / pageWidth;
        return Math.abs(zoom() - expected) < 1e-10 &&
          (!longDoc || Math.abs(Number(el.dataset.height) - ((1056 * expected + 20) * 10000 + 20)) < 1) &&
          revision() > prior && current(1) && sample(1)?.endsWith(",255");
      });
    } finally {
      if (pageWidth) await log("preflight " + JSON.stringify({name, prior, first, last:state()}));
    }
    check([0,17].includes(el.offsetWidth - el.clientWidth), "unexpected scrollport width");
    el.scrollTop = 0;
    await landed(1);
    check(innerWidth === 1120 && innerHeight === 760 && devicePixelRatio === 2, "expected 1120x760 Retina");
    const digest = find("footer code");
    check(/^sha256:[0-9a-f]{64}$/.test(digest.title) && digest.textContent==="SHA-256　"+digest.title.slice(7,23)+"…", "identity");
    await log(name + " " + innerWidth + "x" + innerHeight + " DPR " + devicePixelRatio + " " + digest.textContent);
    if (access) {
      const generator = access.split("-")[0];
      const expected = generator === "quartz" ? "0,0,0,255" : "0,0,255,255";
      check(name === generator + "-plain.pdf" && current(1) && sample(1) === expected,
        "plain reopen " + name + " RGBA " + sample(1));
      await log(access + " reopened " + name + " visible RGBA " + sample(1) + " " + digest.title);
    } else if (name==="01.pdf") {
      const button = label => [...document.querySelectorAll("button")].find(b => b.textContent.trim() === label);
      const press = async label => {
        await wait(label, () => button(label) && !button(label).disabled);
        button(label).click();
        await delay(120);
      };
      await wait("direct mention", () => find(".citation-hotspot.confirmed"));
      const origin = el.scrollTop;
      find(".citation-hotspot.confirmed").click();
      await wait("direct target", () => find(".citation-popover p")?.textContent.includes("Notes on vision"));
      click("关闭引用预览");
      check(el.scrollTop === origin, "preview moved source");
      click("固定 Figure 1");
      await wait("pinned image", () => find(".entity-portal img")?.naturalWidth > 0);
      await press("划词");
      const layer = find(".selection-strip-overlay");
      const rect = area(page(1));
      layer.setPointerCapture = () => {};
      for (const [type,x,y] of [["pointerdown",62,220],["pointermove",208,262],["pointerup",208,262]]) {
        layer.dispatchEvent(new PointerEvent(type, { bubbles:true, pointerId:1,
          clientX:rect.left+x*rect.width/600, clientY:rect.top+y*rect.height/792 }));
      }
      await press("高亮");
      await press("蓝");
      const draft = find(".annotation-editor textarea");
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set.call(draft, "**Offline**");
      draft.dispatchEvent(new Event("input", { bubbles:true }));
      await press("保存批注");
      await wait("local Markdown", () => [...document.querySelectorAll(".annotations strong")].some(node => node.textContent === "Offline"));
      check(find(".entity-portal img")?.naturalWidth > 0, "lost pin");
      await log("offline link, pin, selection, note");
    } else if (name==="paper.pdf") {
      const ready = () => find("[data-index]")?.dataset.index === "文字索引已就绪";
      await wait("index to SQLite", ready);
      await turn(2, "下一页");
      await bottom(15);
      await wait("last page indexed", ready);
      const first = el;
      find(".open").click();
      await wait("new snapshot", () => find(".viewport") && first !== find(".viewport"));
      el = find(".viewport");
      await landed(15);
      await wait("cached reopen", ready);
      await log("index 1 -> 2 -> 15 -> reopen 15, " + find("[data-index]").dataset.index);
    } else if (name==="reader-a1.pdf") await sharedImage(1000,started);
    else if (name==="reader-a2.pdf") await sharedImage(10000,started);
    else if (name==="reader-long.pdf") await long();
    else if (name==="units.pdf") await units();
    else await rotations();
    // Finish pending prefetch before the smoke harness closes the pipe.
    await wait("settled prefetch", () => [...el.querySelectorAll("canvas")].every(
      canvas => canvas.dataset.view===el.dataset.view));
    check(!find('[role="alert"]'), document.body.innerText);
    await finish(true, name + " passed");
  } catch (error) {
    await finish(false, String(error) + " " + error.stack);
  }
})();
