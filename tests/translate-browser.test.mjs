import { execFile } from "node:child_process";
import { existsSync } from "node:fs";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { promisify } from "node:util";
import { build } from "vite";
import { expect, it } from "vitest";

const chrome = [process.env.CHROME_BIN, "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  "/usr/bin/google-chrome", "/usr/bin/chromium"].find(path => path && existsSync(path));

// Use real CSS geometry and hit testing. Small synthetic documents, isolated profiles, no web server.
it.runIf(chrome)("keeps tabs isolated, resizes the left dock and preserves translation, consent and backlinks", async () => {
  const dir = await mkdtemp(join(tmpdir(), "pdfx-translate-"));
  try {
    await build({
      define: { "process.env.NODE_ENV": '"development"' },
      configFile: false, logLevel: "error",
      build: {
        outDir: dir, cssCodeSplit: false,
        lib: { entry: resolve("tests/translate-browser.jsx"), formats: ["iife"], name: "Fixture", fileName: () => "app.js" },
        rollupOptions: { output: { assetFileNames: "style.css" } },
      },
    });
    const page = join(dir, "index.html");
    await writeFile(page, '<!doctype html><meta charset="utf-8"><link rel="stylesheet" href="style.css"><div id="root"></div><script src="app.js"></script>');
    for (const width of [901, 640, 900, 1360, 1024, 840]) {
      const { stdout } = await promisify(execFile)(chrome, [
        "--headless", "--no-first-run", "--disable-background-networking",
        "--user-data-dir=" + join(dir, String(width)), "--window-size=" + width + (width === 640 ? ",480" : ",800"),
        "--dump-dom", "--virtual-time-budget=14000", pathToFileURL(page).href,
      ], { timeout: 15000 });
      expect(stdout.match(/data-result="([^"]+)"/)?.[1], "width " + width + " " + stdout.slice(0, 400)).toEqual("pass");
    }
  } finally {
    await rm(dir, { recursive: true, force: true, maxRetries: 3 });
  }
}, 60000);
