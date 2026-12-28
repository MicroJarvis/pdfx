// Same Reader and synthetic RGBA transport as viewport.js, with an offline
// stream concurrently updating the actual Agent sidebar while the PDF moves.
import "./viewport.js";

const api = window.__TAURI_INTERNALS__;
const original = api.invoke;
const q = selector => document.querySelector(selector);
const frame = () => new Promise(requestAnimationFrame);
const now = () => performance.now();
let playing, running, opened = false, completion = false;
const records = [];
api.invoke = async (cmd, args = {}) => {
  if (cmd === "document_epoch") return Number(opened);
  if (cmd === "open_document") opened = true;
  if (cmd === "magpie_models") return {data:[{id:"Mock",native_endpoints:["/v1/responses"]}]};
  if (cmd === "agent_stream") {
    const { streamId, epoch, requestId } = args.input;
    let seq = 0;
    const emit = (type,data) => args.onEvent.onmessage({ v:1,streamId,epoch,requestId,seq:seq++,type,data });
    return new Promise(resolve => {
      const rec = {ticks:[],late:0,blocked:0,completion};
      records.push(rec);
      playing = {streamId,rec,finish:() => {
        rec.terminal = now();
        emit("terminal", completion ? {state:"completed",partial:false} :
          {state:"cancelled",partial:true,code:"CANCELLED"});
        resolve();
      }};
      const timer = setInterval(() => {
        rec.ticks.push(now());
        if (!rec.terminal) emit("delta",{text:"ok "});
        else {
          rec.late++;
          try { emit("delta",{text:"LATE"}); } catch (error) {
            if (String(error).includes("PROTOCOL_ERROR")) rec.blocked++;
          }
          if (rec.late === 5) clearInterval(timer);
        }
      },20);
    });
  }
  if (cmd === "magpie_cancel_stream") {
    if (playing.streamId !== args.streamId) throw Error("wrong stream");
    if (completion) playing.finish();
    else setTimeout(playing.finish,4);
    return !completion;
  }
  return original(cmd,args);
};

async function until(predicate,label) {
  const start = now();
  while (!predicate()) {
    if (now()-start>5000) throw Error(label+" "+q(".agent-status-notice")?.innerText);
    await frame();
  }
}
window.measure = async () => {
  try {
    await until(()=>q(".open:enabled"),"boot");
    q(".open").click();
    await until(()=>q("main canvas[data-view]") && q(".agent-compose textarea"),"document");
    const m=q("main.viewport"), begin=now();
    running=true;
    function scroll() {
      m.scrollTop=(now()-begin)/1000*m.clientHeight;
      if (running) requestAnimationFrame(scroll);
    }
    scroll();
    for(let i=0;i<=20;i++) {
      completion=i===20;
      const field=q(".agent-compose textarea");
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,"value").set.call(field,"test "+i);
      field.dispatchEvent(new Event("input",{bubbles:true}));
      await until(()=>q(".agent-compose button:enabled"),"send");
      q(".agent-compose button").click();
      await until(()=>records[i]?.ticks.length>=5,"stream");
      const rec=records[i];
      const button=q(".agent-compose button");
      if (button.innerText!=="停止") throw Error("stop");
      rec.start=now();
      button.click();
      await until(()=>q(".agent-compose button")?.innerText==="发送","idle");
      rec.idle=now();
      rec.page=q("nav span").textContent;
      rec.notice=q(".agent-compose [role=status]")?.innerText==="已停止本轮生成。";
      const answer=()=>[...document.querySelectorAll(".agent-message.assistant")].at(-1).textContent;
      const before=answer();
      await until(()=>rec.late===5,"late");
      if (!before.includes("ok") || answer()!==before || before.includes("LATE") || rec.blocked!==5)
        throw Error("changed after terminal");
    }
    return {records};
  } catch (error) { return {records,failure:String(error)}; }
  finally { running=false; }
};
