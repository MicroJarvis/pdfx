import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { expect, it } from "vitest";

it("validates generated icon geometry and transparency", () => {
  const report = JSON.parse(execFileSync("python3", ["-B", "scripts/verify_brand_assets.py"], { encoding: "utf8" }));
  expect(report.assets).toEqual([
    expect.objectContaining({
      path: "src-tauri/icons/icon.png", size: [1024, 1024], mode: "RGBA",
      corners_alpha: [0, 0, 0, 0], center_alpha: 255, opaque_bbox: [100, 100, 923, 923],
      transparent_margin: [100, 100, 100, 100],
    }),
    expect.objectContaining({
      path: "public/pdfx-brand-mark.png", size: [128, 128], mode: "RGBA",
      corners_alpha: [0, 0, 0, 0], center_alpha: 255, opaque_bbox: [4, 4, 123, 123],
    }),
  ]);
});

it("keeps the brand mark, favicon, and image CSP self-contained", () => {
  const index = readFileSync("index.html", "utf8");
  const reader = readFileSync("src/reader/Reader.tsx", "utf8");
  const css = readFileSync("src/reader/reader.css", "utf8");
  const tauri = readFileSync("src-tauri/tauri.conf.json", "utf8");
  expect(index).toContain('<link rel="icon" type="image/png" href="/pdfx-brand-mark.png" />');
  expect(reader).toContain('<img className="brand-mark" src="/pdfx-brand-mark.png" alt="" aria-hidden="true" />');
  expect(css).toContain(".brand-mark { width: 24px; height: 24px; flex: 0 0 24px;");
  expect(css).toContain(".tab-bar > strong { color: #155949; font-size: 18px; letter-spacing: .08em; }");
  expect(tauri).toContain('img-src \'self\' blob:');
  expect(tauri).not.toMatch(/img-src[^;]*https?:/);
});
