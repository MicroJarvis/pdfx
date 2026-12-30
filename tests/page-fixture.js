// Synthetic, non-sensitive academic content. Only the IPC boundary is mocked.
// Tiles are rasterized separately from translation masks for real hit testing.
export function pageFixture(packet, geometryVersion, route) {
  const ink = [[.09,.07,.91,.096], [.09,.14,.46,.156], [.54,.14,.91,.156], [.09,.38,.91,.398]];
  const english = ["Learning from scientific papers", "We train the model.", "The results improve.", "Figure 1. Accuracy across training epochs."];
  const chinese = ["<b>从科学论文中学习</b> <i>样本</i> \\(S\\) x < y", "我们使用合成语料训练模型，保留句子、公式和参考文献。".repeat(7), "实验结果有所改善。", "图 1. 不同训练轮次下的准确率。"];
  const atlasPages = {
    2: "<b>A3</b> 0 < t < 1 \\(S\\) <i>copy</i>",
    3: "通过反射 \\(S\\)=diag(1\\(, \\)1\\(, \\)1\\(, \\)\\(−\\)1)",
  };
  const storage = new Map();
  const requests = [], plans = [], pending = [], cancelled = [];
  let fail = true, peak = 0, probes = 0, hold = false;
  function raster(key, { tileOrigin, zoom, pageIndex, dpr, viewRev }) {
    const fullSize = [450,1000].map(n => Math.round(n * (4 / 3 * zoom) * dpr));
    const [w,h] = fullSize;
    const [x,y] = tileOrigin;
    const canvas = document.createElement("canvas");
    const width = canvas.width = Math.min(1024,w-x), height = canvas.height = Math.min(1024,h-y);
    const g = canvas.getContext("2d");
    g.translate(-x,-y);
    g.fillStyle = "#fffdf5";
    g.fillRect(0,0,w,h);
    g.fillStyle = "#252b33";
    ink.forEach(([l,t,r,b], i) => {
      g.font = .93*(b-t)*h + "px serif";
      g.fillText(english[i], l*w, (t+.79*(b-t))*h, (r-l)*w);
    });
    g.font = h*.018 + "px serif";
    g.fillText("E = mc²    (1)", .36*w, .206*h);
    g.fillStyle = "#eaeee8";
    g.fillRect(.09*w,.23*h,.82*w,.135*h);
    for (let i=0; i<8; i++) {
      g.fillStyle = i%2 ? "#559c88" : "#386b69";
      g.fillRect((.13+i*.096)*w,(.32-i*.011)*h,.06*w,(.035+i*.011)*h);
    }
    g.strokeStyle = "#455856";
    for (const t of [.44,.47,.5]) { g.beginPath(); g.moveTo(.1*w,t*h); g.lineTo(.9*w,t*h); g.stroke(); }
    g.fillText("Model             Score", .23*w, .462*h);
    g.fillText("Baseline          0.72", .23*w, .491*h);
    return packet(key, { width, height, tileOrigin, fullSize, pageIndex, viewRev }, g.getImageData(0,0,width,height).data);
  }
  let version = 0;
  function glossary({ binding, edit }) {
    if (edit) {
      version++;
      storage.delete(binding.docId + "-0-0");
    }
    return { glossaryVersion:version,terms:[],invalidated:edit ? 1 : 0,visibleInvalidated:false };
  }
  function plan({binding, pageIndex}) {
    plans.push(pageIndex);
    return { geometryVersion, pageIndex, route: { ...route, slot: "primary" }, blocks: ink.map((bbox,i) => {
      const hash = binding.docId + "-" + pageIndex + "-" + i;
      return { bbox, lines: [bbox], hash, turn: 0, heading: !i, terms: i === 0 && !pageIndex ? String(version) : "", cached: storage.get(hash) ?? null };
    }) };
  }
  function stream({input, onEvent}) {
    const {ordinal, hash, key} = input;
    requests.push(input);
    let seq = 0;
    const emit = (type,data) => onEvent.onmessage({ v: 1, ...key, type, data, seq: seq++ });
    emit("accepted",input.route);
    if (fail && ordinal === 2) { fail=false; emit("terminal",{ state:"failed", code:"OFFLINE" }); return; }
    if (!hold) {
      const text = atlasPages[input.pageIndex] ?? chinese[ordinal];
      storage.set(hash,text);
      emit("delta",{text});
      emit("terminal",{state:"completed", text});
      return;
    }
    emit("delta",{text:"生成中"});
    return new Promise(resolve => {
      pending.push({ key, resolve, late() {
        emit("delta",{text:"迟到"});
        emit("terminal",{state:"completed",text:"生成中迟到"});
      }});
      peak=Math.max(peak,pending.length);
    });
  }
  const late = [];
  function cancel(key) {
    const index = pending.findIndex(p => ["requestId","streamId","epoch"].every(k => p.key[k]===key[k]));
    if (index<0) throw Error("wrong key " + JSON.stringify(key));
    const [item] = pending.splice(index,1);
    item.resolve();
    late.push(item.late);
    cancelled.push(key);
    return true;
  }
  return { raster, plan, stream, cancel, glossary, probe(){probes++;},
    controls: {
      hold(){hold=true; storage.clear();}, late(){late.splice(0).forEach(send => send());},
      log: () => ({probes,peak,plans,requests:requests.map(r=>[r.pageIndex,r.ordinal]),
        cancelled, active:pending.map(p=>p.key), overflow:chinese[1] }),
      geometry() {
        const rect = el => el.getBoundingClientRect();
        const all = selector => [...document.querySelectorAll(selector)];
        const nav = rect(document.querySelector("nav")), dock = rect(document.querySelector(".agent-dock"));
        const strong = document.querySelector(".page-ink strong");
        const strongStyle = strong ? getComputedStyle(strong) : null;
        const parent = strong?.parentElement;
        const parentStyle = parent ? getComputedStyle(parent) : null;
        const style = strongStyle && parentStyle ? {
          fontSize: strongStyle.fontSize,
          parentFontSize: parentStyle.fontSize,
          color: strongStyle.color,
          parentColor: parentStyle.color,
          letterSpacing: strongStyle.letterSpacing,
          fontWeight: Number(strongStyle.fontWeight),
        } : null;
        const panes = all(".viewport").map(el => {
          const r = rect(el), mid = r.y + r.height/2;
          const pages = [...el.querySelectorAll("section")];
          const page = pages.find(p => rect(p).y <= mid && rect(p).bottom >=mid);
          if (!page) throw Error("center in gap");
          const pageBox = rect(page);
          const inks = [...page.querySelectorAll(".page-ink")];
          const rightOverflow = inks.filter(ink => rect(ink).right > pageBox.right + 1 || rect(ink).left < pageBox.left - 1).length;
          const verticalOverlap = inks.flatMap((a, i) => inks.slice(i + 1).map(b => {
            const x = rect(a), y = rect(b);
            return Math.max(0, Math.min(x.right, y.right) - Math.max(x.left, y.left)) > 1 &&
              Math.max(0, Math.min(x.bottom, y.bottom) - Math.max(x.top, y.top)) > 0;
          })).filter(Boolean).length;
          const invalid = [...el.querySelectorAll(".page-ink")].filter(button => {
            const b=rect(button), p=rect(button.closest("section"));
            const t=(b.y-p.y)/p.height, end=(b.bottom-p.y)/p.height;
            return b.x<p.x || b.right>p.right || t<0 || end>1 || (end>.16 && t<.375) || end>.41 ||
              (t>.13 && t<.16 && b.x < p.x+p.width*.5 && b.right>p.x+p.width*.5);
          });
          const links=[...el.querySelectorAll(".page-backlink")].filter(btn=>rect(btn).top>=r.top && rect(btn).bottom<=r.bottom);
          return { width:r.width, height:r.height, top:el.scrollTop, zoom:el.dataset.zoom,
            page:page.ariaLabel, center:(mid-rect(page).top)/rect(page).height,
            invalid:invalid.length, ink:el.querySelectorAll(".page-ink").length,
            rightOverflow, verticalOverlap,
            links:links.length, hits:links.every(btn=>document.elementFromPoint(rect(btn).x+8,rect(btn).y+5)===btn),
            clear:nav.bottom<=r.top && (dock.right<=r.left || dock.top>=r.bottom) };
        });
        const buttons=all("nav button");
        return { panes, style, navHeight:nav.height, dock:dock.width,
          toolbar:buttons.every(btn=>{const r=rect(btn);return r.x>=0 && r.right<=innerWidth && document.elementFromPoint(r.x+5,r.y+5)===btn;}) };
      },
    },
  };
}
