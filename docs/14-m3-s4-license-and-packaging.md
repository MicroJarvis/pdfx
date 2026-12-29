# PDFX #24 · Apple Silicon 本机自签版与第三方许可终审

基线 `origin/main` 为 `0ebc1be30286fd284728be6a34afbeca2b4280bf`。本地分支 `MicroJarvis/m3-s4-license-audit-macos-packaging`。事项 425 的范围是本机自用，沿用项目版本 0.1.0。未添加 Cargo 或 npm 依赖，未改清单或锁文件。下文以这次构建的可观测证据为限，未发现该分发物引入必须按 GPLv3 或 AGPLv3 分发的代码。没有据此授权对外发布。

## 复跑

实测环境为 macOS 27.3 (26C62) arm64 图形会话、系统签名与磁盘工具、Xcode 命令行工具、Python 3.11.2、Rust/Cargo 1.100.1（含标准库版权文件）、Node 25.8.1、npm 11.19.1。在仓库根目录执行。离线前须备齐 Cargo 全平台锁定归档及源码、npm 本机缓存和 `scripts/install-pdfium.sh` 校验过的完整 8179 目录。已安装应用的运行环境无需这些缓存。

```sh
set -e
export CARGO_NET_OFFLINE=true npm_config_offline=true npm_config_audit=false
npm ci --no-fund
npm run build
python3 -B scripts/license_audit.py --self-test
out="$(mktemp -d "$HOME/PDFX-build.XXXXXX")/release"
python3 -Bu scripts/package_macos.py "$out"
python3 -Bu scripts/smoke_macos.py "$out/PDFX.dmg"
```

`package_macos.py` 也可在 npm ci 后独立运行。只接受仓外新目录。保留 `PDFX.app`、`PDFX.dmg`、`app.sha256`、两份链接 map 和 `vite-modules.json`。安装时把应用复制出只读卷。DMG 摘要是文件 SHA-256，应用体积是所有普通文件字节数之和，摘要是对按相对路径排序的 `SHA256␠␠相对路径LF` 清单再做 SHA-256。镜像卷标识和构建路径等可能改变字节，复跑承诺相同检查流程。成品摘要、最终提交和各门禁耗时放在仓外交付记录，避免将提交自身摘要写回提交。

## 逐条处理 Issue #24

### 8083312472 · option-ext 与 Rust

[SBOM](14-m3-s4-sbom.json) 为项目自定义 JSON。`rust` 覆盖 Cargo.lock 的 409 个注册表包。另有 7 个本仓包，由工作区管理，不把其缺少第三方许可字段混作外部授权。审计用 locked/offline metadata 核对实际清单、归档 SHA-256、解包的 Rust 源文件与许可文件，旧式 `/` 归一为 OR。两个 release 入口独立执行 `cargo tree -e normal,no-proc-macro`，宿主开启 `custom-protocol`，包含本仓包分别为 175 和 64。第三方普通依赖并集 168，另外 241 是工具、测试、其他目标或未使用项。

打包重新用 `cargo rustc --release --locked --offline` 链接这两个入口并要求 Apple ld 写 map。对 `# Symbols` 截至 `# Dead Stripped Symbols` 前的对象编号，查实际 rlib 及同构建的 .d 源路径，得到宿主 73、worker 18 个保有符号的注册表包，并集 78。SBOM 的 `normal` 和 `linked` 分别记录两种集合。对泛型实例化、常量、内联和裁剪，不能凭缺少独立符号就排除其贡献。声明覆盖整个普通图。另附工具链 `COPYRIGHT-library.html`。系统框架和系统 SQLite 动态链接，不随包复制。

- `option-ext 0.2.0` 在宿主 `tauri/wry → dirs 7.0.0 → dirs-sys 0.5.0` 普通图中。核查 dirs-sys 的 src/lib.rs 和 xdg_user_dirs.rs，仅 XDG 模块使用 OptionExt，该模块由 cfg 明确排除 macOS。worker 普通图没有此包。两个 map 没有其活动对象，签后 nm 与二进制检索也未发现相关符号或版本路径。判断本版无其可执行实现，但确实随包提供完整未修改的源码归档。
- [根声明](../THIRD_PARTY_NOTICES.md) 与 SBOM 保留上游作者 Simon Ochsenreither、贡献者、MPL-2.0 和[源码](https://static.crates.io/crates/option-ext/option-ext-0.2.0.crate)。上游未给出独立带年份版权行。`Resources/option-ext-0.2.0.crate` 可直接解包，SHA-256 为 `04744f49eae99ab78e0d5c0b603ab218f515ea8cfe5a456d7629ad883a3b6e7d`。按 [MPL 3.1–3.4](https://www.mozilla.org/en-US/MPL/2.0/) 保留声明，后续分发要继续提供受覆盖文件及其修改的对应源码和获取方式，独立的 PDFX 文件可沿用其自身许可。
- 其余 MPL 为 cssparser 0.38.0、cssparser-macros 0.7.1、dtoa-short 0.3.5、selectors 0.41.0，沿 dom_query / tauri-utils 的构建与宏路径，两个目标普通图和活动对象均无。特殊项包括 brotli 的 BSD-3-Clause AND MIT、dpi 的 Apache-2.0 AND MIT、Unicode-3.0 数据、libloading 的 ISC、dunce 的 CC0 选择及 Zlib 等。r-efi 两版有 LGPL 备选，可选 MIT，均不在分发图。crossbeam-channel 的 matching.go 和 Go 测试授权对应 examples/tests。objc2 家族依各自 .cargo_vcs_info.json 的提交核对根 LICENSE.md，保留上游关于 Apple SDK 的说明，未打包 SDK。无未标许可的第三方锁定条目。

### 8084084790 · PDFium、FTL 与 IJG

`pdfium-render 0.9.8` 选 Apache-2.0，关闭默认特性，启用 pdfium_8179、thread_safe。worker 有该库的活动对象。[bblanchon 发行物](https://github.com/bblanchon/pdfium-binaries/releases/tag/chromium%2F8179) 的 mac-arm64 tgz 与 API 摘要及安装脚本一致。独立解包与开发缓存逐文件比较一致。签名只对副本操作。

| SHA-256 对象 | 值 |
|---|---|
| 发行 tgz | `44b7c6f55dd33454d0909728bd0adf6c86a8e141b36f07a6b6f50e228e1dfb46` |
| 原 dylib，含 linker 签名 | `fa68216ccec6dbdd3b9f46d7a8c921ebfdf942dd542c8f816738b87fcd0018b8` |
| 本机 codesign 后 dylib | `86d2e58d323657951114751b3c994860fad20c7e2fe5121516834b62c37eac64` |
| 两者签名区前归一内容 | `4849856ad9a48941618f5c98f73c82aa36e5bdacbd29e1a26d5c04cfd221a263` |

打包读取 LC_CODE_SIGNATURE，验证签名延伸到文件尾，跳过签名 blob，仅归零签名长度及 __LINKEDIT 的 vmsize、filesize 再对比。主程序和 worker 也执行此检查。仅用 codesign 去签仍会留下 __LINKEDIT 长度差异。本机签后文件全摘要另受 worker 和复验脚本双重锁定。换签名工具若改变字节，必须先核新旧载荷再更新摘要。

核查 [8179 源码树](https://pdfium.googlesource.com/pdfium/+/66ed17ef8fa00526ba3e2633361b6cc312321dc9/) 的 DEPS、build_overrides/pdfium.gni、third_party、core/fxge 和 core/fxcodec 的 BUILD.gn，结合发行 VERSION、args.gn、成品 otool 与字节检查。SBOM 保留输入摘要、依赖修订、字体偏移与长度。静态内容证据分级如下。

- **直接比对**。逐个提取 core/fxge/fontdata/chromefontdata 中 16 份 Foxit 源数组，Fixed、Sans、Serif 各四种字形，另有 Dingbats、Symbol、SansMM、SerifMM。16/16 在最终签名文件逐字节匹配，装机再按偏移校验。保留 PDFium、Foxit 及 MM 内嵌 Adobe 署名。
- **源码配置及二进制佐证**。standalone、非 component，V8/XFA 关闭，默认 AGG 和 bundled FreeType。FreeType 头文件 2.15.0 与 FREETYPE_PROPERTIES 对应，采用 FTL，附 2026 credit。DCTDecode 与 GN 非 Rust JPEG 分支指向 libjpeg-turbo，保留 IJG、BSD 和 SIMD Zlib 声明，明确写入 “This software is based in part on the work of the Independent JPEG Group.”。JPX 和 OpenJPEG 2.5.4 诊断、JBIG2、Flate/zlib、LZW、ICC/lcms 和 Brotli 字典均有成品标记。另依 DEPS 补齐 Brotli 与 libc++/libc++abi 声明。
- **上游声明范围**。Resources/PDFium 中原样保留根 MIT、全部 18 个 license 文件和构建参数。根声明合并全文时将 FreeType 从 Latin-1 转成 UTF-8。除前述组件，还有 Abseil、AGG 2.3、Dragonbox 两种选择、fast_float、HarfBuzz、Highway、ICU、libpng、llvm-libc、simdutf 等。ICU 文本的 GPLv3 属 config.guess，另有 aclocal.m4 条款，含 Autoconf 例外。实际包中没有这些脚本。18 个文件不等于 18 个存活静态库，特别是 XFA 关闭时未把 libpng 记作实证。预编译 dylib 无完整原厂链接 map，未声称穷举所有被保留的对象。

#### R2 · 从 PDFium 成品反查声明

R1 以发行方的 18 份声明为起点，漏了静态链接的 libyuv。R2 按 `nm -ap` 的原始顺序枚举全部含 `/third_party/` 的 OSO 记录，包括 buildtools 下的 libc++ 和 libc++abi。每遇 SO 或 OSO 就清除上一个归属，忽略无名的长度记录，再用 `nm -m` 对每条具名 FUN 的地址和符号名逐对核验 `__TEXT,__text`。本版检出 14 个第三方组件、273 条对象记录和 4,275 条具名函数记录。脚本将对象目录归一为组件名，逐一要求 SBOM 中有对应组件、`staticLink` 实测计数和完整声明块。遇到清单外组件会在检查冻结摘要之前报出名称。该方法仅覆盖库中保留这类记录的目标，无法从缺失的 OSO 断言没有内联代码。

[8179 DEPS](https://pdfium.googlesource.com/pdfium/+/66ed17ef8fa00526ba3e2633361b6cc312321dc9/DEPS#203) 锁定 libyuv `1e2e3a35993609da1d89ac170b907719d555f4b3`。[fxge 构建规则](https://pdfium.googlesource.com/pdfium/+/66ed17ef8fa00526ba3e2633361b6cc312321dc9/core/fxge/BUILD.gn#211) 连接 PDFium 包装层与 libyuv。只计 third_party/libyuv 的 internal、NEON、SVE 三组对象，排除 `core/fxge/.../fx_libyuv_wrappers.o`，共 14 个对象、59 条具名函数。例见 [`_RGB24ToARGB`](https://chromium.googlesource.com/libyuv/libyuv/+/1e2e3a35993609da1d89ac170b907719d555f4b3/source/convert_argb.cc#3833) 位于 `0x249dc8`，[`_ARGBRotate`](https://chromium.googlesource.com/libyuv/libyuv/+/1e2e3a35993609da1d89ac170b907719d555f4b3/source/rotate_argb.cc#208) 位于 `0x24aea8`。

根声明收录 Copyright 2011 The LibYuv Project Authors、BSD-3-Clause 全文和 Google 的附加专利授权及终止条件。保留原厂 `Resources/PDFium/licenses` 的 18 份文件不动，新增原文位于 `Resources/PDFium/supplements/`。SBOM 的 `supplements` 保存原始字节对应的 UTF-8 文本、来源和摘要，`notices` 对应根声明去除行尾空白和末尾换行后的文本块。打包检查签前库，签名后及镜像装机后均重读实际库、随包 SBOM、声明和三个补充文件。

| 补充原文 | 上游原始 SHA-256 |
|---|---|
| [libyuv/LICENSE](https://chromium.googlesource.com/libyuv/libyuv/+/1e2e3a35993609da1d89ac170b907719d555f4b3/LICENSE) | `2b2cc1180c7e6988328ad2033b04b80117419db9c4c584918bbb3cfec7e9364f` |
| [libyuv/PATENTS](https://chromium.googlesource.com/libyuv/libyuv/+/1e2e3a35993609da1d89ac170b907719d555f4b3/PATENTS) | `4da84211f947c6f9f7dd8fbce513e1522e01833407ae732b8c9a2bbb75fed495` |
| [lcms/LICENSE](https://pdfium.googlesource.com/pdfium/+/66ed17ef8fa00526ba3e2633361b6cc312321dc9/third_party/lcms/src/LICENSE) | `6dbd60437f8ef91d8de1f08ad75882547fd4931bfcc3566a0735f28db1484d31` |

Little CMS 的原厂 lcms.txt 与头文件 `LCMS_VERSION 2190` 使用 2.19。[README.pdfium](https://pdfium.googlesource.com/pdfium/+/66ed17ef8fa00526ba3e2633361b6cc312321dc9/third_party/lcms/README.pdfium) 记录上游补丁版本 2.19.1、修订 `21c582a594fe5279f90c0b93437c398f93bf62b0` 和 PDFium 本地修改。该提交的 MIT LICENSE 与 PDFium 的 src/LICENSE 逐字节一致，已一并保留。

### 8084968632 · Hayro

Cargo.lock 仅有 `hayro-syntax 0.10.0`，无默认特性。两个普通图都包含它，worker 有活动对象。以发布 crate 内 .cargo_vcs_info.json 的 [3edadef 根 NOTICE.md](https://github.com/LaurenzV/hayro/blob/3edadef18b22fa36c9e836306beac99282fa1ff7/NOTICE.md) 为准，SHA-256 为 `38bd105a4a722da1d7138b78d88e6ca9de0aadd3c40fe386de7704f67a33d118`。顶层选 MIT，同时保留 Apache-2.0 来源和全文。核过 object/dict.rs 的 PDFBox 改编说明、filter/png 的 image-png 来源及 transform.rs 的 Kurbo 版权。上游 NOTICE 覆盖更多工作区模块，包括 pdf.js 的移植说明，完整保留且不推定全部链接。PDFX 未改动该 crate。根声明做行尾空白整理，SBOM 和 `Resources/Hayro-NOTICE.md` 保留上游原文，按原始摘要核对。

### 8150835194 · 本机安装与签名

Tauri v2 默认 bundler 保持关闭，避免产生缺 sidecar 的通用包。沿用 build.rs 的 tauri_build 及仅调试时的 reader-trace，生产宿主使用 custom-protocol 嵌入 dist。专用脚本从 tauri.conf.json 读取标识、名称、版本、图标及 13.0 最低版本声明（PDFium 的 Mach-O 下限，未实测 13）。用 sips / iconutil 生成 icns。Contents/MacOS 下放 pdfx、pdfx-pdf-worker，Contents/Frameworks 下放 libpdfium.dylib，Contents/Resources 下放根声明、SBOM、源码和许可。阅读及文献库预览共用相邻 worker 定位，包内禁止缓存回退。开发版沿用固定缓存及上游摘要。

按 dylib、worker、应用顺序执行 `codesign --force --sign - --timestamp=none`。实测 `codesign --verify --deep --strict --verbose=2` 与三个 Mach-O 单独严格验签通过，均 arm64、adhoc。otool -L 只见系统库及 dylib 自身 @rpath ID，无 LC_RPATH 或用户目录依赖。初试 hdiutil create 在此系统 HFS+ 与 APFS 上复制后均报 ENOENT，改用系统提示的 diskutil image create from 创建 UDZO，含 /Applications 快捷方式。另对镜像本地签名、严格验签及 hdiutil verify。无 Developer ID、无公证，不推断其他机器 Gatekeeper 行为。

开发复验样本来自 #23 生成器，四页合成学术论文 Depth from stereo baselines。使用 hdiutil attach 只读挂载，ditto 复制到全新 /private/tmp 目录，先 detach 再运行。逐文件清单、许可、权限签名及字体复核后，空环境只传专属 HOME、CFFIXED_USER_HOME、TMPDIR 和系统 PATH。直接启动复制版 CFBundleExecutable。`--check-installation` 仅接受特定临时目录下字节摘要固定的 01.pdf，使用内置固定脚本和隐私 WebView，不注册新 IPC。只替代选择器授权和用户操作，不测 Finder 双击与系统选择器。ps 父子关系与 lsof txt 映射同时确认安装版主程序、worker 和包内动态库。

预验实测宿主 PID 30547、worker 30552，主视图点击至观测到冷渲染页面约 140 ms，1024² 画布深色像素 39922，浅色像素 966581。正文检索 disparity，SQLite 核到作者 Mira Chen、题名和四页文本长度 837/109/71/47。点击已确认引文显示 Notes on vision，选择原文、高亮、写入批注、关页重开读回，磁盘伴生 JSON 修订 1。初版检测器误取“批注”面板标题，检查 JSON 确认已保存，修正为 article 内的文本再测通过。输入 SHA-256 `38399d15e081c4b91c5eae49ab8c9ce6759706f502b037141ab43876e608b858` 与纳秒 mtime 前后一致，退出无该安装 worker 残留，临时目录已删。该计时是一次冒烟观测。未请求在线翻译或网关。

### 8190751685 · 前端、审计和平台边界

[全量 npm 清单](npm-license-report.md) 按锁文件路径区分 211 项。Vite 8.4.6 的 generateBundle 记录输出块的 renderedLength，224 个非空 node_modules 模块分属 87 个包。另计 Vite modulepreload 和 Rolldown runtime 两个虚拟模块，分别保留其 MIT 条款。其余 40 个非 dev 路径没有非空模块，82 个工具或平台路径包括 lightningcss 1.33.0 及 11 个平台变体（MPL-2.0）、Vitest 和 TypeScript。从本次 rustc 的 .d 清单取出 62 个 Tauri 资源，在已签名主程序中定位压缩字节并用 Node 内建 Brotli 解压。61 个 JS、CSS、字体文件与 dist 摘要完全一致，index.html 经过 Tauri 重新序列化，核对其 JS 和 CSS 引用。KaTeX 0.19.4 的脚本采用 MIT，字体另按 TTF 名称表和源文件的 OFL-1.1，保留名称和全文，59 个字体直接输出，另一个由 CSS 内嵌。另收录 Tauri API 自带的 Microsoft tslib 署名。未发现 npm 的 GPL/AGPL 项。

离线脚本交叉核对图、版本、校验和、声明块、全量清单和冻结的 SBOM 摘要。`--self-test` 在临时副本分别注入 npm GPL、Cargo GPL、SBOM AGPL 或删除 FTL、IJG、Hayro、MPL 源码关键句，保留这七项对照，另分别删除 libyuv LICENSE 全文、PATENTS 全文和 SBOM 组件条目。十个子进程均按预期退出 1，父进程退出 0。新增对照各自检查具体缺失的声明或未列入的对象归属，单纯摘要漂移不会通过对照。依赖或工具链有变更时要复查相应源码、声明和实物，重新生成前端记录和链接 map，再更新清单和 REVIEWED。普通源码仓库的快照门禁无法抵御同时恶意篡改审核脚本及其基准。

在本机对三个 target 执行 `cargo tree --offline --locked --target TARGET -p pdfx -p pdfx-pdf-worker --features pdfx/custom-protocol -e normal`。三图均解析出 Tauri 2.13.1 与 pdfium-render 0.9.8。worker 通过 current_exe、PathBuf 和 EXE_SUFFIX 定位，库名由 pdfium-render / libloading 使用 DLL_PREFIX、DLL_SUFFIX 拼出。

| 目标 | 宿主依赖与布局 | 核验范围 |
|---|---|---|
| aarch64-apple-darwin | WebKit / CoreGraphics，MacOS/pdfx-pdf-worker 和 Frameworks/libpdfium.dylib | 真实构建、签名、安装、精读 |
| x86_64-pc-windows-msvc | webview2-com 0.39.1，邻接 pdfx-pdf-worker.exe、pdfium.dll | 离线解析与源代码检查 |
| x86_64-unknown-linux-gnu | webkit2gtk 3.1.0，邻接 pdfx-pdf-worker、libpdfium.so | 离线解析与源代码检查 |

Windows/Linux 未进行编译或打包。需在对应宿主或 CI 补齐 PDFium 平台包、许可与摘要锁、原生权限检测和安装器资源配置。非 macOS 当前缺少平台 pin，加载前即拒绝，access.rs 也保守拒绝。未宣称这些平台可运行。
