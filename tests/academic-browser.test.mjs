import { execFile } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { promisify } from "node:util";
import { build } from "vite";
import { expect, it } from "vitest";

const chrome = [process.env.CHROME_BIN, "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "/usr/bin/google-chrome", "/usr/bin/chromium"]
  .find(path => path && existsSync(path));

it.runIf(chrome)("runs the academic sidebar and exact highlight regression in offline headless Chrome", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pdfx-academic-"));
  try {
    await build({ define: { "process.env.NODE_ENV": '"development"' }, configFile: false, logLevel: "error", build: { outDir: dir, cssCodeSplit: false,
      lib: { entry: resolve("tests/academic-browser.jsx"), formats: ["iife"], name: "AcademicFixture", fileName: () => "app.js" },
      rollupOptions: { output: { assetFileNames: "style.css" } } } });
    const page = join(dir, "index.html");
    await writeFile(page, '<!doctype html><meta charset="utf-8"><link rel="stylesheet" href="style.css"><div id="root"></div><script src="app.js"></script>');
    const { stdout } = await promisify(execFile)(chrome, ["--headless", "--no-first-run", "--disable-background-networking",
      "--user-data-dir=" + join(dir, "profile"), "--window-size=1024,800", "--dump-dom", "--virtual-time-budget=4000", pathToFileURL(page).href], { timeout: 15000 });
    expect(stdout).toContain('data-result="pass"');
  } finally {
    await rm(dir, { recursive: true, force: true, maxRetries: 3 });
  }
});
