// Separate, non-key WK regression. Native NSWindow remains in the background.
(async () => {
  const q = selector => document.querySelector(selector);
  const invoke = (cmd,args) => window.__TAURI_INTERNALS__.invoke(cmd,args);
  const wait = ms => invoke("smoke_delay",{ms});
  const log = (row,passed=null) => invoke("smoke_exit",{passed,report:JSON.stringify(row)});
  async function until(label, check) {
    const start=performance.now();
    while (!check()) {
      if (performance.now()-start>12000) throw Error(label);
      await wait(20);
    }
  }
  try {
    await until("boot",()=>q(".open:enabled"));
    q(".open").click();
    await until("reader",()=>q("main.viewport canvas[data-view]"));
    const m=q("main.viewport");
    q('nav [aria-expanded="true"]').click();
    const width=innerWidth-(plan==="Always"?17:0);
    const settled=z=>Math.abs(+m.dataset.renderZoom-z)<1e-9 && m.dataset.zoom===m.dataset.renderZoom;
    await until("fit",()=>m.clientWidth===width && m.scrollWidth===width && settled((width-40)/816));
    await log(["fit",plan,innerWidth,m.clientWidth,m.scrollWidth,+m.dataset.zoom]);
    const change=async z=>{
      m.dispatchEvent(new Event("gesturestart",{bubbles:true}));
      m.dispatchEvent(Object.assign(new Event("gesturechange",{bubbles:true}),{scale:z/Number(m.dataset.zoom)}));
      await until("gesture",()=>Math.abs(+m.dataset.zoom-z)<1e-9);
    };
    function correct() {
      if (!q("nav span").textContent.startsWith("10000 /")) return false;
      const page=q('section[aria-label="第 10000 页"]');
      if (!page) return false;
      const r=page.getBoundingClientRect();
      const x=r.left+r.width/2, y=m.getBoundingClientRect().top+m.clientHeight/2;
      for (const c of page.querySelectorAll("canvas")) {
        const b=c.getBoundingClientRect();
        if (c.dataset.view===m.dataset.view && b.left<=x && b.right>x && b.top<=y && b.bottom>y) {
          return c.getContext("2d").getImageData((x-b.left)*c.width/b.width,(y-b.top)*c.height/b.height,1,1)
            .data.join()==="0,255,0,255";
        }
      }
      return false;
    }
    const failures=[];
    for (const z of [1080/816*1.2**5,8]) {
      await change(z);
      await until("zoom",()=>settled(z));
      const stride=1056*z+20;
      const y=Math.round(9999*stride*(16000000-m.clientHeight)/(10000*stride+20-m.clientHeight));
      for (const mode of ["height","width","display","resetHeight","resetWidth","zoom","input"]) {
        m.scrollTop=y;
        await until("seek",()=>m.scrollTop===y && correct());
        if (mode==="zoom") {
          for(let i=0;i<3;++i) for(const next of (z===8?[4.5,4,5.5,6,z]:[5,7,5.5,4.5,z])) await change(next);
        } else if(mode==="input") m.scrollTop-=212;
        else {
          const key=mode.replace("reset","").toLowerCase();
          m.style[key]=key==="display"?"none":"0px";
          await until("collapse",()=>!m.clientWidth || !m.clientHeight);
          await wait(200);
          if (mode.startsWith("reset")) {
            m.scrollTop=0;
            await wait(200);
          }
          m.style[key]="";
        }
        // Check geometry independently, including when hidden WK timers
        // have not yet fired the redraw debounce. Keep the 400 ms probe.
        const start=performance.now();
        await wait(200);
        const ratio=(10000*stride+20-m.clientHeight)/(16000000-m.clientHeight);
        const center=m.scrollTop*ratio+m.clientHeight/2;
        const anchor=Math.ceil((center-10)/stride);
        const inset=q('section[aria-label="第 10000 页"]')?.getBoundingClientRect().top-m.getBoundingClientRect().top;
        const geometry=m.scrollTop===(mode==="input"?y-212:y) && (mode==="input" || (
          anchor===10000 && parseInt(q("nav span").textContent)===10000 && Math.abs(inset-20)<=Math.ceil(ratio)));
        const top=m.scrollTop;
        await wait(Math.max(0,400-(performance.now()-start)));
        const actual=m.scrollTop, expected=mode==="input"?y-212:y;
        const ok=expected===actual && (mode==="input" || (settled(z) && correct()));
        await log([mode,z,expected,actual,ok,settled(z),correct(),m.dataset.view,m.dataset.renderZoom]);
        if (!geometry || !ok) failures.push([mode,z]);
        if(mode!=="input") {
          while (!(settled(z) && correct()) && performance.now()-start<18000) await wait(40);
          const elapsed=performance.now()-start;
          const ready=settled(z) && correct() && m.scrollTop===y && elapsed<=18000;
          await log(["settled",mode,z,top,anchor,inset,geometry,elapsed,ready]);
          if (!ready) failures.push(["settled",mode,z]);
        }
      }
    }
    await log(["end",failures],!failures.length);
  } catch (error) {
    await log(["failure",String(error)],false);
  }
})()
