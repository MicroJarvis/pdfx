import { createElement } from "react";
import { createRoot } from "react-dom/client";
import { Reader } from "../../src/reader/Reader";
import "../../src/reader/reader.css";

const count=Number(location.search.slice(1));
const docId="sha256:"+"a".repeat(64);
const result={count, renders:0, cancels:0, peak:0, frames:[], jumps:[]};
let active=0;
function packet(key,data,size=0) {
  const h=new TextEncoder().encode(JSON.stringify({envelope:{...key,seq:1},data,ok:true,error:null,
    terminal:{state:"completed",partial:false}}));
  const buf=new Uint8Array(4+h.length+size);
  new DataView(buf.buffer).setUint32(0,h.length);
  buf.set(h,4);
  if(size) {
    // Distinguish every page, view and tile. No white placeholders.
    const [x,y]=data.tileOrigin;
    const seed=[data.pageIndex&255,data.pageIndex>>8,(x/1024+8*y/1024+data.viewRev)&255,255];
    buf.set(seed,4+h.length);
    for(let i=4;i<size;i*=2) buf.copyWithin(4+h.length+i,4+h.length,4+h.length+Math.min(i,size-i));
  }
  return buf.buffer;
}
window.isTauri=true;
window.__TAURI_INTERNALS__={transformCallback:()=>1, async invoke(cmd,{key,args}={}) {
  switch(cmd) {
    case "document_epoch":return 0;
    case "open_document":return packet(key,{docHandle:"perf",docId,name:"fixture",pageCount:count,lastPageIndex:0,
      pages:Array.from({length:count},(_,pageIndex)=>({pageIndex,width:612,height:792,userUnit:1,pdfRotate:0,
        mediaBox:[0,0,612,792],cropBox:[0,0,612,792],geometryVersion:"visual-normalized-v1"}))});
    case "render_page":{
      result.renders++;
      result.peak=Math.max(result.peak,++active);
      await new Promise(resolve=>setTimeout(resolve,4));
      active--;
      const {zoom,dpr,pageIndex,viewRev,tileOrigin}=args;
      const [w,h]=[612,792].map(x=>Math.round(x*(zoom*(96/72))*dpr));
      const width=Math.min(1024,w-tileOrigin[0]),height=Math.min(1024,h-tileOrigin[1]);
      return packet(key,{pageIndex,viewRev,tileOrigin,width,height,fullSize:[w,h]},width*height*4);
    }
    case "cancel_stream":result.cancels++; return true;
    case "index_viewport":return {ready:true,pages:count,error:null};
    case "annotations":return {data:{docId,revision:0,annotations:[]},recovered:false,backupFailed:false};
    case "magpie_load_settings":return {primary:{},translation:{}};
    case "paper_library_list":case "paper_library_directories":case "list_backlinks":return [];
    case "get_document_outline":throw Error("LIMIT");
    default:return null;
  }
}};
createRoot(document.getElementById("root")).render(createElement(Reader));
const el=s=>document.querySelector(s), frame=()=>new Promise(requestAnimationFrame);
const now=()=>performance.now();
async function until(test) {
  const start=now();
  while (!test()) {
    if(now()-start>5000) throw Error("not ready "+el("nav span")?.innerText);
    await frame();
  }
}
const checked=new WeakMap();
function inspect(m) {
  const z=+m.dataset.zoom, v=m.getBoundingClientRect(), step=1056*z+20;
  const ratio=Math.max(1,(step*count+20-m.clientHeight)/(16000000-m.clientHeight));
  const top=m.scrollTop*ratio, base=Math.floor(top/step);
  const expected=Math.min(count,Math.floor((top+m.clientHeight/2-10)/step)+1);
  const actual=parseInt(el("nav span").textContent);
  let ok=actual===expected && m.dataset.zoom===m.dataset.renderZoom;
  const nodes=m.querySelectorAll("section");
  const canvases=m.querySelectorAll("canvas");
  let bytes=0;
  for(const c of canvases) bytes+=c.width*c.height*4;
  for(let i=base;i<count && i*step+20<top+m.clientHeight;i++) {
    const a=Math.max(0,i*step+20-top), b=Math.min(m.clientHeight,(i+1)*step-top);
    if(b<=a) continue;
    const page=m.querySelector('section[aria-label="第 '+(i+1)+' 页"]');
    if(!page) {ok=false; continue;}
    const r=page.getBoundingClientRect();
    if(Math.abs(r.top-v.top-(i*step+20-top))>1) ok=false;
    const w=Math.min(r.right,v.left+m.clientWidth)-Math.max(r.left,v.left);
    let coverage=0;
    for(const c of page.querySelectorAll("canvas")) {
      const rc=c.getBoundingClientRect();
      const area=Math.max(0,Math.min(rc.right,v.left+m.clientWidth)-Math.max(rc.left,v.left))*
        Math.max(0,Math.min(rc.bottom,v.top+m.clientHeight)-Math.max(rc.top,v.top));
      if(!area) continue;
      if(c.dataset.view!==m.dataset.view || !c.width || !c.height) {ok=false; continue;}
      const x=Math.round((rc.left-r.left)*2/1024), y=Math.round((rc.top-r.top)*2/1024);
      const wanted=[i&255,i>>8,(x+y*8+Number(m.dataset.view))&255,255].join();
      if(checked.get(c)!==wanted) {
        if(c.getContext("2d").getImageData(0,0,1,1).data.join()!==wanted) ok=false;
        else checked.set(c,wanted);
      }
      coverage+=area;
    }
    if(Math.abs(coverage-(b-a)*w)>w) ok=false;
  }
  return [expected,actual,ok,nodes.length,canvases.length,bytes];
}
window.measure=async(duration=12000)=>{
  try {
    await until(()=>el(".open:enabled"));
    el(".open").click();
    await until(()=>el("main canvas[data-view]"));
    const m=el("main");
    await until(()=>inspect(m)[2]);
    result.window=[innerWidth,innerHeight,devicePixelRatio,m.clientWidth,m.clientHeight,+m.dataset.zoom];
    result.duration=duration;
    const start=await frame();
    for(let t=start;t-start<duration;t=await frame()) {
      const before=now(), check=inspect(m);
      result.frames.push([t,m.scrollTop,...check,now()-before]);
      m.scrollTop=Math.round((duration/2-Math.abs(t-start-duration/2))*m.clientHeight/1000);
    }
    for(const z of [1,3.293364705882353,8]) {
      m.dispatchEvent(new Event("gesturestart",{bubbles:true}));
      m.dispatchEvent(Object.assign(new Event("gesturechange",{bubbles:true}),{scale:z/+m.dataset.zoom}));
      await until(()=>Math.abs(+m.dataset.renderZoom-z)<1e-7 && inspect(m)[2]);
      for(const n of [count-2,count-1,count-2,count-1,...Array.from({length:36},(_,i)=>i)]) {
        const t=now(),step=1056*z+20;
        m.scrollTop=Math.round(n*step/Math.max(1,(step*count+20-m.clientHeight)/(16000000-m.clientHeight)));
        let row,miss=0;
        await until(()=>{row=inspect(m); if(row[2] && row[0]===n+1) return true; miss++; return false;});
        result.jumps.push([z,n,t,now(),miss,...row]);
      }
    }
  } catch (error) { result.failure=String(error); }
  return result;
};
