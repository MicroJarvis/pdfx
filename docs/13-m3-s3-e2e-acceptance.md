# PDFX #23 · M3-S3 全链路回归与黄金集

2026-12-29 R2 开发验证，直接父提交为 R1 `6b1a7813cc6dbf7a33886be173b4f682f7bad279`。里程碑基线 `fea41982e2e02ffca22b55811e85b0d4c0e2de60`，分支 `MicroJarvis/m3-s3-e2e-golden-acceptance`。按 [PRD 第 4 节](01-prd.md)、[契约第 8 节](04-contracts-and-quality-gates.md) 和 [学术评测口径](07-academic-benchmark.md) 标注分母与层级。本文记录开发实测，独立复核和发布决策另行进行。

## 离线复跑

在仓库根目录执行。环境为 macOS 27.3 arm64、DPR 2 的图形会话、Python 3.11.2、Cargo 1.100.1、Node 25.8.1、npm 11.19.1、Swift、Clang、sqlite3。预先按仓库说明准备 Cargo 和 npm 缓存、`npm ci --no-fund`、本地 Chrome 或 chrome-headless-shell，以及已通过校验的 PDFium 8179。默认使用 `~/Library/Caches/com.microjarvis.pdfx/pdfium-8179-mac-arm64/lib/libpdfium.dylib`。无需登录、用户文件、运行中的 Zotero 或 Magpie。

```sh
python3 -B tests/acceptance/run.py
```

入口重新编译 release worker、前端和带 reader-trace 的调试宿主。私有宿主旁的 worker 与 release 构建逐字节同摘要。原生阅读、选区、裁图、索引、库和存储通过生产路径运行。调试代码负责固定样本授权、非抢焦点的 WKWebView 驱动和退出检查。Chrome 用真实组件和布局，IPC 边界用确定性响应。Rust 测试进程直接调用生产函数，另有真实 TCP 回环。三层各自有断言，不能把 Chrome 夹具当成原生 IPC 实证。

第一行给出新证据目录。查 `exits.tsv`、各阶段同名日志、`vitest.json`、`home/gold/score.json`、逐篇 JSON 与 PNG、`library/rows.json`、`before.json` 和 `after.json`。失败返回非零，只有全部完成且保全一致才打印 PASS。Python 禁用断言、缺浏览器、Vitest 跳过、输入漂移、子进程失败或超时均阻断。HOME、TMPDIR、WebView、SQLite、目录监听、Zotero 存储和路由配置均隔离。复跑不访问真实网关。内置的在线翻译测试不在离线入口内。

## 24 份独立输入与实测

全部为新编的可重建学术短文、长文和难例。前轮临时目录没有可核验原件，未采用外部论文或历史解析结果。题名、作者、会刊、年份与观测均为测试数据，不代表实际出版记录。每份的真值、完整 SHA-256、字节数、页数、转角、链接和退化类型见 [gold.json](../tests/acceptance/gold.json)。[排版生成器](../tests/acceptance/fixtures.py) 只创建新文件并设为只读。正文 Helvetica、等宽标尺 Courier、指定 Unicode 映射、扫描图像或缺映射 Type0 按样本生成。[评分器](../tests/acceptance/score.py) 独立按 PDF 用户空间坐标、字距、裁边、旋转和人工文本标签算期望。各行列出三字段实测、目录来源、绑定方式和实体命中数。

| ID · 领域 | 版式 / 页数 | 第一作者 / 期刊会议或分类 / 年份 | 目录 / 引文 / 实体或降级 | SHA-256 前缀 |
|---|---|---|---|---|
| 01 · vision | double / 4 | Mira Chen / CVPR / 2023 | 书签 / 内链 / 2 | `38399d15e081` |
| 02 · linguistics | double / 4 | Anna Weber / ACL / 2021 | 版面 / 规则 / 2 | `6b9f6e162873` |
| 03 · ecology | double / 4 | Tom Lake / Nature / 2022 | 版面 / 内链 / 2 | `25797c3f8ce5` |
| 04 · robotics | double / 4 | Ravi Patel / ICRA / 2020 | 书签 / 规则 / 2 | `dc59984b1280` |
| 05 · economics | double / 4 | Eva Lin / Science / 2019 | 版面 / 内链 / 2 | `e61e72666de5` |
| 06 · astronomy | double / 4 | Alan Moore / Journal of Spectroscopy / 2024 | 版面 / 规则 / 2 | `be7bf91aa7bf` |
| 07 · networks | double / 4 | Emil Diaz / SOSP / 2023 | 书签 / 内链 / 2 | `14ce291fe263` |
| 08 · statistics | double / 4 | Olga Fox / JMLR / 2022 | 版面 / 规则 / 2 | `f9247d5102ed` |
| 09 · physics | math / 4 | Jean Noel / arXiv (physics.optics) / 2024 | 版面 / 内链 / 15 | `648eae9d1388` |
| 10 · algebra | math / 4 | Wen Luo / arXiv (math.NA) / 2025 | 书签 / 规则 / 15 | `21a86dbc9b15` |
| 11 · materials | table / 4 | Lisa Stone / Science / 2018 | 版面 / 内链 / 4 | `f421029c4618` |
| 12 · geography | table / 4 | Leo Snow / Nature / 2020 | 版面 / 规则 / 4 | `d2a513a4ff4a` |
| 13 · optics | rotate / 4 | Sarah Ito / Journal of Spectroscopy / 2021 | 书签 / 内链 / 2 | `2ecb5d7a0d3a` |
| 14 · graphics | rotate / 4 | Yan Wu / SIGGRAPH Asia / 2022 | 版面 / 规则 / 2 | `c8cfef50f60e` |
| 15 · geology | rotate / 4 | Paul Mills / Science / 2017 | 版面 / 内链 / 2 | `391a658542b7` |
| 16 · history | review / 4 | Ian Shaw / ICDAR / 2024 | 书签 / 规则 / 2 | `7631b2dd2eaa` |
| 17 · acoustics | review / 4 | Maria Vega / Science / 2019 | 版面 / 内链 / 2 | `fb686a485f3a` |
| 18 · hydrology | nolink / 4 | Sun Lee / Nature / 2023 | 版面 / 规则 / 2 | `de80388f88d6` |
| 19 · education | nolink / 4 | Rosa Martin / Science / 2022 | 书签 / 规则 / 2 | `845c290dc2a6` |
| 20 · transport | mixed200 / 200 | Sam Green / KDD / 2024 | 结构 LIMIT | `5df8b0a92d2d` |
| 21 · systems | long1000 / 1000 | Omar Hassan / OSDI / 2025 | 结构 LIMIT | `d3a3bcd99c0c` |
| 22 · archives | scan / 1 | 三项留空 | Scan | `834140d9031f` |
| 23 · cartography | missing / 1 | 三项留空 | Corrupted | `9d54c4ca5844` |
| 24 · typography | corrupt / 1 | 三项留空 | Corrupted | `92936d02ba22` |

### 分母、误差与门槛

| 指标 | 实测 | 断言和边界 |
|---|---|---|
| 文字和阅读顺序 | 首页 223/223 行精确命中，顺序 21/21。双栏左列三行选取 8/8，右列混入 0 | 8 篇各 23 行，另 13 篇各 3 行。内容流刻意交错，要求左后右。200/1000 页均等到全页索引提交，仅对标注行计准确率 |
| 多语言、审稿行号 | 法语和西语重音 8/8，中文、ﬁ 展开及组合重音 7/7，剥离行号后 36/36 行保留 | 02–08 的 ToUnicode 测文字映射，不评价中文替代字体外观。13–16 的第二页 UserUnit 分别为 0.5、1.25、1.5、2，均覆盖四向旋转与裁边 |
| 目录 | 57/57 个标题、页与来源一致，书签 21、回退 36 | 19 篇可用结构，每篇 3 个指定标题。按目标召回，未声明任意论文的目录精度 |
| 引用 | 内链 TP/FP/FN 为 9/0/0，规则 10/0/0，均 P=R=F1=1 | 对比 0.99 / 0.92，余量 0.01 / 0.08。要求唯一双向边、正确页及作者年份、置信度 ≥0.75 |
| 图、跨页表、公式 | 19/19、4/4、45/45，合计 68/68，最小 IoU 0.864058 | 同编号续表按页计，ID 各自可解析。页、类型、编号、题注须匹配，置信度 ≥0.75，IoU ≥0.50，召回比 95% 高 5 个百分点 |
| 文献库 | 第一作者、会刊或 arXiv 分类、年份分别覆盖 21/21，命中各 21/21。全体每项覆盖 21/24 即 87.5%，其余 3/24 明确留空 | 逐篇直接提取和 #37 旧条目 SQLite 回填分别核对，同一旧索引占位文字 `Indexed quasar with no byline` 回填后仍可用 `quasar` 一次查回 24/24 条，仅验证旧索引保留。无值时不得猜测 |
| 降级 | 20、21 两篇文字索引完整，学术结构明确返回 LIMIT。22–24 为 Scan、Corrupted、Corrupted | 2 篇超过 100 页结构上限，3 篇无可靠文字，共 5 篇结构不适用。后三篇要求空文字、无伪引用或实体，允许手动框图。8192² 大图扫描与纯扫描合用 22，另跑 #21 扫描夹具 |
| 离散 ID | 10 文本 + 10 区域，注册、正查、反查、进程重启后伴随文件回读均 20/20，错页与无效跳转 0 | 精确 docId、epoch、页、ID 和 `visual-normalized-v1`。文本与独立字框 IoU ≥0.75，区域归一化边差 ≤1e−9，伴随文件一基页码 |
| 几何 | 10,000 组往返 P95 1.876e−16，最大 9.4892e−16。960 组 CSS P95 2.274e−13、最大 4.548e−13，位图 P95 0.5、最大 0.887502 px | 往返上限 1e−9。20 目标 × 4 旋转 × 4 缩放 × 3 DPR。CSS 和目标位图上限各 1 px，最紧余量约 0.112498 px。额外旋转为固定画布回放，非产品旋转按钮。10 张 288 dpi 红色标尺实图四边最大误差 0 px |
| 原件 | 24 份黄金输入 + 31 份仓内 PDF + 1 份万页夹具，56/56 字节摘要和纳秒 mtime 一致 | 一键入口前后逐件比对。Zotero 每方向 4 个隔离文件及 #21 动态输入另查。只在私有副本上移动或改名 |

## PRD §4 七场景矩阵

| 编号 | 可执行路径 | 实测与验收边界 |
|---|---|---|
| A1 | `corpus`、`reference`、WK 的 rotations / units / long / index / offline | CoreGraphics 对比 PDFium 的 6 个双栏、图、表和公式区域，1× 和 2× 各一次。8 个左栏段落无串栏。75% 与 200% 将同一原页矩形送至 288 dpi 裁图，两张 240×180 解码像素一致，主符号、上标、下标均有墨迹，无 UI 图层。WK 核验旋转、适宽、页序、万页翻转，15 页冷开至缓存重开 |
| B1 | `matrix.rs`、`translate-browser`、`zotero-smoke`、原生 Agent 测试 | 左侧栏、离线发现及恢复、纯文本拦截、截图一次授权。停止后问题与卡片保留，忙时禁用切槽，手动重试切轻量槽且新 ID。授权裁图与出站逐字节相等。思考过程默认折叠可展开，工具事件检查见下表 |
| B2 | `golden.rs`、`anchors-write/read`、`project.mjs`、Chrome B2 | 10 份旋转裁边 PDF 的 20 个真实 ID 完成双向核验和持久化重开。Chrome 新会话未点回答，直接滚到第 2 页先选 image1，再选 text0，两次均核对问题、证据、对应回答焦点、来源按钮可见性及滚动位置。另用 10 页各两个页底目标验证 UI，20/20 高亮在视口内、反查对应回答并精确返回起点，20 个伪造标记不可点。两次进程验证的是保存的批注锚点，旧会话授权不会自动恢复 |
| C1 | Chrome `citation-portal-browser`、WK offline | 真实指针与键盘验证短悬停、移入、关闭、低置信与歧义禁跳、引用跳回原滚动及缩放。冷索引先返回 BUSY，提交后可预览。固定公式跨第 1 至 5 页，始终一个窗口，返回第 3 页原偏移。无内链可手动框选固定。WK 对 01 实际内链核对目标作者条目并固定 Figure 1 |
| D1 | Chrome D1、原址与双栏页面套件、Rust `translate::tests` | 短句、40 句长段、确认图片都收到完成结果，关闭后三次滚动差 0 CSS px，阈值 1 px。切文档、离开视口和旧 epoch 的迟到结果隔离。三协议翻译、术语表增删改、SQLite 命中零请求和仅关联段落失效分别断言 |
| E1 | WK `zotero-smoke.mjs`、原生 annotations / library / zotero、Chrome 六列检索 | 文件夹与 Zotero 7 API 回环双向起步，各创建、重启、重开，共 6 个应用进程。蓝粉高亮、绿色区域、回答转批注和 Markdown 伴随文件共 4 条，检查回答证据和一基页码。同摘要共享、不同版本隔离，移动改名按摘要恢复。每方向 15 次 Zotero GET、0 写，文件观察哨兵 0，模型 POST 恰 2 次。另验目录新增、六列、检索、编辑和进度重开 |
| E2 | WK offline、`offline_reader`、Chrome annotations、原生存储故障测试 | 无服务时本地开 01、点击内链、固定、划词、保存 Markdown 并从隔离目录读取导出内容。五次阅读启动合计网关 TCP 连接 0。保存失败保留草稿并显示告警，坏数据、过期写及中断不得损坏已提交版本 |

**视觉差异。** 初版将所有墨迹外边沿直接当作几何线，03 第 3 页 Courier 公式的轮廓最大差为 2 px（1×）和 3 px（2×），未达到逐轮廓 1 px。该字体未嵌入。按契约 §8.1 单列字形差，保留原始边差，按 16 pt、600/1000 em 的独立排版逐个检查非空字格，并验证两引擎墨迹中心差 ≤1 CSS px。余下五区边差最大为 0 / 1 px。额外的 960 个几何样本与 288 dpi 标尺保持原始门槛。这里的 1×、2× 是两种输出栅格，实际 WK 屏幕是 DPR 2。未据此推断所有字体、透明度与任意注释外观均一致。

## Magpie 与安全

### 离线 TCP 实证

`gateway.py` 只在 127.0.0.1 申请新端口，拒绝 3425。R1 开发复测端口 55071，R2 复跑的随机端口见入口标准输出，协议共用一次假服务拒绝、一次真实格式的目录回读。每条新连接先发无授权头、无 Cookie、无正文的 hello，合计 32 次，目录 1 次，模型 POST 30 次。非回环地址在解析阶段拒绝，不建立外连。保存再加载主力与轻量配置，每格仅 5 次 POST，覆盖探测、读页、无工具总结、取消、首帧超时。客户端禁止自动重放。

| 协议 | 主力 / 轻量 | 合成视觉探测和授权截图 | 工具、思考、增量与证据 | 终态 |
|---|---|---|---|---|
| Anthropic Messages | 5 / 5 POST | image，探测和原图分离 | tool_use → tool_result，2 个回答增量 | 两槽各 completed、cancelled、timeout |
| OpenAI Responses | 5 / 5 POST | input_image，逐字节校验 | function_call_arguments → function_call_output，2 个回答增量 | 同上 |
| OpenAI Chat | 5 / 5 POST | image_url，逐字节校验 | tool_calls → tool，2 个回答增量 | 同上 |

- 每格限制一次 `read_page_range`，要求中间思考、一次 pending 和 result、后续关闭工具、按序增量和唯一终态。每格 2 个有效证据准确解析，1 个伪造 ID 无快照。缺确认或缺授权 ID 均在发送前失败。取消只见首增量并丢弃迟到帧。6 个静默连接均达到生产超时并断开，R1 实测 45.038–45.060 秒，R2 实测见 `protocols.log`，断言区间 [45,55) 秒。
- 三协议轻量翻译另测成功、停止、换文档和断流。状态机固定种子 1,000 次乱序，取消、提交、写失败分别胜出 308、348、344 次，唯一终态 1,000/1,000。UI 折叠与事件回放分层验证，没有在每一个协议上操作原生窗口。
- #21 扫描与缺映射降级，注入载体仅使用无害合成内容。10 个调用、14 个 POST、4 个允许、6 个拒绝、4 项有效证据与 12 项拒绝，越界读取 0，正对照读取 1。另跑万页和 36 万字形压力用例。保留 #22 轨迹账本和负对照、#25 适宽及 #37 回填和字段边界断言。

### 真实本机观察（仅 R1，R2 按委托离线复跑）

开发过程中通过正常的本机发现入口连接默认回环端口 3425，hello 版本 0.1.7938，模型目录 37 条。仅主力槽已配置，走 OpenAI Responses。以只读 01 首页独立合成句子的 288 dpi 裁片做一次图文识别，裁片 SHA-256 为 `57b52a41bb283f84ed8011533797985dd893fc8b40ca0c884877415991b22606`。未在提示中给答案。首增量 6.174 s、总耗时 6.196 s、6 个文本增量，completed 且转写精确一致。未保留原始对话或目录，未改设置。此为开发阶段单次观察。真实非默认端口、混合组、另两协议、工具回填、手动停止、翻译和签名包联调均未测，不以离线结果替代。

## R1 发现、修复与复核

| 首次观察 | 定向变更及复测 |
|---|---|
| 窄数字导致 [1 ] 和公式编号断开，19 篇标注引用未确认，公式漏检。参考文献年份出现 201 5，标题 Notes 被当成姓氏 | 限制推断间隙合并范围，保留显式空格和大间隙，识别姓氏后的题名边界。19 条引用及作者年份、45 条公式均通过。升至 paper-7，旧缓存重建后再验暖命中 |
| 同编号续表复用 ID，后页会解析到前页。ICRA、ICDAR 缺失 | 保留首 ID，跨页重复项增加页后缀。4 个表位置分别核查。补会刊缩写和正例，旧库回填逐字段比对 |
| 停止后问题变空。引用仅滚到页首，页底目标 0 越出视口，同页反查默认首条 | 仅恢复当前未成功流的问题，截图仍需再次授权。按视觉框中心定位，保留回答和返回位置，验证 20 次同页反查 |
| 新增 WK 冷开 01 等待内链失败。原生字段为 captionBbox，TS 只识别 captionBBox，且首查可能早于提交 | 对字段作严格归一化，冲突或非法框拒绝。索引完成后再读结构。IPC 单测、冷启动 Chrome 与真实 WK 重测 |
| 调试宿主索引 IO_FAILED。新增 Markdown 探针首次读到标题节点而非正文 | 调试索引采用独立目录，冷开与缓存重开均为 15/15。查实际 Markdown 节点及伴随文件的摘要、原文和页码 |

## R2 退回项与对照

[补充夹具和故障对照](../tests/acceptance/controls.py) 在一键入口内执行。25–32 借用 18 的无内链版式，独立指定页眉、参考文献和预期，生成到私有 `home/variants`。只读 8 份的保全清单为 `variants-before.json` 和 `variants-after.json`，单独统计，不计入黄金集分母。以下为开发复测。

| 退回项 | 修前观察与修后实测 |
|---|---|
| 姓氏和绑定 | 同一 `Notes on shapes` 题名下，R1 将 Alice Stone 误读为 notes，同时确认 [1]。R2 得到 stone 和 2015。8/8 补充样本的姓氏、独立年份、正文 [1] 和反向边均匹配。单测另验完整名、复姓、缩写、倒置、多作者、断行、题名词与错年不绑定。旧 paper-7 索引冷重建，paper-8 暖命中 |
| 出版证据 | R1 将 ICRA 2024 dataset、ICDAR 2019 dataset 当成出处和年份，后接 description 才留空。R2 在 6/6 资源标签中两字段都留空，Published in ICRA 2024 和 Proceedings of ICDAR 2019 两例均提取正确。另验大小写、标点、相邻词与普通会刊年 |
| B2 页边反查 | R1 两次直点均定位 text0。R2 多条按问题列出，点击所选回答，单条仍直达。见上方 B2 交互断言。真实指针由 Chrome 驱动，问题及反查 IPC 为合成夹具 |
| 逐篇报告 | R1 表中 17 行各多 1，共 85。R2 逐行比对 24 行的身份、版式、页数、三字段、目录、引用、实体数或降级状态及摘要前缀。实测总和 68，与各类型独立期望及汇总相符。两行增减相抵、缺行、重复、错降级、错总计各退出 1 |
| 退化与快照 | R1 评分器接受 22 的伪文献，评分和投影均接受首个文字快照 epoch 2。R2 要求 22–24 的 references 严格为空数组。每个新宿主的独立打开轮次为 1，Rust 检查解析和解析后回查，TS 以固定轮次核验，Python 逐锚点比对。正常评分、投影、Rust 回放均退出 0。仅注入伪文献时评分退出 1，仅将首个 epoch 从 1 改到 2 时三者依次退出 1、1、101 |

每个负例只改新临时副本，要求对应退出码和预期断言原因同时命中，见 `controls.log`。Rust 回放与现场解析使用同一轮次断言。负例不覆盖原始实测结果。

## 交付检查

同一洁净提交串行执行以下九项，再运行上方一键命令。逐项退出码、耗时、最终提交和远端一致性在仓外按提交记录，避免把前一版 SHA 当作本版证据。

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
npm ci --no-fund
npm run typecheck
npm test
npm run build
cargo build --release --locked -p pdfx-pdf-worker
npm run tauri -- build --no-bundle
```

本项覆盖功能回归。未重新执行 #22 全时长性能与内存基准、全套发布故障强杀轮次、跨平台验证、签名公证、用户研究及独立复核。合成语料的命中率不能外推为真实出版物总体准确率。
