// Short independent diagnostic. Timestamps are on the WK performance clock.
// Keep the raw request ID for joining terminal events and PIPE, no document data.
(() => {
  const rows = [];
  const record = (...args) => rows.push([performance.now(), ...args]);
  const original = window.auditInvoke;
  window.auditInvoke = (cmd, args, opts) => {
    if (cmd !== "render_page" && cmd !== "cancel_stream") return original(cmd, args, opts);
    const key = args.key.requestId;
    if (cmd === "render_page") {
      const a = args.args;
      record("request", key, a.pageIndex + 1, ...a.tileOrigin, a.viewRev);
    } else record("cancel", key);
    return original(cmd, args, opts).then(
      value => { record("reply", key, cmd, value?.byteLength ?? value); return value; },
      error => { record("reject", key, cmd); throw error; }
    );
  };
  document.addEventListener("scroll", event => {
    if (event.target.matches?.("main.viewport")) record("scroll", event.target.scrollTop);
  }, { capture: true, passive: true });
  const put = CanvasRenderingContext2D.prototype.putImageData;
  CanvasRenderingContext2D.prototype.putImageData = function (image, ...args) {
    const t = performance.now();
    const result = put.call(this, image, ...args);
    const page = this.canvas.closest("section")?.getAttribute("aria-label");
    record("paint", page ? Number(page.match(/\d+/)?.[0]) : null, t, image.width, image.height);
    return result;
  };
  window.auditRow = row => row[0] === "done" ? row : [...row, rows.splice(0)];
})();
