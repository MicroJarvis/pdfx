// Run from the repository root with the reader-smoke executable path.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";

const executable = process.argv[2];
assert.ok(executable, "provide the reader-smoke executable");
const hash = name => createHash("sha256")
  .update(readFileSync(new URL(name + ".pdf", import.meta.url))).digest("hex");

execFileSync("swift", ["tests/access/generate.swift", "--verify"], { stdio: "inherit" });
for (const generator of ["quartz", "reportlab"]) {
  const control = generator + "-plain";
  const plain = hash(control);
  for (const variant of ["empty-allow", "empty-deny", "user-allow", "user-deny"]) {
    const mode = generator + "-" + variant;
    const before = hash(mode);
    const output = execFileSync(executable, [], {
      env: { ...process.env, PDFX_SMOKE_FIXTURE: mode },
      encoding: "utf8", timeout: 125000,
    });
    process.stdout.write(output);
    const failures = output.split("\n").filter(line => line.startsWith("Rejected IPC "));
    assert.equal(failures.length, 1);
    const packet = JSON.parse(failures[0].slice("Rejected IPC ".length));
    assert.equal(packet.envelope.seq, 1);
    assert.equal(packet.ok, false);
    assert.equal(packet.data, null);
    assert.deepEqual(packet.terminal, { state: "failed", partial: false, code: "PDF_LOCKED" });
    assert.deepEqual(packet.error, { code: "PDF_LOCKED", phase: "open_document", retryable: false });
    assert.ok(output.includes(mode + " PDF_LOCKED, mounted canvases 0"));
    assert.ok(output.includes(mode + " reopened " + control + ".pdf visible RGBA"));
    assert.ok(output.includes("sha256:" + plain));
    assert.ok(output.includes(control + ".pdf passed"));
    assert.equal(hash(mode), before);
    assert.equal(hash(control), plain);
    console.log(mode, "unchanged", before, control, plain);
  }
}
