# PDFX npm license report

Generated from package-lock.json on 2026-12-28.

The lockfile lists 211 package paths excluding the project root, including 15 direct and 196 transitive entries across all platforms. Each row shows the license declared at that path. A `>` separates nested packages.

## Math dependencies

| Scope | Count | MIT | BSD-2-Clause | ISC | GPLv3 |
| --- | ---: | ---: | ---: | ---: | ---: |
| New lockfile paths relative to `68d5a3a2f3aa13e05aed888471e0da9a422a9d1d` | 19 | 17 | 1 | 1 | 0 |
| Distinct reachable package names including `remark-math`, `rehype-katex` and `katex` | 72 | 70 | 1 | 1 | 0 |

All 19 new paths belong to the math dependency graph. The other 53 reachable names already existed at the baseline. In both rows, `entities` uses BSD-2-Clause and `hast-util-from-dom` uses ISC. Every other math package uses MIT.

Run the following from the repository root to reproduce both counts and print each package and license. All dependency edges reachable from these roots resolve at the top level in this lockfile. The only nested entry, under `parse-entities`, lies outside the graph.

```sh
node <<'NODE'
const { execFileSync } = require("node:child_process")
const base = "68d5a3a2f3aa13e05aed888471e0da9a422a9d1d"
const before = JSON.parse(execFileSync("git", ["show", base + ":package-lock.json"])).packages
const current = require("./package-lock.json").packages
const added = Object.keys(current).filter(path => !(path in before))
const names = new Set(["remark-math", "rehype-katex", "katex"])
for (const name of names) {
  const pkg = current["node_modules/" + name]
  for (const dep of Object.keys(pkg.dependencies ?? {})) names.add(dep)
}
const reachable = Array.from(names, name => "node_modules/" + name)
for (const [scope, paths] of [["new paths", added], ["reachable names", reachable]]) {
  const counts = {}
  for (const path of paths.sort()) {
    const { version, license } = current[path]
    console.log(path, version, license)
    counts[license] = (counts[license] ?? 0) + 1
  }
  console.log(scope, paths.length, counts)
}
NODE
```

## Complete npm inventory

No lockfile entry declares a GPL-family license. The 12 existing MPL-2.0 entries for `lightningcss` and its platform packages belong to the Vite toolchain and lie outside the math dependency graph.

| Dependency path | Version | License | Kind |
| --- | --- | --- | --- |
| `@jridgewell/sourcemap-codec` | `1.6.0` | MIT | transitive |
| `@oxc-project/types` | `0.164.0` | MIT | transitive |
| `@rolldown/binding-android-arm-eabi` | `1.6.0` | MIT | transitive |
| `@rolldown/binding-android-arm64` | `1.6.0` | MIT | transitive |
| `@rolldown/binding-darwin-arm64` | `1.6.0` | MIT | transitive |
| `@rolldown/binding-darwin-x64` | `1.6.0` | MIT | transitive |
| `@rolldown/binding-freebsd-x64` | `1.6.0` | MIT | transitive |
| `@rolldown/binding-linux-arm-gnueabihf` | `1.6.0` | MIT | transitive |
| `@rolldown/binding-linux-arm64-gnu` | `1.6.0` | MIT | transitive |
| `@rolldown/binding-linux-arm64-musl` | `1.6.0` | MIT | transitive |
| `@rolldown/binding-linux-ppc64-gnu` | `1.6.0` | MIT | transitive |
| `@rolldown/binding-linux-s390x-gnu` | `1.6.0` | MIT | transitive |
| `@rolldown/binding-linux-x64-gnu` | `1.6.0` | MIT | transitive |
| `@rolldown/binding-linux-x64-musl` | `1.6.0` | MIT | transitive |
| `@rolldown/binding-openharmony-arm64` | `1.6.0` | MIT | transitive |
| `@rolldown/binding-wasm32-wasi` | `1.6.0` | MIT | transitive |
| `@rolldown/binding-win32-arm64-msvc` | `1.6.0` | MIT | transitive |
| `@rolldown/binding-win32-x64-msvc` | `1.6.0` | MIT | transitive |
| `@rolldown/pluginutils` | `1.1.2` | MIT | transitive |
| `@standard-schema/spec` | `1.1.0` | MIT | transitive |
| `@tauri-apps/api` | `2.13.0` | Apache-2.0 OR MIT | direct |
| `@tauri-apps/cli` | `2.13.1` | Apache-2.0 OR MIT | direct |
| `@tauri-apps/cli-darwin-arm64` | `2.13.1` | Apache-2.0 OR MIT | transitive |
| `@tauri-apps/cli-darwin-x64` | `2.13.1` | Apache-2.0 OR MIT | transitive |
| `@tauri-apps/cli-linux-arm-gnueabihf` | `2.13.1` | Apache-2.0 OR MIT | transitive |
| `@tauri-apps/cli-linux-arm64-gnu` | `2.13.1` | Apache-2.0 OR MIT | transitive |
| `@tauri-apps/cli-linux-arm64-musl` | `2.13.1` | Apache-2.0 OR MIT | transitive |
| `@tauri-apps/cli-linux-riscv64-gnu` | `2.13.1` | Apache-2.0 OR MIT | transitive |
| `@tauri-apps/cli-linux-x64-gnu` | `2.13.1` | Apache-2.0 OR MIT | transitive |
| `@tauri-apps/cli-linux-x64-musl` | `2.13.1` | Apache-2.0 OR MIT | transitive |
| `@tauri-apps/cli-win32-arm64-msvc` | `2.13.1` | Apache-2.0 OR MIT | transitive |
| `@tauri-apps/cli-win32-ia32-msvc` | `2.13.1` | Apache-2.0 OR MIT | transitive |
| `@tauri-apps/cli-win32-x64-msvc` | `2.13.1` | Apache-2.0 OR MIT | transitive |
| `@types/chai` | `5.2.3` | MIT | transitive |
| `@types/debug` | `4.1.13` | MIT | transitive |
| `@types/deep-eql` | `4.0.2` | MIT | transitive |
| `@types/estree` | `1.0.11` | MIT | transitive |
| `@types/estree-jsx` | `1.0.5` | MIT | transitive |
| `@types/hast` | `3.0.5` | MIT | transitive |
| `@types/katex` | `0.16.8` | MIT | transitive |
| `@types/mdast` | `4.0.4` | MIT | transitive |
| `@types/ms` | `2.1.0` | MIT | transitive |
| `@types/react` | `19.3.4` | MIT | direct |
| `@types/react-dom` | `19.3.0` | MIT | direct |
| `@types/unist` | `3.0.3` | MIT | transitive |
| `@ungap/structured-clone` | `1.4.1` | ISC | transitive |
| `@vitest/expect` | `4.1.12` | MIT | transitive |
| `@vitest/mocker` | `4.1.12` | MIT | transitive |
| `@vitest/pretty-format` | `4.1.12` | MIT | transitive |
| `@vitest/runner` | `4.1.12` | MIT | transitive |
| `@vitest/snapshot` | `4.1.12` | MIT | transitive |
| `@vitest/spy` | `4.1.12` | MIT | transitive |
| `@vitest/utils` | `4.1.12` | MIT | transitive |
| `assertion-error` | `2.0.1` | MIT | transitive |
| `bail` | `2.0.2` | MIT | transitive |
| `ccount` | `2.0.1` | MIT | transitive |
| `chai` | `6.3.0` | MIT | transitive |
| `character-entities` | `2.0.2` | MIT | transitive |
| `character-entities-html4` | `2.1.0` | MIT | transitive |
| `character-entities-legacy` | `3.0.0` | MIT | transitive |
| `character-reference-invalid` | `2.0.1` | MIT | transitive |
| `comma-separated-tokens` | `2.0.3` | MIT | transitive |
| `commander` | `15.1.0` | MIT | transitive |
| `convert-source-map` | `2.0.0` | MIT | transitive |
| `csstype` | `3.2.4` | MIT | transitive |
| `debug` | `4.4.3` | MIT | transitive |
| `decode-named-character-reference` | `1.3.0` | MIT | transitive |
| `dequal` | `2.0.3` | MIT | transitive |
| `detect-libc` | `2.1.2` | Apache-2.0 | transitive |
| `devlop` | `1.1.0` | MIT | transitive |
| `entities` | `9.0.0` | BSD-2-Clause | transitive |
| `es-module-lexer` | `2.3.2` | MIT | transitive |
| `escape-string-regexp` | `5.0.0` | MIT | transitive |
| `estree-util-is-identifier-name` | `3.0.0` | MIT | transitive |
| `estree-walker` | `3.0.3` | MIT | transitive |
| `expect-type` | `1.4.0` | Apache-2.0 | transitive |
| `extend` | `3.0.2` | MIT | transitive |
| `fdir` | `6.5.0` | MIT | transitive |
| `fsevents` | `2.3.3` | MIT | transitive |
| `hast-util-from-dom` | `5.0.1` | ISC | transitive |
| `hast-util-from-html` | `2.1.0` | MIT | transitive |
| `hast-util-from-html-isomorphic` | `2.0.0` | MIT | transitive |
| `hast-util-from-parse5` | `8.0.4` | MIT | transitive |
| `hast-util-parse-selector` | `4.0.0` | MIT | transitive |
| `hast-util-sanitize` | `5.0.2` | MIT | transitive |
| `hast-util-to-jsx-runtime` | `2.3.7` | MIT | transitive |
| `hast-util-to-text` | `4.0.5` | MIT | transitive |
| `hast-util-whitespace` | `3.0.0` | MIT | transitive |
| `hastscript` | `9.0.3` | MIT | transitive |
| `html-url-attributes` | `3.0.1` | MIT | transitive |
| `inline-style-parser` | `0.2.11` | MIT | transitive |
| `is-alphabetical` | `2.0.1` | MIT | transitive |
| `is-alphanumerical` | `2.0.1` | MIT | transitive |
| `is-decimal` | `2.0.1` | MIT | transitive |
| `is-hexadecimal` | `2.0.1` | MIT | transitive |
| `is-plain-obj` | `4.1.0` | MIT | transitive |
| `katex` | `0.19.4` | MIT | direct |
| `lightningcss` | `1.33.0` | MPL-2.0 | transitive |
| `lightningcss-android-arm64` | `1.33.0` | MPL-2.0 | transitive |
| `lightningcss-darwin-arm64` | `1.33.0` | MPL-2.0 | transitive |
| `lightningcss-darwin-x64` | `1.33.0` | MPL-2.0 | transitive |
| `lightningcss-freebsd-x64` | `1.33.0` | MPL-2.0 | transitive |
| `lightningcss-linux-arm-gnueabihf` | `1.33.0` | MPL-2.0 | transitive |
| `lightningcss-linux-arm64-gnu` | `1.33.0` | MPL-2.0 | transitive |
| `lightningcss-linux-arm64-musl` | `1.33.0` | MPL-2.0 | transitive |
| `lightningcss-linux-x64-gnu` | `1.33.0` | MPL-2.0 | transitive |
| `lightningcss-linux-x64-musl` | `1.33.0` | MPL-2.0 | transitive |
| `lightningcss-win32-arm64-msvc` | `1.33.0` | MPL-2.0 | transitive |
| `lightningcss-win32-x64-msvc` | `1.33.0` | MPL-2.0 | transitive |
| `longest-streak` | `3.1.0` | MIT | transitive |
| `magic-string` | `0.30.21` | MIT | transitive |
| `markdown-table` | `3.1.0` | MIT | transitive |
| `mdast-util-find-and-replace` | `3.0.5` | MIT | transitive |
| `mdast-util-from-markdown` | `2.1.0` | MIT | transitive |
| `mdast-util-gfm` | `3.1.0` | MIT | transitive |
| `mdast-util-gfm-autolink-literal` | `2.1.2` | MIT | transitive |
| `mdast-util-gfm-footnote` | `2.1.0` | MIT | transitive |
| `mdast-util-gfm-strikethrough` | `2.0.1` | MIT | transitive |
| `mdast-util-gfm-table` | `2.0.1` | MIT | transitive |
| `mdast-util-gfm-task-list-item` | `2.0.1` | MIT | transitive |
| `mdast-util-math` | `3.0.0` | MIT | transitive |
| `mdast-util-mdx-expression` | `2.0.1` | MIT | transitive |
| `mdast-util-mdx-jsx` | `3.2.2` | MIT | transitive |
| `mdast-util-mdxjs-esm` | `2.0.1` | MIT | transitive |
| `mdast-util-phrasing` | `4.1.0` | MIT | transitive |
| `mdast-util-to-hast` | `13.2.2` | MIT | transitive |
| `mdast-util-to-markdown` | `2.2.6` | MIT | transitive |
| `mdast-util-to-string` | `4.0.0` | MIT | transitive |
| `micromark` | `4.0.3` | MIT | transitive |
| `micromark-core-commonmark` | `2.0.4` | MIT | transitive |
| `micromark-extension-gfm` | `3.0.0` | MIT | transitive |
| `micromark-extension-gfm-autolink-literal` | `2.1.0` | MIT | transitive |
| `micromark-extension-gfm-footnote` | `2.1.0` | MIT | transitive |
| `micromark-extension-gfm-strikethrough` | `2.1.0` | MIT | transitive |
| `micromark-extension-gfm-table` | `2.1.2` | MIT | transitive |
| `micromark-extension-gfm-tagfilter` | `2.0.0` | MIT | transitive |
| `micromark-extension-gfm-task-list-item` | `2.1.0` | MIT | transitive |
| `micromark-extension-math` | `3.1.0` | MIT | transitive |
| `micromark-factory-destination` | `2.0.1` | MIT | transitive |
| `micromark-factory-label` | `2.0.1` | MIT | transitive |
| `micromark-factory-space` | `2.1.0` | MIT | transitive |
| `micromark-factory-title` | `2.0.1` | MIT | transitive |
| `micromark-factory-whitespace` | `2.0.1` | MIT | transitive |
| `micromark-util-character` | `2.1.1` | MIT | transitive |
| `micromark-util-chunked` | `2.0.1` | MIT | transitive |
| `micromark-util-classify-character` | `2.0.1` | MIT | transitive |
| `micromark-util-combine-extensions` | `2.0.1` | MIT | transitive |
| `micromark-util-decode-numeric-character-reference` | `2.0.2` | MIT | transitive |
| `micromark-util-decode-string` | `2.0.1` | MIT | transitive |
| `micromark-util-edit-map` | `1.0.0` | MIT | transitive |
| `micromark-util-encode` | `2.0.1` | MIT | transitive |
| `micromark-util-html-tag-name` | `2.0.1` | MIT | transitive |
| `micromark-util-normalize-identifier` | `2.0.1` | MIT | transitive |
| `micromark-util-resolve-all` | `2.0.1` | MIT | transitive |
| `micromark-util-sanitize-uri` | `2.0.1` | MIT | transitive |
| `micromark-util-subtokenize` | `2.1.0` | MIT | transitive |
| `micromark-util-symbol` | `2.0.1` | MIT | transitive |
| `micromark-util-types` | `2.0.3` | MIT | transitive |
| `ms` | `2.1.3` | MIT | transitive |
| `nanoid` | `3.3.20` | MIT | transitive |
| `napi-windows-process-start-time` | `0.1.0` | MIT | transitive |
| `obug` | `2.2.1` | MIT | transitive |
| `parse-entities` | `4.0.2` | MIT | transitive |
| `parse-entities > @types/unist` | `2.0.11` | MIT | transitive |
| `parse5` | `8.1.1` | MIT | transitive |
| `pathe` | `2.0.3` | MIT | transitive |
| `picocolors` | `1.1.1` | ISC | transitive |
| `picomatch` | `4.0.7` | MIT | transitive |
| `postcss` | `8.5.35` | MIT | transitive |
| `property-information` | `7.2.0` | MIT | transitive |
| `react` | `19.3.1` | MIT | direct |
| `react-dom` | `19.3.1` | MIT | direct |
| `react-markdown` | `10.1.0` | MIT | direct |
| `rehype-katex` | `7.0.1` | MIT | direct |
| `rehype-sanitize` | `6.0.0` | MIT | direct |
| `remark-gfm` | `4.0.1` | MIT | direct |
| `remark-math` | `6.0.0` | MIT | direct |
| `remark-parse` | `11.0.0` | MIT | transitive |
| `remark-rehype` | `11.1.2` | MIT | transitive |
| `remark-stringify` | `11.0.0` | MIT | transitive |
| `rolldown` | `1.6.0` | MIT | transitive |
| `scheduler` | `0.28.0` | MIT | transitive |
| `siginfo` | `2.0.0` | ISC | transitive |
| `source-map-js` | `1.3.0` | BSD-3-Clause | transitive |
| `space-separated-tokens` | `2.0.2` | MIT | transitive |
| `stackback` | `0.0.2` | MIT | transitive |
| `std-env` | `4.3.0` | MIT | transitive |
| `stringify-entities` | `4.0.5` | MIT | transitive |
| `style-to-object` | `2.0.4` | MIT | transitive |
| `tinybench` | `2.9.0` | MIT | transitive |
| `tinyexec` | `1.6.0` | MIT | transitive |
| `tinyglobby` | `0.2.17` | MIT | transitive |
| `tinyrainbow` | `3.2.1` | MIT | transitive |
| `trim-lines` | `3.0.1` | MIT | transitive |
| `trough` | `2.2.0` | MIT | transitive |
| `typescript` | `6.0.3` | Apache-2.0 | direct |
| `unified` | `11.0.5` | MIT | transitive |
| `unist-util-is` | `6.0.1` | MIT | transitive |
| `unist-util-position` | `5.0.0` | MIT | transitive |
| `unist-util-remove-position` | `5.0.0` | MIT | transitive |
| `unist-util-stringify-position` | `4.0.0` | MIT | transitive |
| `unist-util-visit` | `5.2.0` | MIT | transitive |
| `unist-util-visit-parents` | `6.1.0` | MIT | transitive |
| `vfile` | `6.0.3` | MIT | transitive |
| `vfile-location` | `5.0.4` | MIT | transitive |
| `vfile-message` | `4.0.4` | MIT | transitive |
| `vite` | `8.4.6` | MIT | direct |
| `vitest` | `4.1.12` | MIT | direct |
| `web-namespaces` | `2.0.1` | MIT | transitive |
| `why-is-node-running` | `2.3.0` | MIT | transitive |
| `zwitch` | `2.0.4` | MIT | transitive |
