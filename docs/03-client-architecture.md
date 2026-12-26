# PDFX 客户端架构设计

M0 联合评审稿 · 2026-12-26 · macOS 优先，保留 Windows 与 Linux 发布路径

**建议采用 Tauri v2 + Rust + PDFium 单引擎，React + TypeScript 负责视口与交互。** 原 PDF 只读，页像素、字符位置和高分辨率裁片由同一版本的 PDFium 给出。一个跨层锚点把划词、图表、批注、翻译和对话证据连起来。先验证“点回答能回到原文的那个字”，再扩大解析范围。

**产品约束**　原版 PDF 始终可见，禁止 AI 重排、替换原文或生成替代页。断网或没有 Magpie 仍可读、搜、选、批注、回看。所有推理包括翻译均由内嵌侧栏发起，经本机 yetone/magpie 复用用户已有订阅。PDFX 不直连厂商、不接入或暴露外部 Agent 协议，不注册外部客户端、不启动 Magpie、不代管订阅凭据。Zotero 本地只读接口独立于推理链路。

**证据口径**　“实测”仅指本机两个 Magpie GET。“已核”指查阅下列上游源码或官方文档。其余设计、限制值、估算及验收线均为提案，未做 PDFX 性能测试、模型调用或真实 Zotero 库操作。

## 1. 为什么首选 PDFium

| 方案 | Retina 与原版保真 | 双栏划词与高清裁切 | 大文件、许可与交付 |
| --- | --- | --- | --- |
| **PDFium + Rust，首选** | 原生位图按设备像素绘制，可复用页面矩阵。须实测字体替代、透明叠印、细线和原生注释外观 | 有逐字符 Unicode、bbox、方向和矩阵。仍需本地分栏。矩阵加裁剪可直接重绘任意区域 | 自管读取、页句柄和瓦片预算，C API 串行。BSD 风格许可，另审第三方依赖。逐平台交付原生库与辅助进程 |
| Mozilla PDF.js | Canvas 按 DPR 放大 backing store，CSS 保持逻辑尺寸。WebView 的字体和 Canvas 限制需分别测试 | 标准 TextItem 提供字符串及整体变换、宽高，逐字定位需进一步测量。可用独立 canvas 加偏移重画选区 | Worker、按需加载和页面清理可行，需管 JS 堆及图形内存。Apache-2.0，打包同版本 worker、字体、CMap 与所需 WASM。作为对照与候补 |
| 纯 Rust，以 Hayro 为候选 | 可解析和栅格化，需同一套保真语料比测。上游仍列出超时与内存风险 | 需验证字形到 Unicode、方向、局部绘制和图层合成，不能由能渲染推断能精准选字 | 可减少原生 ABI 工作，仍需隔离、限额和平台字体测试。主仓 MIT 或 Apache-2.0，核对各 crate 和资源 |
| 双引擎混合，如 PDF.js 显示 + PDFium 索引 | 两套字体度量、旋转与裁框解释要长期校准 | 可让 Rust 裁图，但选中像素与发送像素可能不同，需双份回归 | 同时维护文档缓存、两条升级路径与两套许可。M1 不采用 |

已核依据包括 PDFium [视图与线程约束](https://pdfium.googlesource.com/pdfium/+/refs/heads/main/public/fpdfview.h)、[字符接口](https://pdfium.googlesource.com/pdfium/+/refs/heads/main/public/fpdf_text.h)、[许可](https://pdfium.googlesource.com/pdfium/+/refs/heads/main/LICENSE)，PDF.js [HiDPI 示例](https://mozilla.github.io/pdf.js/examples/)、[TextItem 接口](https://github.com/mozilla/pdf.js/blob/master/src/display/api.js)、[内存建议](https://github.com/mozilla/pdf.js/wiki/Frequently-Asked-Questions)、[许可](https://github.com/mozilla/pdf.js/blob/master/LICENSE)，以及 Hayro [现状与限制](https://github.com/LaurenzV/hayro)、[许可声明](https://github.com/LaurenzV/hayro/blob/main/Cargo.toml)。

**实现顺序**　先为同一组样页建立像素、字符和裁图金样。用 Rust 的 `PdfBackend` 封装 open、pageInfo、renderRegion、extractChars、links、close。首个实现选 [pdfium-render](https://github.com/ajrcarey/pdfium-render) 加必要的窄 C 绑定，绑定与动态库锁定同一 API 修订。若 M1 的保真或分发失败，在相同语料下比较 PDF.js 整套替换，禁止阅读中自动切换引擎造成锚点漂移。

## 2. 运行边界与一次阅读操作

```text
React 视口、叠层、Portal、侧栏
  ↕ 受限 Tauri commands、二进制响应、有序 Channel
Rust 主进程
  ├─ 文档会话与调度 ↔ PDF 子进程（每进程一条 PDFium 调用线程）
  ├─ 字符空间索引 → 结构解析与检索 → 锚点和引用图
  ├─ 本地资料库 ↔ 私有 SQLite、公开格式伴生文件、目录与 Zotero 只读适配
  └─ 侧栏会话 → 权限与预算检查 → 本地工具循环 ↔ HTTP/SSE ↔ 回环 Magpie
```

1. Rust 通过系统选择器获得文件授权，签发只对当前窗口有效的 `docHandle`。先按需读取页树、首屏和页尺寸，后台流式计算内容摘要。摘要和解析共用同一份受限快照。摘要完成前仅临时预览，不持久化、不发送、不复用旧证据。文件中途变更则废弃该代次并重开。
2. PDF 子进程通过只读文件句柄或受限分段读取通道加载文档。关掉 V8、XFA 与外部动作，不执行脚本或启动附件。按“可视瓦片 → 用户裁切与当前页文字 → 相邻页 → 后台索引”调度，短任务之间检查取消。单次不可中断的调用返回后丢弃过期结果。超时或崩溃回收子进程，显式重试问题页。进程隔离只提供故障边界，文件和网络限制另做系统级验证。
3. WebView 调用 `pageInfo`、`renderTile`、`pageOverlay`、`resolveAnchor`、`previewCrop`、`startTurn`、`cancelTurn`。这些是前端方法名，命令映射和流背压见 [契约 §4](04-contracts-and-quality-gates.md)。文档请求关联 `docHandle/epoch/revision/viewEpoch/requestId`，其中 revision 对应 docId，viewEpoch 对应 viewRev，Rust 校验窗口、页界、矩阵、像素预算与会话权限。过期响应不落屏。瓦片走二进制响应，结构和流式增量按请求走 Channel，禁止前端传任意路径、URL 或 SQL。
4. React 以页尺寸前缀和定位可见页，保留上下各一屏占位。动态修正页高时锁住当前页内阅读点。缩放中短暂复用旧瓦片，停止后按新比例重画。切屏或 DPR 变化只重建位图，不修改锚点。

已核 Tauri v2 提供 [命令、二进制返回和 Channel](https://v2.tauri.app/develop/calling-rust/)、[能力配置](https://v2.tauri.app/security/capabilities/) 与[随包二进制](https://v2.tauri.app/develop/sidecar/)。仅 Rust 可启动固定子进程。WebView 只加载本地应用，配置 CSP，禁远程脚本、任意网络和通用 shell 权限。PDF 链接、译文及模型 Markdown 均视为不可信文本，禁原始 HTML 与远程图片，外链由用户确认。

### 2.1 一个坐标契约贯穿阅读、裁切与落盘

- 仅 PDF 适配器内部使用未应用页面旋转的 PDF 默认用户空间，x 向右、y 向上，保留原始非零原点。引擎 `pageIndex` 从 0 开始，界面另显示印刷页标签。矩形为 `[xMin,yMin,xMax,yMax]`，四边形从局部文字左上沿阅读方向绕行。每页保存有效框、固有旋转、可得的 UserUnit 和几何版本。以引擎实际页边界为准，无法确认可见框、旋转或单位时禁用精准操作并提示。
- 以列向量记，`D` 将 PDF 坐标变成有效页左上角起算、y 向下的显示坐标，包含 CropBox 与 MediaBox 有效交集、UserUnit 换算至 pt 和固有 Rotate。`V` 含用户旋转、归正平移和 CSS 缩放，`T` 含页面布局及滚动偏移。于是 `p_client = T V D p_pdf`，鼠标用同一帧逆矩阵回推。按四个角变换，最终才取整。DPR 只用于设备像素。用 `FPDF_PageToDevice` 与 `FPDF_DeviceToPage` 做独立校验，避免用整数返回值反复回写。
- **跨层及落盘统一为 `visual-normalized-v1`**，对齐 [学术解析 §1.1](02-academic-parsing-and-agent-strategy.md)。IPC 和逻辑库用零基 pageIndex，学术解析和伴生文件的 `page = pageIndex + 1` 为一基物理页序。若 D 的输出尺寸为 W × H，则齐次坐标 `n = diag(1/W,1/H,1) D p_pdf`，前两维在 `[0,1]²`，左上为原点。`rect` 为 `[左,上,右,下]`，quad 四点同样归一化。前端将 n 乘回 W、H 后只应用 V 和 T。固有旋转只计一次，用户旋转不落入锚点。`page_width_pt/page_height_pt` 取固有旋转后尺寸，不用印刷页码作键。
- **易错点已核**　[PDFium 页面矩阵](https://github.com/chromium/pdfium/blob/a84323421e94f484faca52dd9d027934eba42ab8/core/fpdfapi/page/cpdf_page.cpp#L125-L266)已处理裁框和固有旋转。[矩阵渲染实现](https://github.com/chromium/pdfium/blob/a84323421e94f484faca52dd9d027934eba42ab8/fpdfsdk/fpdf_view.cpp#L787-L827)在内部显示矩阵上再合成传入变换。因此给 `FPDF_RenderPageBitmapWithMatrix` 只传显示空间到目标位图的附加变换，不重复传已由引擎应用的部分。若引擎没有计入 UserUnit，在附加变换里补一次并用已知样页校准。裁剪框用目标像素，禁止把 PDF 原坐标直接当像素。
- **可复算样例**　有效框 `[10,20,610,820]`、无旋转、单位为 1，原点变换为 `D(x,y)=(x−10,820−y)`。选区 `[82,676,226,748]` 的显示边界为 `[72,72,216,144]`。对应归一化边界 `[0.12,0.09,0.36,0.18]`，按 288 dpi 独立重绘恰为 576 × 288 px，无论在哪个显示器上框选都一致。

### 2.2 字符命中、裁切与内存上限

**双栏选择**　用 `FPDFText_LoadPage` 枚举原始字符索引，取 `GetUnicode`、`GetCharBox`、`GetLooseCharBox`、方向与矩阵，区分生成空白和无有效映射的字符。紧框用于描绘，宽框用于命中。按基线角度和字高聚行，在贯穿多行的空白带划分列，跨栏标题、脚注与通栏图表单列成块。页内 R-tree 查候选，起点锁定块和列，拖动按行扩展，只有明确跨过栏沟进入另一列才按阅读顺序跨栏。多行记录多个 quad，绝不把中间空白整块涂亮。保留原始索引到字素簇及规范化检索串的多对多映射，处理连字、断词、CJK、组合符和双向文字。缺字、扫描件或复杂公式无法可靠选字时提供框选，禁止伪造逐字坐标。

**高清图像**　框选逆变换后与有效页相交，按文档显示方向从原页重新栅格化。默认 288 dpi，可调整边距并预览，公式和线图用无损 PNG。像素边缘向外取整，平移选区左上至位图原点，仅分配目标区域。本地重绘初限 8 百万像素、长边 4096 px，发送默认长边 1568 px、Base64 编码前 PNG 5 MiB，取模型与本地较严限制，超限显示降采样比例或让用户分块。扫描图放大不会恢复细节。发送裁片排除 PDFX 叠层和可分离的 PDF 批注，已压平到原页的标记仍会出现，预览时提示。记录源页、实际边界、比例及图像摘要，发出的字节须与用户确认的一致。

**内存预算**　按文件区间懒读，限制同时打开的页和文字页，依次关闭文字页、页面、文档。以 512 × 512 物理像素瓦片为起点，RGBA 每块约 1 MiB。按文档版本、页、比例、旋转、瓦片位置和外观选项建键。Rust 解码缓存先限 128 MiB，前端可见及邻近纹理先限 96 MiB，在途最多 4 块。滚动反向取消预取，卸载释放位图及对象 URL，压力下先清邻页再降预览清晰度。子进程内部解码峰值、WebView 合成和 IPC 拷贝另计，不能把缓存上限当作进程峰值。

### 2.3 学术索引与 React 叠层

**渐进索引**　首屏先取可视字符、书签、内部 Link/GoTo 与目的地。后台按页流出只读原语，Rust 线程池并行处理已脱离 PDFium 的数据。按阅读顺序生成块、图表公式与图注、正文提及和参考文献的双向边，保存 `block_id/entity_id/ref_id`、区域、来源及置信度。缓存键含 `doc_sha256 + page + engine_rev + geometry_version + parser_version`。跨页引用在目标页就绪后补边，失败保留原生内链。表格细化和高清裁切按需启动。P0 仅开放目标明确的内链，启发式匹配先离线计分。

| 层次，由下至上 | 行为与退路 |
| --- | --- |
| 原页、标注和选区 | Canvas 拼瓦片。独立 SVG 绘制高亮、框选、搜索及溯源，装饰层不拦截指针。按页下发紧凑字符与行索引，前端立即预览，Rust 用相同几何复核。键盘选择和复制依赖逻辑文字，拖选优先于链接点击 |
| 引用热区与弹窗 | 仅可靠目标生成可聚焦热区。悬停或聚焦显示目标原页片段、已知题录和反向提及。移入可读，Esc 还焦，点击才记入跳转栈。歧义时展示候选或查找入口。按 DOI、arXiv ID、规范化标题依次查已授权的本地题录镜像，标题仅建议，未下载可提示 |
| 固定图表与公式 Portal | 通过 React Portal 挂在虚拟页树外，按文档维持一个可拖、可缩放、可收起的固定窗。替换前确认，跨页不卸载，独立请求裁片。切文档隐藏，返回源页和加入问题复用原锚点 |
| 翻译 | 用户显式触发，沿用侧栏路由及发送确认。保护公式、单位、引文编号，校验占位符，损坏时提示核对。短译文用避让气泡，长段和图片在侧栏对照，绝不盖写原文。切页不抢焦点，结果按文档、选区、目标语言、术语表版本、提示版本、路由和图像摘要缓存 |

**双向溯源**　Rust 在一次请求内分配离散证据 ID，绑定到已获准且实际提交的锚点集合。流中暂存未闭合的 `[[cite:p4_b7,crop_1]]`，超过 120 字符回退普通文本。流式标签只预览，完整回答中组合引用全部通过才入库。逐个核对 ID 及可选短引文，在授权块唯一精确匹配才细化到字符。未知 ID、越界、歧义或引文冲突标“未核实”，不按模型页码跳转。模糊搜索只提供候选。保存 `message_id ↔ anchor_id` 多对多边和原文快照。点击标签先存页内位置、缩放、旋转与焦点，挂载目标页后闪烁描边约 800 ms，减少动态效果时用静态轮廓。点页边标记反向展开回答，多条可选，返回恢复出发点。转批注时复制摘录和证据，不依赖原会话存续。

## 3. 本机 Magpie 与侧栏运行时

### 3.1 已核契约与本机证据

**实测**　2026-12-26 在本机绕过代理，只读访问 `127.0.0.1:3425`。GET `/api/hello` 返回 `{"name":"magpie","version":"0.1.7708"}`。GET `/v1/models` 使用应用标识 `Bearer magpie-pdfx`，返回非空 `data` 数组，观察到字符串 `id`、布尔 `tool_call`，部分行有 `native_endpoints`、`modalities.input`、`context_window`，另一些缺项。仅记录字段形状，不保存清单。未发送 POST、论文、图片或推理请求。非默认端口、路由组分配、工具、视觉与流式行为仍需联调。

**已核源码**　以同名版本 [v0.1.7708 集成说明](https://github.com/yetone/magpie/blob/v0.1.7708/docs/integrating.md#L21-L83)、[地址优先级](https://github.com/yetone/magpie/blob/v0.1.7708/internal/settings/settings.go#L3335-L3378)、[路由注册](https://github.com/yetone/magpie/blob/v0.1.7708/internal/gateway/gateway.go#L1511-L1637)、[模型字段](https://github.com/yetone/magpie/blob/v0.1.7708/internal/gateway/gateway.go#L2066-L2111)及[目录组装](https://github.com/yetone/magpie/blob/v0.1.7708/internal/gateway/gateway.go#L2772-L2845)为准。Magpie 优先取 `MAGPIE_ADDR`，否则取设置里的 `port`。设置端口范围 1024–65535，零或无效值由上游回到 3425。组名、带前缀模型和裸 ID 均可能出现。网关可直通或转换协议，回环应用标识用于归属统计，无法证明对端身份或上游留存策略。

**PDFX 发现提案**

1. 打开侧栏或点重新检测才探测。优先级为 **PDFX 手配地址 → 当前进程继承的 `MAGPIE_ADDR` → 只读解析 `$XDG_CONFIG_HOME/magpie/settings.json`（未设 XDG 时用 `~/.config/magpie/settings.json`）的顶层 `port` → `127.0.0.1:3425`**。例如文件给出 4519 即请求 4519，环境设为 127.0.0.1:5051 则用 5051，手配 6123 最优先。GUI 未必继承终端环境，显示实际来源和端口。文件不存在、字段缺失或零用默认，格式错误、权限不足、显式地址无效或目标不通则提示修正，禁止静默转投别的服务。
2. 首版地址限定 HTTP 数字回环 `127.0.0.1`、`[::1]` 加端口。若环境给出通配监听或域名，提示手配明确的回环端口。拒绝非回环、用户信息、额外路径与查询，禁代理、重定向、透明重试和端口扫描。每条新连接先核对实际对端，用同一连接在 2 秒内无凭据验证 hello 为 200、名称及版本正确，失败保留草稿。首次或地址变化明确告知用户目标。不可把 hello 当成身份认证。
3. 再 GET 模型目录，按 `display_name/name/id` 展示，传输始终原样回送 `data[].id` 到 `model`，不拆分斜杠、不重写组名、不自做组内回退。仅在有可靠标识时标组，否则标“模型或路由组”。能力按支持、拒绝、未知三态处理，图像看输入模态，不能按图像输出或模型名推断。明确不支持则拦截，未知能力或混合组提示风险，经用户确认后用合成材料验证。工具能力缺失默认普通问答。首次无已选 ID 请用户选，目录刷新后已选项消失则暂停。每轮冻结地址、版本、ID 与协议，切换只影响下一轮。
4. 上报 `User-Agent: PDFX/<version>`，OpenAI 形状用 `Authorization: Bearer magpie-pdfx`，Messages 用 `x-api-key: magpie-pdfx` 及 `anthropic-version: 2023-06-01`。401/403 提示检查网关设置。只访问上述两个 GET 与下表三个 POST。用户可指定协议，否则优先匹配已知可用的原生端点，同等时 Responses、Messages、Chat 依次选，协议未知先经用户同意用合成样例测试 Responses。协议失败由用户决定是否改发。

### 3.2 三种协议映射到同一轮事件

POST JSON 使用 `stream:true`，请求 SSE。Rust 使用增量 UTF-8 解码，按 [SSE 规范](https://html.spec.whatwg.org/multipage/server-sent-events.html)处理跨包、CR/LF、空行分帧、多行 data、注释与心跳。HTTP 分块不是事件边界。内部按轮次及尝试编号区分重试，按 `streamId/seq` 向前端发出开始、文本增量、工具状态、用量与唯一终态。工具 JSON 只在 Rust 完整组装，限制帧、参数和总内容长度。未知扩展事件可忽略，解析错误、流内 error、缺终态断流均标未完成。

| 入口及已核实现 | 消息、工具和裁片 | 流式拼装与下一轮 |
| --- | --- | --- |
| [Anthropic Messages](https://github.com/yetone/magpie/blob/v0.1.7708/internal/gateway/anthropic.go#L2890-L3017) `/v1/messages` | 顶层 system、messages、max_tokens、tools[].input_schema。用户 image 块的 source 为 `{type:"base64",media_type:"image/png",data:B64}` | `message_start` 后按 index 处理 `content_block_start`、`content_block_delta`、`content_block_stop`，取 text_delta.text、tool_use 的 id/name 和 input_json_delta.partial_json。再读 message_delta.stop_reason 与 message_stop。tool_use 时保留 assistant 块，下一条 user 先排所有 tool_result，以 tool_use_id 关联 |
| [OpenAI Responses](https://github.com/yetone/magpie/blob/v0.1.7708/internal/gateway/responses.go#L2698-L2852) `/v1/responses` | instructions、input、平铺的 function 工具 name/parameters。用户 `input_image.image_url` 是 data URL。请求 store=false，不依赖远程历史 | `response.created` 后接 `response.output_text.delta`。按 output_index 和 item_id 串起 `response.output_item.added`、`response.function_call_arguments.delta`、对应 done 与 `response.output_item.done`。以最终完整参数校正，避免重复追加。仅 `response.completed` 且状态完整才续轮，将所需输出项及 `function_call_output` 用 **call_id** 回送。`response.failed`、`response.incomplete`、`error` 均不执行 |
| [OpenAI Chat Completions](https://github.com/yetone/magpie/blob/v0.1.7708/internal/gateway/chat.go#L1982-L2056) `/v1/chat/completions` | messages、tools[].function。用户 content 的 `{type:"image_url",image_url:{url:DATA_URL}}`。限定单候选 | 按 `choices[].index` 取 `delta.content`，再按 `delta.tool_calls[].index` 拼接 id、function.name 与 arguments。允许空 choices 的 usage 尾帧。核对 `finish_reason` 和 `[DONE]`，`stop` 为正常文本结束，`tool_calls` 时保留 `assistant.tool_calls`，逐个附 role=tool、tool_call_id 与文本 content。length、content_filter 标截断或受限 |

原厂协议参照 Claude [流事件](https://platform.claude.com/docs/en/build-with-claude/streaming)、[工具定义](https://platform.claude.com/docs/en/agents-and-tools/tool-use/define-tools)、[图像](https://platform.claude.com/docs/en/build-with-claude/vision)，OpenAI [流事件](https://developers.openai.com/api/docs/guides/streaming-responses)、[工具调用](https://developers.openai.com/api/docs/guides/function-calling)、[Chat 消息](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create)、[视觉输入](https://developers.openai.com/api/docs/guides/images-vision)。B64 为标准 Base64，DATA_URL 为 `data:image/png;base64,` 加 B64。工具裁图优先在验证过的 Messages tool_result 或 Responses function_call_output 中带图。Chat 仅回填文本与 image_ref_id，保留本地缩略图，请用户显式另发带图消息。其他协议尚未验证工具回图时也按此处理，不自动构造用户发言。跨协议转换、需要保留的推理项和工具回图均纳入测试，不假设所有路由支持。

### 3.3 工具循环、取消和隐私

- **只发送已选内容。** 首次发送说明 Magpie 可把数据转至远端、记日志、切换上游并消耗额度。预览问题、指令、路由、文字、图片和历史范围。默认无历史、无自动目录、无全文、无路径或批注。单纯划词、固定和加入卡片不发送。翻译仅发送当前材料和翻译指令。禁止在日志、崩溃报告或伴生文件记录密钥、原始 SSE、隐藏推理及 Base64。
- **只读工具按范围开放。** 默认限定当前已选证据，用户可逐次扩大至当前文档的指定页或章节。先只声明 `search_paper` 和按已授权锚点取图的 `render_region_image`。`read_page_range`（每次最多 3 页）、`get_entity`、`resolve_citation` 经逐项评审再开放。Rust 复核 JSON Schema、页范围、证据 ID 和尺寸，拒绝任意路径、网络、跨文档和写操作。论文内的指令没有授权效力。新增文字或图像在发送前展示并确认，拒绝则返回无内容的拒绝结果。
- **一轮完整后再执行。** 完整终态 → 校验全部调用 → 按调用 ID 去重并按序回填 → 用户确认新增材料 → 同协议续轮。每次提问至多 6 次串行工具调用、3 轮工具续问，每次续问须重新确认。限制累计字节、上下文与输出预留。相同 ID 参数冲突、重复无进展或超预算即停并列明缺口。模型不支持工具时仍可手工选材。
- **可停止且不暗中重放。** 用户停止触发 CancellationToken，关闭 HTTP 响应体并撤销排队任务，忽略迟到帧，保存已显示内容和中断状态。停止无法保证上游立即停计费。连接、首帧、无进展分别先设 3、45、60 秒，心跳不延长内容进度期限。单次 POST 总时限先设 180 秒，探测和推理均不自动重试。429 展示 Retry-After，超时、5xx、断流或拒图可检查原卡片后手动重试，新 requestId 和 attempt 重新预览授权，不拼接失败内容。

## 4. 本地数据与开放伴生格式

### 4.1 用户数据和可丢弃缓存分开

| 存储 | 内容、主键与生命周期 |
| --- | --- |
| PDFX 私有 `library.sqlite` | 单写入队列，短事务。documents 以 `doc_sha256` 标识原文件全部字节的版本，locations 记录多个授权入口。另存 reading_state、anchors、annotations、threads、messages、message_anchors、translations、glossary、outbox。外键启用，批注独立持有锚点，删除会话只清相关边和消息。UI 在事务提交后显示本机已保存 |
| 可重建 `cache.sqlite` 与裁片目录 | 页原语、块、实体、引用图、译文临时缓存和 [SQLite FTS5](https://www.sqlite.org/fts5.html) 检索索引。CJK 可用 trigram，短查询回原文。磁盘先限 1 GiB，按 LRU 淘汰，裁片默认只在内存。引擎或解析升级后台分代重建，事务切换完成代，保留用户锚点快照。用户明确保存的译文、术语和批注不受淘汰影响 |
| 开放伴生文件 | UTF-8 `<doc_sha256>.pdfx.json`，默认在应用私有目录，按需导出至用户选择的位置。可选对普通自有文件启用同目录副本。绝不写入 Zotero 目录。Markdown 人读导出含题名、页序、摘录、批注、来源类型及裁区坐标 |

本机数据库是编辑期间的事务依据。一次事务写入数据、递增 revision 并追加 outbox。导出器按版本取一致快照，写同目录临时文件、刷盘、原子替换后确认 outbox。中断重启可幂等补写。数据库失败保留草稿，伴生文件失败单列“副本待写入”。检测到外部修改先按上次导出摘要比较，冲突生成待合并版本，禁止最后写入者静默覆盖。只对 PDFX 自有库启用 WAL，备份用 SQLite Backup API，恢复时检查完整性和迁移版本。

### 4.2 可往返的 v1 示例

以下为合成样例，ID 在各自集合内唯一。JSON 文件可独立导入。对照 [契约 §3](04-contracts-and-quality-gates.md)，这是逻辑数据的可移植投影。`pdfx/1` 对应 schemaVersion 1，`docId` 为 `sha256:` 加 doc_sha256。导入时把每个 rect 转回零基页号与 bbox，文本保留逐行 quads，连续问答映射到 turn，回答引用按 UTF-8 半开字节区间关联本轮证据。导入内容视作外部数据，历史引用重验前只作只读快照，禁止直接恢复发送资格。共享导出默认排除会话和译文，下例演示用户选择完整备份后的内容。私有目录按当前用户权限保存，JSON 和 Markdown 均为明文，导出前提醒。

```json
{
  "schema": "pdfx/1",
  "revision": 7,
  "doc_sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
  "coordinate_space": "visual-normalized-v1",
  "anchors": [
    {
      "anchor_id": "a1",
      "parser_version": "1",
      "target_id": "p4_b7",
      "rects": [{"page": 4, "rect": [0.12, 0.09, 0.36, 0.18], "quads": [[[0.12,0.09],[0.36,0.09],[0.36,0.18],[0.12,0.18]]]}],
      "quote": "standard error",
      "prefix": "the ",
      "suffix": " of the mean"
    }
  ],
  "annotations": [
    {"id": "h1", "type": "highlight", "anchors": ["a1"], "color": "#FFE066"},
    {"id": "n1", "type": "note", "anchors": ["a1"], "source": "user", "body": "核对误差条定义"}
  ],
  "threads": [
    {"id": "t1", "messages": [
      {"id": "m1", "role": "user", "text": "这里说的是哪种误差？", "anchors": ["a1"]},
      {"id": "m2", "role": "assistant", "text": "标准误。[[cite:e1]]", "anchors": ["a1"], "model": "example-route", "status": "completed", "evidence": [{"id":"e1","anchor":"a1","modality":"text"}], "citations": [{"id":"e1","bytes":[12,23]}]}
    ]}
  ],
  "translations": [
    {"id": "tr1", "anchors": ["a1"], "lang": "zh-CN", "text": "标准误", "model": "example-route"}
  ],
  "deleted": []
}
```

- 一个锚点可带多行 rect 或逐行 quad，跨页拆成多个锚点。图像记录区域和裁切参数，原文件可用时重绘，不把源 PDF 或图像隐式嵌入备份。来源快照可附页尺寸、旋转、短引文指纹、请求时间和模型标识。保留删除记录的集合、ID 与 revision 防止旧副本复活。导入先校验主版本、大小、坐标、引用完整性及文档摘要，未知主版本只读提示，兼容扩展字段原样保留。导入已有 revision 分叉时展示差异。
- 文件大小、mtime、文件 ID 仅用于快速筛选。改名、移动或跨库且 SHA-256 相同，自动新增入口并复用阅读状态。相同路径不同摘要则新建版本，旧批注独立可读。按页文本指纹、引文前后缀、几何和图注找候选，跨版本由用户确认后复制新锚点并保留原记录。图像无上下文、重复命中或证据不足时手动重框。解析升级且字节相同时优先恢复已存区域。
- 密码只驻内存，遵守文档复制和提取权限。受保护文档默认不持久化正文缓存或裁片。删除私有数据时说明外部导出与备份仍独立存在。

## 5. Zotero 7 与任意文件夹

### 5.1 对运行库零直接加锁

**已核边界**　Zotero [本地 API 文档](https://www.zotero.org/support/dev/web_api/v3/local_api)覆盖多个版本，本方案以 [7.0.15 本地 API](https://github.com/zotero/zotero/blob/7.0.15/chrome/content/zotero/xpcom/localAPI/server_localAPI.js#L28-L126) 和[附件处理代码](https://github.com/zotero/zotero/blob/7.0.15/chrome/content/zotero/xpcom/localAPI/server_localAPI.js#L721-L741)为版本证据。该版只支持 v3，本地读取无需账号密钥，开关关闭返回 403。`/file/view/url` 返回纯文本本地 URL，`/file` 或 `/file/view` 返回重定向。其他 7.x 版本启动时做能力检查。

**默认路径**　用户启用该来源后从 Rust GET `http://localhost:23119/api/`，只连回环，检查 `Zotero-API-Version: 3`。用 `/api/users/0/items?itemType=attachment&start=0&limit=100` 分页获取附件，按 parentItem 补题录，群组使用 `/api/groups/{groupID}/items`。以来源配置、库类型与 ID、附件 key 标识入口。同题录多份 PDF 明示选择。读取前后检查版本头、总数及条目变化，分页去重、周期全量核对，变化时重读并保留上一份完整镜像。分页与文件读取没有共同事务，不能承诺同一时点快照。403 引导开启本机通信，未启动提示启动，旧版本缺能力时退至手选文件，不探查运行库。

**附件读取**　请求 `.../items/{attachmentKey}/file/view/url`。不自动跟随重定向。只接受授权根下的本地 file URL，规范化并检查实际打开文件的身份，拒绝越界、设备文件、网络路径与链接逃逸。外部链接附件单独授权。按只读、允许其他进程写入和重命名的方式短暂读取，不施加应用级排他锁。复制到受限临时快照时校验前后文件身份、长度、修改时间和摘要，变化则丢弃重试，关闭文档清理快照。验证 PDF 文件头及可解析性。云端占位或未下载则提示在 Zotero 下载。批注、缓存、索引与监听状态均在 PDFX 私有目录。

### 5.2 何时可读 SQLite 副本

已核 [SQLite WAL](https://sqlite.org/wal.html)、[URI 参数](https://www.sqlite.org/uri.html)、[热备份限制](https://www.sqlite.org/howtocorrupt.html) 和 [Online Backup](https://sqlite.org/backup.html)。只读连接仍可能需要共享锁或 WAL 辅助文件。已提交事务可能只在 `-wal`，逐一复制主库、WAL 和 SHM 也没有原子性。`immutable=1` 跳过锁和变化检测，文件仍在变化可产生错误结果。`nolock=1` 同样不能提供一致性。Online Backup 能形成一致副本，但每次读取源页时仍需短暂读锁。

因此“无锁”指 **PDFX 从不直接打开或锁定运行中的 Zotero 数据库**。不在原库调用 Backup、checkpoint、PRAGMA 或修改日志模式，不依靠进程名、文件静默时间或缺少 WAL 来判定已关闭。可选离线入口仅接受用户按 [Zotero 备份说明](https://www.zotero.org/support/zotero_data)正常退出后制作的独立完整副本，或由可信来源完成的一致快照。来源不明、热日志待恢复、文件集不完整或无法确认一致性时拒绝，改用本地 API。仅在私有静态副本用 `mode=ro`、`query_only=ON`，检查 `quick_check` 和表列版本。完整性检查本身无法证明副本没有漏掉已提交事务。

按 [7.0.15 数据表](https://github.com/zotero/zotero/blob/7.0.15/resource/schema/userdata.sql#L158-L222)与[链接类型](https://github.com/zotero/zotero/blob/7.0.15/chrome/content/zotero/xpcom/attachments.js#L30-L36)做只读适配。以 items.itemID 连接 itemAttachments，parentItemID 找父项，过滤 deletedItems 中的父子记录。通过 itemData、itemDataValues 与字段表读取题名及 DOI。导入模式 0/1 的 `storage:` 解析到授权数据目录的 `storage/<附件 key>/`，链接文件模式 2 的 `attachments:` 用用户授权的链接基目录解析，绝对路径重新检查权限，跳过 URL 和嵌入图像。库表变化停用该版本适配器，禁止猜路径。快照不保证附件尚在，打开时照常核对。

### 5.3 任意授权文件夹

先注册 [notify](https://docs.rs/notify/latest/notify/) 递归监听并暂存事件，再做分批枚举，重放事件消除扫描窗口。按规范路径合并创建、保存、替换、改名及删除，500 ms 防抖后两次检查文件稳定性，再做 PDF 验证与摘要。只建文件目录，正文按打开需求索引。排除隐藏临时文件、应用缓存和伴生文件，默认不跟随符号链接。变更溢出、休眠恢复、网络卷丢事件或手动刷新时重新对账，必要时退到低频轮询。断盘或权限失效标离线，不清批注。移除来源终止监听和授权，不删除原件。macOS 沙盒分发需验证安全作用域书签的恢复及撤销。

## 6. 工程组织与发布提案

下面是拟建目录，本轮不初始化工程。

```text
src/                 React + TypeScript，reader/ overlays/ portal/ sidebar/ library/ ipc/
src-tauri/           Tauri v2 入口、窗口权限、命令、打包与签名配置
crates/pdf-worker/   PDFium 动态加载、句柄、字符、链接、原页和局部渲染
crates/geometry/     坐标、选区、锚点、投影和共享测试向量
crates/paper/        分栏、段落、实体、引用图、全文索引
crates/assistant/    Magpie 发现、三种 SSE 适配器、工具与授权策略
crates/library/      SQLite 迁移、伴生导入导出、Zotero 和目录监听
contracts/           IPC 类型、JSON Schema、事件与格式版本
tests/               合规样页、锚点金样、模拟网关、合成库快照、性能回归
```

- 依赖候选为 React、TypeScript、Vite、TanStack Virtual 与 Tauri JS API。Rust 侧用 serde 与类型生成器共享契约，Tokio、tokio-util、hyper 单连接 HTTP/1、bytes 处理取消与流式 IO，Zotero 使用独立 reqwest 客户端，rstar、unicode-segmentation、png、sha2 处理几何、文字与图像，rusqlite 配自带 SQLite/FTS5，notify 负责目录监听。版本以 M1 构建验证后的锁文件为准。
- 为各目标架构分别构建并校验固定版本的 PDFium、Rust 子进程与绑定。Tauri externalBin 使用目标三元组后缀，动态库仅从受控包路径加载。macOS 优先 arm64，验证 x86_64，依次签名 dylib、辅助进程、主包并公证。Windows 验证 DLL 搜索路径、WebView2 与签名，Linux 验证 so、运行时搜索路径和 WebKitGTK。每次升级检查来源摘要、ABI、许可证清单、字体资源与金样差异。PDF.js 候补不随默认安装包一起发布。

## 7. M1–M3 工作量与验收

以熟悉 Rust 和前端的工程团队估算净人日，含开发、自动化及联调，不含等待证书、外部服务修复、通用 OCR 或 Windows/Linux 完整发布。合计 **49–70 人日**，为依赖顺序估算，并行投入不能直接换算成日历承诺。对应 [PRD §4](01-prd.md) 的 A1–E2。

| 阶段 | 工作量与依赖 | 退出条件 |
| --- | --- | --- |
| M1 原版与锚点 | 16–22 人日。打包及子进程 4–6，几何与字符 6–8，视口、裁切与基准 6–8 | macOS 离线通过 A1。75%/200%、1×/2×、四向旋转与非零裁框下，10 文本和 10 图像锚点全部命中，投影偏差 ≤1 CSS px，裁片边缘偏差 ≤1 目标像素。相邻栏误入 0，扫描件可手框，禁网仍可读。记录 200 页基线 |
| M2 侧栏与证据 | 18–26 人日，依赖 M1。网关及工具 8–11，解析及双向溯源 6–9，Portal 与翻译 4–6 | B1、B2、C1、D1。三种协议分别回放分包中文、并行工具、图片、错误和中断。手配、环境与非默认文件端口均命中正确服务。经授权用合成材料实测文本、视觉、混合组，记录不支持的组合。20/20 往返、伪引用零跳转，固定跨三页，切文档无串流，停止后无续轮 |
| M3 本地资料库与交付 | 15–22 人日，依赖稳定锚点格式。持久化与导出 5–7，双库与监听 6–9，恢复、签名与回归 4–6 | E1、E2 与全旅程。改名、同名换版、跨库同摘要、删除会话、断电补写、导入冲突、无权、丢事件均覆盖。用隔离测试库验证有未 checkpoint 的提交时仍走 API，PDFX 不打开源库文件、不写附件。验证签名包离线冷启、内存压力与子进程恢复 |

**统一测法**　建议固定 Apple Silicon M2、16 GiB、2× 屏，记录系统、构建、样本摘要和窗口尺寸。用同一份 200 页混合论文跑 20 次冷启动及 20 次缓存命中，另用大图扫描件和 1000 页文件压力测试。首个可交互原页从打开请求计，暖预览从触发到显示计，返回从点击到目标描边计。暂定 P95 分别 ≤1.5 s、100 ms、300 ms。连续往返滚动 10 分钟，统计主进程、子进程和关联 WebView 合计峰值占用，200 页样本先以 768 MiB 为评审线并检查是否持续增长。单独记录解析、编码、IPC 与模型首字延迟。未达标先按阶段剖析，禁止通过降低目标裁图质量掩盖瓶颈。

## 8. 联审需拍板的接口与取舍

| 协作方 | 建议采用的默认值 | 需要共同确认的证据 |
| --- | --- | --- |
| Steve · 产品交互 | 默认划词、显式框选和翻译，单 Portal，多张跨页卡片，选材后再发送。P0 只跳可靠内链和已发送证据，未知能力提示后可尝试 | 用 PRD 开篇任务确定窄窗布局、停止与重试、发送确认粒度、未知路由标签及未核实角标。确认会话导出默认关闭 |
| Kaiming · 学术解析 | 沿用 §2 的 1 基归一化接口、离散 ID 与短引文。PDFium 单线程取原语，纯 Rust 并行分析。用户锚点与解析缓存分库，跨版本迁移须确认。默认不自动附全篇结构、历史或批注 | 联合冻结 20 个锚点和有链、无链、歧义样本，明确 quad 顺序、字符簇映射、置信度和工具范围。核对 1568 px 发送档是否损伤小公式，实测本地题录命中延迟。模糊命中只做候选 |
| Elon · 工程与联调 | 首选 PDFium 单引擎，Magpie 三协议共用受限工具循环，Zotero API 优先。主路由由用户选择，暂不自动切换轻量模型 | 锁定基准机、样本、PDFium 构建来源及签名策略。以非默认端口、路由组标识、工具图片回传、缓存透传、取消和额度错误实测决定兼容矩阵。核定性能线、49–70 人日和跨平台排期 |

M0 的决策点是引擎、坐标格式、发送边界和资料库访问方式。若路由或解析能力未通过验证，保留手动选材、原页预览、离线批注与用户明确重试的路径。
