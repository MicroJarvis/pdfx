// Installed only in the temporary WK diagnostic. All actions target this window.
(async () => {
  const api = (cmd,args) => window.__TAURI_INTERNALS__.invoke(cmd,args);
  const delay = ms => api("smoke_delay",{ms});
  const log = (row,passed=null) => api("smoke_exit",{report:JSON.stringify(row),passed});
  const el = s => document.querySelector(s);
  const rect = node => node.getBoundingClientRect();
  const clock = () => performance.now();
  const button = text => [...document.querySelectorAll("nav button")].find(b => b.textContent === text);
  async function wait(label, test) {
    const start = clock();
    while (!test()) {
      if (clock()-start > 15000) throw Error(label);
      await delay(4);
    }
  }

  function ready(n) {
    const main = el("main");
    if (!main || !+main.dataset.view || main.dataset.zoom !== main.dataset.renderZoom ||
        !el("nav span").textContent.startsWith(n+" / ") || el(".reader-center[inert]")) return false;
    const v = rect(main);
    const area = r => Math.max(0,Math.min(v.left+main.clientWidth,r.right)-Math.max(v.left,r.left)) *
      Math.max(0,Math.min(v.top+main.clientHeight,r.bottom)-Math.max(v.top,r.top));
    const page = el('main section[aria-label="第 '+n+' 页"]');
    if (!page || page.closest("[inert]") || !area(rect(page))) return false;
    let ink = false;
    for (const section of main.querySelectorAll("section")) {
      const expected = area(rect(section));
      if (!expected) continue;
      let covered = 0;
      for (const c of section.querySelectorAll("canvas")) {
        const r = rect(c);
        if (!area(r)) continue;
        if (c.dataset.view !== main.dataset.view || !c.width || !c.height || c.closest("[inert]") ||
            !c.checkVisibility({opacityProperty:true,visibilityProperty:true})) return false;
        // WebKit snaps percentage offsets and sizes independently to 1/64 CSS px.
        // Check actual placement and count coverage in unrounded page coordinates.
        const p = rect(section);
        const left = p.left+p.width*parseFloat(c.style.left)/100;
        const top = p.top+p.height*parseFloat(c.style.top)/100;
        const right = left+p.width*parseFloat(c.style.width)/100;
        const bottom = top+p.height*parseFloat(c.style.height)/100;
        if (Math.max(Math.abs(left-r.left),Math.abs(top-r.top),
            Math.abs(right-r.right),Math.abs(bottom-r.bottom)) > 0.05) return false;
        covered += area({left,top,right,bottom});
        if (section !== page || ink) continue;
        const y = (Math.max(v.top,r.top)+Math.min(v.top+main.clientHeight,r.bottom))/2;
        const x = rect(page).left+rect(page).width/2;
        const ctx = c.getContext("2d");
        if (el("nav span").textContent.endsWith("/ 15")) {
          const data = ctx.getImageData(0,0,c.width,c.height).data;
          ink = data.some((a,i) => !(i%4) && a < 160);
        } else if (r.left <= x && x < r.right) {
          const pixel = ctx.getImageData((x-r.left)*c.width/r.width,(y-r.top)*c.height/r.height,1,1).data;
          ink = pixel.join() === (n%2 ? "255,0,255,255" : "0,255,0,255");
        }
      }
      if (Math.abs(covered-expected) > 0.001*expected) return false;
    }
    return ink;
  }

  async function open(kind, target=el(".open"), n=1) {
    const old = el("main"), start = clock();
    target.click();
    await wait(kind, () => el("main") !== old && ready(n));
    const main = el("main");
    await log([kind,start,clock(),document.visibilityState,innerWidth,innerHeight,devicePixelRatio,
      main.clientWidth,main.clientHeight,+main.dataset.zoom,el("nav span").textContent]);
    if (innerWidth!==1280 || innerHeight!==800 || devicePixelRatio!==2) throw Error("window");
  }

  // During a smooth return the target can be selected in nav before the
  // retained overlay reaches the scrollport. Check in the same task as ready().
  function marked(main, page, view) {
    if (el("main")!==main || main.dataset.view!==view) return false;
    const target=main.querySelector('section[aria-label="第 '+page+' 页"]');
    const mark=target?.querySelector(".selection-mark");
    if (!mark || mark.closest("[inert]") || !mark.checkVisibility({opacityProperty:true,visibilityProperty:true})) return false;
    const v=rect(main), r=rect(mark), p=rect(target);
    const x=v.left+main.clientLeft, y=v.top+main.clientTop;
    const left=Math.max(x,p.left,r.left), top=Math.max(y,p.top,r.top);
    const right=Math.min(x+main.clientWidth,p.right,r.right), bottom=Math.min(y+main.clientHeight,p.bottom,r.bottom);
    const style=getComputedStyle(mark);
    return left<right && top<bottom && parseFloat(style.outlineWidth)>0 && style.outlineStyle!=="none" &&
      (left===r.left || top===r.top || right===r.right || bottom===r.bottom);
  }

  async function turns(count,mark=false) {
    let page = 1;
    const preview=mark && el(".context-pill img");
    for (let i=0; i<count*2; ++i) {
      if (mark && !el("nav span").textContent.startsWith(page+" / ")) throw Error("return source");
      const next = mark ? page===1 : i<count;
      page += next ? 1 : -1;
      const main=el("main"), view=main.dataset.view;
      const t = clock();
      el(next ? '[aria-label="下一页"]' : '[aria-label="上一页"]').click();
      let firstReady=null, end;
      await wait("turn "+page, () => {
        if (!ready(page)) return false;
        firstReady ??= clock();
        if (mark && (preview!==el(".context-pill img") || !preview?.naturalWidth)) throw Error("stale preview");
        if (mark && !next && !marked(main,page,view)) return false;
        end=clock();
        return true;
      });
      await log([next?"next":"back",t,end,page,main.scrollTop,...(mark?[firstReady,view]:[])]);
      if (plan!=="burst") await delay(Math.max(0,100-(clock()-t)));
    }
  }

  async function crops() {
    const main = el("main");
    main.dispatchEvent(new Event("gesturestart",{bubbles:true}));
    main.dispatchEvent(Object.assign(new Event("gesturechange",{bubbles:true}),{scale:1.5/+main.dataset.zoom}));
    await wait("zoom",()=>+main.dataset.zoom===1.5 && ready(1));
    button("框选").click();
    await wait("mode",()=>el(".page-overlay")?.style.pointerEvents==="auto");
    const c = document.createElement("canvas");
    c.width=1440;
    c.height=960;
    const ctx = c.getContext("2d",{willReadFrequently:true});
    for (let i=0; i<20; ++i) {
      ctx.clearRect(0,0,c.width,c.height);
      const layer = el(".page-overlay"), r = rect(layer);
      // Synthetic pointer IDs have no system capture. Both events go to the same layer.
      layer.setPointerCapture = () => {};
      const pointer = (type,x,y) => layer.dispatchEvent(new PointerEvent(type,
        {bubbles:true, pointerId:1, clientX:r.x+252+x, clientY:r.y+552+y}));
      pointer("pointerdown",0,0);
      const t = clock();
      pointer("pointerup",720,480);
      await wait("png",()=>el(".context-pill img")?.naturalWidth);
      const image = el(".context-pill img");
      await image.decode();
      if (image.naturalWidth!==1440 || image.naturalHeight!==960) throw Error(image.alt);
      const decoded = clock();
      await wait("ink",()=>{
        ctx.drawImage(image,0,0);
        return ctx.getImageData(520,304,1,1).data.join()==="255,0,0,255" &&
          ctx.getImageData(1072,732,1,1).data.join()==="0,0,255,255";
      });
      const end = clock();
      await log(["crop",t,end,image.alt,decoded]);
      if (plan==="guards") {
        await log(["guards",guards(main,ready,marked)]);
        return;
      }
      if (i<19) {
        el('[aria-label="移除材料"]').click();
        await wait("remove",()=>!el(".context-pill"));
      }
    }
    c.width = c.height = 0;
    const image = el(".context-pill img");
    for (let i=0; i<=20; ++i) {
      image.style.display="none";
      if (rect(image).width) throw Error("preview still visible");
      await delay(10);
      const start=clock();
      image.style.display="";
      await image.decode();
      if (!rect(image).width) throw Error("preview");
      await log([i?"warm":"prime",start,clock()]);
    }
    await turns(21,true);
  }

  async function steady() {
    const m=el("main"), start=clock(), z=Number(m.dataset.zoom);
    await log(["scroll-start",start]);
    for (;;) {
      const elapsed=Math.min(124000,clock()-start);
      m.scrollTop=Math.round((62000-Math.abs(elapsed-62000))*m.clientHeight/1000);
      const expected=Math.floor((m.scrollTop+m.clientHeight/2-10)/(1056*z+20))+1;
      await wait("scroll",()=>ready(expected));
      await log(["scroll",elapsed,clock()-start,m.scrollTop,expected]);
      if (elapsed===124000) break;
      await delay(40);
    }
    await log(["scroll-end",clock()]);
  }

  async function tabs() {
    await open("tab2");
    await open("tab3");
    for (let i=0;i<18;++i) await open("switch",document.querySelectorAll(".paper-tab [role=tab]")[i%3]);
    el("[data-background-close]").click();
    await wait("one",()=>document.querySelectorAll(".paper-tab").length===2);
    await log(["one"]);
    await delay(1000);
    el("[data-background-close]").click();
    await wait("active",()=>document.querySelectorAll(".paper-tab").length===1);
    for (let i=0;i<=12;++i) {
      if (i) await open("repeat");
      el(".close-tab").click();
      await wait("all",()=>!el(".paper-tab") && !el("main.viewport") && el(".open:enabled"));
      await log(["all",i]);
      await delay(500);
    }
    for(let i=0;i<4;i++) await delay(1000);
  }

  try {
    await wait("boot",()=>el(".open:enabled"));
    await open("cold");
    if (plan==="cold") await open("hot");
    if (plan==="turn" || plan==="burst") await turns(20);
    if (plan==="steady") await steady();
    if (plan==="tabs") await tabs();
    if (plan==="crop" || plan==="guards") await crops();
    await delay(200);
    await window.flushJournal?.();
    await log(["done"],true);
  } catch (e) {
    try { await window.flushJournal?.(); } catch (error) { e=Error([e,error].join(" / ")); }
    await log(["failure",String(e),el("nav span")?.textContent,el("main")?.dataset.zoom,
      el('[role="alert"]')?.innerText,el("main")?.scrollTop,[...document.querySelectorAll("main canvas")].map(c=>[c.dataset.view,c.width,c.height])],false);
  }
})()
