// Included inside wk.js in the private diagnostic only. The binary stripe is
// for an independent recorder. A zero code explicitly marks an unready frame.
async function endurance() {
  const visible=plan==="desktop", m=el("main"), height=m.clientHeight, z=+m.dataset.zoom;
  const max=m.scrollHeight-height;
  if (max<300*height) throw Error("document too short");
  let stripe;
  if (visible) {
    const c=document.createElement("canvas");
    c.width=208; c.height=12;
    c.style.cssText="position:fixed;left:0;top:0;z-index:2147483647;pointer-events:none";
    document.body.append(c);
    stripe=c.getContext("2d");
  }
  const start=clock();
  await log(["scroll-start",start]);
  let id=0, lastGood=start, batch=[];
  try {
    for (;;) {
      if (visible) {
        if (document.hidden || !document.hasFocus()) throw Error("occluded");
        await new Promise(requestAnimationFrame);
      }
      const t=clock(), elapsed=Math.min(600000,t-start);
      const y=Math.round((300000-Math.abs(elapsed-300000))*height/1000);
      m.scrollTop=y;
      if (m.scrollTop!==y || m.clientHeight!==height || +m.dataset.zoom!==z) throw Error("geometry");
      const expected=Math.ceil((y+height/2-10)/(1056*z+20));
      const actual=parseInt(el("nav span").textContent);
      const injected=plan==="fault" && id===36;
      const ok=ready(expected) && !injected;
      if (injected) lastGood=t-15001; // Exercise the real guard, in a separate process only.
      if (ok) lastGood=t;

      ++id;
      if (stripe) {
        const code=ok?id:0;
        for(let i=0;i<26;++i) {
          const bit=i===0 || (i<=20 && (code >> (i-1) & 1)) || (i>20 && ((code%31) >> (i-21) & 1));
          stripe.fillStyle=bit?"white":"black";
          stripe.fillRect(i*8,0,8,12);
        }
      }
      batch.push([t-start,y,expected,actual,+ok,clock()-t]);
      if (t-lastGood>15000) throw Error("persistent blank");
      if (batch.length===60 || elapsed===600000) {
        await log(["frames",id,batch]);
        batch=[];
      }
      if (elapsed===600000) break;
      if (!visible) await delay(Math.max(1,16-(clock()-t)));
    }
  } finally {
    if (batch.length) await log(["frames",id,batch]);
    await window.flushJournal?.();
  }
  await log(["scroll-end",clock()]);
  await wait("return to origin",()=>ready(1));
  await turns(1);
}
