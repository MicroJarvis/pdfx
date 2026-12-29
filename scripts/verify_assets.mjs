// Verify the signed executable against the actual inputs of this rustc invocation.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { brotliDecompressSync } from "node:zlib";

const exe = readFileSync(process.argv[2]);
const { dist } = JSON.parse(readFileSync("docs/14-m3-s4-sbom.json"));
const deps = readFileSync("target/release/pdfx.d", "utf8").split("\n")[0];
const assets = deps.split(/(?<!\\) /).filter(file => file.includes("/tauri-codegen-assets/"));
const sha = bytes => createHash("sha256").update(bytes).digest("hex");
const pending = new Map(Object.entries(dist).map(([name, hash]) => [hash, name]));
assert.equal(assets.length, Object.keys(dist).length);
for (const dep of assets) {
  const bytes = readFileSync(dep.replaceAll("\\ ", " "));
  const offset = exe.indexOf(bytes);
  assert.ok(offset >= 0, "Missing asset in signed executable " + dep);
  const decoded = brotliDecompressSync(exe.subarray(offset, offset + bytes.length));
  // Tauri parses and serializes index.html before embedding it.
  const hash = dep.endsWith(".html") ? dist["dist/index.html"] : sha(decoded);
  const name = pending.get(hash);
  assert.ok(name, "Unrecognized asset " + dep);
  if (name === "dist/index.html") {
    for (const file of Object.keys(dist).filter(path => /\.(js|css)$/.test(path))) {
      assert.ok(decoded.includes(file.slice(4)), file);
    }
  }
  console.log(name, "offset", offset, "encoded bytes", bytes.length, "decoded SHA256", sha(decoded));
  pending.delete(hash);
}
assert.equal(pending.size, 0);
