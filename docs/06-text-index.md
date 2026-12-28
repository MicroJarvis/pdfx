# M1-S3 · 逐字索引与双栏阅读顺序

2026-12-26，MicroJarvis/pdfx #9。起点 `63ed2750caa54e01e855e9dfc9d1fb3de892ee96`。按 [00](00-architecture-baseline.md) 和 [04 §2、§8](04-contracts-and-quality-gates.md) 处理身份、几何和测量。分栏参数与 15 页计时目标来自 [02 §1.1、§1.3](02-academic-parsing-and-agent-strategy.md)。此处只验 #9 的文字部分，未覆盖其他 Story 的内链、书签、引用、交互选区、裁图和全文语义解析。

## 阅读器路径

- 桌面应用启动时异步拉起已校验的 PDFium，在空内存文档上初始化系统字体映射。此时没有文件授权或用户文档。正常文件选择、SHA-256 全量身份、不可变快照、权限和页表校验沿用 [05](05-pdfium-reader.md)。拒绝加密或权限不足的文件后不查询索引。全程原件只读。测试夹具和 SQLite 在测试目录隔离，未连接模型或网关。
- 主进程从成功的 Open 启动一个索引任务。默认首屏是物理页 0。React 发送可见页范围、窗口代次、句柄和递增修订号，页脚显示进度。只允许 main 窗口，前端不提供文件路径，也收不到全文或数据库连接。切换实际范围时撤下旧窗口结果，按可见页、前后各两页、后台页的次序处理。已进入 PDFium 的单页任务不抢占。每页让出同一条管道给渲染。管道有 10 秒限时，半读时丢弃子进程。原生页与文字句柄只在 worker 串行访问，跨进程传长度受限的副本。
- Tier 0 根据窗口内的重复块和词频先提供 `Supervisor::text_page`。Tier 1 对典型论文用全篇上下文复核，原子切换已提交的可见页。勿把临时字符偏移持久化成引文。超过 100 页按 32 页一批，后台逐页让出 2 ms，分批时两侧各重叠两页取边缘证据。长文词频局限于该批及两侧各一页。每页限 64,000 原始字符、每个负载限 16 MiB，视口至多 64 页，窗口含邻页最多 320,000 字形。后台累计至 320,000 字形后在页边界分批。
- 取消文件选择保留旧文档。新打开获准、窗口刷新或关闭时撤销旧任务，信道断开唤醒等待，未提交的事务回滚。每次读管道前后、对会话发布与最终提交前均核对当前授权。切换与提交由同一会话锁裁决。恢复仍校验同一快照、权限和页表。索引失败不自动重试，不用旧结果填空，重新打开可重试。已提交的其他文档缓存按内容隔离。
- 私有目录为 Tauri `app_cache_dir()/text`，macOS 新目录 0700、新库 0600。系统 SQLite `cache.sqlite` 开 WAL 和 FULL，按原件 docId、PDFium 8179、几何版本、解析版本和页数分代，物理页零基。每行含几何版本、逻辑串、LZ4 压缩的 bincode 页记录与含键和页号的校验摘要。重开先核对页数范围与版本，缺页重建，按需读页时校验摘要、几何、来源范围和逻辑串。损坏记录拒用并告警，不覆盖故障库。缓存未加密。库限制 262,144 页，按默认 4 KiB 页约 1 GiB，接近上限时按写入时间淘汰其他文档的派生缓存。WAL、SHM 另计。没有用户笔记或伴生文件写入。
- 新增 rusqlite 0.32.1、bincode 2.0.1、lz4_flex 0.13.2 为 MIT。锁文件新增传递依赖均提供 MIT 或 Apache-2.0 选项。沿用开发机分发边界。

## 坐标与逻辑文字

取 MediaBox 与 CropBox 交集，对新提取的字框求交后应用一次 UserUnit 和固有旋转。坐标均为视觉左上起的 f64 比例，持久版本为 `visual-normalized-v1`。页表进入前端也检查版本。字号和基线以 pt 供聚行，缩放、滚动、DPR、用户旋转不进入锚点。每个字记录 PDFium 原序号、字符、紧框和相对视觉页的方向，空格等无紧框时尝试宽框。按方向生成有序 quad。生成换行和间隙无墨迹，不伪造坐标。跳过无映射字和非正交基线，扫描页可为空。未标定任意斜排、双向文字、竖排正文、复杂公式、坏 CMap 或字素簇级选择。固定 pdfium-render 0.9.8 的 `has_unicode_map_error()` 对原生无错误的 0 返回 true，升级必须重新核对。

以字号中位数的 0.35 倍聚合相近基线，以 1.5 倍间隙切行片。上下 8% 和左右 6% 的固定位置重复内容、边栏递增短数字列标为 `margin_artifact`，保留位置。跨正文中轴且超过正文宽 62% 的行片先分水平带，另识别上下留白隔开的居中短标题。带内扫描 X 投影并集，超过 1.5 倍字号的贯通槽分列，逐列自上而下。逻辑串展开常见拉丁连字。行尾短横、U+2010 和软连字符按后继、词频及前缀处理，断词两侧仍可分别定位。字符偏移按 Unicode 标量计，`locate` 返回行和字形，`offsets` 可从原序号查回多个偏移。分栏与断词均为启发式算法。

## R2 定向回归

R1（`278c9cb9e395a6b5b2e8eae5596b607d70181b8a`）会将通栏摘要的短末行与下方双栏合并投影，还会把靠近正文的审稿行号并入阅读流。R2 保留 62% 的通栏判据。已有通栏块后，横跨中轴、同向、左端相差不超过一个中位字号、基线相距不超过两个中位字号且同行无第二栏的短末行随该块输出。带内投影不再包含该末行。

行片两端分别按局部阅读方向检查。对于已并入行片的短数字，要求间隙至少 0.75 倍中位字号且数字字号较小。候选中心须在页侧 6% 内，最多五位，跨行对齐且递增。R2 中步长 1 需要两行，更大固定步长需要三行。R3 的行连续性要求见下。确认前不改原行片。标成 `margin_artifact` 后保留原字框及序号，正文另建来源映射。分栏与边缘数字仍依赖版面证据，同字号紧邻数字、孤立数字或不规则行号可能保留。私有 SQLite 的解析版本从 `paper-1` 递增到 `paper-2`，旧键不会命中，重新提取后写新键，旧记录沿用缓存淘汰机制。几何版本保持不变。

以下五份合成 Courier 夹具来自 #9 首轮独审，均为四页，固有旋转依次 0°、90°、180°、270°，裁边交集 [−30,−30,570,770]，UserUnit 1.25。期望串独立写在 `crates/pdf-worker/tests/index.rs`。compact 和 abstract 检查两行与三行摘要后的整栏顺序，control 只加长末行。adjacent 的 001–020 与正文间距约 14 pt，spaced 增大间距。两者均保留正文 1–5，检查行号坐标和正文双向映射。测试用独立连接短暂持有写锁，在视口页 1 及邻页 0、2、3 首次可读时取得快照，立即释放写锁。随后核对全量提交、SQLite 逻辑串和重开后的整页编码。测试锁不进入性能计时。

```sh
cargo test --release --locked -p pdfx-pdf-worker --test index spanning_abstract -- --nocapture
```

## R3 边栏与页间证据

- 数字列至少需要三个同方向、同侧对齐、步长相等且递增的候选。按局部基线聚行后计入中间所有行，要求行数间隔相同，每行纵距在中位字号的 0.7 至 2.5 倍内，两次纵距的差至多是较短纵距的 25%。数字前缀不跨未编号行。稀疏列须为独立行片，跨过的基线间隔数须与数字步长一致。未达条件时保留原文，不按数值猜测年份。
- 页边文字匹配完整行片、区域和局部归一化位置（中心横差 ≤ 0.015，基线纵差 ≤ 0.005）。顶部允许相隔两页，以识别奇偶刊名。其他边缘只看相邻页。独立纯数字与方括号数字另判，须独占底部一行、中心距中线不超过页宽的 10%，连续三页采用同一种模板，且数值与物理页序号的差相同。仅两页、位置移动、间断或混用模板时保留。
- 视口和后台都取前后各两页的边缘证据。视口优先读可见页及其 ±2 邻页。只有靠近窗口边界且证据不足时才临时读取外侧页，这些页只供边缘判断，不对外发布，不改变词频。分批边界使用相同的证据半径。SQLite 键更新为 `paper-3`，旧版正文不能命中，旧记录仍按原机制淘汰。
- `tests/margin-gold.json` 与 11 份合成 PDF 来自第二轮独审，覆盖段首数字、紧邻行号、奇偶及固定页眉、普通与括号页码、正文引用。另有 106 页 `margins-long.pdf`，成对页眉跨第 32、64、96 页的批次切口，顶部带编号的唯一正文应保留。测试锁定首次发布，检查窗口外不可读取，再比较全量、SQLite 和重开结果。相同字号且间隙不足以分片的 equal 样本仅作诊断，保留数字可能使行号进入正文。非连续页码、变化的标题、仅两行的行号也可能漏滤。位置固定又按页重复的正文仍可能被当作页边文字。

```sh
cargo test --locked -p pdfx-paper
cargo test --release --locked -p pdfx-pdf-worker --test index margins:: -- --nocapture --test-threads=1
```

## 原址翻译的图形避让

PDFium 提取每页至多 8192 个非文字对象边界，按字形使用的裁剪区、UserUnit 和页面旋转映射到 `visual-normalized-v1`。局部位图、路径和表单的边界与行片相交时，原址翻译保留该行的原始像素。文字和字形仍可用于选区、检索和溯源。私有 SQLite 正文索引升级到 `paper-4`，旧索引按需重建，译文缓存键不变。

路径包围框可能比可见笔画更大，边缘的文字可能保留原文。接近整页的路径和表单容器不作为局部图形证据。渲染时还会在实际瓦片上采样每个文字行的两条长边，底色不均匀或采样不完整时保留原文。仅靠边缘采样可能漏掉容器内部未触边的细线。

```sh
cargo test --locked -p pdfx-pdf-worker --test index mixed_page_graphics -- --nocapture
mkdir -p target/mixed
PDFX_TEST_SCREENSHOTS="$PWD/target/mixed" npm test -- tests/translate-browser.test.mjs -t 'real PDFium'
```

原生测试动态合成旋转四向的混排 PDF，检查可提取的图内标签、数字、位图、折线、局部填色和冷暖索引。macOS arm64 上的 Chrome 测试直接加载原生测试导出的 RGBA 及所有翻译候选，模拟 IPC 与译文。每个方向分别比较原址和双栏译文侧开启与隐藏译文时的图内像素，并检查图外标题、正文和图注。

## 复验

先按 Readme 准备依赖与固定库。以下在仓库根目录运行。正常检查仍执行 Readme 的全部命令。WK 的应用使用优化构建，仅测试壳包打开 debug assertions，以启用固定夹具和退出钩子。普通 release 无测试入口。

```sh
export CARGO_NET_OFFLINE=true
node tests/reader-fixtures.mjs --paper
shasum -a 256 tests/paper.pdf tests/rotations.pdf
PDFX_RAW_ERRORS=1 cargo test --release --locked -p pdfx-geometry --test roundtrip -- --nocapture
cargo test --locked -p pdfx-paper
cargo test --release --locked -p pdfx-pdf-worker --test index -- --nocapture --test-threads=1
cargo test --release --locked -p pdfx-pdf-worker --test pipeline -- --nocapture --test-threads=1
node tests/index-bench.mjs
npm run build
cargo build --release --locked -p pdfx-pdf-worker
cargo --config 'profile.smoke.inherits="release"' --config 'profile.smoke.package.pdfx.debug-assertions=true' build --profile smoke --locked -p pdfx --features reader-smoke
cp target/release/pdfx-pdf-worker target/smoke/
cmp target/release/pdfx-pdf-worker target/smoke/pdfx-pdf-worker
node tests/index-bench.mjs target/smoke/pdfx
```

`index-bench.mjs` 输出逐次 JSON 与分位数。在 WK 或已预热的正常入口发生单次超限会返回非零，包括重开建议值。未预热的额外诊断也按相同阈值计超限次数。#8 的 WK 回归使用 [05 的 debug 壳、release worker 和全套脚本](05-pdfium-reader.md)，另加 `PDFX_SMOKE_FIXTURE=index`。可见与隐藏测试须在已解锁、允许动画的 2× 屏幕执行。

以下原始计时、失败和门禁记录对应 R1，保留供对照。

## 固定样本与判定

- 自制 `tests/paper.pdf`，101,812 字节，SHA-256 `6fc8d666de4f9bdb0461154b7d3b780465d845519f2de178df603d15b9c0909f`，15 页，Base14 Courier，MediaBox [−50,−60,610,810]，CropBox [−20,−10,580,790]，U=1.25，固有旋转逐页轮换。下带、右栏、后行先画。独立 Rust 金样要求先标题，再上带左→右、通栏表题、下带左→右。每页 72 行正文、36 个边栏行号、重复刊名、递增页码、裁边外干扰。每页 2,863 个逻辑标量（含空格和换行），共 42,945。核对所有页完整字符串、每页 38 个过滤片段、行号查回、self-attention 保留、跨栏 representation 拼接、原连字符仍有坐标。用右栏首字 s 的独立基线 (304,680) 核对方向和位置，再用同一页真实位图检查字框含墨。该检查未把抗锯齿边缘当作字框真值。
- 仓库 `tests/rotations.pdf`，3,302 字节，SHA-256 `426377988a1ac61fb58b5e0b323b22216f5853e0ccee2c9d6988a891fe286a2a`，4 页 Helvetica，不同旋转的单栏和双栏。逐页核对原文与列顺序。Rust 原语另验三栏、唯一短标题、连字展开、软连字符和跨页词频。空文字层、句柄切换、重开、伪造缓存、撤销和索引中途 SIGKILL 分开验证。
- 10,000 组使用种子 `0x50444658`。每组检查起点和相距最多 1e−11 页宽的第二点，含四角、中心、像素交界比例、负原点、非方页和 CropBox 伸出 MediaBox 的交集。独立金样从左下比例给出四向旋转结果。逐组取正变换对金样、原坐标正逆往返及金样反变换三者最大轴向绝对误差，原坐标误差分别除以有效宽、高。门槛为全组最大 ≤ 1e−9。以下报告无量纲数值。

| 旋转 | 样本数 | P50 | P95 | 最大值 |
| --- | ---: | ---: | ---: | ---: |
| 0° | 2,500 | 5.5511e−17 | 1.8616e−16 | 9.4891e−16 |
| 90° | 2,500 | 5.5750e−17 | 1.7527e−16 | 8.0120e−16 |
| 180° | 2,500 | 7.0968e−17 | 1.9178e−16 | 7.5531e−16 |
| 270° | 2,500 | 8.0090e−17 | 2.0064e−16 | 6.9942e−16 |
| 全部 | 10,000 | 6.1473e−17 | 1.8756e−16 | 9.489103552135322e−16 |

## 计时口径

2026-12-26，Apple M5 Max，18 核、64 GiB，macOS 27.3 (26C62)，WebKit 22626.1.17.11.6，接电，Rust 1.100.1，Node 25.8.1，npm 11.19.1，PDFium 8179。保留 OS 文件缓存。每组 20 个新进程和独立测试目录，每进程首次打开 15 页样本，预热一次后在同一进程重开。每个进程均退出。三组分别为 Rust release 未提前启动子进程、Rust release 空阅读器已完成引擎初始化、优化 WK 实际入口在启动时异步准备引擎。WK 用 1120×760、DPR 2，系统选择器由固定路径替代，点击打开后走正常 IPC，再翻至第 2 页、末页并重开。锁屏期间的 WK 只能验证页面逻辑与实际画布，不能据此宣称用户已看到帧。

- 单调时钟从已授权的 `Supervisor::execute(Open)` 开始，含读取、哈希、权限、页表、管道等待。若引擎没有就绪，也包含剩余启动时间。Tier 0 截至 Rust 发布首窗口页 0、1、2 的逐字索引，目标严格 <30 ms。UI 状态轮询、选文件、Tauri 启动和绘制完成不在这项计时内。
- Tier 1 从上述发布到全部 15 页提交 SQLite 完成，含分栏、背景页提取、全文复核、压缩和建库，目标严格 <200 ms。另逐次合计两段报告从打开到全量提交。二次打开从新 Open 到校验缓存命中、首窗口就绪，另核对 02 建议 <10 ms。记录 openUs 可分离快照及权限阶段。原始值整数微秒，表中为 ms。各组独立升序取 ceil(p×20) 项，P95 即第 19 项，逐次统计 ≥ 门槛的次数。

| 入口 | 指标 | P50 | P95 | 最大值 | 超限次数 / 20 |
| --- | --- | ---: | ---: | ---: | ---: |
| Rust 含启动 | Tier 0 | 25.812 | 27.393 | 114.143 | 1 |
| Rust 含启动 | Tier 1 | 20.536 | 22.734 | 32.855 | 0 |
| Rust 含启动 | 打开至全量提交 | 46.401 | 48.987 | 146.998 | 0 |
| Rust 含启动 | 重开 | 1.080 | 1.336 | 1.459 | 0 |
| Rust 含启动 | 重开扣除打开阶段 | 0.602 | 0.809 | 0.848 | 0 |
| Rust 已预热 | Tier 0 | 5.218 | 10.967 | 11.028 | 0 |
| Rust 已预热 | Tier 1 | 22.952 | 33.759 | 51.707 | 0 |
| Rust 已预热 | 打开至全量提交 | 28.274 | 44.726 | 62.735 | 0 |
| Rust 已预热 | 重开 | 1.212 | 4.168 | 7.404 | 0 |
| Rust 已预热 | 重开扣除打开阶段 | 0.706 | 2.226 | 5.870 | 0 |
| 优化 WK | Tier 0 | 6.414 | 11.738 | 12.152 | 0 |
| 优化 WK | Tier 1 | 43.560 | 60.561 | 63.649 | 0 |
| 优化 WK | 打开至全量提交 | 50.052 | 66.608 | 72.026 | 0 |
| 优化 WK | 重开 | 1.160 | 1.409 | 1.443 | 0 |
| 优化 WK | 重开扣除打开阶段 | 0.640 | 0.815 | 0.849 | 0 |

[逐轮原始计时](06-index-runs.csv) 的单位为微秒，final 为本次提交，initial 和 before-db-change 保留开发中两轮完整测量。initial 的 WK 尚未细分 open_us，该字段为空。Rust 初轮的 open_us 取自外部调用计时，后续取自主管理器批准发布时的单调时钟。未混算三轮分位数。

### 失败记录和修复

- 首次提取为空，核对绑定源码后修正 Unicode 判定。修正了按紧框间隙给等宽字体插入额外空格的问题。最初合成样本把跨栏表题与正文末行基线相隔仅 3 个单位，实际字形重叠，旧摘要 `a0d96b999be1418b1cd43a7e3c81af2ae8dff0cb8ddad47c7e9241945f5201a3`。在正式跑样前将表题基线从 405 移至 388，前后各距正文 20，保持独立期望串。另修复独立短标题被排入中栏的问题。未验证重叠正文的阅读顺序。
- 早期 Rust 预热组在 20 轮中全部满足两档目标，但早期优化 WK 单次实测 Tier 0 为 43.887 ms，发现首次初始化字体和渲染排队的影响。改用启动时异步准备空引擎和字体。随后 initial WK 的两档 P95 为 10.265 和 52.108 ms，重开 9 次 ≥10 ms。
- before-db-change 组遇到并发编译，观察到 18 核机器负载约 53，保留所有样本。Rust 已预热组 Tier 0 有 16 次超限，P95 118.878 ms，Tier 1 最大 109.660 ms。WK 的 Tier 0 有 1 次超限，重开有 12 次超限。发现建库和连接关闭都可能使首窗口等待磁盘同步。现仅在授权后按需打开一个由后台任务串行使用的应用级连接，已有缓存先按身份和版本查询，首次建库属于 Tier 1。每次重开仍重新读取原件和执行权限检查。最后一轮开始时测得负载约 22.50，未发现系统热警告。不同负载下的差异不能全部归因于代码变化。
- final 额外含启动组第 1 次 Tier 0 为 114.143 ms，其中 open_us 为 110.521 ms。未预热进程的单次打开仍可能超限。未从统计中移除首次启动。

## 项目门禁、回归与未决项

- Readme 中 npm ci（离线）、typecheck、Vitest 25/25、前端构建、rustfmt、全目标 Clippy、Rust 工作区测试 41 项通过、工作区构建和 Tauri no-bundle 均通过。Rust 的单轮计时入口标为 ignored，由独立进程基准命令显式执行。新增 release 集成 5/5，包括索引中杀死 worker 返回 STREAM_BROKEN、未建库，显式重开得到 15 页。切往三页空文字样本、加密失败、reset 后只有该三页的记录。校验冲突时未发布伪造文字。独立只读 SQL 校验 quick_check 为 ok，15 行、页号 0–14、文字总长 42,945。
- #8 release pipeline 14/14，8 个加密样本均在拒绝后同时拒绝渲染和文字提取。A1 千页页表 42.177 ms，A2 万页 90.909 ms。B 两轮取消后分别在 178.007 / 1.951 ms、112.349 / 2.112 ms 恢复两次独立渲染。
- debug WK + release worker 另验 8 份加密拒绝和普通对照重开，原件哈希不变。index、rotations、units、a1、a2、long 均通过。index 的单次 Tier 0 / Tier 1 为 16.534 / 150.342 ms，重开 11.803 ms 超出 10 ms 建议。A1 从点击到第 1、2、1000 页画布为 128、337、378 ms，A2 到第 1、2、10000 页为 606、854、897 ms。long 在 329% 和 800% 均验证 10000 → 9999 → 10000 中心红、蓝、红，long-reopen 3/3 无旧代次告警。
- **未过可见性前置检查**。系统会话锁屏，WK 报 hidden，long-visible 和 long-hide 各 3 次均未进入可见性翻页断言。保留原判据，须在解锁的 2× 桌面按 05 复验。这两项不能计为通过。未验真实文件选择器交互、跨屏或 04 的全套 24 份、960 组、十分钟帧率、峰值内存、模型网络计数等阶段门槛。
- 本机原始证据位于该工作树 `target/s3/final/`。门禁见 `gates.log`，坐标逐项见 `roundtrip.log`，文字与渲染见 `index.log`、`pipeline.log`，缓存见 `cache-check.log`，性能见 `bench.jsonl`、`wk.jsonl`，WK 见 `wk-suite.log`、`access.log`、各模式日志及 `visibility.log`。早期失败和修复前原始数据在 `target/s3/` 和 `target/s3/load-before/`。原始目录为本地构建产物，仓库另存去路径的逐轮数值与复验命令。

### 逐行遮罩回归

`paper-4/mask-4` 在正文缓存中另存图形边界，含按主横线两端分组识别的三线表。高表体还需紧凑的分组表头和跨行对齐的短单元格。末行下方可以留白，若表体区内出现长正文行则不将整块区域视为表格。旧的 `paper-4`、`paper-4/mask-1`、`paper-4/mask-2` 和 `paper-4/mask-3` 键不会命中，首次重开按需重建正文和学术索引。新索引继续使用原字形坐标。译文计划中的 `lines` 是原文行框，`limits` 逐行限制遮罩外扩，选区和溯源不使用外扩后的框。

默认浏览器测试会在 Apple Silicon 上调用本地 PDFium 生成混排和三线表夹具。真实论文回归另需按 `docs/07-academic-labels.json` 核对五篇 PDF 的哈希。取 Transformer 第 1、3、4、6 页和其余四篇的第 1 页。每个页面分别导出四个单页副本，设置固有旋转 0、90、180、270 度，保留原始内容流和裁剪框。文件名使用 `<样本名>-<从 1 开始的页码>-<0 至 3 的转数>.pdf`。样本名见 `tests/mask-regions.js`，例如 `1706.03762-1-0.pdf` 和 `alexnet-1-3.pdf`。不要在同一文档重复插入四个相同页面，否则重复边缘检测会将相同的脚注判作页眉页脚。

```sh
export PDFX_ROTATED_PAGES=/path/to/isolated/single-pages
export PDFX_RASTER_DIR="$(mktemp -d)"
export PDFX_BOOKTABS_DIR="$PDFX_RASTER_DIR/booktabs" PDFX_TALL_DIR="$PDFX_RASTER_DIR/tall"
export PDFX_SPARSE_DIR="$PDFX_RASTER_DIR/sparse"
export PDFX_MIXED_DIR="$PDFX_RASTER_DIR/mixed" PDFX_SEPARATORS_DIR="$PDFX_RASTER_DIR/separators"
cargo test --offline --locked -p pdfx-pdf-worker --test index -- _graphics sparse_span
cargo test --offline --locked -p pdfx-pdf-worker --test index export_rotated_papers -- --ignored
PDFX_TEST_SCREENSHOTS="$PDFX_RASTER_DIR" node_modules/.bin/vitest run tests/translate-browser.test.mjs -t 'preserves real PDFium|protects a .*PDFium booktabs|translates prose between PDFium'
```

原生测试保存 PDFium 位图、字形、行框和译文候选，并检查缓存重开。Chrome 在真实 Reader 中使用相同位图缩放生成瓦片，以离线中文模拟缓存回复。每种视图保存原文、只留遮罩、正常译文、解除行内裁切和恢复裁切五张图。每次切换都等待字体就绪与两次动画帧回调，核对行框、字号和换行方式。解除与恢复裁切两张图各自与正常译文逐像素比较。测试区域独立标注于原文，不依赖译文候选。白纸区的每一个非白原文像素都参与残墨检查，按单独投影的原始横线与邮箱像素扣除相邻内容。逐像素比较图表、公式和脚注线，对照解除裁切前后译文，并检查每段都有中文字形、每行都有遮罩。临时目录含原文和整页截图，不能提交到仓库。
