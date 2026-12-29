// Exercise the embedded production view and its normal command handlers.
(async () => {
  const find = selector => document.querySelector(selector);
  const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
  async function wait(label, test) {
    const deadline = Date.now() + 15000;
    while (!await test()) {
      if (Date.now() > deadline) throw Error(label + " " + find('[role="alert"]')?.textContent);
      await pause(60);
    }
  }
  async function press(label) {
    const button = () => [...document.querySelectorAll("button")].find(b => b.textContent.trim() === label);
    await wait(label, () => button() && !button().disabled);
    button().click();
    await pause(140);
  }
  const started = performance.now();
  await wait("open", () => find(".open") && !find(".open").disabled);
  find(".open").click();
  const page = 'section[aria-label="第 1 页"]';
  let pixels;
  await wait("ink", () => [...document.querySelectorAll(page + " canvas")].some(c => {
    const rgba = c.getContext("2d").getImageData(0, 0, c.width, c.height).data;
    let ink = 0, paper = 0;
    for (let i = 0; i < rgba.length; i += 4) {
      if (rgba[i + 3] === 255) {
        if (rgba[i] < 128) ink++;
        if (rgba[i] > 245) paper++;
      }
    }
    pixels = { ink, paper, width: c.width, height: c.height };
    return ink > 100 && paper > 100;
  }));
  const paintMs = Math.round(performance.now() - started);
  const docId = find("footer code").title;
  await wait("citation", () => find(".citation-hotspot.confirmed"));
  find(".citation-hotspot.confirmed").click();
  await wait("target", () => find(".citation-popover p")?.textContent.includes("Notes on vision"));
  find('[aria-label="关闭引用预览"]').click();
  let hit;
  await wait("body search", async () => {
    const hits = await window.__TAURI_INTERNALS__.invoke("paper_library_search", { query: "disparity" });
    hit = hits.find(h => h.docId === docId && h.matchSource === "body");
    return hit?.matchSummary.includes("disparity");
  });
  await press("划词");
  const layer = find(".selection-strip-overlay");
  const rect = find(page).getBoundingClientRect();
  layer.setPointerCapture = () => {};
  for (const [type,x,y] of [["pointerdown",62,220],["pointermove",208,262],["pointerup",208,262]]) {
    layer.dispatchEvent(new PointerEvent(type, { bubbles:true, pointerId:1,
      clientX:rect.left+x*rect.width/600, clientY:rect.top+y*rect.height/792 }));
  }
  await press("高亮");
  await press("蓝");
  const draft = find(".annotation-editor textarea");
  Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value").set.call(draft, "**PDFX24**");
  draft.dispatchEvent(new Event("input", { bubbles:true }));
  await press("保存批注");
  const note = () => find(".annotations article strong")?.textContent === "PDFX24";
  await wait("save", note);
  find(".close-tab").click();
  await wait("close", () => !find(".viewport") && find(".open"));
  find(".open").click();
  await press("批注");
  await wait("read", note);
  window.installResult = { pixels, paintMs, docId, citation: "Notes on vision",
    body: hit.matchSummary, reopened: find("footer code").title };
})().catch(error => { window.installResult = { error: String(error) }; });
