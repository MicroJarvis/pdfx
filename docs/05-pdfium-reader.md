# M1-S2 原版阅读器复验

## macOS arm64 准备

在仓库根目录运行。首次准备需联网获取 Cargo 和 npm 锁定依赖、PDFium 归档。已装好依赖的本机可直接执行离线复验。其他架构尚未提供动态库。

```sh
scripts/install-pdfium.sh
npm ci --no-fund
cargo fetch --locked --target aarch64-apple-darwin
npm run tauri -- dev
```

安装脚本仅在未传参数时联网，已有归档可运行 `scripts/install-pdfium.sh /absolute/path/pdfium-mac-arm64.tgz`。先验归档再解包，校验 dylib，保留完整许可证，已有安装不覆盖。缓存路径由登录用户共享，系统清理缓存后须重新安装。应用与测试运行时不下载资源。

| 项 | 锁定值 |
| --- | --- |
| 来源 | [bblanchon/pdfium-binaries Chromium 8179](https://github.com/bblanchon/pdfium-binaries/releases/tag/chromium/8179)，非 V8 的 [pdfium-mac-arm64.tgz](https://github.com/bblanchon/pdfium-binaries/releases/download/chromium/8179/pdfium-mac-arm64.tgz) |
| 归档 SHA-256 | `44b7c6f55dd33454d0909728bd0adf6c86a8e141b36f07a6b6f50e228e1dfb46`，与 GitHub release asset digest 比对 |
| VERSION / args.gn | 160.0.8179.0，mac arm64，standalone release，V8、XFA、partition_alloc 关闭 |
| 动态库 SHA-256 | `fa68216ccec6dbdd3b9f46d7a8c921ebfdf942dd542c8f816738b87fcd0018b8`，7,579,216 字节 |
| Rust 绑定 | [pdfium-render 0.9.8](https://docs.rs/crate/pdfium-render/0.9.8)，禁用默认特性，仅启用 pdfium_8179 和 thread_safe。该版本的 Pdfium::new 在 thread_safe 下调用 FPDF_InitLibrary。Cargo.lock 包摘要 `f47347da074ecde615df259c123f1c3251ba5f5b518fbf4b011e28174320efa0` |

Tauri 的 beforeDevCommand 和 beforeBuildCommand 分别先构建 debug、release worker。主程序只启动当前可执行文件同目录的 `pdfx-pdf-worker`。子进程每次启动读取并验证 `$HOME/Library/Caches/com.microjarvis.pdfx/pdfium-8179-mac-arm64/lib/libpdfium.dylib` 后按此绝对路径绑定，无 PATH、当前目录或系统库回退。缺库、摘要不符、符号不匹配均会使健康检查失败。主进程不加载 PDFium。当前交付物限开发机和 no-bundle 验证。

## 离线复验

```sh
export CARGO_NET_OFFLINE=true
cargo test --locked --offline -p pdfx-pdf-worker --test pipeline -- --nocapture
npm run build
cargo build --locked --offline -p pdfx-pdf-worker
node tests/reader-fixtures.mjs
cargo build --locked --offline -p pdfx --features reader-smoke
for mode in rotations units long; do
  PDFX_SMOKE_FIXTURE=$mode target/debug/pdfx || exit 1
done
npm run tauri -- build --no-bundle
target/release/pdfx
```

- 集成测试固定使用 Cargo 构建的真实子进程，缺库时直接失败。自制 `tests/rotations.pdf` 为 3302 字节，含单栏、双栏、尾随字节、页树继承框和叶节点框。原件前后 SHA-256 均为 `426377988a1ac61fb58b5e0b323b22216f5853e0ccee2c9d6988a891fe286a2a`。四页旋转 0/90/180/270 度，MediaBox [0,0,200,280]、CropBox [10,20,190,260]。zoom 0.75、DPR 1 下 180×240 和 240×180 交替，测试核对非白像素、红色标记方向与白底。zoom 2.25、DPR 2 下整页 1080×1440，第二行左瓦片 1024×416。
- SIGSTOP 固定真实在途请求，随后 SIGKILL。故障请求仅返回一次 STREAM_BROKEN，下一次独立请求恢复到新 PID。该用例打开测试副本后移除副本路径，确认恢复只用原快照。其他测试验证超时、排队取消、重复请求、视图与文档代次竞争、撤销句柄和完成后取消。
- 仅 debug 显式启用 reader-smoke 时，使用固定样本替代系统选择，关闭窗口装饰和后台节流，在 1120×760 的 WKWebView 内注入 `tests/reader-smoke.js`。每项必须退出 0。要求原生 DPR 2。脚本检查页脚短摘要、可视区和当前代次画布交点的 RGBA。通过按钮和合成滚轮、捏合事件走正常 React、Tauri、worker 链路。正常桌面版仍经系统选择器打开。
- `rotations` 核对首屏红标记、首屏卸载，第 2 页中部、第 3 页近末、第 4 页底部缩小、原始大小、适宽和连续缩放。布局变更前按中心页保存相对位置，投影后受滚动边界约束。缩放引发的整数滚动事件保留亚像素误差，避免连续累积。DPR 2 下实测第 4 页 338% → 281%、800% → 338% 均留在第 4 页，中心画布可见。
- `long` 使用脚本生成的 `target/reader-long.pdf`，SHA-256 为 `0cd6bbda70a30226fdbb32e521b465c1ac91b8dda070701e29e22d0bdedd38c8`。10,000 页 612×792 pt，适宽放大五次至 329% 和最大 800% 时逻辑高度约 34,977,951 和 84,680,020 CSS px。物理滚动条高度最多 16,000,000 px，按可滚动距离等比例映射逻辑位置，虚拟页相对视口重新定位，页宽高不压缩。长文档的单个物理滚动像素对应多个逻辑像素。两档均检查末页下边缘及 10000 → 9999 → 10000 可见中心红、蓝、红像素。
- `units` 使用 `tests/units.pdf`，运行 `node tests/reader-fixtures.mjs --units` 可重建。直接 U=2、缺省 U=1、间接 U=2 三页含嵌套干扰字段。G1 和 G2 旋转后 800×600 pt，worker 拼接所有瓦片，核对红标记、跨缝蓝色和右下绿色。G1 实测 CSS 1200×900、位图 2400×1800、红框 [1320,360,1800,720]、末片 352×776。G2 实测 CSS 1066.65625×800、位图 1333×1000、红框 [733,200,1000,400]、末片 309×1000。缺省 U 的 400×300 pt 页 CSS 533.328125×400、位图 533×400。G2 和缺省 U 在 WKWebView 内覆盖 devicePixelRatio 为 1.25 和 1，使用实际 worker 渲染。单测另覆盖 562.5 → 563。
- 2026-12-26 本机 macOS 27.3 arm64，四页非白像素依次 7267、7350、6416、7350。未完成系统选择器交互、跨屏、触控板真机、24 份语料和 §8 的性能、峰值内存及网络计数验收。离线模式验证已缓存依赖和本地加载，未关闭操作系统网络。

## 边界与失败语义

- 系统选择器在 Rust 侧签发单窗口授权。WebView 不能提交路径。只读打开一次，检查长度及修改时间，按同一份内存快照计算全文件 SHA-256、打开和恢复。前端只得到文件名、随机句柄、摘要、页数与页几何。打开即读取全部元信息，暂限 256 MiB 和 10,000 页。主进程与 worker 各保留一份快照，不提供磁盘级写入锁或文件持续监视。
- `doc_sha256` 保留 64 位裸小写摘要，线上的 `docId` 为 `sha256:` 加完整摘要。页脚仅显示摘要前 16 位，悬停看完整身份。测试在同一路径只替换最后一字节，验证身份随之变化。
- 单线程串行使用 PDFium。8179 公开接口不提供 UserUnit。逐页用 PDFium 导入单页内存文档解析继承项，从该引擎单页导出的经典 xref 和页树读取页字典的 UserUnit 和 Rotate，支持间接数值，跳过嵌套内容。该方法依赖锁定版本的导出格式，大型共享资源会增加打开开销。临时导出限 256 MiB，逐页释放。缺省 CropBox 取 MediaBox，缺省 U 取 1，交集宽高仅乘一次 U，再按固有旋转交换轴。对照 PDFium 实际页尺寸，按已含 U 或未含 U 校验。无法确认导出格式、U 超出 (0,75000]、旋转无效、交集为空或有效边长超过 100,000 pt 时以 GEOMETRY_UNSAFE 停止加载并提示。渲染始终使用原快照和负瓦片偏移。未独立标定罕见字体、表单或错误页树，不开放精确锚定或裁图。
- 每次打开须为下一 epoch，渲染须匹配当前窗口、epoch、docHandle、零基 PageIndex 与非回退 viewRev。刷新窗口会撤销旧代次。每个请求和流 ID 在代次内唯一。当前渲染为单次命令，key 内 v=1、seq=0，唯一返回信封 seq=1。与后续模型 Channel 的多事件序列分开。主进程核对 worker 回复，前端再次核对信封、终态、视图、页号、位置与字节数。拒收的请求无终态发布权。
- 管道和 Tauri 二进制回包采用 4 字节大端 JSON 长度、JSON 头、可选紧排原始字节。渲染头中带终态和瓦片尺寸，随后是顶行优先 RGBA8，避免二次读取或全局广播。每片最多 1024×1024，前端最多两个在途，按可视区优先，预取上下各一屏。缩放暂时复用画布，稳定 100 ms 后重绘。Rust 和 TS 使用相同 f64 运算顺序，s = zoom × (96/72)，CSS 边长为 pt × s，位图边长为 max(1, round(pt × s × DPR))，正数半入。缩放、DPR 和滚动不进入持久 Region。
- 打开限时 30 秒，渲染含排队限时 10 秒。取消确认只表示获得取消权。终态与取消由同一把会话锁裁决。排队取消不影响执行中任务。在途超时或中止丢弃整个子进程及两端管道，独立请求按需重新启动，先健康检查再恢复并校对同一快照页表。失败请求不自动重放。进程隔离提供故障边界，未实现操作系统级沙箱。

## 许可核对与发布限制

```sh
root="$HOME/Library/Caches/com.microjarvis.pdfx/pdfium-8179-mac-arm64"
cat "$root/VERSION" "$root/args.gn" "$root/LICENSE"
ls "$root/licenses"
shasum -a 256 "$root/lib/libpdfium.dylib"
otool -L "$root/lib/libpdfium.dylib"
cargo metadata --locked --offline --filter-platform aarch64-apple-darwin --format-version 1 | jq -r '.packages[] | [.name,.version,.license] | @tsv'
node -e 'for (const [k,p] of Object.entries(require("./package-lock.json").packages)) console.log(k,p.version,p.license,p.dev)'
```

- 新增直接 Rust 依赖均提供 MIT 或 Apache-2.0 许可。pdfium-render 为 MIT OR Apache-2.0，rfd、tokio 为 MIT。前端锁文件未变，运行依赖为 React、React DOM、scheduler（MIT）及 Tauri API（Apache-2.0 OR MIT）。未发现 GPLv3 运行依赖。传递链含 libloading 0.9.1（ISC）。已有依赖图还含 MPL-2.0、Unicode-3.0、Zlib 等条款，如 selectors、option-ext、ICU、zlib-rs，开发工具 lightningcss 为 MPL-2.0。
- 上游归档根 LICENSE 为 MIT，licenses/pdfium.txt 含 BSD 三条款与 Apache 文本。otool 显示 dylib 仅外链 Apple 系统框架和 libSystem。包内另有 abseil、highway、dragonbox、llvm-libc 的 Apache 或附例外文本，dragonbox 另附 Boost，agg23 为许可式声明，fast_float、lcms、simdutf、HarfBuzz 为 MIT 类。FreeType 按 FTL，OpenJPEG 为 BSD，libjpeg-turbo 含 IJG/BSD，libpng、zlib、ICU 分别保留 PNG、zlib、Unicode 及第三方声明。ICU 通知中的 GPLv3 段落针对 config.guess 构建脚本并附 Autoconf 例外，归档无该脚本，运行路径不引入它。
- 此分支不提交或打包 dylib。严格限定 MIT、Apache-2.0、BSD 三类时，上述其他许可仍需单独裁决。保留缓存内所有声明。正式分发前按 04 §6.3 补齐最终二进制和内置字体来源、SBOM、归属和 NOTICE、许可复核、签名及公证。未满足前不得据本次开发机检查放行发布。
