// Private shell only. No document handles, URLs, pixel data or page text.
// Emit before dispatch and on every terminal path independently of frame batches.
(() => {
  if (!["endurance","desktop","fault"].includes(window.plan)) return;
  const buffers = new WeakMap();
  const writing = new Set();
  let seq = 0, failure;
  function record(...fields) {
    const report = "TRACE " + JSON.stringify([++seq,performance.now(),...fields]);
    const sent = window.__TAURI_INTERNALS__.invoke("smoke_exit",{report,passed:null});
    writing.add(sent);
    sent.catch(e => { failure = String(e); }).finally(() => writing.delete(sent));
  }
  window.flushJournal = async () => {
    await Promise.all(writing);
    if (failure) throw Error(failure);
  };
  const invoke = window.auditInvoke;
  window.auditInvoke = (cmd,args,opts) => {
    if (cmd !== "render_page" && cmd !== "cancel_stream") return invoke(cmd,args,opts);
    const id = args.key.requestId;
    if (cmd === "render_page") {
      const a = args.args;
      record("request",id,a.pageIndex+1,...a.tileOrigin,a.viewRev);
    } else record("cancel",id);
    return invoke(cmd,args,opts).then(buffer => {
      if (cmd === "render_page") buffers.set(buffer,id);
      record("reply",id,cmd,buffer?.byteLength ?? 0);
      return buffer;
    }, error => { record("reject",id,cmd); throw error; });
  };
  const put = CanvasRenderingContext2D.prototype.putImageData;
  CanvasRenderingContext2D.prototype.putImageData = function(image,...args) {
    const id = buffers.get(image.data.buffer);
    const result = put.call(this,image,...args);
    const c = this.canvas;
    // PageTile stamps data-view synchronously after putImageData.
    if (c.closest("main.viewport")) queueMicrotask(() => {
      const page = c.closest("section");
      record("paint",id,+page?.dataset.page+1,...c.dataset.origin.split("-").map(Number),
        +c.dataset.view,+c.closest("main.viewport")?.dataset.view,c.width,c.height);
    });
    return result;
  };
})();
