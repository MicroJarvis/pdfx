// Installed by the macOS debug reader-trace shell before the unchanged smoke test.
(async function installTrace(control) {
  const invoke = (action, data) => window.__TAURI_INTERNALS__.invoke("reader_trace", { action, data });
  const now = () => performance.now();
  let turn = 0, seq = 0, lost = 0, pending = 0;
  let expected, deviated = false, armed = false;
  const emit = (kind, fields = {}) => {
    const id = seq++;
    if (pending >= 32) { lost++; return; }
    pending++;
    // Enqueue on the current event, never await a pipe or a clock during a turn.
    void invoke("row", { t: now(), turn, seq: id, lost, kind, ...fields })
      .catch(() => { lost++; }).finally(() => { pending--; });
  };
  async function calibrate(anchor) {
    for (let i = 0; i < 5; i++) {
      const a = now();
      const ms = await invoke("clock");
      const b = now();
      emit("clock", { anchor, a, b, ms });
    }
  }
  await invoke("install");
  await calibrate(0);
  const tick = now();
  let step = 0;
  for (let i = 0; i < 300000 && !step; i++) step = now() - tick;
  emit("resolution", { step, control });

  const viewport = () => document.querySelector(".viewport");
  const position = el => ({
    top: el?.scrollTop, left: el?.scrollLeft, nav: parseInt(document.querySelector("nav span")?.textContent),
    visible: !document.hidden, focus: document.hasFocus(),
  });
  function sample(kind, el) {
    const state = position(el);
    const first = expected !== undefined && !deviated && state.top !== expected;
    if (first) deviated = true;
    emit(kind, { ...state, expected, first });
  }
  function wheel() {
    if (!armed) return;
    armed = false;
    emit("control-request");
    void invoke("wheel").catch(() => emit("control-error"));
  }
  document.addEventListener("visibilitychange", () => {
    sample("visibility", viewport());
    if (!document.hidden && window.pdfxLongMode === "hide") wheel();
  });
  for (const kind of ["focus", "blur"]) window.addEventListener(kind, () => sample(kind, viewport()));
  document.addEventListener("wheel", e => emit("wheel", {
    dx: e.deltaX, dy: e.deltaY, units: e.deltaMode, viewport: !!e.target.closest(".viewport"),
    trusted: e.isTrusted, ...position(viewport()),
  }), { capture: true, passive: true });
  document.addEventListener("scroll", e => {
    if (e.target === viewport()) sample("scroll", e.target);
  }, { capture: true, passive: true });
  document.addEventListener("click", e => {
    const button = e.target.closest("button");
    const action = ({ "上一页": "prev", "下一页": "next", "放大": "in", "缩小": "out" })[button?.ariaLabel]
      ?? (button?.classList.contains("open") ? "open" : "other");
    // A later device click is evidence, not another scripted turn.
    if (e.isTrusted || !["prev", "next"].includes(action)) {
      emit("click", { action, trusted: e.isTrusted });
      return;
    }
    const el = viewport();
    const zoom = Math.round(Number(el.dataset.zoom) * 100);
    const id = ++turn;
    expected = undefined;
    deviated = false;
    emit("button", { action, zoom, ...position(el) });
    queueMicrotask(() => void calibrate(id).catch(() => emit("clock-error")));
    if (control && id === 3 && zoom === 329 && action === "prev") {
      armed = true;
      if (window.pdfxLongMode === "visible") setTimeout(wheel, 64);
    }
  }, true);

  // Reader.jump uses top only, projection includes left. The script seeks to
  // scrollHeight before each pair. Preserve the original receiver and arguments.
  const scrollTo = Element.prototype.scrollTo;
  Element.prototype.scrollTo = function (...args) {
    if (this !== viewport()) return scrollTo.apply(this, args);
    const o = args[0] ?? {};
    const call = o.left !== undefined ? "project" : o.top === this.scrollHeight ? "bottom" : "jump";
    if (call === "bottom") expected = undefined;
    emit("call", { call, y: o.top, x: o.left, behavior: o.behavior, ...position(this),
      height: this.clientHeight, width: this.clientWidth, track: this.scrollHeight,
      logical: Number(this.dataset.height), zoom: Number(this.dataset.zoom) });
    const result = scrollTo.apply(this, args);
    if (call === "jump" && expected === undefined) {
      expected = this.scrollTop;
      emit("sync", { call, ...position(this) });
    } else {
      emit("return", { call, ...position(this) });
    }
    return result;
  };
})
