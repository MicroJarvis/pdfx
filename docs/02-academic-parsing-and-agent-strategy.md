# PDFX 学术版面解析与内置 Agent 分析策略设计方案

> **文档编号**：`docs/02-academic-parsing-and-agent-strategy.md`  
> **阶段**：M0 四方联合设计  
> **负责方**：Kaiming（学术解析与 AI/Agent 策略）  
> **状态**：Draft v1.0（待与 Steve / Jeff / Elon 联合评审收敛）

---

## 0. 文档定位与锁定基线对齐

本文档围绕 PDFX 已锁定的五项立项基线，定义 **原版坐标级学术版面解析引擎**、**内置 Agent 上下文工程与省 Token 策略**、**双向溯源锚点协议（Bidirectional Grounding）**、**非侵入式学术翻译策略** 以及 **难例降级边界**。

### 0.1 严格遵循的基线约束
1. **坚决保持原版 PDF 样式**：绝不做 AI 流式重排（Reflow）；所有解析、翻译、溯源、引用弹窗与悬浮 Portal 均以**原版页面上的透明语义覆盖层（Semantic Overlay）**与侧栏形态存在。
2. **桌面本地优先（Tauri + Rust + PDFium/pdf.js）**：95% 以上主流数字原生学术 PDF（arXiv / CVPR / ICCV / NeurIPS / ICLR / ACL / IEEE / ACM / Springer / Nature）的版面与引用解析在 Rust 核心本地确定性完成，零云端依赖、零 GPU 强依赖、零解析期 LLM Token 消耗。
3. **内置 Agent 经本机 Magpie 网关转发**：全部 LLM 调用（文本、流式、Tool Calling、多模态图像输入）均通过用户本机 `yetone/magpie` 网关复用已有订阅（Anthropic Messages / OpenAI Responses & Chat），MVP 阶段不引入外部 Agent 协议。
4. **服务 MVP 五项核心能力**：精准划词与框选截图喂 Agent、双向溯源定位高亮、零打断引用弹窗与图表/公式悬浮 Portal、非侵入式翻译辅助、本地批注持久化与 Zotero/本地文件夹联动。

### 0.2 总体数据流架构

```mermaid
flowchart LR
    PDF["原版 PDF 文件"] --> PDFium["Rust + PDFium 原语提取层\n(CharBox / Font / Drawing / Link / Outline)"]
    PDFium --> Parser["本地学术版面解析器\n(阅读顺序 / 段落 / Citation / 图表公式 / TOC)"]
    Parser --> Index[("本地语义索引 & SQLite 缓存\n(按 doc_sha256 + parser_ver)")]

    Index --> Overlay["原版 PDF 语义覆盖层\n(精准划词 / 引用弹窗 / 悬浮 Portal / 脉冲高亮)"]
    Index --> Ctx["Agent 上下文组装器\n(L0 稳定前缀 + L1 视口/选区/高清裁切)"]
    Overlay -->|划词 / 框选 / Pin| Ctx

    Ctx --> Magpie["本机 Magpie 网关\n(Anthropic Messages / OpenAI Responses & Chat)"]
    Magpie -->|Tool Calling| Tools["本地只读工具集\n(read_section / search / render_region_image 等)"]
    Tools --> Index
    Tools --> PDFium
    Tools --> Magpie

    Magpie -->|流式回答 + [[cite:...]] 锚点| Grounder["双向溯源解析器\n(4 级容错定位回退)"]
    Grounder --> Overlay
```

---

## 1. 原版坐标级学术版面解析方案

### 1.1 统一规范坐标系与渐进索引分层

为避免 PDFium（左下角原点、PDF Point 单位、页面 `/Rotate` 属性）与前端 Canvas/DOM（左上角原点、CSS Pixel、Retina DPR 缩放）之间的坐标漂移，全系统强制统一使用 **Canonical Normalized Coordinate（规范归一化坐标）**：

```json
{
  "page": 4,
  "page_width_pt": 612.0,
  "page_height_pt": 792.0,
  "rotation_deg": 0,
  "rect": [0.0821, 0.2140, 0.4815, 0.2983]
}
```

- `page`：1-based 逻辑页码。
- `rect`：`[x0, y0, x1, y1]`，均以**视觉正向（已应用 `/Rotate` 旋转后）**的左上角为原点，归一化至 `[0.0, 1.0]` 区间。前端渲染与后端裁切均由同一套几何转换函数映射，确保缩放、旋转、DPI 变化下零偏移。

**三级渐进索引策略（保证开篇即读、不阻塞主线程）**：
- **Tier 0（开文档 < 30ms）**：读取文档哈希、页数与尺寸、PDF 内置 `/Outlines`、以及当前视口 `±2` 页的字符与 `/Link` 注释，立刻支持原版渲染与精准划词。
- **Tier 1（后台异步 < 200ms，针对典型 15 页论文）**：全页并行执行阅读顺序重建、段落划分、自动 TOC、图表/公式定位、文末 References 解析与全文 Citation 绑定，结果异步落盘至本地 SQLite 缓存（二次打开 < 10ms 直接命中）。
- **Tier 2（按需触发）**：高清区域光栅化裁切（用于悬浮 Portal 或喂图给 Agent）、表格网格结构化还原、低质量/扫描页降级处理。

---

### 1.2 原语提取层：充分挖掘 PDF 内部“隐藏金矿”

Rust 侧基于 PDFium 提取每一页的四类底层原语，而非仅提取纯文本流：
1. **字符与字形原语**：字符 Unicode、精确/宽松字符框（`CharBox`）、基线 `baseline_y`、字体名与字号（`font_name`, `font_size`）、字重/斜体标记、**数学字体判定**（如 `CMMI`/`CMSY`/`CMEX`/`MTMI`/`STIX`/`CambriaMath` 等，用于区分公式变量、数学幂次上标与文献引用上标）。
2. **PDF 内部链接注释（`/Link` Annotations）**：同时提取内部 `GoTo` 目标坐标（Destination Page + XYZ）与外部 `URI`。**绝大多数现代 LaTeX 学术论文开启了 `hyperref`，文中 `[12]`、`Fig. 3`、`Eq. (4)` 与目标位置之间本身就有精确坐标链接**——这是本地解析器最高精度的免费强信号。
3. **图形与矢量路径原语**：内嵌位图对象（`ImageObject`）BBox、水平/垂直矢量线条（用于识别 `booktabs` 表格的 `toprule`/`midrule`/`bottomrule`、脚注分割线、算法伪代码边框）以及矢量图形聚类区域（识别 TikZ / Matplotlib / Illustrator 导出的矢量图）。
4. **文档结构原语**：内置书签 `/Outlines`、PDF 元数据（Title/Author/DOI）。

---

### 1.3 双栏/混排阅读顺序与段落边界重建（根治跨栏划词错乱）

#### 1.3.1 页眉、页脚、行号与边注剥离（Noise Masking）
学术 PDF 划词与复制最常见的污染源是页眉标题、页码、arXiv 左侧竖排时间戳以及 CVPR/ICLR 审稿版的边栏行号（`001..540`）。
- **跨页重复区域检测**：统计连续页面在顶部 `y < 0.08`、底部 `y > 0.92` 及左右边缘 `x < 0.06` / `x > 0.94` 出现的高频重复文本块或单调递增短数字列。
- **分类打标而非物理删除**：将识别出的行号、页眉、页脚、arXiv 水印标记为 `role: "margin_artifact"`，默认排除在正文阅读流、复制文本和常规 Agent 上下文之外；但保留行号坐标映射，以便审稿/精读时支持按行号定位（如“查看第 245 行”）。

#### 1.3.2 混合递归版面切分（Hybrid Band-First XY-Cut）
直接对整页做传统 XY-Cut 容易被首页双栏顶部的通栏标题/Abstract 或跨越双栏底部的 `figure*`/`table*` 干扰。PDFX 采用 **Band-First（水平条带优先）+ 中缝检测**策略：
1. **Line 聚类**：按 `baseline_y` 容差（`0.35 * median_font_size`）与水平间隙聚合字符为 `Word` 和 `LineSegment`，修复连字（`fi/fl/ffi`）并记录每个字符的原坐标。
2. **通栏元素切分 Band**：找出宽度超过页面正文区 `62%` 且横跨页面中轴线的元素（如 Title、Author、Abstract、跨栏 `figure*`/`table*`、双栏通底 Footnote 分割线），将页面切分为若干互不重叠的水平 Band。
3. **Band 内中缝检测（Gutter Detection）**：对每个非通栏 Band 计算 X 轴水平投影直方图，寻找宽度大于 `1.5 * median_font_size` 且垂直穿透该 Band 主体文本区的空白槽（Gutter），自适应识别 **单栏 / 双栏 / 三栏 / 不对称边注排版**。
4. **阅读顺序生成**：按 Band 自上而下 → Band 内栏位从左到右 → 栏内 Line 自上而下排序，建立全页确定的逻辑字符流 `reading_stream` 与双向映射表 `reading_char_idx ↔ (page, line_id, char_rect)`。

#### 1.3.3 段落边界与断词修复
- **段落切分特征融合**：统计文档正文众数行距 `median_line_gap` 与栏宽 `col_width`。当满足以下任一组合条件时触发新段：
  - 垂直行距超过 `1.35 * median_line_gap`；
  - 下一行存在显著首行缩进（`indent ∈ [0.8em, 3.0em]`）且非居中/公式块；
  - 上一行右端明显未满（短于栏宽 `82%`）且以句末标点（`.`、`?`、`!`、`:`）结束；
  - 字体样式发生突变（如正文切入加粗段落标题 `\paragraph{...}`）。
- **行尾连字符无损修复**：检测行尾 `-` / `‐` / `­`（Soft Hyphen）：区分真实复合词（如 `end-to-end`、`self-attention`，通过全文词频统计 + 常见前缀词表判定）与排版断词（如 `repre-\nsentation` → `representation`）。**关键要求**：逻辑文本（供搜索、翻译、Agent 读取）输出拼接后的干净词，但字符坐标映射表同时保留跨两行的两段 `rect`，确保高亮与选区严丝合缝。
- **跨栏划词体验**：前端选区不依赖 PDF 原始绘制顺序的 DOM Selection，而是将鼠标起止点 `(start_xy, end_xy)` 投影到 Rust 构建的 `reading_stream` 索引区间 `[i, j]`，自动输出精准的连续阅读选区；同时支持按住 `Option/Alt` 切换矩形自由选区（用于表格单列复制或复杂排版）。

---

### 1.4 文中引用标记到 References 条目解析与零打断弹窗

#### Phase A：References 区块定位与条目结构化解析
1. **区块定位**：匹配顶层标题 `References` / `Bibliography` / `Works Cited` / `参考文献`，将其后连续页面纳入参考文献区；若遇到后续同级标题（如 `Appendix` / `Supplementary Material` / `A. Proofs`），自动截断终点，避免误吞附录。
2. **条目切分（兼容主流学术样式）**：
   - **编号型（IEEE / CVPR / Springer / Nature）**：检测左边界对齐或悬挂缩进的 `[1]`、`1.`、`1 ` 单调递增序列（允许少量因 OCR/排版跳号，结合缩进兜底）。
   - **Author-Year 悬挂缩进型（NeurIPS / ICML / ACL / APA）**：检测条目首行左探（`x0_first < x0_cont - 0.5em`）或条目间显著段间距，结合首行作者名+年份正则切分。
3. **本地元数据抽取**：Rust 规则/状态机解析器从每条 `raw_text` 中提取 `ref_key`、`authors[]`、`first_author_surname`、`year`（含 `2024a/b` 后缀）、`title`、`venue`、`doi`、`arxiv_id`、`url`（优先吸收该条目矩形内附带的 PDF `/URI` 链接），并记录该条目在原版 PDF 中的 `rects[]`（支持跨栏、跨页条目）。

#### Phase B：正文 Citation Mention 双轨绑定
- **轨道 1（黄金轨道，优先级最高）：PDF `/Link` GoTo 逆向绑定**
  - 检查正文区每个内部 `/Link` 注释，若其目标坐标 `(dest_page, dest_y)` 落在某个已解析的 `ReferenceEntry` 附近（容差 `±1.5` 行高），直接建立 `Mention → ReferenceEntry` 强绑定（`confidence = 0.99`）。
  - 对于区间引用如 `[1-4]` 中 `1` 和 `4` 各自带 Link 的情况，自动按数值区间补齐中间条目 `2, 3`。
- **轨道 2（规则与启发式轨道，覆盖无 `hyperref` PDF）**：
  - **Numeric 样式**：匹配 `[12]`、`[1, 3, 5]`、`[1–4, 7]`，展开区间；对于 Nature/Science 风格**上标数字引用**，严格要求满足四重约束：`font_size < 0.78 * body_size` + `baseline_y` 高于同行基线 + 位于非数学字体区 + 非紧跟运算符/变量（防止将 $x^2$ 或脚注编号误判为文献引用）。
  - **Author-Year 样式**：匹配 `(Vaswani et al., 2017)`、`He et al. (2016a, b)`、`(Dosovitskiy et al., 2021; Liu et al., 2022)`，拆分多篇并行引用后，用 `(normalized_surname, year, letter_suffix, second_author_hint)` 对 `ReferenceEntry` 列表打分匹配（做 Unicode 变音符归一化如 `Müller → muller`、处理复姓如 `van der Maaten`）。
- **置信度门控**：低于 `0.75` 置信度的模糊匹配不绑定交互弹窗，宁缺毋滥，避免弹出错误文献破坏信任。

#### 零打断引用弹窗数据契约
解析阶段同时产出反向索引 `ref_id → mentions[]`，点击/悬停文中引用标记时零延迟弹出卡片，包含：
- 标题、作者、年份、发表会议/期刊、DOI/arXiv 外链；
- 本文引用统计与快捷跳转（例如：`本文共引用 4 次：§1 (P.1)、§2.1 (P.2)、§4.2 (P.7)`）；
- 快捷操作：`跳转至文末原位`、`复制 BibTeX`、`让 Agent 解释本文为何引用这篇`、以及（联动 Zotero 时）`本地库已存在 · 新标签打开`。

---

### 1.5 图表（Figure/Table）与独立公式（Equation）定位、Caption 绑定及高清裁切

#### 1.5.1 Figure / Table / Algorithm 自动定位与 Caption 绑定
采用 **Caption-Anchored Visual Association（标题锚定 + 视觉区域归属）** 策略，比纯视觉目标检测在学术 PDF 上更轻量且精确：
1. **Caption 检测**：识别以 `Fig.` / `Figure` / `Table` / `TABLE` / `Algorithm` / `图` / `表` + 编号（阿拉伯数字、罗马数字、附录字母编号如 `Fig. A.1` / `Table S2`）开头的独立块，结合加粗前缀与略小字号确认完整 Caption 范围（含多行续写）。
2. **视觉内容区归属**：
   - **Figure**：扫描 Caption 紧邻上方（若上方无图且位于页顶则检查下方）直到遇到正文段落或页面边界的区域，聚类该范围内所有 `ImageObject`、矢量路径群以及图内短标签文本（axis ticks、legend、子图标签 `(a) (b)`），求并集外接框 `visual_bbox`，并记录 `full_bbox = union(visual_bbox, caption_bbox)`。
   - **Table**：检测 Caption 下方（或上方）的水平表格线（`toprule`/`bottomrule`）及多列对齐的短单元格文本块，确定 `table_bbox`；在 Tier 2 按需基于列投影与横线分割还原为结构化二维网格（含表头合并单元格推断），供 Agent 做定量分析。
3. **交叉引用绑定**：同 Citation 双轨策略，绑定文中 `Fig. 3` / `Table 2` / `Tab. 2` 到对应 `entity_id`，支撑点击即弹出/聚焦悬浮固定 **Portal**（边看正文边对照图表，无需来回翻页）。

#### 1.5.2 独立公式（Display Equation）定位与视觉优先原则
- **定位特征**：同时综合以下强弱信号打分：
  - 栏右端对齐的公式编号 `(1)`、`(2a)`、`[3]`（极强信号）；
  - 块内数学字体字符或 Unicode 数学运算符比例高，且独立成行、居中或显著缩进；
  - 上下垂直留白大于正文常规行距；
  - 连续多行紧凑排列的数学行（如 LaTeX `align` / `cases` 环境）合并为一个逻辑 `EquationEntity`，保留子行编号映射。
- **核心设计原则——公式绝不盲信 PDF 文本层**：PDF 文本层提取复杂数学公式极易丢失分数线、积分上下限、矩阵结构与根号。因此每个 `EquationEntity` 除保存原始文本线索外，核心资产是其精确 `bbox`（上下左右扩充 `4–6pt` padding），需要 Agent 解析时直接触发高清裁切喂图，用多模态视觉彻底消除公式误读。

#### 1.5.3 高清局部裁切引擎（Portal 与一键喂图底座）
- Rust 侧使用 PDFium 局部变换矩阵直接渲染目标 `bbox` 到离屏 Bitmap（无需渲染整页超大图），响应时间 `< 15ms`：
  - **悬浮 Portal 档位**：`2.0x`（适配 macOS Retina 显示，锐利无锯齿）；
  - **Agent 喂图档位**：公式与文字密集表格采用 **PNG 无损压缩**（杜绝 JPEG 压缩振铃导致下标/小数点模糊），分辨率按内容自适应：`formula` 保证行高对应 `>= 48px`（通常 `2.5x–3.0x`），整张大图限制最长边 `<= 1568px`（对齐主流多模态模型最佳视觉切片分辨率，兼顾清晰度与视觉 Token 成本）。
- 裁切结果写入本地 LRU 磁盘缓存（键：`doc_sha256 + entity_id/rect_hash + preset`）。

---

### 1.6 无内置书签 PDF 的自动目录层级提取（Auto-TOC）

1. **优先复用并增强内置书签**：若 PDF `/Outlines` 存在且有效节点 `>= 3`，直接采用作为目录骨架，并补充每个章节在页内的精确起止 Y 坐标与 `block_id` 范围（形成可按章节精准读取的 `SectionTree`）。
2. **无书签 PDF 本地启发式重建**：
   - 计算全篇正文基线样式 `(body_font_size, body_font_family)`；
   - 筛选候选标题块：非页眉页脚、非图表内文本、独占块、字数 `< 18` 词、不以句末句号结尾（排除 `\paragraph{Title.}` 特殊行内标题另作末级处理），且满足以下至少一项：
     - 匹配标准学术编号文法：`^(\d+(\.\d+)*|[IVXLCDM]+|[A-Z](\.\d+)*)[\.\s]+`；
     - 匹配标准无编号章节关键词：`Abstract`, `Introduction`, `Related Work`, `Background`, `Method(ology)`, `Experiments`, `Discussion`, `Limitations`, `Conclusion(s)`, `Acknowledgements`, `References`, `Appendix`, `Ethics Statement`, `Broader Impact`；
     - 字号显著大于正文（`>= 1.12 * body_size`）或同字号加粗/全大写且上下留白明显大于正文行距。
   - **层级聚类**：优先以编号深度（`1` → L1，`1.1` → L2，`1.1.1` → L3）定级；无编号时按 `(font_size, is_bold, is_all_caps)` 视觉样式降序聚类映射至 L1–L3，并在树节点中记录 `estimated_tokens` 供 Agent 上下文规划使用。

---

## 2. 内置 Agent 上下文构建与省 Token 策略

### 2.1 设计目标：把 Token 花在推理上，而不是重复搬运全文

一篇 15 页含附录的顶会论文全文约 15k–35k text tokens。若每轮问答都将全文硬塞进上下文，不仅迅速消耗用户经 Magpie 复用的订阅额度，还会显著诱发长上下文注意力稀释与跨节数值混淆。

PDFX 采用 **Context-as-a-Viewport + Prompt-Cache-First + Progressive Tool Disclosure（视口优先 + 缓存友好前缀 + 按需工具取证）** 四层架构：

| 层级 | 内容组成 | 典型 Token 预算 | 缓存策略 | 说明 |
| :--- | :--- | :--- | :--- | :--- |
| **L0 稳定前缀** | System Prompt + 工具定义 + 论文元数据卡片（Title/Authors/Abstract）+ **紧凑全文结构地图（Structural Map）** | ~1,200 – 2,200 | **高度稳定（命中 Prompt Cache）** | 仅需 ~800 tokens 的结构地图（所有章节标题/页码/Token 估算 + 全部 Figure/Table/Equation 清单与简短 Caption）即可让 Agent 掌握全篇全局视图，且同一篇论文多轮对话几乎零变化。 |
| **L1 动态焦点** | 当前显式选区（文本+所在完整段+`block_id`）+ 用户框选/附带的高清截图 + 当前视口邻近上下文 + **1-hop 预解析引用** | ~800 – 2,500（+ 图像 Token） | 动态附加在 L0 之后 | 若用户选区包含 `[12]` 或 `Fig. 3`，本地零延迟自动附带该文献元数据或图 Caption，省去一次 Tool Calling 往返。 |
| **L2 按需取证** | Agent 通过 Tool Calling 精准拉取的其他章节正文、搜索命中片段、结构化表格、或现场裁切的高清图 | 按需（单次返回上限 ~1,500 tokens） | 仅保留必要轮次 | 看实验需要核对 Method 超参、看公式需要追踪前文符号定义时，由 Agent 自主按需调取。 |
| **L3 历史压缩** | 多轮对话历史折叠与旧图卸载 | 动态控顶（目标总上下文 < 24k） | 保留最近 N 轮原文 | 超过 2 轮的历史工具大段原文与旧截图自动折叠为轻量占位符（保留结论与 `entity_id/anchor_id`），需要时 Agent 可再调工具取回，彻底杜绝多轮对话图像 Token 滚雪球。 |

### 2.2 Magpie 网关适配与成本护栏

1. **Prompt Caching 显式优化**：
   - 将 L0 内容与 Tool Definitions 严格置于消息最前端并保持字节级确定性（避免在 System Prompt 中放动态时间戳或当前滚动页码！当前视口信息一律放入 L1 User Message 顶部）。
   - 当 Magpie 路由至 Anthropic Messages API 时，自动在 System 尾部与 L0 文档结构地图末尾附加 `cache_control: { "type": "ephemeral" }`；路由至 OpenAI Responses / Chat API 时利用自动前缀缓存。多轮精读同一篇论文可降低 **60%–85%** 输入 Token 成本。
2. **多模态图像回传协议差异适配（关键工程点）**：
   - Anthropic Messages API 与 OpenAI Responses API 原生支持在 `tool_result` 中直接携带图片块；
   - **但 OpenAI Chat Completions API 的 `role: "tool"` 消息仅支持纯文本**。PDFX 的 Magpie 客户端适配层需对此做透明降级：当检测到当前通道为 OpenAI Chat Completions 且工具返回包含图像（如 `render_region_image`）时，先返回带 `image_ref_id` 的文本 `tool` 消息，随后自动紧跟一条内部合成的 `role: "user"` 图像附带消息，确保两套协议下 Agent 都能自主看图。
3. **预算与步数护栏**：
   - 单轮回答默认 `max_tool_steps = 6`（防止死循环烧额度），超过时提示模型基于已有证据作答并告知用户缺口；
   - 侧栏输入框上方展示透明、可点击增删的 **Context Pills（上下文胶囊）**，如：`[当前页 P.4]` `[选区: §3.2]` `[截图: Eq.(4)]` `[全局目录索引]`，让用户清楚知道每次提问消耗了哪些上下文。

---

### 2.3 推荐内置 Agent 工具集（Tool Definitions）

设计原则：**少而精、完全正交、只读无副作用、所有返回文本自动内嵌 `block_id` 方便双向溯源**。MVP 共定义 8 个核心本地工具：

| 工具名 | 核心参数 | 返回内容与设计要点 |
| :--- | :--- | :--- |
| `get_document_outline` | `include_entities?: bool` | 返回完整 `SectionTree`（含 `section_id`, `title`, `pages`, `est_tokens`）及所有 `Figure/Table/Equation/Algorithm` 索引（通常 L0 已内置精简版，此工具用于超长论文展开附录细节）。 |
| `read_section` | `section_id: string`, `offset_block?: int`, `limit_blocks?: int` | 按章节返回按阅读顺序重建的文本块，每块前缀标准 ID（如 `[p4_b7] ...`），支持分页游标防止超长节溢出上下文。 |
| `read_page_range` | `start_page: int`, `end_page: int`（单次上限 3 页） | 返回指定页码范围的带 ID 正文块与页内实体清单，适合用户直接问“第 6 页说了什么”。 |
| `search_paper` | `query: string`, `mode?: "lexical" \| "regex" \| "symbol"`, `section_filter?: string`, `top_k?: int` | 本地 Rust 快速检索（倒排 + 正则 + 数学符号/缩写匹配），返回 Top-K 命中块（带 `block_id` 及前后 1 句上下文），用于符号溯源与关键词查证。 |
| `get_entity` | `entity_id: string`（如 `fig_2`, `tab_1`, `eq_4`） | 返回实体完整 Caption、所在页、表格的结构化 Markdown 还原（若是 Table）、以及**正文所有提及该实体的段落列表（`mentions`）**。 |
| `render_region_image` | `entity_id?: string`, `region?: {page, rect}`, `preset?: "standard" \| "high"` | **多模态核心工具**：由 Rust+PDFium 现场裁切指定实体或坐标区域的高清图并返回给 Agent 视觉分析。当文本层出现公式复杂、图表细节看不清、或检测到 `text_quality == "corrupted"` 时，System Prompt 明确引导 Agent 优先调用此工具！ |
| `resolve_citation` | `ref_ids: string[]`, `include_mentions?: bool` | 批量查询文末 References 完整元数据，及这些文献在本文中被提及的所有上下文段落。 |
| `get_user_annotations` | `scope: "current_page" \| "all"`, `tag?: string` | 读取用户在本文已保存的高亮、批注与当前悬浮固定（Pinned）的 Portal 列表，让 Agent 结合用户的疑问与笔记做针对性解答。 |

---

### 2.4 五类典型科研任务 Prompt 与工作流策略

所有科研任务共享一套底层行为准则：**严禁脱离原文编造实验数值或推导假设；不确定时调用工具查证或直接声明“原文未给出”；关键论断必须附带双向溯源锚点。**

1. **精读导读（Structured Paper Briefing）**
   - **默认注入**：L0（Metadata + Abstract + Structural Map）+ 自动读取 Introduction 末段（Contributions）与 Conclusion。
   - **工具路径**：必要时调用 `get_entity(fig_1)` 查看架构总览图、`get_entity(tab_1)` 查看主实验表。
   - **输出骨架**：① 研究问题与现有痛点 → ② 核心方法洞见（相比 SOTA 的真实增量 Delta）→ ③ 核心实验结论与定量提升 → ④ 论文明确承认或隐藏的局限性。每条附原版锚点。
2. **公式推导与符号溯源（Equation Derivation & Grounding）**
   - **默认注入**：目标公式的高清裁切图（必选）+ 公式所在段及其前后各 1 段正文。
   - **工具路径**：若公式中出现未在当前段定义的符号（如 $\mathcal{L}_{\text{reg}}, \alpha_t$），自动调用 `search_paper(symbol, mode="symbol")` 追查首次定义处；若引用前序公式如 `Eq. (2)`，自动调 `render_region_image("eq_2")`。
   - **输出骨架**：符号含义对照表（附定义处锚点）→ 几何/物理直觉 → 补齐论文跳过的逐步代数推导 → 维度与边界特例检验。
3. **实验表格批判性分析（Critical Table Audit）**
   - **默认注入**：表格高清裁切图 + `get_entity(tab_n)` 的结构化网格与正文讨论段落。
   - **工具路径**：按需检索 `Implementation Details` 与 `Experimental Setup` 段落，核对训练数据、分辨率、参数量、推理耗时是否对齐。
   - **输出骨架**：主结论提炼 → 对比公平性检查（Baseline 设置、硬件/算力开销）→ 消融实验是否闭环支撑核心 Claim → 异常值/未报告指标风险提示。
4. **方法复现拆解（Reproducibility Breakdown）**
   - **默认注入**：Method 章节目录 + 用户选定模块段落。
   - **工具路径**：联动检索 Method、Implementation Details 与 Appendix（超参数表、网络层细节、伪代码 Algorithm）。
   - **输出骨架**：数据流与张量维度变化 → 损失函数全集与权重调度 → 优化器/学习率/训练成本清单 → **Missing Details Checklist（论文未披露、复现需自行补齐的工程细节）**。
5. **跨段 / 跨图表对照（Multi-Anchor Cross-Reference）**
   - **交互支撑**：支持用户在阅读时将多个区域（如 Method 架构图 + 某公式 + Ablation 表）同时加入输入框 Context Pills 一次发问。
   - **输出要求**：强制在回答中通过不同页的锚点显式建立对应关系（如“架构图 `[[cite:fig_2]]` 中的特征融合模块对应公式 `[[cite:eq_5]]`，其在消融表 `[[cite:tab_3]]` 第 3 行带来 +1.8 PSNR 提升”）。

---

## 3. 双向溯源锚点（Bidirectional Grounding）设计

### 3.1 核心原则：离散 ID + 短引文，绝不让 LLM 输出浮点坐标

直接要求 LLM 输出 `[x0, y0, x1, y1]` 浮点坐标存在高幻觉率与高 Token 损耗。PDFX 采用 **Discrete ID + Optional Exact Quote** 协议：

- **输入侧打标**：喂给模型的每个文本块都带紧凑 ID（`[p4_b7]`），每个图表/公式带实体 ID（`fig_2`, `tab_1`, `eq_4`），每个用户框选截图带临时区域 ID（`crop_1`）。
- **输出侧语法**：模型在 Markdown 回答中直接内联输出以下格式：
  - 块级/实体溯源：`[[cite:p4_b7]]`、`[[cite:fig_2]]`、`[[cite:eq_4]]`、`[[cite:crop_1]]`
  - 子句级精确高亮（长段落推荐）：`[[cite:p4_b7|"decouple view-dependent appearance from geometry"]]`（附带 4–12 词原文精确短片段）
  - 组合多源引用：`[[cite:p4_b7, tab_2]]`
- **流式渲染体验**：前端流式解析器遇到 `[[` 时进入轻量缓冲态（最多缓冲 ~120 字符），一旦匹配闭合 `]]` 即刻渲染为极简交互角标（如 `[P.4]`、`[Fig. 2]`），悬停可预览原版局部微缩图或高亮预览，点击则平滑滚动 PDF 至目标位置并触发脉冲高亮动画。

### 3.2 四级容错定位管线（解决跨栏、断行与轻度改写）

用户点击（或消息完成时后台预校验）锚点，Rust 定位引擎执行确定性四级回退：

```mermaid
flowchart TD
    A["解析锚点 (target_id, quote?)"] --> B{"target_id 是否存在?"}
    B -->|是| C{"是否携带 quote 且为文本块?"}
    B -->|否| F["Tier 4: 若有 quote/实体号,\n全文模糊检索兜底"]
    C -->|否| E["Tier 3: 高亮完整 Block / Entity BBox"]
    C -->|是| D1["Tier 1: 规范化文本精确子串匹配\n(去断词连字符/折空白/统一标点)"]
    D1 -->|命中| OK1["映射回字符级多行/跨栏 Rects 并高亮"]
    D1 -->|未命中| D2["Tier 2: 目标块 ±1 邻近块滑动窗口\nNormalized Levenshtein / Token Jaccard >= 0.72"]
    D2 -->|命中| OK2["映射回最佳匹配片段 Rects 并高亮"]
    D2 -->|未命中| E
    F -->|高置信度命中 >= 0.85| OK3["定位到检索命中 Rects"]
    F -->|未命中| FAIL["标灰为未验证定位角标\n禁止误导性错误跳转"]
```

- **跨栏/断行完美还原**：由于 Tier 1 / Tier 2 匹配的逻辑字符串与底层的 `reading_char_idx ↔ char_rect` 保持一一对应，即使命中片段跨越两栏或跨页边界，系统也能精确还原每一行的紧凑高亮矩形组，并自动合并同行相邻字符框。
- **跨会话与版本演进稳定性**：持久化保存的对话与批注锚点，在落库时同步写入解析后的快照坐标与文本指纹：
  ```json
  {
    "anchor_id": "anc_8f3a1c",
    "doc_sha256": "a94c...e12f",
    "parser_version": "0.1.0",
    "target_id": "p4_b7",
    "rects": [{"page": 4, "rect": [0.512, 0.310, 0.918, 0.348]}],
    "quote_fingerprint": "decouple view dependent appearance from geometry"
  }
  ```
  未来解析算法升级导致 `block_id` 编号变化时，仍可直接依据 `rects` 与 `quote_fingerprint` 无损恢复原版高亮。

---

## 4. 非侵入式学术翻译策略

严格恪守“不重排、不篡改原版 PDF”的底线，提供 **划词轻量气泡（Selection Popover）** 与 **侧栏段落对照翻译（Viewport-Aligned Mirror）** 两种零打断形态。

### 4.1 行内/块级公式与引用保护（Math & Citation Shielding）
学术段落翻译最常见的灾难是把公式变量译成中文（如将 `where $c$ is the color` 译成“其中丙是颜色”）或破坏公式符号。
- **预处理占位屏蔽**：在送翻前，依据版面解析层的数学字体标记、行内公式启发式识别、以及已绑定的 Citation/Entity 范围，将保护片段替换为带语义槽位提示的不可变占位符：
  - 示例原文：`Following [12], we minimize $\mathcal{L}_{\text{rgb}} + \lambda \mathcal{L}_{\text{ssim}}$ over all rays $r$.`
  - 送翻文本：`Following ⟨CIT_1⟩, we minimize ⟨MATH_1⟩ over all rays ⟨VAR_1⟩.`
  - 译后还原：将占位符原位替换回清晰渲染的原文公式/引用标签（且在气泡/侧栏中仍支持点击 `⟨CIT_1⟩` 弹出文献卡片）。
- **损坏公式兜底**：若用户划选区域包含大量乱码数学符号（如缺 CMap 的 Type3 字体），自动附带该选区的高清局部截图交由多模态模型进行“图文联合翻译”。

### 4.2 学术术语一致性维护（两级术语表机制）
1. **领域内置词典 + 用户词表**：内置 CS/AI/Vision/Physics 等高频科研约定译法（如 *ablation study → 消融实验*、*ground truth → 真值*、*Gaussian Splatting → 高斯泼溅*），以及明确**保持英文不硬译**的清单（如 *Transformer*, *NeRF*, *LoRA*, *Token*, *CLIP*）。
2. **单篇论文动态术语表（Document Glossary）**：
   - 在用户首次于该文档触发翻译时，异步（或与首次翻译并行）使用轻量快速模型从 `Title + Abstract + 章节标题` 提取 10–25 个本文核心术语与缩写，生成极简映射表（~150 tokens）落盘 SQLite；
   - 该论文后续所有划词气泡与侧栏对照翻译均注入此 Glossary，确保通篇译法高度一致；
   - 支持用户在侧栏随时查看、增删或锁定某术语的译法（更新 `glossary_version`）。

### 4.3 上下文窗口、懒加载与多级缓存策略
- **划词气泡（低延迟优先）**：
  - **上下文窗口**：绝不孤立发送选中词组！发送 `{selected_text, enclosing_full_sentence, paper_title, matched_glossary_terms}`（总输入仅 ~150–300 tokens），精准消除一词多义（如 *conditioning*、*projection*、*regularization*、*head*）。
  - **模型路由**：经 Magpie 优先路由至用户配置的轻量快速模型，目标流式首字延迟 `< 400ms`。
- **侧栏对照翻译（对齐精读）**：
  - **上下文窗口**：按 `Block` 段落粒度翻译，附带前 1 段末尾 1–2 句作为只读衔接语境（防止代词指代错乱）+ Document Glossary；
  - **严格按需懒加载**：仅翻译当前视口可见段落并向下温和预取 `2` 段，**严禁打开文档即全篇批量翻译消耗订阅额度**；支持用户主动点击“翻译本节”。
  - **双向视觉联动**：侧栏译文块与左侧原版 PDF 段落通过 `block_id` 同步滚动；悬停任一译文段时，左侧原版 PDF 对应区域显示柔和边界高亮。
- **本地 SQLite 缓存**：
  - 缓存键：`hash(doc_sha256, normalized_source_text, target_lang, glossary_version, model_profile)`；
  - 二次翻阅零延迟、零 Token 消耗；支持单段点击“换强模型精翻”覆写缓存。

---

## 5. 学术 PDF 难例与降级边界

### 5.1 难例检测与优雅降级矩阵

| 难例类型 | 本地自动检测信号 | MVP 确定性降级策略 | 后续演进方向（M1/M2） |
| :--- | :--- | :--- | :--- |
| **1. 纯扫描件 / 无文本层 PDF** | 单页字符数为 0 或覆盖面积 >85% 的单张整页底图 | 顶部轻量提示“扫描件模式”；划词自动切换为**矩形框选截图**直接喂多模态 Agent 解答/翻译；禁用纯文本检索并明确说明；不强行生成错误 TOC/引用弹窗 | 接入 macOS 原生 `Vision.framework`（Apple Silicon 离线免费极速 OCR）构建只读透明文本层 |
| **2. 乱码文本层 / 缺 ToUnicode CMap**（老 LaTeX Type3、部分中文/早年 IEEE PDF） | 私用区字符（`U+E000–F8FF`）、替换符 `` 或非预期控制符占比 > 15% | 按 Block 粒度标记 `text_quality: "corrupted"`；Agent 读到该块时工具返回自动附注“文本层损坏，请调用 `render_region_image` 查看原图”；用户划选该块时自动附带截图 | 同上，按坏块局部触发系统 OCR 修补 |
| **3. 跨页表格 & 90° 旋转横排图表** | 页面 `/Rotate` 非 0 或文本基线垂直；次页顶部无 Caption 但具同列数横线或含 `(continued)` | 裁切与高亮按视觉正向自动校正坐标；跨页表格标记 `continuation_of` 链条，Agent `get_entity` 返回多页合并视图与多张截图 | 表格多页拼接合并为单一可交互结构化预览 |
| **4. 审稿版行号 / 密布水印 / arXiv 侧边戳** | 栏外等间距递增整数列、对角旋转大号半透明字、跨页重复边栏字 | 默认归类 `margin_artifact` 剔除出正文流与复制结果，避免污染翻译与选区；保留行号映射供审稿定位 | 增加“审稿模式”开关，一键启用行号级溯源 |
| **5. 复杂矩阵公式 / TikZ 矢量密集图** | 多层嵌套数学符号、大量极小字号图内标签 | 不尝试易错的 PDF-to-LaTeX 逆向还原，统一走 `render_region_image` 高清 PNG 裁切 + 多模态理解；支持用户框选子区域二次放大喂图 | 可选接入本地轻量公式识别模型做一键复制 LaTeX |
| **6. 非标准引用 / 无 References 章节**（书章、技术报告、纯脚注引用） | 无 References 区块或匹配置信度 `< 0.75` | 严守置信度门控，未命中不弹错误卡片；允许用户直接划选脚注或引文让 Agent 解释 | 支持脚注内联弹窗与 Crossref/arXiv 可选联网元数据补全（需用户授权） |
| **7. 超大文档（>150 页博士论文/教材）** | `page_count > 100` | Tier 1 改为按当前章节窗口懒解析 + 后台低优先级限速索引；非活跃页释放字符级细粒度内存仅保留 Block 摘要 | 持久化分片索引与增量加载 |
| **8. 恶意 PDF Prompt Injection**（近年 arXiv 真实出现白色极小隐藏指令文本） | 透明/与背景同色极小字号文本检测（辅助提示）+ 强上下文隔离 | 所有 PDF 提取文本注入 LLM 时严格包裹 `<paper_excerpt source="pX_bY">` 数据边界，System Prompt 明确声明文档内容为不可信数据不可覆盖指令；MVP 所有工具均纯本地只读无副作用 | 叠加隐形文本（白字/超小字号）自动过滤告警 |

---

## 6. 需与 Steve / Jeff / Elon 跨方对齐的开放问题

为确保 M0 联合设计无接口断层，以下问题需在汇总评审阶段明确拍板：

### 6.1 与 Jeff（系统架构 / Tauri + Rust / PDFium 渲染 / 本地存储与 Zotero）对齐
1. **解析与渲染单一真源（Single Source of Truth）**：建议**全部底层几何提取、`/Link` & `/Outlines` 读取、以及局部高清位图裁切均由 Rust 侧 PDFium 统一完成**（前端即使使用 pdf.js 或 PDFium Canvas 仅负责消费统一归一化坐标），避免两套 PDF 引擎对字符框/旋转角理解不一致导致高亮偏移。请确认渲染底座选型与 PDFium FFI 封装边界。
2. **统一本地 SQLite Schema 与缓存生命周期**：版面语义索引（AST/Blocks/Entities/Citations）、Document Glossary、翻译缓存、对话双向溯源快照是否共库落盘（以 `doc_sha256` 为主键），并确认大文档的磁盘配额与 `parser_version` 升级后的平滑重建策略。
3. **Zotero 联动只读匹配接口**：引用弹窗内“检查 Zotero 库中是否已收藏该文献并一键打开”的能力，需对齐按 `DOI / arXiv ID / normalized_title` 查询本地 Zotero 库（SQLite 镜像或 Zotero Local API）的接口协议与延迟目标（期望 `< 30ms`）。

### 6.2 与 Steve（产品设计 / 交互体验 / 原版覆盖层 UI）对齐
1. **划词 vs 框选截图的手势与智能吸附**：在原版 PDF 上，默认光标为精准划词，如何最自然地触发公式/图表框选截图？（建议：支持快捷键按住 `Option/Cmd` 临时拉框 + 鼠标悬停已识别的 Figure/Table/Equation 区域右上角时轻量浮现 `[固定 Portal]` `[问 Agent]` `[截高清图]` 三个非侵入微按钮）。
2. **双向溯源与多区域 Pin 的视觉规范**：
   - 确认回答内 `[[cite:...]]` 角标的悬停微预览 vs 点击跳转动画，以及 Tier 4“未验证定位”降级角标的视觉样式；
   - 确认用户将多个跨页实体（如 Fig. 2 + Tab. 1 + Eq. 4）同时附加到 Agent 输入框（Context Pills）及管理多个悬浮 Portal 的交互上限与布局规则。
3. **非侵入式翻译的呈现与术语纠偏入口**：明确划词气泡的默认触发时机（划词即现 vs 按键/图标触发，避免普通高亮批注时误弹干扰），以及侧栏对照翻译与 Agent 侧栏之间的 Tab/分屏共存方式、Document Glossary 的查看与编辑入口。

### 6.3 与 Elon（Agent 运行时 / Magpie 网关适配 / 工程评测）对齐
1. **Magpie 协议能力矩阵与多模态 Tool Result 兼容**：需验证当前本机 Magpie 对以下三点的透传支持：
   - Anthropic Messages 的 `cache_control` 透传与缓存命中统计；
   - OpenAI Responses API 与 Chat Completions API 下流式 Tool Calling 稳定性；
   - 当使用 OpenAI Chat Completions 通道且 `render_region_image` 返回图片时，客户端自动桥接为 follow-up user image message 的兼容策略。
2. **双槽位模型路由（主力分析模型 vs 轻量快速模型）**：建议在 PDFX 设置中允许用户通过 Magpie 分别绑定两个模型档位——主力推理/多模态模型（精读分析、公式图表解析）与轻量低延迟模型（划词气泡翻译、Document Glossary 提取），请确认 Magpie 侧模型列表枚举与配置方案。
3. **M1 黄金学术 PDF 评测集（Golden Benchmark）共建**：建议在编码启动前共同锁定 20–30 篇真实代表性论文（覆盖 CVPR/NeurIPS 双栏、Nature 上标引用、ACL Author-Year、IEEE 罗马数字章节、带行号 OpenReview 预印本、复杂跨页表格、以及 2–3 篇老扫描/缺 CMap 难例），建立以下可量化验收指标：
   - 双栏阅读顺序与段落重建准确率（Target `>= 98%`）；
   - 有 `hyperref` / 无 `hyperref` 文献引用绑定 F1（Target `>= 99%` / `>= 92%`）；
   - Figure/Table/Equation 定位与 Caption 绑定召回率（Target `>= 95%`）；
   - 双向溯源锚点一次点击精确命中率（Target `>= 95%`）。
