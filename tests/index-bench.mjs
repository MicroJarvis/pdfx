// Each invocation gets a fresh supervisor process, worker and private cache.
// The second open in the same invocation checks a validated cache hit.
import { execFileSync } from "node:child_process";
import assert from "node:assert/strict";

const wk = process.argv[2];
function indexBinary() {
  const cargo = execFileSync("cargo", [
    "test", "--offline", "--locked", "--release", "-p", "pdfx-pdf-worker",
    "--test", "index", "--no-run", "--message-format=json"
  ], { encoding: "utf8" });
  return cargo.trim().split("\n").map(line => JSON.parse(line))
    .find(item => item.target?.name === "index" && item.executable).executable;
}

function webview(output) {
  const events = output.split("\n").filter(line => line.startsWith("Index viewport "))
    .map(line => JSON.parse(line.slice("Index viewport ".length)));
  assert.ok(output.includes("paper.pdf passed") && events.some(e => e.last === 14));
  const epochs = [...new Set(events.map(e => e.epoch))];
  assert.equal(epochs.length, 2);
  const timings = epochs.map((epoch, i) => {
    const { status } = events.find(e => e.epoch === epoch && e.first === 0 && e.status.pages === 15);
    assert.equal(status.cached, i === 1);
    assert.ok(status.ready && !status.error);
    return { status };
  });
  return { timings, events };
}

const exe = wk || indexBinary();
for (const mode of wk ? ["wk"] : ["cold-process", "prepared"]) {
  const env = { ...process.env };
  delete env.PDFX_PREPARE;
  if (mode === "prepared") env.PDFX_PREPARE = "1";
  if (wk) env.PDFX_SMOKE_FIXTURE = "index";
  const samples = [];
  for (let run = 1; run <= 20; run++) {
    try {
      const output = execFileSync(exe, wk ? [] : ["--ignored", "--exact", "sample", "--nocapture"],
        { env, encoding: "utf8", timeout: 45000 });
      const record = wk ? webview(output) : JSON.parse(output.match(/sample (\{.*\})/)[1]);
      console.log(JSON.stringify({ mode, run, ...record }));
      samples.push(record.timings);
    } catch (error) {
      console.log(JSON.stringify({ mode, run, error: String(error), stdout: error.stdout }));
      process.exitCode = 1;
    }
  }
  for (const [label, limit, read] of [
    ["tier0", 30000, ([first]) => first.status.tier0Us],
    ["tier1", 200000, ([first]) => first.status.tier1Us],
    ["open-through-commit", 200000, ([first]) => first.status.tier0Us + first.status.tier1Us],
    ["reopen", 10000, ([, second]) => second.status.tier0Us],
    ["cache-after-open", 10000, ([, second]) => second.status.tier0Us - second.status.openUs],
  ]) {
    const us = samples.map(read).sort((a,b) => a-b);
    assert.ok(us.every(n => Number.isFinite(n) && n > 0));
    const p = q => us[Math.ceil(q * us.length) - 1];
    const misses = us.filter(t => t >= limit).length;
    console.log(JSON.stringify({ mode, label, unit: "us", n: us.length, p50: p(.5), p95: p(.95),
      max: p(1), limit, misses }));
    // Open with the engine already launched is the product path. Also report
    // the full startup diagnostic, with exactly the same cutoffs.
    if (mode !== "cold-process" && misses) process.exitCode = 1;
  }
}
