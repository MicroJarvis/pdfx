// Headless Chrome, real time. A private inherited pipe avoids an open debugging port.
import { spawn } from "node:child_process";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { writeFileSync, mkdtempSync, rmSync } from "node:fs";
import { build } from "vite";
import { once } from "node:events";

const long = process.argv[3] === "--endurance";
const mock = process.argv[3] === "--mock";
const out = resolve(process.argv[2]);
const dir = mkdtempSync(join(out,"chrome-"));
const file = join(dir,"index.html");
await build({ configFile:false, logLevel:"error", define:{ "process.env.NODE_ENV":'"production"' },
  build:{ outDir:dir, cssCodeSplit:false,
    lib:{ entry:resolve(mock ? "tests/perf/mock.js" : "tests/perf/viewport.js"), formats:["iife"], name:"Viewport", fileName:()=>"app.js" },
    rollupOptions:{ output:{ assetFileNames:"style.css" } } } });
writeFileSync(file,'<!doctype html><meta charset="utf-8"><link rel="stylesheet" href="style.css"><div id="root"></div><script src="app.js"></script>');
const chrome = spawn(process.env.CHROME_BIN ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  ["--headless","--disable-background-networking","--no-first-run","--disable-sync",
    "--host-resolver-rules=MAP * ~NOTFOUND","--no-default-browser-check","--remote-debugging-pipe",
    "--user-data-dir="+join(dir,"private"),"about:blank"],{stdio:["ignore","ignore","inherit","pipe","pipe"]});
let buffer="", id=0, sessionId;
const pending=new Map();
function send(method,params={}) {
  return new Promise((resolve,reject)=>{
    pending.set(++id,{resolve,reject});
    chrome.stdio[3].write(JSON.stringify({method,params,id,sessionId})+"\0");
  });
}
chrome.stdio[4].setEncoding("utf8").on("data",chunk=>{
  const lines=(buffer+chunk).split("\0");
  buffer=lines.pop();
  for(const line of lines) {
    const msg=JSON.parse(line);
    if(!msg.id) continue;
    const p=pending.get(msg.id);
    pending.delete(msg.id);
    if(msg.error) p.reject(Error(JSON.stringify(msg.error)));
    else p.resolve(msg.result);
  }
});
const timeout=setTimeout(()=>chrome.kill(),long ? 5700000 : 180000);
try {
  const version=await send("Browser.getVersion");
  const { targetId }=await send("Target.createTarget",{url:"about:blank"});
  sessionId=(await send("Target.attachToTarget",{targetId,flatten:true})).sessionId;
  await send("Emulation.setDeviceMetricsOverride",{width:1280,height:800,deviceScaleFactor:2,mobile:false});
  await send("Network.enable");
  await send("Network.emulateNetworkConditions",{offline:true,latency:0,downloadThroughput:0,uploadThroughput:0});
  for (let round=0; round<(long ? 3 : 1); round++) {
    for (const pages of mock ? [200] : long ? [200,1000,10000] : [1000,10000]) {
      await send("Page.navigate",{url:pathToFileURL(file).href+"?"+pages});
      await new Promise(resolve=>setTimeout(resolve,350));
      const data=await send("Runtime.evaluate",{expression:long ? "window.measure(600000)" : "window.measure()",awaitPromise:true,returnByValue:true});
      if (!data.result.value) throw Error(JSON.stringify(data));
      writeFileSync(join(out,mock ? "mock.json" : "chrome-"+pages+(long ? "-"+round : "")+".json"),JSON.stringify({version:version.product,...data.result.value}));
      if (data.result.value.failure) throw Error(data.result.value.failure);
    }
  }
} finally {
  clearTimeout(timeout);
  const exit=once(chrome,"exit");
  chrome.kill();
  await exit;
  rmSync(dir,{recursive:true,maxRetries:5});
}
