// Injected only into the private shell. Times share the action clock.
(() => {
  const now = () => performance.now();
  if (!["turn","crop"].includes(window.plan)) return;
  const paints = [];
  const draw = CanvasRenderingContext2D.prototype.putImageData;
  CanvasRenderingContext2D.prototype.putImageData = function(image, ...args) {
    const start = now();
    const result = draw.call(this, image, ...args);
    paints.push([start, now(), image.width, image.height]);
    return result;
  };
  const tick = now();
  let step = 0;
  for (let i = 0; i < 500000 && !step; i++) step = now() - tick;
  window.auditRaster = () => {
    const m = document.querySelector("main.viewport");
    return { step, visibility:document.visibilityState,
      reduced:matchMedia("(prefers-reduced-motion: reduce)").matches, paints:paints.splice(0),
      bytes:m ? [...m.querySelectorAll("canvas")].reduce((n,c)=>n+c.width*c.height*4,0) : 0 };
  };
})();
// Only tile and crop requests in the temporary shell. No source bytes, user
// text, paths or handles. Join to supervisor elapsed times by request ID.
(() => {
  const calls=[];
  window.auditInvoke=(cmd,args,options)=>{
    const invoke=()=>window.__TAURI_INTERNALS__.invoke(cmd,args,options);
    if (!["turn","crop"].includes(window.plan) || !["render_page","crop_region","cancel_stream"].includes(cmd)) return invoke();
    const t=performance.now();
    const record=n=>calls.push([cmd,args.key.requestId,t,performance.now(),n]);
    return invoke().then(data=>{record(data?.byteLength??0);return data;},e=>{record(-1);throw e;});
  };
  // Independent post-timing check. Keep the original offscreen rejection.
  window.auditReturn=row=>{
    const m=document.querySelector("main.viewport");
    const mark=m.querySelector('section[aria-label="第 1 页"] .selection-mark');
    const v=m.getBoundingClientRect(), r=mark?.getBoundingClientRect();
    function elMatchesTarget() {
      return m.dataset.view===row[6] && m.dataset.zoom===m.dataset.renderZoom &&
        document.querySelector("nav span").textContent.startsWith("1 / ");
    }
    if (row[3]!==1 || !elMatchesTarget() || !r || r.width<=0 || r.height<=0 || r.bottom<=v.top || r.right<=v.left ||
        r.top>=v.top+m.clientHeight || r.left>=v.left+m.clientWidth || mark.closest("[inert]")) {
      throw Error("offscreen return mark");
    }
    row.push([r.left,r.top,r.right,r.bottom,v.left,v.top,m.clientWidth,m.clientHeight]);
  };
  window.auditRow=row=>{
    if (!["crop","turn"].includes(window.plan)) return row;
    if (window.plan==="crop" && row[0]==="back") window.auditReturn(row);
    const info=window.auditRaster();
    if (row[0]==="done") return row;
    return [...row,{...info,calls:calls.splice(0)}];
  };
})();
