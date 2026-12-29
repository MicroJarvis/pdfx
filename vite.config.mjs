import { mkdirSync, writeFileSync } from "node:fs";
import { relative } from "node:path";

// Capture included output modules, outside the assets embedded by Tauri.
export default {
  plugins: [{
    name: "pdfx-license-inventory",
    apply: "build",
    generateBundle(_, bundle) {
      const modules = {};
      for (const chunk of Object.values(bundle)) {
        if (chunk.type !== "chunk") continue;
        for (const [file, info] of Object.entries(chunk.modules)) {
          const id = relative(process.cwd(), file);
          if (id.startsWith("node_modules/")) modules[id] = info.renderedLength;
          else if (!file.startsWith(process.cwd())) modules[file] = info.renderedLength;
        }
      }
      mkdirSync("target", { recursive: true });
      writeFileSync("target/vite-modules.json", JSON.stringify(modules, null, 2));
    },
  }],
};
