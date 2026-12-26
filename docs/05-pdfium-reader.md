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
cargo test --release --locked --offline -p pdfx-pdf-worker --test pipeline -- --nocapture --test-threads=1
npm run build
cargo build --release --locked --offline -p pdfx-pdf-worker
node tests/reader-fixtures.mjs
cargo build --locked --offline -p pdfx --features reader-smoke
mkdir -p target/r4/wk
cp target/debug/pdfx target/release/pdfx-pdf-worker target/r4/wk/
cmp target/release/pdfx-pdf-worker target/r4/wk/pdfx-pdf-worker
node tests/access/smoke.mjs target/r4/wk/pdfx
for mode in a1 a2 rotations units long; do
  PDFX_SMOKE_FIXTURE=$mode target/r4/wk/pdfx || exit 1
done
# 允许动画，保持测试窗口可见。long-hide 由测试壳自行隐藏和恢复。
for mode in long-visible long-hide long-reopen; do
  for run in 1 2 3; do
    PDFX_SMOKE_FIXTURE=$mode target/r4/wk/pdfx || exit 1
  done
done
npm run tauri -- build --no-bundle
target/release/pdfx
```

- 集成测试固定使用 Cargo 构建的真实子进程，缺库时直接失败。自制 `tests/rotations.pdf` 为 3302 字节，含单栏、双栏、尾随字节、页树继承框和叶节点框。原件前后 SHA-256 均为 `426377988a1ac61fb58b5e0b323b22216f5853e0ccee2c9d6988a891fe286a2a`。四页旋转 0/90/180/270 度，MediaBox [0,0,200,280]、CropBox [10,20,190,260]。zoom 0.75、DPR 1 下 180×240 和 240×180 交替，测试核对非白像素、红色标记方向与白底。zoom 2.25、DPR 2 下整页 1080×1440，第二行左瓦片 1024×416。
- SIGSTOP 固定真实在途请求，随后 SIGKILL。故障请求仅返回一次 STREAM_BROKEN，下一次独立请求恢复到新 PID。该用例打开测试副本后移除副本路径，确认恢复只用原快照。其他测试验证超时、排队取消、重复请求、视图与文档代次竞争、撤销句柄和完成后取消。
- 仅 debug 显式启用 reader-smoke 时，使用固定样本替代系统选择，关闭窗口装饰和后台节流，在 1120×760 的 WKWebView 内注入 `tests/reader-smoke.js`。每项必须退出 0。要求原生 DPR 2。脚本检查页脚短摘要、可视区和当前代次画布交点的 RGBA。通过按钮和合成滚轮、捏合事件走正常 React、Tauri、worker 链路。正常桌面版仍经系统选择器打开。
- release 集成测试在 `target/` 生成 `reader-a1.pdf`、`reader-a2.pdf`、`reader-b.pdf`。每页 612×792 pt，双栏各 40 行文字，所有页引用同一个未压缩的 8 位 DeviceGray 图像对象。A1 为 1,000 页、2048×2048 图，A2 为 10,000 页、768×768 图。测试通过子进程管道计时，从发送 Open 到解析校验全页表，再核对首末页的灰带、彩色标记与两栏字形。生成和读入文件不计入页表时间。WKWebView 用 debug 测试壳和同目录 release worker，从点击打开到首屏可见瓦片绘制完成，点击下一页再滚到末页。三处中心均应为灰 94，标记依次红、绿、蓝，末页底边完整，总计须小于 30 秒。
- B 为 10,000 页、448×448 图。真实 Supervisor 打开后渲染末页，SIGSTOP 固定下一次同页渲染在途，30 ms 后取消。验证唯一 cancelled、重复 ID 拒绝及旧 PID 消失。连续两个独立请求均须在各自 10 秒内返回正确图像与文字。重复两轮，日志记录四次耗时。首次恢复包含进程启动、健康检查、快照传输和页表比对。
- `rotations` 核对首屏红标记、首屏卸载，第 2 页中部、第 3 页近末、第 4 页底部缩小、原始大小、适宽和连续缩放。布局变更前按中心页保存相对位置，投影后受滚动边界约束。缩放引发的整数滚动事件保留亚像素误差，避免连续累积。DPR 2 下实测第 4 页 338% → 281%、800% → 338% 均留在第 4 页，中心画布可见。
- `long` 使用脚本生成的 `target/reader-long.pdf`，SHA-256 为 `0cd6bbda70a30226fdbb32e521b465c1ac91b8dda070701e29e22d0bdedd38c8`。10,000 页 612×792 pt，适宽放大五次至 329% 和最大 800% 时逻辑高度约 34,977,951 和 84,680,020 CSS px。物理滚动条高度最多 16,000,000 px，按可滚动距离等比例映射逻辑位置，虚拟页相对视口重新定位，页宽高不压缩。长文档的单个物理滚动像素对应多个逻辑像素。两档均检查末页下边缘及 10000 → 9999 → 10000 可见中心红、蓝、红像素。压缩轨道上的翻页按钮直接定位到最近的物理像素，并同步记下实际滚动位置，避免 WK 平滑滚动被中断后停在原页或页中。不安排延迟补滚。普通轨道仍按可见性和减少动态效果偏好决定是否使用平滑滚动。
- `long-visible` 和 `long-hide` 复用同一文件和倍率顺序，要求原生 DPR 2、允许动画。每个进程每档从末页底部开始往返三轮，首轮为该进程首次进入该档，后两轮复用已打开的文档。每次只点击一次。这两个模式将测试窗口置顶，避免被其他应用完全遮挡。前者要求持续可见，后者由 debug 壳在点击时独立启动计时，目标约 33 ms 后隐藏窗口 650 ms，按 WK 实测的两个 visibilitychange 时间判定（分别允许 15 和 50 ms 调度误差）。恢复可见才可通过。每次翻页总时限 18 秒，记录 `landing` JSON，核对点击同步落点与稳定至少 160 ms 后的位置相同、导航页码和中心命中页正确、页顶距视口 20 CSS px（允许一个物理滚动像素的换算误差）以及当前代中心 RGBA。
- `long-reopen` 在 800% 从末页单击上一页，约 10 ms 后重新打开同一文件。打开期间暂停旧句柄的瓦片队列，保留已有画布。新句柄必须从第一页开始，中心为蓝色，过程中无旧请求的错误提示。
- `units` 使用 `tests/units.pdf`，运行 `node tests/reader-fixtures.mjs --units` 可重建。直接 U=2、缺省 U=1、间接 U=2 三页含嵌套干扰字段。G1 和 G2 旋转后 800×600 pt，worker 拼接所有瓦片，核对红标记、跨缝蓝色和右下绿色。G1 实测 CSS 1200×900、位图 2400×1800、红框 [1320,360,1800,720]、末片 352×776。G2 实测 CSS 1066.65625×800、位图 1333×1000、红框 [733,200,1000,400]、末片 309×1000。缺省 U 的 400×300 pt 页 CSS 533.328125×400、位图 533×400。G2 和缺省 U 在 WKWebView 内覆盖 devicePixelRatio 为 1.25 和 1，使用实际 worker 渲染。单测另覆盖 562.5 → 563。
- `tests/revisions.pdf` 由同一条 `--units` 命令重建。测试继承框及旋转、直接小数 1.25、Flate 压缩 ObjStm 中的页及其间接小数 1.5、增量修订覆盖旧值 2.25 为 1.75。三页分别渲染到 500×375、600×450、700×525，检查红色标记和原始文件字节。非法数值、字符串、null、错误或悬空引用和非法旋转必须返回 GEOMETRY_UNSAFE。
- 2026-12-26 本机 macOS 27.3 arm64，四页非白像素依次 7267、7350、6416、7350。未完成系统选择器交互、跨屏、触控板真机、24 份语料和 §8 的性能、峰值内存及网络计数验收。离线模式验证已缓存依赖和本地加载，未关闭操作系统网络。

## 加密与权限复验

- 主进程按原件全部字节计算摘要后发送只读快照。worker 在页树解析前使用 CoreGraphics 的 CGPDFDocumentIsEncrypted、IsUnlocked 和 AllowsCopying 判断有效加密状态及复制权限。PDFium 使用同一份内存、空密码参数，检查 FPDF_GetSecurityHandlerRevision、FPDF_GetDocPermissions 和 FPDF_GetDocUserPermissions。只有确认未加密、允许复制、修订为 -1、两套标志均为 0xffffffff 时才可继续。密码错误、安全处理器错误或任一加密信号返回 PDF_LOCKED，其他权限不符或独立读取器无法确认已打开文档的权限返回 DENIED。产品不接收密码。
- worker 拒绝时不保留原生文档。Supervisor 在打开和重启恢复时都校验管道中的权限字段，仅成功时保留快照和发布随机句柄。恢复时若权限检查失败，撤销当前快照。Tauri 发布前复核，权限字段不传到 WebView。失败只返回一次 failed，data 为 null，无像素。Reader 提示加密或权限不足并卸载阅读器。
- `tests/access/` 含 CoreGraphics 和 ReportLab 两组自制单页样本。每组有普通对照、空与非空用户密码各搭配允许或禁止复制，共 5 件。普通 ReportLab PDF 标题故意包含 `/Encrypt` 字面量。测试用 Swift 调用只读系统 API 核对状态，仅在验证非空用户密码样本的复制权限时使用生成器设置的测试密码。
- 上述 `node tests/access/smoke.mjs target/r4/wk/pdfx` 依次用 8 个独立 WKWebView 进程运行。每次先尝试加密样本，核对一次 PDF_LOCKED 回包、无句柄、MutationObserver 未见挂载画布、提示正确，再在同一窗口打开对应普通对照。检查可见中心 RGBA 为 CoreGraphics [0,0,0,255] 或 ReportLab [0,0,255,255]，页脚身份及原件前后 SHA-256 一致。Rust 集成另核对同代次子进程拒绝后无法渲染、重复请求与旧句柄失效。权限标志单独不符的 DENIED 分支由策略单测覆盖。
- 已提交小样本，复验仅需 Swift 和现有构建环境。要主动重建样本，可在仓库根目录依次运行 `python3 tests/access/generate.py`（ReportLab 4.4.10）与 `swift tests/access/generate.swift`。CoreGraphics 输出包含动态元数据，重建后摘要可变化。仅核对现有样本用 `swift tests/access/generate.swift --verify`。

## 边界与失败语义

- 系统选择器在 Rust 侧签发单窗口授权。WebView 不能提交路径。只读打开一次，检查长度及修改时间，按同一份内存快照计算全文件 SHA-256、打开和恢复。前端只得到文件名、随机句柄、摘要、页数与页几何。打开即读取全部元信息，暂限 256 MiB 和 10,000 页。主进程与 worker 各保留一份快照，不提供磁盘级写入锁或文件持续监视。
- `doc_sha256` 保留 64 位裸小写摘要，线上的 `docId` 为 `sha256:` 加完整摘要。页脚仅显示摘要前 16 位，悬停看完整身份。测试在同一路径只替换最后一字节，验证身份随之变化。
- PDFium 在子进程单线程串行渲染。打开时用 hayro-syntax 解析同一份只读字节的交叉引用、对象流和页树。按间接引用缓存中间页树节点的继承值，继承深度上限 128，UserUnit 仅读叶页，支持间接数值。页表构建不解码页面内容或图像，不导入和重导出页面。语法读取结束后用同一份快照上的 PDFium 文档核对页数并用 FPDF_GetPageSizeByIndexF 逐页核对尺寸。渲染时才加载目标页面，核对原生旋转并按负瓦片偏移输出。
- 缺省 CropBox 取 MediaBox，缺省 U 取 1，交集宽高仅乘一次 U，再按固有旋转交换轴。原生尺寸按已含 U 或未含 U 校验。无法确认几何、U 超出 (0,75000]、旋转无效、交集为空或有效边长超过 100,000 pt 时以 GEOMETRY_UNSAFE 停止并提示。未独立标定罕见字体、表单或错误页树，不开放精确锚定或裁图。
- 每次打开须为下一 epoch，渲染须匹配当前窗口、epoch、docHandle、零基 PageIndex 与非回退 viewRev。刷新窗口会撤销旧代次。每个请求和流 ID 在代次内唯一。当前渲染为单次命令，key 内 v=1、seq=0，唯一返回信封 seq=1。与后续模型 Channel 的多事件序列分开。主进程核对 worker 回复，前端再次核对信封、终态、视图、页号、位置与字节数。拒收的请求无终态发布权。
- 管道和 Tauri 二进制回包采用 4 字节大端 JSON 长度、JSON 头、可选紧排原始字节。渲染头中带终态和瓦片尺寸，随后是顶行优先 RGBA8，避免二次读取或全局广播。每片最多 1024×1024，前端最多两个在途，按可视区优先，预取上下各一屏。缩放暂时复用画布，稳定 100 ms 后重绘。Rust 和 TS 使用相同 f64 运算顺序，s = zoom × (96/72)，CSS 边长为 pt × s，位图边长为 max(1, round(pt × s × DPR))，正数半入。缩放、DPR 和滚动不进入持久 Region。
- 打开限时 30 秒，渲染含排队限时 10 秒。取消确认只表示获得取消权。终态与取消由同一把会话锁裁决。排队取消不影响执行中任务。在途超时或中止丢弃整个子进程及两端管道，独立请求按需重新启动，主进程仅在当前 docId、句柄和 epoch 的不可变快照中保留页表。新进程先健康检查，再从该快照重建页表并与保留值逐项比对。不跨会话复用，也不重读源路径。失败请求不自动重放。进程隔离提供故障边界，未实现操作系统级沙箱。

## 许可核对与发布限制

```sh
root="$HOME/Library/Caches/com.microjarvis.pdfx/pdfium-8179-mac-arm64"
cat "$root/VERSION" "$root/args.gn" "$root/LICENSE"
ls "$root/licenses"
shasum -a 256 "$root/lib/libpdfium.dylib"
otool -L "$root/lib/libpdfium.dylib"
cargo tree --locked --offline -p hayro-syntax -e features
cargo metadata --locked --offline --filter-platform aarch64-apple-darwin --format-version 1 | jq -r '.packages[] | [.name,.version,.license] | @tsv'
node -e 'for (const [k,p] of Object.entries(require("./package-lock.json").packages)) console.log(k,p.version,p.license,p.dev)'
```

- 权限检查把锁文件已有的 objc2-core-graphics 0.3.2 列为 macOS 直接依赖。worker 单独构建时仅启用 std、CGPDFDocument 和 CGDataProvider，子树包含 objc2-core-foundation 0.3.2 和 bitflags 2.13.2。三者均提供 MIT 或 Apache-2.0，不新增锁文件包或 GPLv3 依赖。CoreGraphics 来自本机系统，ReportLab 只用于生成测试文件。
- 页树解析使用 hayro-syntax 0.10.0（Apache-2.0 OR MIT），包 SHA-256 `c55fe29b7de834c2dd0f248c06ac6f2d67e6943ddfecfc409bdba7d58fdc4f9e`。禁用默认特性，未启用 images。实际子树沿用 smallvec 1.16.7（MIT OR Apache-2.0）、miniz_oxide 0.8.9（MIT OR Zlib OR Apache-2.0）、adler2 2.0.1（0BSD OR MIT OR Apache-2.0）、simd-adler32 0.3.10（MIT），全部可选 MIT，未引入 GPLv3。
- 新增直接 Rust 依赖均提供 MIT 或 Apache-2.0 许可。pdfium-render 为 MIT OR Apache-2.0，rfd、tokio 为 MIT。前端锁文件未变，运行依赖为 React、React DOM、scheduler（MIT）及 Tauri API（Apache-2.0 OR MIT）。未发现 GPLv3 运行依赖。传递链含 libloading 0.9.1（ISC）。已有依赖图还含 MPL-2.0、Unicode-3.0、Zlib 等条款，如 selectors、option-ext、ICU、zlib-rs，开发工具 lightningcss 为 MPL-2.0。
- 上游归档根 LICENSE 为 MIT，licenses/pdfium.txt 含 BSD 三条款与 Apache 文本。otool 显示 dylib 仅外链 Apple 系统框架和 libSystem。包内另有 abseil、highway、dragonbox、llvm-libc 的 Apache 或附例外文本，dragonbox 另附 Boost，agg23 为许可式声明，fast_float、lcms、simdutf、HarfBuzz 为 MIT 类。FreeType 按 FTL，OpenJPEG 为 BSD，libjpeg-turbo 含 IJG/BSD，libpng、zlib、ICU 分别保留 PNG、zlib、Unicode 及第三方声明。ICU 通知中的 GPLv3 段落针对 config.guess 构建脚本并附 Autoconf 例外，归档无该脚本，运行路径不引入它。
- 此分支不提交或打包 dylib。严格限定 MIT、Apache-2.0、BSD 三类时，上述其他许可仍需单独裁决。保留缓存内所有声明。正式分发前按 04 §6.3 补齐最终二进制和内置字体来源、SBOM、归属和 NOTICE、许可复核、签名及公证。未满足前不得据本次开发机检查放行发布。

## 万页翻页的可选诊断

仅 macOS 的 debug 构建可显式启用 `reader-trace`（包含 `reader-smoke`）。它只给 main 窗口的 long-visible 和 long-hide 安装观测，安装时核对编译目录下固定万页夹具的完整 SHA-256。默认没有观测。正常发行版和仅启用 reader-smoke 的壳不链接观测器，两种壳执行相同的 tests/reader-smoke.js。不得对用户文件使用。

离线用例只处理合成记录，不启动窗口。要求 Python 3.10+ 和项目 Node 环境。

```sh
node tests/check-reader-trace.mjs
python3 -B tests/test_trace_ledger.py -v
```

在已经准备好前端、固定 PDFium 和同版 release worker 的工作树中运行。输出目录须为新目录。仅在独占空闲、解锁、亮屏、允许动画的真实 2× 桌面启动。以下示例预留五分钟，按实际授权改用明确的截止时间戳。

```sh
node tests/reader-fixtures.mjs
out=$(mktemp -d "$PWD/target/reader-trace.XXXXXX")
mkdir "$out/raw" "$out/trace"
cargo build --offline --locked -p pdfx --features reader-smoke
cp target/debug/pdfx target/release/pdfx-pdf-worker "$out/raw/"
cargo build --offline --locked -p pdfx --features reader-trace
cp target/debug/pdfx target/release/pdfx-pdf-worker "$out/trace/"
python3 -B tests/reader_trace.py "$out/desk" "$out/raw/pdfx" "$out/trace/pdfx" --until $(($(date +%s)+300))
# 即使采集中断，也可另开输出目录只读重算
python3 -B tests/trace_ledger.py "$out/desk" "$out/desk/plan" "$out/replay"
```

- 驱动预存全计划，启动后记 PID，在读到真实 DPR 和文件身份后核对父子进程、proc_pidpath 和同目录 worker 的摘要。仅在被测进程内按本窗口对象匹配滚轮、惯性阶段、鼠标类别、焦点、激活和遮挡，不采键入内容，不申请系统权限。会话检查仅判断桌面可用性，空闲时长不能说明哪个窗口收到输入。遇锁屏、休眠、冲突或期限不足则停止，保留已完成、在途和未启动位置。
- 观测组 `PDFX_READER_TRACE=observe` 与原壳各按上文两模式各三进程。另两进程 `wheel` 仅在第 3 击、329% 第二轮上一页之后，向当前测试 NSWindow 内命中的视图直接送一次 212 像素滚轮。可见组约 64 ms，隐藏组在实际恢复时请求。没有全局投递、补点、锁位或延迟补滚。预期原断言仍失败，只有本地正控与 WK 滚轮、首次异位、保留新位置和原超时都符合时才记为阳性，独立于主测。不得用合成轨迹或新通过撤销历史失败。
- `.log` 是逐行写入的原始流。WK 非阻塞发送，最多 32 个未决请求，原生有界队列 256 项并由专用线程写出，结束才排空。驱动按行无缓冲落盘，无法保证强杀时未送达的尾部或断电持久性。序号、丢弃数、末尾计数和校时缺失均需审查。丢失、进程中断、未送达的系统事件和不完整采样都不能解释为没有输入。原壳仅有原生测试日志。
- `ledger/turns.csv` 保留原始 landing JSON，inset 缺失和 null 以 inset_present 区分，均判失败。已见滚动行或按钮而无 landing 记 interrupted，未见启动记 not-started。进程退出码独立于单击判定。`processes.json` 记录校时、缺口和分账。`*.jsonl` 逐条保存原始数据及相对按钮时标，按原始序号核实相邻事件。每个观测进程在开始及每击取五次 performance.now 与 CLOCK_UPTIME_RAW 往返，局部选最小 RTT 中点，原生回调使用最近校准点。半 RTT 加一个 WK 步长仅估计量化和往返误差，另记偏移极差，不能涵盖调度延迟。异端同毫秒先后不可靠。原生序号取最近收到的按钮号，边界处应结合原始时标。布局投影按带 left 的 scrollTo、脚本定位按 scrollHeight、翻页按其余目标识别。first 是同步位置之后首次采到异位，须结合 landing 截点剔除下一轮准备动作。时限、稳定、显隐及像素最终仍以原壳断言为准。
