// Diagnostic counterexamples in a separate WK process, after a genuine crop.
// Mutate and restore the same rendered page synchronously, without scrolling.
function guards(main,ready,marked) {
  const view=main.dataset.view;
  const target=main.querySelector('section[aria-label="第 1 页"]');
  const mark=target.querySelector(".selection-mark");
  const canvas=target.querySelector("canvas");
  const accepted=()=>ready(1) && marked(main,1,view);
  const tested=[];
  if (!accepted()) throw Error("missing positive control");
  const reject=(name,node,property,value,audit=false)=>{
    const old=node[property];
    node[property]=value;
    try {
      if (accepted()) throw Error("false positive: "+name);
      if (audit) {
        let rejected=false;
        try { window.auditReturn(["back",0,0,1,0,0,view]); }
        catch (error) { rejected=error.message==="offscreen return mark"; }
        if (!rejected) throw Error("audit false positive: "+name);
      }
      tested.push(name);
    } finally {
      node[property]=old;
    }
    if (!accepted()) throw Error("restore: "+name);
  };
  reject("outside-y",mark.style,"top","150%",true);
  reject("outside-x",mark.style,"left","150%",true);
  reject("inert-mark",mark,"inert",true,true);
  reject("inert-overlay",mark.parentElement,"inert",true,true);
  reject("inert-section",target,"inert",true,true);
  reject("wrong-page",target,"ariaLabel","第 5 页",true);
  reject("stale-view",main.dataset,"view","999",true);
  reject("stale-canvas",canvas.dataset,"view","999");
  reject("no-stroke",mark.style,"outline","none");
  reject("invisible",mark.style,"opacity","0");
  if (marked(main,1,"0") || marked(main.cloneNode(false),1,view)) throw Error("stale operation");
  for (const tile of target.querySelectorAll("canvas")) tile.width=tile.width;
  if (accepted()) throw Error("empty raster");
  return [...tested,"stale-operation","wrong-root","empty-raster"];
}
