// Injected by the debug-only Tauri smoke build. Uses the regular reader and
// IPC handlers. The native file grant is restricted to tests/rotations.pdf.
(async () => {
  const finish = (passed, report) => window.__TAURI_INTERNALS__.invoke("smoke_exit", { passed, report });
  const find = selector => document.querySelector(selector);
  async function wait(label, test) {
    await finish(null, label);
    const deadline = performance.now() + 12000;
    while (!test()) {
      if (find('[role="alert"]') || performance.now() > deadline)
        throw new Error(label + " " + document.visibilityState + " scrollTop=" + find(".viewport")?.scrollTop + " " + document.body.innerText);
      await new Promise(resolve => setTimeout(resolve, 40));
    }
  }
  try {
    await wait("opening", () => find(".open"));
    find(".open").click();
    const first = 'section[aria-label="第 1 页"] canvas';
    await wait("first tile", () => find(first)?.dataset.view);
    const canvas = find(first);
    const width = canvas.parentNode.getBoundingClientRect().width;
    const scale = width * devicePixelRatio / 180;
    const sample = Math.round(38 * scale);
    const rgba = canvas.getContext("2d").getImageData(sample, sample, 1, 1).data;
    if (rgba.join() !== "255,0,0,255") throw new Error("wrong sample " + rgba);
    const revision = canvas.dataset.view;
    find('[aria-label="放大"]').click();
    await wait("zoom", () => find(first)?.dataset.view > revision &&
      find(first).parentNode.getBoundingClientRect().width > width);
    const enlarged = find(first).dataset.view;
    find('[aria-pressed="false"]').click();
    await wait("fit", () => find('[aria-pressed="true"]') &&
      find(first)?.dataset.view > enlarged && Math.abs(find(first).parentNode.getBoundingClientRect().width - width) < 1);
    find('[aria-label="下一页"]').click();
    await wait("next", () => find("nav span").textContent === "2 / 4" &&
      find('section[aria-label="第 2 页"] canvas[data-view]'));
    const el = find(".viewport");
    el.scrollTo({ top: el.scrollHeight, behavior: "instant" });
    await wait("virtual page", () => !find(first) && find('section[aria-label="第 4 页"] canvas[data-view]'));
    await finish(true, "DPR " + devicePixelRatio + ", RGBA " + rgba + ", zoom, fit, page 2, virtual page 4");
  } catch (error) {
    await finish(false, String(error));
  }
})();
