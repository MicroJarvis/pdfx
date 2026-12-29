// macOS 14+, offline. Build the reader-smoke binary first. No live profile,
// port 23119, Zotero executable, cloud service or user library required.
import { createServer } from "node:http";
import { once } from "node:events";
import { execFileSync, spawn } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import assert from "node:assert/strict";

const library = "Library/Caches/com.microjarvis.pdfx/pdfium-8179-mac-arm64/lib/libpdfium.dylib";
const stamp = file => ({
  sha256: createHash("sha256").update(readFileSync(file)).digest("hex"),
  mtimeNs: String(statSync(file, { bigint: true }).mtimeNs),
});
async function mock(handler) {
  const server = createServer(handler);
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  return server;
}
async function run(direction) {
  const root = realpathSync(mkdtempSync(join(tmpdir(), "pdfx-z7-")));
  const observer = join(root, "observe.dylib");
  execFileSync("clang", ["-dynamiclib", "tests/zotero-access.c", "-lsqlite3", "-o", observer]);
  for (const suffix of ["", "-wal", "-shm", "-journal"]) writeFileSync(join(root, "zotero.sqlite" + suffix), "test sentinel");
  const source = join(root, "local", "origin.pdf");
  const copy = join(root, "storage", "FILE0001", "Copy 1.pdf");
  const different = join(root, "storage", "FILE0002", "Other.pdf");
  const product = file => { mkdirSync(join(file, ".."), { recursive: true }); return file; };
  const bytes = Buffer.concat([readFileSync("tests/compact.pdf"), Buffer.from("\n% " + direction)]);
  writeFileSync(product(source), bytes);
  writeFileSync(product(copy), bytes);
  writeFileSync(product(different), Buffer.concat([bytes, Buffer.from("!")]));
  const files = [source, copy, different];
  const before = files.map(stamp);
  assert.equal(before[0].sha256, before[1].sha256);
  assert.notEqual(before[0].sha256, before[2].sha256);
  copyFileSync(join(homedir(), library), product(join(root, library)));
  const settings = join(root, "settings.json");
  writeFileSync(settings, JSON.stringify({ primary: { modelId: "offline", protocol: "open-ai-chat-completions" }, translation: {} }));
  mkdirSync(join(root, "cache"), { mode: 0o700 });
  const links = [
    "http://example.org/a/-/b",
    "https://gitlab.example.org/g/p/-/blob/main/paper.pdf",
    "https://example.org/papers/foo_/bar.pdf",
    "https://example.org/~/papers",
    "https://example.org/_/demo",
    "https://example.org/p%20a/%2F?q=a%2Fb&x=1#sec/2",
    "HTTPS://example.org/a.b/?q=/a/b&v=2#part-1",
    "https://example.org/a/./b/%25?p=q#f",
    "https://example.org/@alice/library/paper.pdf",
    "https://example.org/a;b/home/doc",
    "https://example.org/Foo_(bar)/home",
    "https://example.org/10.1000/a+b:c/data",
    "https://example.org/x,y/library/report",
    "https://example.org/a!b$c/home/doc",
    "https://example.org/v[2]/library/a",
    "https://example.org/ab@/home/Doc",
    "https://example.org/a;/library/doc",
    "https://example.org/?k=A;b@c:d+e,f=g!$&z=[q]/home/a",
    "HTTPS://example.org/#x@y;z:t+e,f=g!$&A(B)[C]/library/doc",
    "https://example.org/a%2Fb/%3A/-._~?x=1&k=Y#tag/home/doc",
    "https://example.org/O'Neil/library/paper.pdf",
    "https://example.org/a*b/home/doc",
    "https://example.org/a*b.c/library/doc",
    "https://example.org/O%27Neil/library/paper.pdf",
    "https://example.org/a%2Ab/home/doc",
    "https://example.org/a*b/data/doc",
  ];
  const profile = JSON.stringify([...randomBytes(16)]);
  const calls = [], model = [];
  let disabled = true;
  const api = await mock((req, res) => {
    const path = req.url.split("?")[0];
    calls.push(req.method + " " + req.url);

    assert.equal(req.method, "GET");
    assert.equal(req.headers["zotero-api-version"], "3");
    res.setHeader("Zotero-API-Version", "3");
    res.setHeader("Content-Type", "text/plain");
    if (disabled) { disabled = false; res.statusCode = 403; return res.end("disabled"); }
    if (path === "/api/") return res.end("Nothing to see here.");
    const name = path.replace(/^\/api\/users\/0\//, "");
    if (name === "items/FILE0001/file/view/url") return res.end(pathToFileURL(copy).href);
    if (name === "items/FILE0002/file/view/url") return res.end(pathToFileURL(different).href);
    const rows = {
      collections: [{ key: "COLL0001", data: { name: "Methods" } }, { key: "COLL0002", data: { name: "Other" } }],
      items: [{ key: "BOOK0001", data: { itemType: "journalArticle", title: "Zotero Fixture", date: "2025-01", publicationTitle: "Journal of Offline Studies",
        creators: [{ creatorType: "author", firstName: "Ada", lastName: "Doe" }, { creatorType: "author", name: "Other Name" }], DOI: "https://doi.org/10.1234/DEMO",
        url: "https://arxiv.org/abs/2412.12345v3", collections: ["COLL0001"], tags: [{ tag: "synthetic" }] } }],
      "items/BOOK0001/children": ["Copy 1.pdf", "Other.pdf"].map((filename, i) => ({
        key: "FILE000" + (i+1), data: { parentItem: "BOOK0001", itemType: "attachment", filename,
          contentType: "application/pdf", linkMode: "imported_file", path: "storage:" + filename },
      })),
    }[name];
    assert.ok(rows);
    res.setHeader("Content-Type", "application/json");
    res.setHeader("Total-Results", rows.length);
    res.setHeader("Last-Modified-Version", "71");
    res.end(JSON.stringify(rows));
  });
  const magpie = await mock((req, res) => {
    model.push(req.method + " " + req.url);

    res.setHeader("Content-Type", "application/json");
    if (req.url === "/api/hello") return res.end(JSON.stringify({ name: "magpie", version: "mock" }));
    if (req.url === "/v1/models") return res.end(JSON.stringify({ data: [{ id: "offline", native_endpoints: ["chat"] }] }));
    assert.equal(req.url, "/v1/chat/completions");
    let body = "";
    req.on("data", chunk => { body += chunk; });
    req.on("end", () => {
      const content = body.includes("SeparateQuestion") ? "SeparateReply" : "SharedReply [[cite:ctx_p1]]";
      res.setHeader("Content-Type", "text/event-stream");
      res.end('data: {"choices":[{"delta":{"reasoning_content":"Review"}}]}\n\ndata: ' +
        JSON.stringify({ choices: [{ delta: { content } }] }) + '\n\ndata: [DONE]\n\n');
    });
  });
  try {
    const outputs = [];
    for (const phase of ["create", "restart", "reopen"]) {
      if (phase === "restart") {
        // Legacy rows bypass today's edit validation. Exercise real IPC, including
        // both record serialization and a snippet from the pre-existing index.
        const values = [
          "Note `/usr/local/share/demo/secret.pdf`", "路径为/data/demo/secret.pdf",
          "路径→/data/demo/secret.pdf", "**/usr/local/share/demo/secret.pdf**",
          "https://example.org/docs→C:/demo/secret.pdf", "→D:\\demo\\secret.pdf",
          "https://example.org/a/-/b→/data/demo/secret.pdf",
          "https://example.org/a/-/b **/usr/local/share/demo/secret.pdf**",
          "https://example.org/a/-/b**/data/demo/secret.pdf**",
          "https://example.org/a/-/b中文/data/demo/secret.pdf",
          "https://example.org/a/-/b\"/data/demo/secret.pdf\"",
          "https://example.org/a/-/b'/data/demo/secret.pdf'",
          "https://example.org/a/-/b`/data/demo/secret.pdf`",
          "https://example.org/a/-/b→C:/demo/secret.pdf",
          "https://example.org/a/-/b**D:\\demo\\secret.pdf**",
          "https://example.org/@alice/library/paper.pdf→/data/demo/secret.pdf",
          "https://example.org/a;b/home/doc**/usr/demo/secret.pdf**",
          "https://example.org/Foo_(bar)/home中文/data/demo/secret.pdf",
          "https://example.org/a+b:c/data\"/data/demo/secret.pdf\"",
          "https://example.org/a!$b/library/a'/data/demo/secret.pdf'",
          "https://example.org/v[2]/library/a`/data/demo/secret.pdf`",
          "https://example.org/x,y/home/doc*C:/demo/secret.pdf",
          "https://example.org/a;b/home/doc→D:\\demo\\secret.pdf",
          "https://example.org/@alice/library/paper.pdf /data/demo/secret.pdf",
          "https://example.org/docs→/data/demo/secret.pdf",
          "https://example.org/a/b→C:/demo/secret.pdf",
          "https://example.org/a/-/b**/usr/local/share/demo/secret.pdf**",
          "http://example.org/a/-/b→/data/demo/secret.pdf",
          "https://gitlab.example.org/g/p/-/blob/main/paper.pdf**/usr/local/share/demo/secret.pdf**",
          "https://example.org/_/demo路径为/data/demo/secret.pdf",
          "https://example.org/~/papers`/usr/local/share/demo/secret.pdf`",
          "https://example.org/_/demo **/usr/local/share/demo/secret.pdf**",
          "https://example.org/a;b/home/doc*/data/demo/secret.pdf*",
          "https://example.org/Foo_(bar)/home\"/data/demo/secret.pdf\"",
          "https://example.org/Foo_(bar)/home'/data/demo/secret.pdf'",
          "https://example.org/a+b:c/data`/data/demo/secret.pdf`",
          "https://example.org/a;b/home/doc中文/data/demo/secret.pdf",
          "https://example.org/a;b/home/doc“/data/demo/secret.pdf”",
          "https://example.org/docs→/data/demo/secret.pdf**",
          "https://example.org/docs**/usr/local/share/demo/secret.pdf**",
          "https://example.org/docs*/data/demo/secret.pdf",
          "https://example.org/docs(/data/demo/secret.pdf)",
          "https://example.org/a;b/home/doc[/data/demo/secret.pdf]",
          "https://example.org/@alice/library/a→/data/demo/secret.pdf",
          "https://example.org/a'/data/secret.pdf",
          "https://example.org/a'C:/demo/secret.pdf",
          "https://example.org/a'D:\\demo\\secret.pdf",
          "https://example.org/a'\\\\host\\secret.pdf",
          "https://example.org/a'%2Fdata%2Fsecret.pdf",
          "https://example.org/a'%5Cdemo%5Csecret.pdf",
          "https://example.org/a*/data/secret.pdf",
          "https://example.org/a*C:/demo/secret.pdf",
          "https://example.org/a*D:\\demo\\secret.pdf",
          "https://example.org/a*\\\\host\\secret.pdf",
          "https://example.org/a*%2Fdata%2Fsecret.pdf",
          "https://example.org/a*%5Cdemo%5Csecret.pdf",
          "https://example.org/O'Neil/library/paper.pdf**/usr/demo/secret.pdf**",
          "https://example.org/a*b/home/doc→/data/demo/secret.pdf",
        ];
        const quote = value => "'" + value.replaceAll("'", "''") + "'";
        for (const [i, value] of [...values, ...links].entries()) {
          const web = i >= values.length;
          const name = web ? "link" + String(i - values.length).padStart(2, "0") : "legacy" + i;
          const query = web ? "linkproof" : i === 2 ? "quasar" : "redtest";
          const field = quote(web ? "Old" : value);
          const tags = quote(JSON.stringify(web ? [] : [value, "one,two", "IEEE/ACM"]));
          execFileSync("sqlite3", [join(root, "cache", "papers.sqlite")], { input: `
            INSERT INTO papers(doc_id,path,title,user_title,author,author_custom,venue,tags,body_text,
              page_index,page_count,first_opened,last_opened,offline,metadata_done)
            VALUES('sha256:${i.toString(16).padStart(64,"0")}','${name}.pdf','Old',${field},${field},1,${field},
              ${tags},${quote(query + " " + value)},0,1,1,1,1,1);` });
        }
      }
      const app = spawn(join(process.env.CARGO_TARGET_DIR || "target", "debug", "pdfx"), [], { env: {
        ...process.env, DYLD_INSERT_LIBRARIES: observer, HOME: root, CFFIXED_USER_HOME: root, PDFX_SETTINGS_PATH: settings,
        PDFX_SMOKE_PROFILE: profile, PDFX_SMOKE_FIXTURE: "zotero", PDFX_SMOKE_ROOT: root,
        PDFX_MOCK_PORT: api.address().port, PDFX_SMOKE_MODE: direction + "-" + phase,
        MAGPIE_ADDR: "127.0.0.1:" + magpie.address().port,
        HTTP_PROXY: "http://127.0.0.1:" + magpie.address().port, NO_PROXY: "",
      } });
      let report = "", added = false;
      let access = "";
      app.stderr.on("data", data => { access += data; });
      app.stdout.on("data", data => {
        report += data;
        process.stdout.write(data);
        if (report.includes("watch-ready") && !added) {
          added = true;
          const event = join(root, "local", "event.pdf");
          writeFileSync(event, Buffer.concat([bytes, Buffer.from("-watch")]));
          files.push(event);
          before.push(stamp(event));
        }
      });
      const [code] = await once(app, "close");
      const count = name => access.split("PDFX_ACCESS " + name).length - 1;
      const counts = { pdf: count("pdf"), catalog: count("catalog"), engine: count("engine"), forbidden: count("forbidden") };
      console.log(phase, counts);
      if (code) console.error(access.replace(/^PDFX_ACCESS .*$/gm, "").trim());
      assert.equal(code, 0, phase);
      assert.equal(counts.forbidden, 0);
      if (phase === "reopen") {
        // A fresh process reads the edited metadata without opening PDFs.
        assert.ok(counts.catalog && report.includes("web links persisted"));
        continue;
      }
      if (phase === "restart") {
        // Compare both independently written fields to the original URLs,
        // so neither snippet normalization nor IPC rewriting can pass.
        const rows = execFileSync("sqlite3", ["-json", join(root, "cache", "papers.sqlite"),
          "SELECT user_title, tags FROM papers WHERE path LIKE 'link%.pdf' ORDER BY path"], { encoding: "utf8" });
        assert.deepEqual(JSON.parse(rows), links.map(url => ({ user_title: url, tags: JSON.stringify([url]) })));
      }
      assert.ok(counts.pdf && counts.catalog && counts.engine, "missing file observation control");
      const snapshot = JSON.parse(report.match(/WebView smoke: result (.*)/)[1]);
      assert.equal(snapshot.docId, "sha256:" + before[0].sha256);
      const file = join(root, "annotations", before[0].sha256 + ".pdfx.json");
      const exported = JSON.parse(readFileSync(file, "utf8"));
      assert.equal(exported.doc_sha256, before[0].sha256);
      assert.deepEqual(exported.annotations.map(n => n.kind).sort(), ["answer", "highlight", "highlight", "region"]);
      const answer = exported.annotations.find(n => n.kind === "answer");
      assert.ok(answer.body.includes("SharedReply") && !answer.body.includes("ctx_p1"));
      const origin = exported.anchors.find(a => a.anchor_id === answer.anchors[0]);
      assert.equal(origin.citation.evidenceId, "ctx_p1");
      assert.equal(origin.rects[0].page, 1);
      outputs.push({ ...snapshot, exported });
    }
    assert.deepEqual(outputs[0], outputs[1]);
    assert.equal(calls.length, 15);
    const after = files.map(stamp);
    assert.deepEqual(before, after);
    assert.equal(model.filter(x => x.startsWith("POST ")).length, 2);
    console.log(JSON.stringify({ direction, before, after, calls, model }));
  } finally {
    api.close();
    magpie.close();
    rmSync(root, { recursive: true, force: true });
  }
}
for (const direction of ["local", "zotero"]) await run(direction);
