import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { build } from "vite";
import { expect, it } from "vitest";
import { chrome, dumpDom } from "./browser.mjs";

it.runIf(chrome)("runs the annotations sidebar and exact highlight regression in offline headless Chrome", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pdfx-annotations-"));
  try {
    await build({ define: { "process.env.NODE_ENV": '"development"' }, configFile: false, logLevel: "error", build: { outDir: dir, cssCodeSplit: false,
      lib: { entry: resolve("tests/annotations-browser.jsx"), formats: ["iife"], name: "AnnotationFixture", fileName: () => "app.js" },
      rollupOptions: { output: { assetFileNames: "style.css" } } } });
    const page = join(dir, "index.html");
    await writeFile(page, '<!doctype html><meta charset="utf-8"><link rel="stylesheet" href="style.css"><div id="root"></div><script src="app.js"></script>');
    const { stdout } = await dumpDom([
      "--user-data-dir=" + join(dir, "profile"), "--window-size=901,800", "--dump-dom", "--virtual-time-budget=10000", pathToFileURL(page).href]);
    expect(stdout.match(/data-result="([^"]+)"/)?.[1], stdout.slice(0, 500)).toEqual("pass");
  } finally {
    await rm(dir, { recursive: true, force: true, maxRetries: 3 });
  }
}, 25_000);
