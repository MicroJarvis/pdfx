import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { build } from "vite";
import { expect, it } from "vitest";
import { chrome, dumpDom } from "./browser.mjs";

it.runIf(chrome)("renders the 24px brand mark beside the unchanged PDFX title", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pdfx-brand-mark-"));
  try {
    await build({
      configFile: false, logLevel: "error", publicDir: resolve("public"), define: { "process.env.NODE_ENV": "\"development\"" },
      build: { outDir: dir, cssCodeSplit: false, lib: { entry: resolve("tests/brand-mark-browser.jsx"), formats: ["iife"], name: "BrandFixture", fileName: () => "app.js" }, rollupOptions: { output: { assetFileNames: "style.css" } } },
    });
    await readFile(join(dir, "pdfx-brand-mark.png"));
    await readFile(join(dir, "style.css"));
    await writeFile(join(dir, "index.html"), '<!doctype html><meta charset="utf-8"><link rel="stylesheet" href="style.css"><div id="root"></div><script src="app.js"></script>');
    const { stdout } = await dumpDom(["--user-data-dir=" + join(dir, "profile"), "--window-size=1024,800", "--dump-dom", "--virtual-time-budget=1000", pathToFileURL(join(dir, "index.html")).href]);
    expect(stdout).toContain('data-result="pass"');
  } finally {
    await rm(dir, { recursive: true, force: true, maxRetries: 3 });
  }
});
