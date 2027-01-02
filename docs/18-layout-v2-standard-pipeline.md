# PDFX Layout-v2 标准流水线规范

状态为路线 C 一期的实现与验收契约。基线是 `origin/main` 的 `8006a8435116ce44c8e7720de3e2f2e4eb1a3f7f`。本文件只定义文档布局、阅读顺序、几何归一化、缓存和验收行为，不授权修改 Rust、前端、锁文件、跟踪 PDF、`papers.sqlite`、Issue、Project 或主分支。

本规范使用以下约束词。`MUST` 表示实现和测试都必须满足。`MUST NOT` 表示禁止。`SHOULD` 表示默认行为，只有记录了诊断原因时才允许例外。`MAY` 表示可选能力。所有浮点比较先确认有限性，再使用规定的容差。所有排序使用显式稳定键，不依赖哈希表遍历顺序。

## 1. 目标、边界和不变量

### 1.1 一期目标

路线 C 一期把 PDF 原生信号、标准几何分栏、文档级跨页投票和二期插件接口接到同一条确定性流水线中。输出供索引、翻译块、学术解析和前端投影共同使用。

流水线的层级固定为以下顺序。

1. L0 生成并校验 `visual-normalized-v1` 的唯一几何真源。
2. L1 读取 Tagged PDF 和内容流索引信号。
3. L2 锁定不可切分实体，生成空白矩形候选，执行标准几何分栏和受约束 Recursive X-Y Cut。
4. L2.5 在文档级做跨页一致性投票，并保护局部异常页。
5. L3 预留纯 Rust `LayoutHintProvider`，默认实现为 `NoopLayoutHintProvider`。
6. `layout.rs` 产出行和区域顺序，`blocks.rs` 产出可翻译段落与逐行遮罩，`academic/` 产出文档结构和实体引用。

L1、L2 和 L2.5 只能消费 L0 的不可变数据。L3 只能提供候选提示。任何外部提示都不能替换 L0，也不能绕过硬守卫。任何层失败都必须保持页级降级能力，不能让单页布局错误中止整份文档。

### 1.2 一期不做的事情

一期不训练模型，不在 worker 进程中引入推理运行时，不把原始位图写入 `papers.sqlite`，不改 PDF 字节，不改 PDFium 引擎版本，不把用户旋转、缩放、DPR、滚动位置写入索引几何，也不把前端的视觉修正反向写入 Rust 几何真源。

### 1.3 全局硬不变量

- 所有持久布局记录带 `geometry_version = "visual-normalized-v1"`。
- 页面使用零基 `page_index`。学术解析伴生文件若使用一基物理页码，必须在边界处转换。
- 所有归一化矩形严格表示为 `[left, top, right, bottom]`，满足 `0 <= left < right <= 1` 和 `0 <= top < bottom <= 1`。
- 所有四边形点按视觉阅读方向顺时针排列，点坐标均在闭区间 `[0,1]`。
- 固有页面旋转只应用一次。用户旋转只改变投影。
- L2 证据不足时输出单栏全页区间。单栏默认 `column_id = 0`、`column_interval = [0, 1]`。
- 确认的多栏正文使用从左到右的列编号。双栏左列为 `0`，右列为 `1`。跨栏或无法安全归属的行使用 `column_id = 255`，并以 `column_interval` 表示其真实跨度。
- 字形顺序、行顺序、块顺序和候选框顺序都必须有稳定的显式键。
- 失败回退只能丢弃可疑布局证据，不能伪造文字、坐标或图形对象。

## 2. L0 唯一几何真源 `visual-normalized-v1`

### 2.1 坐标定义

对每页先取 `MediaBox ∩ CropBox`，应用 PDF `UserUnit` 和 PDF 固有 `/Rotate`。设固有旋转后的可视页面尺寸为 `Wpt × Hpt`，视觉左上角为原点，向右为 u 轴，向下为 v 轴。PDFium 原始点经过可视变换后归一化为

```text
u = x_visual / Wpt
v = y_visual / Hpt
```

页面尺寸、字形、行框和图形对象都使用同一坐标空间。`page_width_pt` 和 `page_height_pt` 是应用固有旋转后的尺寸。页面物理尺寸不能使用印刷页码或前端显示尺寸代替。

以下值必须拒绝写入索引。

- NaN、正负无穷和非有限的 `UserUnit`、尺寸或坐标。
- 越过页面边界超过 `1e-9` 的点。实现可以在同一容差内夹紧，夹紧必须计入诊断计数。
- 反向矩形、零面积对象和自交四边形。
- 非正交字形在一期的 axis-aligned quad 投影。
- 与页号、几何版本或对象来源不匹配的记录。

### 2.2 Rust 侧规范数据结构

下列结构是协议级形状。字段名称可在实现中使用现有 `serde` 命名规则，但语义和精度必须保持一致。

```rust
pub const GEOMETRY_VERSION: &str = "visual-normalized-v1";

pub type Norm = f64;
pub type Rect = [Norm; 4]; // [left, top, right, bottom]
pub type Quad = [[Norm; 2]; 4];

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum PaintKind {
    Image,
    Stroke,
    Fill,
    Form,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NormalizedPageGeometry {
    pub geometry_version: String,
    pub page_index: u32,
    pub width_pt: f64,
    pub height_pt: f64,
    pub rotation_deg: u16,       // 0, 90, 180, 270
    pub glyphs: Vec<GlyphQuad>,
    pub lines: Vec<LineBox>,
    pub images: Vec<ImageBox>,
    pub strokes: Vec<StrokeBox>,
    pub fills: Vec<FillBox>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GlyphQuad {
    pub raw: u32,               // page-local PDFium text index
    pub ch: char,
    pub quad: Quad,
    pub bbox: Rect,
    pub turn: u8,               // 0, 1, 2, 3 clockwise quarter turns
    pub baseline: f64,
    pub em: f64,
    pub bold: bool,
    pub italic: bool,
    pub math: bool,
    pub content_order: u32,     // stable extraction order, page-local
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LineBox {
    pub line_id: u32,
    pub glyph_range: Range<u32>,
    pub ink_bbox: Rect,
    pub ink_quad: Quad,
    pub baseline: f64,
    pub em: f64,
    pub turn: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LayoutLine {
    pub geometry: LineBox,
    pub role: LineRole,
    pub column_id: u8,
    pub column_interval: [f64; 2],
    pub overlaps_graphic: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum LineRole {
    Body,
    Heading,
    Caption,
    Formula,
    Figure,
    Table,
    MarginArtifact,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImageBox {
    pub object_id: u32,
    pub bbox: Rect,
    pub quad: Quad,
    pub content_order: u32,
    pub is_background: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StrokeBox {
    pub object_id: u32,
    pub bbox: Rect,
    pub quad: Quad,
    pub stroke_width_pt: f64,
    pub closed_path: bool,
    pub content_order: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FillBox {
    pub object_id: u32,
    pub bbox: Rect,
    pub quad: Quad,
    pub closed_path: bool,
    pub content_order: u32,
}
```

实现可以继续使用现有 `Glyph`、`PageText`、`Features` 和 `Paragraph` 作为内部载体。上面的结构规定所有跨层传递的字段。现有 `Glyph.bbox` 是唯一字形墨迹框，`Glyph.quad()` 负责按 `turn` 生成四点。若实现使用单独的 `GlyphQuad`，必须证明它与现有 `Glyph` 在四旋转下逐字段等价。

`LineBox.ink_bbox` 只覆盖真实字形墨迹。行间自动生成的空格、首尾留白和遮罩保护区不能进入 `ink_bbox`。L0 的 `NormalizedPageGeometry.lines` 只保存 `LineBox`，列区间和角色由 L2 写入 `LayoutLine`。`LayoutLine.column_interval` 记录归一化列区间，不能使用 CSS 像素或 PDF 原始点。

`ImageBox`、`StrokeBox` 和 `FillBox` 是布局保护几何。它们不等价于位图内容，也不携带原始图像 bytes。页面背景或全页表单容器若覆盖宽高均超过页面的 `0.95`，默认标记 `is_background = true`，不能单独制造分栏。

### 2.3 字形四旋转契约

`turn` 的取值与含义固定如下。

| `turn` | 方向 | 视觉阅读方向中的基线 |
| --- | --- | --- |
| `0` | 0° | 向右 |
| `1` | 90° 顺时针 | 向下 |
| `2` | 180° | 向左 |
| `3` | 270° 顺时针 | 向上 |

PDFium 字形矩阵的正交方向先转换为 `orientation`，再与页面固有旋转相加并对 4 取模。固有旋转后的页面尺寸同时交换。不能把 `/Rotate` 既写入 `bbox` 又再次写入 `turn`。

`quad` 的四点顺序为视觉阅读方向的左上、右上、右下、左下。每个点都必须能由同一 `bbox` 和 `turn` 重建。四旋转合成回归必须验证点集、面积、基线方向和页面尺寸的关系。

### 2.4 四类图形的定义

- `glyph quad` 是 PDFium 文本对象的真实字形墨迹。空格没有紧框时可以使用 loose bounds 作为布局锚点，生成的空格不能被当作墨迹证据。
- `line box` 是同一阅读方向、基线和行带上的字形集合。它的墨迹 union 只来自非空白字形。行的显示角色、页眉页脚角色和列信息由后续层写入。
- `image` 是 PDFium 的 `PdfPageObject::Image` 经过同一 crop、UserUnit 和固有旋转得到的保护矩形。它提供图像占用和背景覆盖证据，不提供 OCR 文字。
- `stroke` 是路径的几何边界，包含 hairline 的 `0.5 / UserUnit` 保护扩张。规则线、三线表和边框由 stroke 几何识别。
- `fill` 是闭合路径或填充对象的几何边界。表格单元背景和图形填充可阻止跨对象连接，但页面级大背景必须标记为背景。

### 2.5 层边界

`crates/pdf-worker/src/extract.rs` 只负责授权快照、PDFium 句柄、原始字形与对象读取、可视归一化、诊断计数和序列化。它不能做文档级分栏，也不能读取前端状态。

`crates/paper/src/layout.rs` 负责从 `NormalizedPageGeometry` 或等价的现有 `Glyph` 与图形列表生成行、页眉页脚标记、列区间、跨栏标记和阅读顺序。它可以使用 L1、L2、L2.5 的结果，不能修改字形原始几何。

`crates/paper/src/blocks.rs` 只消费已经解析好的 `PageText`、图形保护框和列信息，负责段落连接、逐行 ink mask、障碍裁剪、展示公式保护和翻译块。它不能重新推断全页分栏。当前 `Paragraph.lines` 继续表示逐行绘制框，不能使用段落 hull 作为遮罩宽度。

`crates/paper/src/academic.rs` 及 `academic/` 只消费稳定的页面文本、行角色、图形和学术特征，负责章节、图表、公式、引用和翻译许可。它不能反向修改 `column_id`、`column_interval` 或 L0 几何。

前端只负责把归一化视觉坐标投影到当前页面尺寸。前端旋转、zoom、DPR 和滚动位置不能写入 Rust 索引、缓存键或 `papers.sqlite`。

## 3. L1 PDF 原生信号

L1 的结果是页级辅助信号集合。它必须带 `source`、`confidence`、`checked_page` 和诊断计数。L1 任何单一信号都不能独立决定分栏或阅读顺序。

### 3.1 Tagged PDF StructTreeRoot 快路径

Tagged PDF 是可选快路径。实现按页调用 PDFium 的 `FPDF_StructTree_GetForPage`，然后读取页面的结构元素、标准类型和 marked-content ID。若当前 `pdfium-render` 版本没有安全封装，允许在 worker 的单一 PDFium FFI 适配层调用同名原生 API，所有句柄必须在同一页抽取完成前释放。

快路径必须满足以下步骤。

1. 查询当前页的 StructTree。没有 StructTreeRoot、返回空句柄或页面不支持 tagged 结构时，直接返回 `Unavailable`。
2. 深度优先遍历元素，读取标准标签 `P`、`H1` 至 `H6`、`Span`、`L`、`LI`、`Figure`、`Table`、`Caption`、`Formula` 和 `Artifact`。未知标签保留为 `Unknown`，不能猜测语义。
3. 对每个叶节点读取 MCID，并建立页内 `mcid -> element path` 映射。MCID 只在当前页有效，不能跨页复用。
4. 将同一页的 PDFium 文本对象和内容流 raw 索引映射到 MCID。每个已出现 MCID 必须在 StructTree 中恰好有一个合法归属。重复归属、越界、缺失、页号不符、元素路径循环和节点计数超过 `8192` 都记为校验失败。
5. 仅在所有已读取 MCID 通过逐页校验后，把结构标签作为 L1 投票项。`Artifact` 可把页眉、页脚和页码提升为 `MarginArtifact` 候选，`Figure`、`Table`、`Caption` 和 `Formula` 可提升为不可切分实体候选，`P` 和 `H*` 可提升为行带边界候选。
6. 页面校验失败时释放当前页的树句柄，丢弃全部 StructTree 投票，继续同一页的几何 L1/L2 流程。失败不能成为文档错误。

“失败零成本回退”有两层含义。没有 StructTreeRoot 时不分配结构节点表，不改变几何路径。已有结构校验失败时只释放页级临时表并回到原有 L1/L2，不能触发第二次 PDFium 页面读取。结构解析的所有内存必须在页完成后释放。

Tagged PDF 的置信度只表示信号质量。置信度不允许直接写入 `column_id`。当 StructTree 与几何候选冲突时，只有通过几何硬守卫的结果可被接受。

### 3.2 Content Stream raw 索引流序信号

`Glyph.raw` 是 PDFium 页内文字对象索引。实现可以读取原始内容流对象索引作为辅助信号，但必须保留现有字形顺序和页内范围检查。原始索引信号至少计算以下量。

```text
n                    = body glyph count
backward_pairs       = count(raw[i+1] < raw[i])
backward_distance    = sum(max(0, raw[i] - raw[i+1]))
revisit_jumps        = count(raw[j] <= q95(raw[0..j-1]) - jump_floor)
horizontal_breaks    = same-baseline span discontinuities / same-baseline pairs
mono                 = 1 - backward_pairs / max(1, n - 1)
revisit              = 1 - min(1, revisit_jumps / max(1, n / 8))
continuity           = 1 - min(1, horizontal_breaks / max(1, same-baseline pairs))
raw_vote             = 0.40*mono + 0.25*revisit + 0.35*continuity
```

`jump_floor = max(2, floor(0.25 * median_em))`，`horizontal_breaks` 只统计同一 `turn`、同一基线带、两侧都属于正文候选的字形。跨页、页眉页脚、公式、图注和被锁定的不可切分实体不进入该量。

流序信号必须遵守以下规则。

- raw 索引大体单调可以提高同一列连续性的投票，但不能单独创建列。
- 回顶跳变是从右列或页下方回到较高的 raw 区段。它可以支持“先左列后右列”的候选顺序，但不能在没有几何中缝时决定顺序。
- 同水平行跨度断层必须以基线带内的相邻墨迹、跨度和中缝距离量化。一个 justified word gap 不能被 raw 断层提升为 gutter。
- `raw_vote` 的最大权重为 L2 总分的 `0.10`。L2 硬守卫失败时，raw_vote 不能救活候选。
- raw 索引在同一页只能作为辅助投票，不能单独决定分栏、阅读顺序、图注并排关系或段落连接。

## 4. L2 标准几何分栏和区域树

### 4.1 先锁定不可切分实体

L2 在生成任何空白矩形前建立页级 `AtomicRegion` 集合。每个实体保存 `bbox`、`kind`、`source_ids`、`priority` 和 `locked = true`。锁定实体在 RAST、Recursive X-Y Cut、块连接和阅读顺序阶段都不能被切开。

必须锁定以下实体。

- 展示公式，包括公式主体、对齐公式的多行带、公式编号和外置编号之间的保护关联。
- Figure 和 Table 的图形区域。Table 至少包括三线表的顶线、表头线、底线、单元填充和跨行跨列边界。
- 图注、表注和图形下方的包围图注。
- 并排图注带。左右图注的各自行可以形成局部列，但整个 caption band 是不可跨越的区域边界。
- 页眉、页脚和页码。重复运行头、页码系列和边缘注释进入 `MarginArtifact`，不能成为正文分栏证据。
- 通过 StructTree 标记为 `Artifact`、`Figure`、`Table`、`Caption` 或 `Formula` 且通过几何校验的对象。
- 与 stroke、fill、image 的真实墨迹相交并满足对象保护阈值的行片。

展示公式的检测至少满足以下任一条件，并在诊断中记录触发原因。

- 文本含有独立 display delimiter、布局命令或主要数学符号密度超过正文阈值。
- 公式行高度超过正文 `1.35em`，且横向跨度超过同页正文中位宽的 `0.55`。
- 公式编号与主体在垂直方向相邻，或由 StructTree 标记为 Formula。

三线表检测使用至少两条平行 stroke、表头或底线与若干竖向单元边界的组合证据。单条长水平规则线不能单独锁定整页。

### 4.2 RAST 输入

Breuel 2002 最大空白矩形覆盖使用页级 RAST 输入。RAST 的输入固定为以下集合。

```text
P              归一化可视页面 [0,1]²
B_body         正文行的 ink bbox 和基线带
A_locked       已锁定 AtomicRegion 的 bbox
G_graphic     image、stroke、fill 的保护 bbox
M_margin      页眉、页脚、页码和边缘 artifact bbox
S_struct      通过 MCID 校验的结构区域
R_raw         Content Stream raw 辅助统计
```

`A_locked` 和 `G_graphic` 先做有限合并。只有同一类型、相邻边距不超过 `0.25em` 且合并后不跨越正文候选的对象才允许合并。全页背景、透明表单容器和重复 tiled image 先标记为背景，再从阻断集合中移除。

RAST 使用页面阅读方向坐标。`turn = 0` 使用宽乘高，`turn = 1` 和 `3` 交换轴，`turn = 2` 保持宽高。每个候选必须记录自己的 `turn`，不能把横向页的 gutter 直接复用到纵向页。

### 4.3 竖向空白矩形枚举和裁剪

候选竖向空白矩形的左右边界来自下列有序集合。

```text
X = {0, 1}
  ∪ {left(g), right(g) for g in B_body}
  ∪ {left(a), right(a) for a in A_locked}
  ∪ {left(g), right(g) for g in G_graphic}
  ∪ {left(m), right(m) for m in M_margin}
```

候选枚举前对 `X` 做 `1e-6` 归一化分箱，保留每箱中最小索引的稳定代表。只枚举满足以下条件的 `(x0, x1)`。

- `x1 - x0 >= max(1.25 * em, 0.008 * page_width)`。
- 矩形中心位于页面宽度的 `[0.18, 0.82]`，局部 caption band 可使用 `[0.20, 0.80]`。
- 矩形从正文带的上边界延伸到下边界，或由同一 caption band 的上下边界限制。
- 矩形内部不与 `A_locked`、非背景 `G_graphic` 或正文墨迹相交。

裁剪按以下顺序进行。

1. 用页边界裁剪。
2. 用 locked atomic region 的左右边和垂直跨度裁剪。矩形若穿过实体，缩短到实体边缘。缩短后不满足最小宽度的候选直接丢弃。
3. 用页眉页脚和页码带裁剪。边缘 artifact 的间隙不能成为正文 gutter。
4. 用正文行墨迹做连续性裁剪。候选内部存在正文墨迹时，切成更小的垂直片段。任何片段若不能覆盖至少三条配对正文基线，直接丢弃。
5. 用页面中轴、列宽中位数和局部 band 边界做最终裁剪。裁剪必须保留原始候选的稳定键。

候选按 `(turn, center_bin, -body_pairs, -support, left, right)` 稳定排序。`center_bin = floor(center / em)`。同票时依次比较总证据降序、到页面中轴距离升序、bin 升序、左边界升序。

### 4.4 RAST 评分和硬阈值

每个候选计算下列归一化量。

```text
channel             连续无墨垂直通道覆盖率
body_pairs          中缝两侧均为正文的独立行对数
independent_rows    不同基线索引的行数
body_height         候选基线跨度 / 全部正文基线跨度
edge_alignment      左右列边界中位模型的对齐率
center_stability    中缝中心最大偏差的反向分数
crossing_penalty    中缝范围内被正文穿过的行比例
locked_penalty      与锁定实体相交的比例
raw_vote            L1 的 content-stream 辅助分数
```

推荐总分为

```text
score = 0.25*channel
      + 0.20*support
      + 0.15*edge_alignment
      + 0.15*center_stability
      + 0.10*body_height_score
      + 0.10*raw_vote
      + 0.05*caption_or_struct_support
      - 0.30*crossing_penalty
      - 0.50*locked_penalty
```

其中 `support = min(1, body_pairs / 8)`，`body_height_score = min(1, body_height / 0.60)`。总分只有在所有硬守卫通过时才有意义。接受阈值为 `score >= 0.78`，保留为候选的最低阈值为 `0.62`。低于 `0.78` 的候选不能改写整页列标记，只能作为诊断证据。

硬守卫固定如下。

- `body_pairs >= 3`。
- `independent_rows >= 4`，或 `body_height >= 0.60`。
- 配对正文左边界和右边界分别以中位数建模。内点必须满足左右边界均在 `0.8em` 内，内点数至少 `3` 且不低于原 body candidates 的一半。
- 中缝中心 spread、左右边界 spread 均不超过 `0.8em`。
- 候选正文跨度内 `crossing_rows / body_rows <= 0.20`。短证据带要求 `crossing_rows = 0`。
- 候选不得穿过锁定实体。与实体仅在容差边界接触时也保留实体完整性。
- 候选左右区域各自至少包含两条正文基线，且每个区域的有效宽度不小于 `6em`。
- 候选不能只由显式空格、单行 justified gap、页码、规则线或单个图片边缘产生。

已有 DentalGEN 第 3 页的中缝基线必须继续通过。真实稳定中缝约为 `a≈294.3–295.0pt`、`b≈306.2–306.5pt`、`b-a≈11.9pt`、`em≈8.9663pt`，因此 `(b-a)/em≈1.33`。一期门槛使用 `1.25em`，不使用会丢失该中缝的 `1.5em`。修复后的候选应接近 `center≈300.544pt`、`body_pairs=52`、`body_height≈1.001`、`crossing_rows=0/64`。诊断日志只写脱敏样本 ID。

### 4.5 受约束 Recursive X-Y Cut

RAST 选出中缝后建立区域树。Recursive X-Y Cut 的切分顺序固定为先水平带，再在每个水平带内做垂直切分。每个切分候选必须同时满足几何约束和角色约束。

水平带规则如下。

- 带边界只能位于两条正文基线带之间，或 locked atomic region 的完整外边界。
- 带内不能切穿展示公式、Figure、Table、caption band、页眉、页脚和页码。
- 上下子区域各自必须含有正文、标题或完整 atomic region。空白边缘不能单独形成区域。
- 带高至少为 `1.5em`。包含展示公式或表格时使用其完整高度。
- 规则线和图片的空白间隔只有在同一带内有文字或结构证据时才可用于切分。

垂直切分规则如下。

- 切分位置来自已接受的竖向空白矩形或通过 MCID 校验的结构边界。
- 切分不能穿过 locked atomic region。穿过一个 `Figure`、`Table`、公式主体或 caption band 的候选直接拒绝。
- 左右子区域各自必须有两条正文基线或一个完整的 atomic region 加一条正文基线。
- 子区域的最小有效正文宽度为 `6em`。页面归一化宽度小于 `12em` 时整页保持单栏。
- 同一水平带中的多条垂直切分按从左到右编号。不同带只有在列宽、边界和模板投票一致时才共享列编号。

终止条件固定为以下任一项。

- 没有通过硬守卫的切分。
- 区域深度达到 `8`。
- 区域叶子达到 `32`。
- 继续切分会切穿 locked atomic region、破坏 caption band 或使子区域低于最小宽度。
- 叶子中正文基线不足两条，或结构证据只剩低于 `0.78` 的候选。

区域树节点保存 `bbox`、`children`、`locked_entities`、`column_id`、`column_interval`、`reading_rank` 和 `evidence_mask`。最终阅读顺序先按水平带，再按列从左到右，再按基线从上到下。由 raw 索引提供的顺序只能在几何排序完全相等时作为稳定次键。

### 4.6 与现有列字段、#49 和 #51 的兼容

`layout.rs` 对外继续提供现有 `Line.column_id` 和 `Line.column_interval`。

- 单栏正文、封面摘要、单栏附录和证据不足页面使用 `0` 与 `[0,1]`。
- 双栏左侧使用 `0`，右侧使用 `1`。区间端点由真实行墨迹和接受的 gutter 计算，允许的归一化误差为 `0.02`。
- 跨栏标题、展示公式、全幅图表和 #49 跨栏尾行使用 `255`。`column_interval` 是其真实 union，不能伪装成左栏或右栏。
- #49 的跨栏尾行在段落连接时保持独立的 spanning-tail 标记。短尾行不能把下一行强行拉回左列，下一列首行不能与尾行合并。
- #51 并排双图注只在 caption band 内使用局部 `[0, midpoint]` 和 `[midpoint,1]`。上下正文继续使用 `[0,1]`。局部中缝不足以把整页升级为双栏。
- 显式空格 glyph 保留在输入中。分栏扫描在相邻非空白 glyph 的 ink-to-ink 间隙上进行，尾随空格不能隐藏真实 gutter。
- 规则线、展示公式、图形和表格的行可以被索引和检索，但 `blocks.rs` 不能把它们作为可覆盖正文。

## 5. L2.5 文档级跨页一致性投票

### 5.1 生命周期

L2.5 复用 `crates/pdf-worker/src/supervisor/index.rs` 的 `Supervisor -> Job -> Run::work` 生命周期，不创建第二套页面读取线程，也不改变授权、取消、快照和提交线性化点。

- `Run::load` 每次只从授权快照加载一个页面，PDFium pipe 仍由同一个锁保护。
- `Run::work` 继续使用 `Window { rev, first, last }`、`Window::priority` 和两页邻域 `EDGE_RADIUS = 2`。
- 视口发生变化时，丢弃过期的 speculative page，保留当前窗口、两页边证据和 `GLYPH_BUDGET = 320_000` 内的 pending 页面。
- 先生成局部 L0/L1/L2 结果，再把页级摘要写入有界投票器。投票器不能阻塞首个窗口发布。
- `visible`、`graphics`、`status.ready` 的发布仍与当前窗口比较。过期窗口不能写入新窗口。
- 有界文档在 Tier 1 完成时生成最终文档级摘要。大于 100 页的文档保留现有分批索引策略，L2.5 只能写入摘要统计，不能要求同时保留所有 `PageText`。

### 5.2 主栏模板

主栏模板由以下聚类组成。

```text
page_cluster       固有旋转后的 page_width_pt/page_height_pt
rotation_cluster   {0, 90, 180, 270}
seam_cluster       归一化中缝中心、中心 spread、support
column_widths      每个候选列的中位宽度和边界
main_template      票数最高且通过质量门槛的组合
```

页面宽高在 `0.5pt` 或归一化 `0.002` 内进入同一页宽簇。旋转必须精确相同。中缝中心在 `0.02` 归一化宽度内进入同一 seam 簇，列宽中位数在 `0.03` 归一化宽度内进入同一列宽簇。每个簇保存计数、加权票数、页面索引的最小值和最近窗口时间戳，使用 `BTreeMap` 或等价稳定结构。

主模板只有在至少三页通过 L2 硬守卫、每页至少四条独立正文基线、总加权票数占可用正文页的 `0.60` 以上时才生效。封面、单栏摘要、全幅图、单栏附录和并排双图注页不进入主模板票数，除非页面自身已经满足完整多栏证据。

页面模板票数为

```text
page_vote = 0.35*seam_support
          + 0.25*column_width_agreement
          + 0.20*edge_alignment
          + 0.10*rotation_agreement
          + 0.10*raw_order_support
```

`raw_order_support` 仍只占辅助权重。主模板不能越过 L2 硬守卫，也不能把单栏页提升为多栏页。

### 5.3 局部异常页保护

页面与主模板的中缝中心偏差超过 `0.04`、列宽偏差超过 `0.06`、正文页比例低于 `0.35`、图形覆盖率超过 `0.55` 或出现单栏摘要、全幅图、附录标识时，标记为局部异常页。异常页保留自己的 L2 结果，主模板只作为低权重排序和诊断证据。

以下页面永远不被主模板强制覆盖。

- 封面和版权页。
- 单栏摘要或关键词页。
- 全幅 Figure、Table、展示公式页。
- 单栏参考文献或单栏附录页。
- 只有并排双图注而正文单栏的页。
- L1 校验失败且 L2 证据不足的页。

模板投票只能补充一个通过 L2 的候选。它不能把 `[0,1]` 改为双栏，不能把 `255` 跨栏行拆成左右两列，也不能改变 locked atomic region。

### 5.4 106 页窗口和延迟预算

“106 页窗口性能”定义为对 106 页文档进行冷启动、首个视口发布、全量 Tier 1 建索引和重复视口切换的完整预算。实现必须继续满足以下内存形状。

- 同时驻留的 `PageText`、`Layout` 和图形列表只来自当前窗口、两页邻域、pending batch 和必要的 academic bounded pages。
- 文档级投票器只保存常数级簇摘要和最多 `106` 个页级轻量摘要。不能保存 106 页的原始 glyph、PDFium 句柄或位图。
- batch 大于 100 页时继续使用 `batch(n) = 32` 和 `GLYPH_BUDGET = 320_000`。dense page 超出预算时停止当前批次扩张，等待较小窗口或下一批次。
- RAST 的页级临时内存上界为 `16 MiB`，布局候选最多 `4096` 个，保留候选最多 `128` 个。超限时页级降级为受限 Recursive X-Y Cut 或单栏，并记录 `LayoutBudgetExceeded`。
- 10000 页稠密文档的额外内存上界为 `O(window + batch + cluster_summary)`，不得出现 `O(page_count * glyph_count)` 分配。任何页级临时表在提交或丢弃后释放。

性能门槛为以下值。

- 单页 L2 计算目标为 p95 `<= 8 ms`，硬上限 `<= 25 ms`，不含首次启动 PDFium 和磁盘 IO。
- 106 页冷启动的 Tier 0 与基线相比增加不超过 `5%` 或 `2 ms`，取较宽的上限。
- 106 页 Tier 1 完整建索引的 p95 增加不超过 `5%` 或 `10 ms`。
- 10,000 页稠密压力样本不 OOM，不产生未界定增长，且单批峰值不超过现有 `peak_pending_pages` 与 `peak_batch_glyphs` 预算。

## 6. L3 二期插件接口

### 6.1 纯 Rust trait

L3 的插件接口必须是纯 Rust。插件不能接收 PDFium 句柄、前端对象、SQLite 连接或原始 PDF 路径。默认实现不得链接推理运行时。

```rust
pub trait LayoutHintProvider: Send + Sync {
    fn name(&self) -> &'static str;

    fn hints(
        &self,
        page: &NormalizedPageGeometry,
        context: &LayoutHintContext,
        bitmaps: &dyn BitmapProvider,
    ) -> Result<LayoutHintResult, LayoutHintError>;
}

pub trait BitmapProvider {
    fn request(&self, request: BitmapRequest) -> Result<BitmapView<'_>, BitmapError>;
}

pub struct LayoutHintContext {
    pub geometry_version: &'static str,
    pub page_index: u32,
    pub rotation_deg: u16,
    pub document_template: Option<ColumnTemplateSummary>,
}

pub struct BitmapRequest {
    pub page_index: u32,
    pub bbox: Rect,
    pub max_side: u16,
    pub scale: u16,
}

pub struct BitmapView<'a> {
    pub width: u16,
    pub height: u16,
    pub rgba: &'a [u8],
}

pub struct LayoutHintResult {
    pub provider_version: String,
    pub boxes: Vec<LayoutHintBox>,
}

pub struct LayoutHintBox {
    pub category: LayoutHintCategory,
    pub bbox: Rect,
    pub confidence: f32,
    pub ordinal: u32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum LayoutHintCategory {
    ColumnBoundary,
    Heading,
    Figure,
    Table,
    Formula,
    Caption,
    Artifact,
    ReadingOrderEdge,
}

pub enum LayoutHintError {
    Timeout,
    BitmapUnavailable,
    InvalidOutput,
    ProviderFailure,
}

pub enum BitmapError {
    Unavailable,
    BudgetExceeded,
    InvalidRequest,
}
```

`LayoutHintCategory` 至少包括 `ColumnBoundary`、`Heading`、`Figure`、`Table`、`Formula`、`Caption`、`Artifact` 和 `ReadingOrderEdge`。类别未知时拒绝该框。输出框必须按 `category`、`bbox` 的量化元组、`ordinal` 稳定排序。置信度使用 `[0,1]`，保留至少 6 位可复现的小数精度。

位图回调按需执行。回调必须带页面、归一化 bbox、最大边长和缩放。实现可以返回 `BitmapUnavailable`，插件必须把它视为页级无提示结果。位图只存在于调用栈或受限内存中，调用结束后释放，不能进入缓存、日志或 `papers.sqlite`。

### 6.2 默认实现和权重

默认 provider 是 `NoopLayoutHintProvider`。它返回空集合，不分配位图，不调用外部服务，不启动推理，不读取原始图像，不改变 Tier 0/Tier 1 延迟。默认权重为零，直到显式配置 provider、版本和验证开关。

任意 provider 的提示只能以候选票形式加入 L2。提示权重上限为 L2 总分的 `0.10`。提示不能越过 locked atomic region、列最小宽度、跨栏守卫、MCID 逐页校验或页面预算。

### 6.3 六项确定性误框回退守卫

以下六项守卫按固定编号执行。任一守卫失败，当前页丢弃该 provider 的全部提示并回到无插件的 L1/L2 结果。失败不会中止文档索引。

1. **几何有效性守卫**。框必须有限、在 `[0,1]²` 内、面积大于 `1e-8`，且 `left < right`、`top < bottom`。
2. **类别和置信度守卫**。类别必须是已知枚举，`confidence < 0.60` 或置信度非有限的框全部拒绝。未知类别不能降级为正文。
3. **版本和页面守卫**。`geometry_version`、页号、旋转和 provider schema 必须与当前页一致。版本不匹配、页号越界或旋转不在四值集合时回退。
4. **保护实体冲突守卫**。框若穿过 locked atomic region、页眉页脚页码或非背景 graphic，且重叠面积超过较小实体面积的 `0.15`，回退整页提示。
5. **规模和预算守卫**。单页框数超过 `128`、总框面积超过页面的 `0.80`、单框覆盖超过 `0.65`，或位图请求超出 `16 MiB`、`max_side > 1024` 时回退。
6. **确定性和运行守卫**。provider 超过 `20 ms` 页级预算、位图回调失败、重复调用输出排序或字段不一致，或返回未排序重复 ordinal 时回退。

每次回退只记录守卫编号和错误码。日志不能记录提示框原文、图像 bytes 或原始文件名。

## 7. 输出、缓存和失败契约

### 7.1 L2 输出

页级输出至少包括以下字段。

```text
geometry_version
page_index
rotation_deg
lines[]
regions[]
atomic_regions[]
column_template_id?
l1_diagnostics
l2_diagnostics
l2_5_diagnostics
fallback_code?
```

`lines[]` 与现有 `PageText.lines` 兼容。`regions[]` 的阅读顺序必须能重放为相同的行序列。`atomic_regions[]` 只用于保护和诊断，不允许前端直接当作可翻译段落。

### 7.2 回退等级

- L1 unavailable 或校验失败。继续 L2 几何流程，`fallback_code = L1Unavailable` 或 `L1StructTreeRejected`。
- L2 没有接受的 gutter。保留单栏全页区间，`fallback_code = SingleColumnEvidenceInsufficient`。
- RAST 或 Recursive X-Y Cut 超预算。保留已锁定实体和安全行序，单栏输出，`fallback_code = LayoutBudgetExceeded`。
- L2.5 模板不足或页异常。保留页级 L2，`fallback_code = TemplateNotApplied`。
- L3 provider 任一守卫失败。丢弃整页提示，保留无插件 L2，`fallback_code = HintProviderRejected:<guard>`。

页级回退不能改变 `glyphs`、`graphics`、`source` 或 PDF snapshot。`academic/` 收到的页必须保持可验证的几何和行序。

### 7.3 缓存版本 `paper-23`

路线 C 的列、区域树、L1/L2.5 诊断和布局输出改变文本索引语义。实现启用本规范时将现有

```text
pdfium-8179/visual-normalized-v1/paper-22/mask-10
```

递增为

```text
pdfium-8179/visual-normalized-v1/paper-23/mask-10
```

`paper-23` 的失效规则如下。

- `paper-22` 的 `PageText`、列标记、块顺序和 layout diagnostics 不能复用。
- `visual-normalized-v1` 保持不变时，几何真源仍可以按字段校验后重建。任何坐标语义、旋转定义或四边形点序变化都必须升级为 `visual-normalized-v2`，不能伪装成 `paper-23`。
- provider schema、provider 名称或提示类别变化必须清除提示派生物。默认 Noop 不产生提示缓存。
- `papers.sqlite` 只允许按已有 worker cache 生命周期重建。规范落盘本身不能修改真实库，验收使用独立空库和脱敏副本。
- PDF bytes、跟踪 PDF、SBOM、锁文件和前端缓存不随本规范自动修改。

## 8. #57/#58 精确验收标准

### 8.1 统一输入和输出

每个验收运行使用固定的脱敏输入副本、输入 SHA-256、`geometry_version`、`paper_cache_version`、provider 名称和旋转参数。输出目录只保存 JSON 诊断、结构摘要和必要的脱敏像素 hash，不保存原始 PDF、原始位图、文本全文或 MCID 列表。

每页输出至少包含以下可比较字段。

```text
page_index
page_width_pt
page_height_pt
rotation_deg
glyph_count
line_count
atomic_region_count
column_ids
column_intervals
region_reading_rank
l1_source_and_counts
l2_score_and_hard_guard_results
l2_5_template_id_and_vote
fallback_code
elapsed_us
```

失败契约是页级可回退、文档级可继续。输入几何非法时返回现有 `GeometryUnsafe` 或等价既有错误码。单页 L1/L2/L3 失败时输出页级 fallback code 和安全单栏结果。只有授权失败、snapshot 不一致、worker 超时、磁盘不可用或协议损坏才允许整批失败。

### 8.2 四旋转合成回归矩阵

合成回归必须运行 `rotation_deg ∈ {0, 90, 180, 270}`，每个 fixture 都要比较原始视觉几何、列区间、区域树、段落边界、遮罩保护和阅读顺序。矩阵至少覆盖下表中的五组 issue 目标。

| 目标 | 合成输入 | 必须验证的输出 |
| --- | --- | --- |
| #50 | 四旋转的 visual-normalized 页面，含正文、标题、规则线和不同 glyph turn | 四旋转坐标可逆，字形 quad、line box、baseline 和页面尺寸逐字段稳定，用户旋转不进入缓存 |
| #51 | 单栏页面中的并排双图与左右多行 caption | 只有 caption band 使用局部列，正文保持 `[0,1]`，左右 caption 完整聚合，长侧第 4、5 行不被拆散 |
| #52 | 窄中缝、justified 单栏假大空白、跨栏尾行 | 真实 gutter 通过 `1.25em` 和独立行守卫，假 gutter 被拒绝，#49 spanning tail 输出 `255` 和正确 union interval |
| #54 | 显式空格、尾随空格、规则线、表格三线和展示公式 | 空格不能隐藏中缝，单行 word gap 不能分栏，三线表、公式和 stroke 保持不可切分 |
| #55 | 三栏、全幅图、混排标题、摘要和单栏附录 | 三栏区域树稳定，跨栏标题和全幅对象保持 `255`，异常页不被主模板覆盖，附录回到单栏 |

每个 fixture 必须具备人工或脚本固定的 gold 输出。四旋转之间的几何归一化误差上限为 `1e-6`，投影到 1x 画布的边界误差上限为 `0.25 px`。列 ID 必须精确匹配 gold。列区间端点误差上限为 `0.02`。正文行的阅读顺序必须逐行相同。不可切分实体不得被切成两个区域。

以下专项门槛必须全部通过。

- 两栏真实 gutter 召回率 `1.00`，单栏 justified、显式空格和单 caption band 的假 gutter 数为 `0`。
- #49 跨栏尾行的 `column_id = 255`，其后续右列首行不能并入同一块。
- #51 并排 caption 至少保留左右各两条对应行。上下正文不能获得局部列编号。
- 公式、Figure、Table、三线表和页眉页脚保护框的 IoU 至少 `0.95`，遮罩不得覆盖真实非正文墨迹。
- 四旋转下两次独立冷跑的输出按规范字段字节相同。HashMap 遍历顺序变化不能影响结果。

### 8.3 真实脱敏样本

真实验收使用以下三类输入。

1. **DentalGEN 脱敏副本**。至少包含已有第 3 页窄中缝样本。必须重现 `a≈294.3–295.0pt`、`b≈306.2–306.5pt`、`center≈300.544pt`、`body_pairs=52`、`body_height≈1.001` 和 `crossing_rows=0/64` 的稳定诊断范围。禁止把脱敏 PDF 名称、绝对路径或原始文本写入日志。
2. **Atlas 脱敏 73 页副本**。使用两个独立空库分别冷建两次，比较 73 页的页面、行、块、列区间、角色、区域树和缓存命中。既有基线三元组 `285/141/140` 必须按 fixture manifest 绑定的三个统计字段原样通过。第 70 页和第 73 页必须稳定，不能因跨页模板投票或批次边界波动。
3. **Unified Target-Domain 单栏对照**。每页声明单栏 gold。整页必须保持 `column_id = 0` 和 `[0,1]`，局部图注可按 #51 规则使用局部列。对照页不能因 L1 raw 回顶、StructTree 缺失或文档主模板而被提升为多栏。

三个样本集都必须比较冷启动与缓存命中。缓存命中输出与第一次冷建输出的几何、行、区域、块、角色和 column 字段逐字段一致。任何失败都必须给出页号、脱敏 sample ID、fallback code、硬守卫编号和耗时。

### 8.4 性能、延迟和内存验收

- 单页 L2 p95 `<= 8 ms`，单页硬上限 `<= 25 ms`。
- 106 页冷启动的 Tier 0 p95 相对基线不增加超过 `5%` 或 `2 ms`。
- 106 页 Tier 1 p95 相对基线不增加超过 `5%` 或 `10 ms`。
- 10,000 页稠密合成压力不 OOM。峰值 RSS 必须报告，布局临时内存不能超过每页 `16 MiB`，不能随总页数线性乘 glyph 数增长。
- 默认 Noop provider 的推理运行时成本为零，位图回调次数为零，原始图像落盘次数为零。
- `peak_pending_pages`、`peak_batch_glyphs`、`tier0_us`、`tier1_us` 和 `batches` 必须保留在 `IndexStatus` 诊断中，方便和现有 supervisor 基线比较。

### 8.5 确定性和日志脱敏

同一输入、同一缓存版本、同一 provider 配置和同一旋转参数，至少做两次独立冷跑。以下字段必须完全一致。

- 页面、字形、行、区域、列、块和 academic 角色序列。
- 所有 `column_interval`、分数、阈值结果和 fallback code。
- provider 输出经量化后的候选框顺序。
- cache key、geometry version、paper version 和输出摘要 hash。

运行耗时可以不同，但必须写入独立性能字段，不能参与布局排序或缓存内容。日志只允许包含脱敏 `doc_key = sha256(doc_bytes)[0..12]`、页号、计数、错误码、guard 编号和耗时。日志禁止包含绝对路径、原始文件名、标题、作者、正文片段、glyph 字符串、MCID 列表、PDF bytes、位图 bytes 和 SQLite 记录值。

## 9. 与 `docs/17-translation-layout-and-style-spec.md` 的关系

`docs/17-translation-layout-and-style-spec.md` 继续作为翻译覆盖层、遮罩、样式签名、字号收敛和缓存失效的上层契约。本文件只补充页面几何、L1/L2/L2.5/L3 和区域树。

两份文档的对接点固定如下。

- 两份文档都使用 `visual-normalized-v1`、四旋转、`column_id`、`column_interval` 和逐行 ink union。
- 本文件的 L2 输出供文档 17 的 `flowLeft`、`flowRight`、`flowWidth`、`translation_blocks_with_graphics` 和逐行 masks 使用。段落 hull 不能改变本文件的列区间。
- 文档 17 的 `1.25em` 真实 gutter、显式空格、局部 caption band、#49 spanning tail 和 #51 并排双图注要求在本文件中作为 L2 硬守卫继续有效。
- 文档 17 的翻译缓存版本 `paper-22/mask-10` 在路线 C 启用后按本文件的 `paper-23/mask-10` 规则失效。翻译流版本、样式签名和数学保护规则保持原契约。
- 本任务无需改动文档 17。若后续实现需要加链接，只能增加指向本文件的引用，不能改变文档 17 的阈值和语义。

## 10. 交付检查

交付分支只能包含本文件，或在确有交叉引用需要时包含文档 17 的无冲突引用。必须执行以下检查。

```sh
git diff --check
git diff --name-only origin/main...HEAD
git status --short --branch
git worktree list
```

允许的改动文件集合为

```text
docs/18-layout-v2-standard-pipeline.md
docs/17-translation-layout-and-style-spec.md
```

本任务不执行 Rust、前端、锁文件、PDF、`papers.sqlite`、Issue、Project 或主分支改动。工作树必须 clean。已有 `target/` 和 `node_modules/` 必须保留。普通推送目标为 `origin/MicroJarvis/layout-v2-spec`，不创建 PR，不合入 `main`。
