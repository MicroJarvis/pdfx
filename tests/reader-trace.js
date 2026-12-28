// Installed by the macOS debug reader-trace shell before the smoke test.
(async function installTrace(control, offset = false) {
  const invoke = (action, data) => window.__TAURI_INTERNALS__.invoke("reader_trace", { action, data });
  const now = () => performance.now();
  let serial = 0, turn = 0, seq = 0, lost = 0, pending = 0;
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
  emit("resolution", { step, control, offset, inner: [window.innerWidth, window.innerHeight], dpr: window.devicePixelRatio });

  const viewport = () => document.querySelector(".viewport");
  // Independent geometry for the fixed 10k fixture (612 x 792 pt, 20px gaps).
  function geometry(el) {
    if (!el) return {};
    const width = el.clientWidth, height = el.clientHeight, track = el.scrollHeight;
    const logical = Number(el.dataset.height), scale = Number(el.dataset.zoom);
    const ratio = Math.max(1, (logical-height)/Math.max(1, track-height));
    const center = el.scrollTop * ratio + height/2;
    const stride = 1056 * scale + 20;
    const anchor = Math.max(1, Math.min(10000, Math.ceil((center-10)/stride)));
    const offset = center - (anchor-1)*stride - 20;
    const target = turn ? (turn % 2 ? 9999 : 10000) : anchor;
    const page = el.querySelector?.('section[aria-label="第 ' + target + ' 页"]');
    const inset = page ? page.getBoundingClientRect().top - el.getBoundingClientRect().top : null;
    return {width,height,track,logical,scale,ratio,anchor,offset,target,inset,
      deviation: inset === null ? null : inset-20};
  }
  const position = el => ({
    ...geometry(el),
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
    if (!document.hidden && window.pdfxLongMode === "hide") {
      wheel();
      if (offset && turn === 12) {
        emit("offset-control", {dy:9});
        viewport().scrollTop += 9;
      }
    }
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
    const id = turn = ++serial;
    expected = undefined;
    deviated = false;
    emit("button", { action, zoom, cycle:Math.floor((id-1)%6/2)+1, ...position(el) });
    window.requestAnimationFrame?.(() => {
      if (turn === id) sample("frame", el);
    });
    queueMicrotask(() => void calibrate(id).catch(() => emit("clock-error")));
    if (control && id === 3 && zoom === 329 && action === "prev") {
      armed = true;
      if (window.pdfxLongMode === "visible") setTimeout(wheel, 64);
    }
  }, true);

  // Observe actual Reader callbacks, including zero-size entries.
  if (window.ResizeObserver) {
    window.ResizeObserver = class extends window.ResizeObserver {
      constructor(callback) {
        super((entries, observer) => {
          for (const entry of entries) {
            if (entry.target.matches(".viewport,.reading-split,.viewer-workspace")) {
              emit("resize", {node:entry.target.className, rect:[entry.contentRect.width,entry.contentRect.height],
                ...position(viewport())});
            }
          }
          callback(entries, observer);
        });
      }
    };
  }
  const descriptor = Object.getOwnPropertyDescriptor(Element.prototype, "scrollTop");
  if (descriptor?.set) Object.defineProperty(Element.prototype, "scrollTop", {
    ...descriptor,
    set(y) {
      if (this !== viewport()) return descriptor.set.call(this, y);
      emit("set", { y, ...position(this) });
      descriptor.set.call(this, y);
      sample("set-return", this);
    },
  });
  // Reader.jump uses top only, projection includes left. The script seeks to
  // scrollHeight before each pair. Preserve the original receiver and arguments.
  const scrollTo = Element.prototype.scrollTo;
  Element.prototype.scrollTo = function (...args) {
    if (this !== viewport()) return scrollTo.apply(this, args);
    const o = args[0] ?? {};
    const call = o.left !== undefined ? "project" : o.top === this.scrollHeight ? "bottom" : turn ? "jump" : "seek";
    if (call === "bottom") expected = undefined;
    emit("call", { call, y: o.top, x: o.left, behavior: o.behavior, ...position(this), zoom: Number(this.dataset.zoom) });
    const result = scrollTo.apply(this, args);
    if (call === "jump" && expected === undefined) {
      expected = this.scrollTop;
      emit("sync", { call, ...position(this) });
    } else {
      emit("return", { call, ...position(this) });
    }
    return result;
  };

  window.pdfxTrace = {
    end(id) {
      if (turn !== id) throw new Error("turn sequence");
      sample("end", viewport());
      turn = 0;
      expected = undefined;
    },
    async stress(el, {pinch, bottom, delay, log, check, wait}) {
      // Measure this engine's actual layout limit independently of Reader.
      const probe = document.createElement("div");
      probe.style.cssText = "position:fixed;visibility:hidden;width:1px;left:0;top:0";
      document.body.append(probe);
      try {
        for (const requested of [16000000, 34977951, 84680020]) {
          probe.style.height = requested + "px";
          const actual = probe.getBoundingClientRect().height;
          emit("height-probe", {requested, actual});
          if (requested === 16000000) check(actual === requested, "native track truncated");
        }
      } finally {
        probe.remove();
      }
      const failures = [];
      const z = 1080 / 816 * 1.2 ** 5;
      const change = async scale => {
        pinch(scale);
        await wait("gesture", () => Math.abs(Number(el.dataset.zoom) - scale) < 1e-9);
      };
      for (const scale of [z, 8]) {
        await change(scale);
        await bottom(10000);
        for (const scenario of ["height", "width", "display", "resetHeight", "resetWidth", "zoom", "scroll"]) {
          // Seek independently of Reader to a point inside the last page.
          const stride = 1056 * scale + 20;
          const ratio = (10000 * stride + 20 - el.clientHeight) / (16000000 - el.clientHeight);
          const y = Math.round(9999 * stride / ratio);
          el.scrollTo({top:y,behavior:"instant"});
          await delay(150);
          const before = position(el);
          check(before.anchor === 10000 && before.nav === 10000 && before.top === y, "stress seek");
          let collapsed;
          if (scenario === "zoom") {
            for (let i=0; i<3; i++) {
              const path = scale === 8 ? [4.5, 4, 5.5, 6, 8] : [5, 7, 5.5, 4.5, z];
              for (const value of path) await change(value);
            }
          } else if (scenario === "scroll") {
            el.scrollTop = y-212;
          } else {
            const prop = scenario.replace("reset", "").toLowerCase();
            el.style[prop] = prop === "display" ? "none" : "0px";
            await delay(100);
            if (scenario.startsWith("reset")) {
              el.scrollTop = 0; // Controlled UA clamp, separate from native hide.
              await delay(100);
            }
            collapsed = position(el);
            check(!collapsed.height || !collapsed.width, "expected zero dimension");
            el.style[prop] = "";
          }
          await delay(200);
          const after = position(el);
          const ok = after.top === y-(scenario === "scroll" ? 212 : 0) &&
            (scenario === "scroll" || (after.anchor === 10000 && after.nav === 10000 &&
              Number.isFinite(after.inset) && Math.abs(after.deviation) <= Math.ceil(ratio)));
          await log("stress " + JSON.stringify({scenario,scale,before,collapsed,after,ok}));
          if (!ok) failures.push([scenario,scale]);
        }
      }
      check(!failures.length, "stress " + JSON.stringify(failures));
    },
  };
})
