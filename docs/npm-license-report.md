# PDFX npm 许可证清单

package-lock.json 全平台 211 个第三方路径。dist 为 Vite 生产块中非空模块所属的 87 个包。
helper 为 Vite 的 modulepreload 和 Rolldown 的 runtime 两段生成代码，仅这些辅助代码随包。
dev/platform 为其余 82 个开发、测试和可选平台条目，含 lightningcss 及其 11 个平台包
（MPL-2.0）、TypeScript 与 Vitest。unbundled 为其余 40 个非 dev 路径，含类型和被裁剪的模块。
KaTeX 的 CSS 与字体另核对，字体适用 OFL-1.1。@tauri-apps/api 自带 tslib 许可见根声明。
本快照没有 GPL 或 AGPL 项。运行 npm run build 后执行 python3 scripts/license_audit.py 校验。

| 锁文件路径 | 版本 | SPDX | 范围 |
|---|---|---|---|
| node_modules/@jridgewell/sourcemap-codec | 1.6.0 | MIT | dev/platform |
| node_modules/@oxc-project/types | 0.164.0 | MIT | dev/platform |
| node_modules/@rolldown/binding-android-arm-eabi | 1.6.0 | MIT | dev/platform |
| node_modules/@rolldown/binding-android-arm64 | 1.6.0 | MIT | dev/platform |
| node_modules/@rolldown/binding-darwin-arm64 | 1.6.0 | MIT | dev/platform |
| node_modules/@rolldown/binding-darwin-x64 | 1.6.0 | MIT | dev/platform |
| node_modules/@rolldown/binding-freebsd-x64 | 1.6.0 | MIT | dev/platform |
| node_modules/@rolldown/binding-linux-arm-gnueabihf | 1.6.0 | MIT | dev/platform |
| node_modules/@rolldown/binding-linux-arm64-gnu | 1.6.0 | MIT | dev/platform |
| node_modules/@rolldown/binding-linux-arm64-musl | 1.6.0 | MIT | dev/platform |
| node_modules/@rolldown/binding-linux-ppc64-gnu | 1.6.0 | MIT | dev/platform |
| node_modules/@rolldown/binding-linux-s390x-gnu | 1.6.0 | MIT | dev/platform |
| node_modules/@rolldown/binding-linux-x64-gnu | 1.6.0 | MIT | dev/platform |
| node_modules/@rolldown/binding-linux-x64-musl | 1.6.0 | MIT | dev/platform |
| node_modules/@rolldown/binding-openharmony-arm64 | 1.6.0 | MIT | dev/platform |
| node_modules/@rolldown/binding-wasm32-wasi | 1.6.0 | MIT | dev/platform |
| node_modules/@rolldown/binding-win32-arm64-msvc | 1.6.0 | MIT | dev/platform |
| node_modules/@rolldown/binding-win32-x64-msvc | 1.6.0 | MIT | dev/platform |
| node_modules/@rolldown/pluginutils | 1.1.2 | MIT | dev/platform |
| node_modules/@standard-schema/spec | 1.1.0 | MIT | dev/platform |
| node_modules/@tauri-apps/api | 2.13.0 | Apache-2.0 OR MIT | dist |
| node_modules/@tauri-apps/cli | 2.13.1 | Apache-2.0 OR MIT | dev/platform |
| node_modules/@tauri-apps/cli-darwin-arm64 | 2.13.1 | Apache-2.0 OR MIT | dev/platform |
| node_modules/@tauri-apps/cli-darwin-x64 | 2.13.1 | Apache-2.0 OR MIT | dev/platform |
| node_modules/@tauri-apps/cli-linux-arm-gnueabihf | 2.13.1 | Apache-2.0 OR MIT | dev/platform |
| node_modules/@tauri-apps/cli-linux-arm64-gnu | 2.13.1 | Apache-2.0 OR MIT | dev/platform |
| node_modules/@tauri-apps/cli-linux-arm64-musl | 2.13.1 | Apache-2.0 OR MIT | dev/platform |
| node_modules/@tauri-apps/cli-linux-riscv64-gnu | 2.13.1 | Apache-2.0 OR MIT | dev/platform |
| node_modules/@tauri-apps/cli-linux-x64-gnu | 2.13.1 | Apache-2.0 OR MIT | dev/platform |
| node_modules/@tauri-apps/cli-linux-x64-musl | 2.13.1 | Apache-2.0 OR MIT | dev/platform |
| node_modules/@tauri-apps/cli-win32-arm64-msvc | 2.13.1 | Apache-2.0 OR MIT | dev/platform |
| node_modules/@tauri-apps/cli-win32-ia32-msvc | 2.13.1 | Apache-2.0 OR MIT | dev/platform |
| node_modules/@tauri-apps/cli-win32-x64-msvc | 2.13.1 | Apache-2.0 OR MIT | dev/platform |
| node_modules/@types/chai | 5.2.3 | MIT | dev/platform |
| node_modules/@types/debug | 4.1.13 | MIT | unbundled |
| node_modules/@types/deep-eql | 4.0.2 | MIT | dev/platform |
| node_modules/@types/estree | 1.0.11 | MIT | unbundled |
| node_modules/@types/estree-jsx | 1.0.5 | MIT | unbundled |
| node_modules/@types/hast | 3.0.5 | MIT | unbundled |
| node_modules/@types/katex | 0.16.8 | MIT | unbundled |
| node_modules/@types/mdast | 4.0.4 | MIT | unbundled |
| node_modules/@types/ms | 2.1.0 | MIT | unbundled |
| node_modules/@types/react | 19.3.4 | MIT | unbundled |
| node_modules/@types/react-dom | 19.3.0 | MIT | dev/platform |
| node_modules/@types/unist | 3.0.3 | MIT | unbundled |
| node_modules/@ungap/structured-clone | 1.4.1 | ISC | dist |
| node_modules/@vitest/expect | 4.1.12 | MIT | dev/platform |
| node_modules/@vitest/mocker | 4.1.12 | MIT | dev/platform |
| node_modules/@vitest/pretty-format | 4.1.12 | MIT | dev/platform |
| node_modules/@vitest/runner | 4.1.12 | MIT | dev/platform |
| node_modules/@vitest/snapshot | 4.1.12 | MIT | dev/platform |
| node_modules/@vitest/spy | 4.1.12 | MIT | dev/platform |
| node_modules/@vitest/utils | 4.1.12 | MIT | dev/platform |
| node_modules/assertion-error | 2.0.1 | MIT | dev/platform |
| node_modules/bail | 2.0.2 | MIT | dist |
| node_modules/ccount | 2.0.1 | MIT | dist |
| node_modules/chai | 6.3.0 | MIT | dev/platform |
| node_modules/character-entities | 2.0.2 | MIT | unbundled |
| node_modules/character-entities-html4 | 2.1.0 | MIT | unbundled |
| node_modules/character-entities-legacy | 3.0.0 | MIT | unbundled |
| node_modules/character-reference-invalid | 2.0.1 | MIT | unbundled |
| node_modules/comma-separated-tokens | 2.0.3 | MIT | dist |
| node_modules/commander | 15.1.0 | MIT | unbundled |
| node_modules/convert-source-map | 2.0.0 | MIT | dev/platform |
| node_modules/csstype | 3.2.4 | MIT | unbundled |
| node_modules/debug | 4.4.3 | MIT | unbundled |
| node_modules/decode-named-character-reference | 1.3.0 | MIT | dist |
| node_modules/dequal | 2.0.3 | MIT | unbundled |
| node_modules/detect-libc | 2.1.2 | Apache-2.0 | dev/platform |
| node_modules/devlop | 1.1.0 | MIT | dist |
| node_modules/entities | 9.0.0 | BSD-2-Clause | unbundled |
| node_modules/es-module-lexer | 2.3.2 | MIT | dev/platform |
| node_modules/escape-string-regexp | 5.0.0 | MIT | dist |
| node_modules/estree-util-is-identifier-name | 3.0.0 | MIT | dist |
| node_modules/estree-walker | 3.0.3 | MIT | dev/platform |
| node_modules/expect-type | 1.4.0 | Apache-2.0 | dev/platform |
| node_modules/extend | 3.0.2 | MIT | dist |
| node_modules/fdir | 6.5.0 | MIT | dev/platform |
| node_modules/fsevents | 2.3.3 | MIT | dev/platform |
| node_modules/hast-util-from-dom | 5.0.1 | ISC | dist |
| node_modules/hast-util-from-html | 2.1.0 | MIT | unbundled |
| node_modules/hast-util-from-html-isomorphic | 2.0.0 | MIT | dist |
| node_modules/hast-util-from-parse5 | 8.0.4 | MIT | unbundled |
| node_modules/hast-util-parse-selector | 4.0.0 | MIT | dist |
| node_modules/hast-util-sanitize | 5.0.2 | MIT | dist |
| node_modules/hast-util-to-jsx-runtime | 2.3.7 | MIT | dist |
| node_modules/hast-util-to-text | 4.0.5 | MIT | dist |
| node_modules/hast-util-whitespace | 3.0.0 | MIT | dist |
| node_modules/hastscript | 9.0.3 | MIT | dist |
| node_modules/html-url-attributes | 3.0.1 | MIT | dist |
| node_modules/inline-style-parser | 0.2.11 | MIT | dist |
| node_modules/is-alphabetical | 2.0.1 | MIT | unbundled |
| node_modules/is-alphanumerical | 2.0.1 | MIT | unbundled |
| node_modules/is-decimal | 2.0.1 | MIT | unbundled |
| node_modules/is-hexadecimal | 2.0.1 | MIT | unbundled |
| node_modules/is-plain-obj | 4.1.0 | MIT | dist |
| node_modules/katex | 0.19.4 | MIT | dist |
| node_modules/lightningcss | 1.33.0 | MPL-2.0 | dev/platform |
| node_modules/lightningcss-android-arm64 | 1.33.0 | MPL-2.0 | dev/platform |
| node_modules/lightningcss-darwin-arm64 | 1.33.0 | MPL-2.0 | dev/platform |
| node_modules/lightningcss-darwin-x64 | 1.33.0 | MPL-2.0 | dev/platform |
| node_modules/lightningcss-freebsd-x64 | 1.33.0 | MPL-2.0 | dev/platform |
| node_modules/lightningcss-linux-arm-gnueabihf | 1.33.0 | MPL-2.0 | dev/platform |
| node_modules/lightningcss-linux-arm64-gnu | 1.33.0 | MPL-2.0 | dev/platform |
| node_modules/lightningcss-linux-arm64-musl | 1.33.0 | MPL-2.0 | dev/platform |
| node_modules/lightningcss-linux-x64-gnu | 1.33.0 | MPL-2.0 | dev/platform |
| node_modules/lightningcss-linux-x64-musl | 1.33.0 | MPL-2.0 | dev/platform |
| node_modules/lightningcss-win32-arm64-msvc | 1.33.0 | MPL-2.0 | dev/platform |
| node_modules/lightningcss-win32-x64-msvc | 1.33.0 | MPL-2.0 | dev/platform |
| node_modules/longest-streak | 3.1.0 | MIT | dist |
| node_modules/magic-string | 0.30.21 | MIT | dev/platform |
| node_modules/markdown-table | 3.1.0 | MIT | dist |
| node_modules/mdast-util-find-and-replace | 3.0.5 | MIT | dist |
| node_modules/mdast-util-from-markdown | 2.1.0 | MIT | dist |
| node_modules/mdast-util-gfm | 3.1.0 | MIT | dist |
| node_modules/mdast-util-gfm-autolink-literal | 2.1.2 | MIT | dist |
| node_modules/mdast-util-gfm-footnote | 2.1.0 | MIT | dist |
| node_modules/mdast-util-gfm-strikethrough | 2.0.1 | MIT | dist |
| node_modules/mdast-util-gfm-table | 2.0.1 | MIT | dist |
| node_modules/mdast-util-gfm-task-list-item | 2.0.1 | MIT | dist |
| node_modules/mdast-util-math | 3.0.0 | MIT | dist |
| node_modules/mdast-util-mdx-expression | 2.0.1 | MIT | unbundled |
| node_modules/mdast-util-mdx-jsx | 3.2.2 | MIT | unbundled |
| node_modules/mdast-util-mdxjs-esm | 2.0.1 | MIT | unbundled |
| node_modules/mdast-util-phrasing | 4.1.0 | MIT | dist |
| node_modules/mdast-util-to-hast | 13.2.2 | MIT | dist |
| node_modules/mdast-util-to-markdown | 2.2.6 | MIT | dist |
| node_modules/mdast-util-to-string | 4.0.0 | MIT | dist |
| node_modules/micromark | 4.0.3 | MIT | dist |
| node_modules/micromark-core-commonmark | 2.0.4 | MIT | dist |
| node_modules/micromark-extension-gfm | 3.0.0 | MIT | dist |
| node_modules/micromark-extension-gfm-autolink-literal | 2.1.0 | MIT | dist |
| node_modules/micromark-extension-gfm-footnote | 2.1.0 | MIT | dist |
| node_modules/micromark-extension-gfm-strikethrough | 2.1.0 | MIT | dist |
| node_modules/micromark-extension-gfm-table | 2.1.2 | MIT | dist |
| node_modules/micromark-extension-gfm-tagfilter | 2.0.0 | MIT | unbundled |
| node_modules/micromark-extension-gfm-task-list-item | 2.1.0 | MIT | dist |
| node_modules/micromark-extension-math | 3.1.0 | MIT | dist |
| node_modules/micromark-factory-destination | 2.0.1 | MIT | dist |
| node_modules/micromark-factory-label | 2.0.1 | MIT | dist |
| node_modules/micromark-factory-space | 2.1.0 | MIT | dist |
| node_modules/micromark-factory-title | 2.0.1 | MIT | dist |
| node_modules/micromark-factory-whitespace | 2.0.1 | MIT | dist |
| node_modules/micromark-util-character | 2.1.1 | MIT | dist |
| node_modules/micromark-util-chunked | 2.0.1 | MIT | dist |
| node_modules/micromark-util-classify-character | 2.0.1 | MIT | dist |
| node_modules/micromark-util-combine-extensions | 2.0.1 | MIT | dist |
| node_modules/micromark-util-decode-numeric-character-reference | 2.0.2 | MIT | dist |
| node_modules/micromark-util-decode-string | 2.0.1 | MIT | dist |
| node_modules/micromark-util-edit-map | 1.0.0 | MIT | dist |
| node_modules/micromark-util-encode | 2.0.1 | MIT | unbundled |
| node_modules/micromark-util-html-tag-name | 2.0.1 | MIT | dist |
| node_modules/micromark-util-normalize-identifier | 2.0.1 | MIT | dist |
| node_modules/micromark-util-resolve-all | 2.0.1 | MIT | dist |
| node_modules/micromark-util-sanitize-uri | 2.0.1 | MIT | dist |
| node_modules/micromark-util-subtokenize | 2.1.0 | MIT | dist |
| node_modules/micromark-util-symbol | 2.0.1 | MIT | unbundled |
| node_modules/micromark-util-types | 2.0.3 | MIT | unbundled |
| node_modules/ms | 2.1.3 | MIT | unbundled |
| node_modules/nanoid | 3.3.20 | MIT | dev/platform |
| node_modules/napi-windows-process-start-time | 0.1.0 | MIT | dev/platform |
| node_modules/obug | 2.2.1 | MIT | dev/platform |
| node_modules/parse-entities | 4.0.2 | MIT | unbundled |
| node_modules/parse-entities/node_modules/@types/unist | 2.0.11 | MIT | unbundled |
| node_modules/parse5 | 8.1.1 | MIT | unbundled |
| node_modules/pathe | 2.0.3 | MIT | dev/platform |
| node_modules/picocolors | 1.1.1 | ISC | dev/platform |
| node_modules/picomatch | 4.0.7 | MIT | dev/platform |
| node_modules/postcss | 8.5.35 | MIT | dev/platform |
| node_modules/property-information | 7.2.0 | MIT | dist |
| node_modules/react | 19.3.1 | MIT | dist |
| node_modules/react-dom | 19.3.1 | MIT | dist |
| node_modules/react-markdown | 10.1.0 | MIT | dist |
| node_modules/rehype-katex | 7.0.1 | MIT | dist |
| node_modules/rehype-sanitize | 6.0.0 | MIT | dist |
| node_modules/remark-gfm | 4.0.1 | MIT | dist |
| node_modules/remark-math | 6.0.0 | MIT | dist |
| node_modules/remark-parse | 11.0.0 | MIT | dist |
| node_modules/remark-rehype | 11.1.2 | MIT | dist |
| node_modules/remark-stringify | 11.0.0 | MIT | unbundled |
| node_modules/rolldown | 1.6.0 | MIT | helper |
| node_modules/scheduler | 0.28.0 | MIT | dist |
| node_modules/siginfo | 2.0.0 | ISC | dev/platform |
| node_modules/source-map-js | 1.3.0 | BSD-3-Clause | dev/platform |
| node_modules/space-separated-tokens | 2.0.2 | MIT | dist |
| node_modules/stackback | 0.0.2 | MIT | dev/platform |
| node_modules/std-env | 4.3.0 | MIT | dev/platform |
| node_modules/stringify-entities | 4.0.5 | MIT | unbundled |
| node_modules/style-to-object | 2.0.4 | MIT | dist |
| node_modules/tinybench | 2.9.0 | MIT | dev/platform |
| node_modules/tinyexec | 1.6.0 | MIT | dev/platform |
| node_modules/tinyglobby | 0.2.17 | MIT | dev/platform |
| node_modules/tinyrainbow | 3.2.1 | MIT | dev/platform |
| node_modules/trim-lines | 3.0.1 | MIT | dist |
| node_modules/trough | 2.2.0 | MIT | dist |
| node_modules/typescript | 6.0.3 | Apache-2.0 | dev/platform |
| node_modules/unified | 11.0.5 | MIT | dist |
| node_modules/unist-util-is | 6.0.1 | MIT | dist |
| node_modules/unist-util-position | 5.0.0 | MIT | dist |
| node_modules/unist-util-remove-position | 5.0.0 | MIT | unbundled |
| node_modules/unist-util-stringify-position | 4.0.0 | MIT | dist |
| node_modules/unist-util-visit | 5.2.0 | MIT | dist |
| node_modules/unist-util-visit-parents | 6.1.0 | MIT | dist |
| node_modules/vfile | 6.0.3 | MIT | dist |
| node_modules/vfile-location | 5.0.4 | MIT | unbundled |
| node_modules/vfile-message | 4.0.4 | MIT | dist |
| node_modules/vite | 8.4.6 | MIT | helper |
| node_modules/vitest | 4.1.12 | MIT | dev/platform |
| node_modules/web-namespaces | 2.0.1 | MIT | dist |
| node_modules/why-is-node-running | 2.3.0 | MIT | dev/platform |
| node_modules/zwitch | 2.0.4 | MIT | unbundled |
