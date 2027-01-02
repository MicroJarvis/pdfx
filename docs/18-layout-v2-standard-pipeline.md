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
- 所有持久布局记录带 `paper_cache_version = "paper-23"`，版本不匹配时必须失效并从 L0 重建。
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

### 2.1.1 单位和坐标换算

本规范严格区分三种单位。PDF 点 `pt` 是固有旋转后页面上的物理布局单位，`1pt = 1/72in`。归一化坐标 `norm` 是无量纲的 `visual-normalized-v1` 坐标。字形和 raw 流序值分别使用 `em_pt` 和 `raw_index`，二者都不能直接当作页面长度。

旋转后的页面阅读方向尺寸写为 `Wpt` 和 `Hpt`，其单位均为 `pt`。归一化点到页面点的换算为

```text
x_pt = u_norm * Wpt
y_pt = v_norm * Hpt
u_norm = x_pt / Wpt
v_norm = y_pt / Hpt
```

对 `turn = 1` 或 `turn = 3`，`frame()` 使用旋转后的阅读方向尺寸

```text
Wread_pt = if turn % 2 == 0 { Wpt } else { Hpt }
Hread_pt = if turn % 2 == 0 { Hpt } else { Wpt }
[left_pt, right_pt, Wread_pt, Hread_pt] = frame(glyph, [Wpt, Hpt])
```

其中 `glyph.bbox` 的四边界仍是 `norm`，`frame()` 将边界乘以对应的 `pt` 尺寸后返回 `pt`。`Glyph.baseline`、`Glyph.em`、`stroke_width_pt`、页面宽高、RAST 的 `x0`、`x1`、`y0`、`y1` 和所有 ink 间隙均使用 `pt`。`Glyph.raw`、对象序号和行号使用 `raw_index` 或其他无量纲整数。`column_interval`、`bbox`、`quad`、页面占比、IoU、评分、比例、置信度和 `crossing_rows / body_rows` 使用 `norm` 或无量纲值。

`Wread_norm` 和 `Hread_norm` 是阅读方向页面尺寸在 `visual-normalized-v1` 中的无量纲表示，定义为页面归一化边界之差，等价于物理尺寸除以同一阅读方向的物理尺寸

```text
Wread_norm = right_page_u_norm - left_page_u_norm
            = Wread_pt / Wread_pt = 1.0 norm
Hread_norm = bottom_page_v_norm - top_page_v_norm
            = Hread_pt / Hread_pt = 1.0 norm
page_norm² = Wread_norm * Hread_norm = 1.0 norm²
```

它们的取值范围为 `(0, 1]`，完整页面在四种旋转下固定为 `1.0`。任意页面子区域的归一化宽和高分别为 `width_norm = width_pt / Wread_pt` 与 `height_norm = height_pt / Hread_pt`，取值范围为 `[0,1]`。因此 `Wread_norm` 不能被当作 `Wread_pt`，也不能参与需要 `pt` 的间隙或边界计算。任意矩形的面积换算固定为

```text
area_pt²   = width_pt * height_pt
area_norm² = area_pt² / (Wread_pt * Hread_pt)
            = width_norm * height_norm
```

`page_norm²` 是归一化页面面积，不是 `pt²`。后文所有“页面面积比例”都用 `area_norm² / page_norm²` 比较，因此 `0.80 page_norm²` 表示 `0.80`，而不是 `0.80pt²`。

任何涉及 `em` 的阈值都先在 `pt` 中计算，再按需要除以 `Wread_pt` 或 `Hread_pt`。例如

```text
gap_min_pt        = 1.25 * em_pt
edge_tolerance_pt = 0.80 * em_pt
left_norm         = left_pt / Wread_pt
width_norm        = (right_pt - left_pt) / Wread_pt
```

本文件中未带后缀的 `em` 指 `em_pt`，未带后缀的页面长度指当前阅读方向的 `pt` 长度。`0.18`、`0.82`、`0.008`、`0.02`、`0.04`、`0.06`、`0.60`、`0.78`、`0.95` 和 `1e-6` 等数字在公式中均为无量纲 `norm` 或评分比例，除非同一行明确写出 `pt`。`0.5pt`、`1.25em_pt` 和 `6em_pt` 是物理长度。`1e-9 norm` 和 `0.25px` 分别只用于归一化几何和最终投影验收，不能参与 RAST 的 `pt` 计算。`1e-6 norm²` 是面积阈值，不能与 `1e-6 norm` 的坐标量化精度混用。

阈值换算表固定如下。

| 名称 | 内部单位 | 归一化方式 | 用途 |
| --- | --- | --- | --- |
| `em_pt` | `pt` | `em_pt / Wread_pt` 或 `em_pt / Hread_pt` | 字形间隙、边界对齐、最小列宽 |
| `gap_min_pt` | `pt` | `gap_min_pt / Wread_pt` | 真实 gutter 最小宽度 |
| `edge_tolerance_pt` | `pt` | `edge_tolerance_pt / Wread_pt` | 双侧文本边界内点 |
| `bbox`、`quad` | `norm` | 直接使用 `[0,1]` | 持久几何和前端投影 |
| `crossing_ratio` | 无量纲 | `crossing_rows / body_rows` | RAST 硬守卫和异常页回退 |
| `score`、`confidence`、`IoU` | 无量纲 | 保持 `[0,1]` | 评分、插件和验收 |
| `raw_index` | 无量纲整数 | 不换算 | 内容流辅助排序 |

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
pub const PAPER_CACHE_VERSION: &str = "paper-23";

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
    pub paper_cache_version: String,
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
    pub mcid: Option<i32>,      // page-local marked-content ID, if bridged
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

`ImageBox`、`StrokeBox` 和 `FillBox` 是布局保护几何。它们不等价于位图内容，也不携带原始图像 bytes。页面背景或全页表单容器若宽度和高度均超过页面的 `0.95 norm`，默认标记 `is_background = true`，不能单独制造分栏。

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
- `stroke` 是路径的几何边界，包含 hairline 的 `0.5pt` 保护扩张。若 PDFium 原始路径使用 user space，先用 `pad_user = 0.5pt / UserUnit` 扩张，再应用 crop、旋转和归一化。规则线、三线表和边框由 stroke 几何识别。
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

### 3.1.1 MCID 与 `Glyph.raw` 桥接

worker 侧把 `Glyph.raw` 定义为当前页 PDFium text-object 的页内索引。遍历 PDFium text page 后，过滤 generated、hidden、不可归一化和非正交字形，仍必须满足 emitted glyph 的严格递增不变量

```text
raw[0] < raw[1] < ... < raw[n - 1]
```

跳过的 source text-object 不会复用索引。`raw` 的严格递增校验在进入 StructTree 或 RAST 前执行，发现 `raw[i + 1] <= raw[i]` 时，当前页的 MCID 映射和 raw 流序投票一并标记为 unavailable。该页继续使用纯几何 L2，不能因桥接失败触发第二次 PDFium 读取。

PDFium text-object 与 marked-content 的桥接允许两种实现，二者输出完全相同。

1. 原生适配器能从当前 text-object 直接得到 MCID 时，按 text-object 的 `raw` 建立 `raw -> mcid` 关联。
2. 原生适配器不能直接读取 MCID 时，在同一页的 content stream 上维护 `BDC/ BMC / EMC` 栈，将可见 text-object 的 raw 范围映射到最近的有效 marked-content span。适配器输出页级 `RawMcidSpan`。

```rust
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct RawMcidSpan {
    pub raw_start: u32, // raw_index, inclusive
    pub raw_end: u32,   // raw_index, exclusive
    pub mcid: i32,
    pub content_order: u32,
}
```

规范链路固定为

```text
content-stream -> RawMcidSpan -> Glyph.raw
```

content-stream 到 `RawMcidSpan` 再到 `Glyph.raw` 的生成使用一个规范化的确定性算法。内容流遍历以 PDF 操作符出现顺序作为 `content_order`，同一操作符产生的文本对象按 PDFium 返回的 text-object 顺序编号。每个可见、可归一化、非 generated 的 emitted glyph 先得到唯一的 `raw`，再把它放入当前 text-object 的半开区间 `[raw_start, raw_end)`。被过滤的 source text-object 保留其原始索引间隔，但不产生 glyph，也不产生 span。

每个可见 text-object 的 MCID 候选按以下优先级唯一选择。

1. 原生 PDFium text-object bridge 返回的页内 MCID，只有在该 bridge 对整个 text-object 给出单一 MCID 时才可用。
2. 同一 content-stream segment 的 active marked-content 栈中，最近打开且带非负 `/MCID` 的最内层 frame。
3. 若最内层有多个候选，选择 `open_content_order` 最大者。相同 `open_content_order` 仍对应不同 MCID 时，该 text-object 标为 ambiguous。

外层 MCID 只在内层没有有效 MCID 时继承。`Artifact` 或无 MCID 的外层 frame 不覆盖内层有效 MCID。一个 text-object 或内容流 segment 跨越 MCID 边界时，必须在边界处分割成多个半开 raw span。一个 MCID 在内容流中出现多段时产生多个不重叠 `RawMcidSpan`，这些 span 通过 `(mcid, content_order, raw_start)` 组成稳定列表。上述优先级、分割规则和稳定排序共同确定唯一的 `content-stream -> RawMcidSpan` 映射。

原生 bridge 和 content-stream bridge 都必须先生成同一份规范 span 列表，再按 `(raw_start, raw_end, mcid, content_order)` 逐字段比较。二者有任何差异、一个 raw 同时落入两个 MCID、嵌套栈无法唯一选择、同一 MCID 反向指向多个 StructTree element path，或 span 与 emitted `Glyph.raw` 的页号不一致时，当前页返回 `McidAmbiguous`，清空全部 `mcid` 关联并丢弃 StructTree 投票。该回退不再读取页面、不分配第二份内容流表，并继续使用无 MCID 的 L0/L2 几何路径。没有任何 MCID 候选时直接返回 `NoMcid`，`Glyph.mcid` 全为 `None`，同样不分配关联表。

`RawMcidSpan` 必须满足 `raw_start < raw_end`，span 按 `raw_start` 严格递增，任意两个 span 不能重叠，`mcid >= 0`，`content_order` 按 content stream 顺序递增。对每个 `Glyph.raw` 使用二分查找，恰好落入一个 span 时写入 `GlyphQuad.mcid = Some(mcid)`，没有 span 时写入 `None`。一个 glyph 不能同时归属两个 MCID。隐藏 glyph、generated glyph 和没有可见字形的 MCID 不会伪造关联。

一一映射的可验收定义是每个 emitted `Glyph.raw` 最多命中一个 span，每个 `RawMcidSpan` 至少覆盖一个 emitted `Glyph.raw`，同一 MCID 的多段 span 通过其有序列表反向枚举而不合并间隔。映射完成后执行 `raw -> span -> mcid -> element path -> raw span list` 的往返比较，任一步无法得到唯一结果都按 `McidAmbiguous` 页级回退处理。

回溯一致性校验必须双向执行。

- 正向校验要求每个 `Some(mcid)` 都能在当前页 StructTree 找到唯一 element path，且同一 MCID 的所有 mapped raw 保持严格递增。
- 反向校验要求每个 StructTree 叶节点的 mapped MCID 只能覆盖该 element path 的 raw span。一个 MCID 跨越两个不相同的 element path、raw span 部分重叠、span 顺序倒退或页面号不匹配时，当前页的全部 StructTree 投票作废。
- 允许 StructTree 叶节点只有图片、stroke 或隐藏文字而没有可见 glyph。该情况不算桥接错误，但只能保留为几何 `AtomicRegion`，不能制造正文行。
- `mcid: None` 的 glyph 可以继续进入 L0、L2 和检索。它们不参与 StructTree 语义投票。全页没有可映射 MCID 时不分配 StructTree 关联表，并直接走几何路径。

桥接表只在当前页的 worker 调用栈中存在。验证完成后释放 `RawMcidSpan`、element path 和 FFI 句柄。无映射、无 StructTreeRoot 或校验失败都属于零成本回退，不能写入 cache key，不能落盘原始 content stream。

### 3.2 Content Stream raw 索引流序信号

`Glyph.raw` 是 PDFium 页内文字对象索引。实现可以读取原始内容流对象索引作为辅助信号，但必须保留现有字形顺序和页内范围检查。原始索引信号至少计算以下量。

`Glyph.raw` 在 PDFium emitted extraction 序列中始终严格递增。3.2 的 `raw[0..n)` 是把正文 glyph 按当前候选阅读序列重排后的 raw 值序列，重排只改变统计输入的访问顺序，不修改任何 `Glyph.raw` 或 L0 数据。这样既保留 worker 侧严格递增契约，也能量化跨列回顶和阅读顺序的辅助证据。

```text
n                    = |G_body|, a count of body glyphs
backward_pairs       = count(raw[i+1] < raw[i])
backward_distance    = sum(max(0, raw[i] - raw[i+1])) raw_index
q95(S)               = S[k] + alpha * (S[k+1] - S[k])
                       where S is sorted, k=floor(0.95*(|S|-1)),
                       alpha=0.95*(|S|-1)-k
revisit_jumps        = count(raw[j] <= q95({raw[0], ..., raw[j-1]}) - jump_floor)
horizontal_breaks    = sum(break_i) / max(1, same_baseline_pairs)
mono                 = 1 - backward_pairs / max(1, n - 1)
revisit              = 1 - min(1, revisit_jumps / max(1, n / 8))
continuity           = 1 - horizontal_breaks
raw_vote             = 0.40*mono + 0.25*revisit + 0.35*continuity
```

上式中 `n > 0` 时使用各分式。`n = 0` 时不把空集合视为连续证据，规范定义 `backward_pairs = backward_distance = revisit_jumps = horizontal_breaks = mono = revisit = continuity = raw_vote = 0.0`。

`q95(S)` 只对 `|S| >= 1` 定义，`|S| = 1` 时直接等于该唯一 raw。`revisit_jumps` 的 `j` 从 `1` 到 `n-1`，因此每次比较都使用当前 glyph 之前已经出现的 raw 前缀。`jump_floor` 的精确定义为

```text
max_raw_index_span = max(raw) - min(raw) + 1 raw_index
jump_floor         = max(2 raw_index,
                         ceil(0.05 * max_raw_index_span))
```

当 `n = 0` 时 `jump_floor = 2 raw_index`、`q95` 不调用、所有 raw 投票项为 `0.0`。在 `n > 0` 时，`jump_floor` 是整数 `raw_index`，范围为 `[2, max(2, max_raw_index_span)]`，`q95` 是可带线性插值的小数 `raw_index`。`backward_distance` 只用于诊断，不能改变 `raw_vote`。

`horizontal_breaks` 的单位和计算固定如下。把同一 `turn`、同一 baseline band、且两端都属于 `B_e` 的非空 glyph 按 `left_pt` 稳定排序。每个相邻 pair `i` 的 `gap_i_pt = max(0pt, left_pt(i+1) - right_pt(i))`，`span_i_pt = max(0.5pt, min(width_pt(i), width_pt(i+1)))`，`gap_floor_pt = max(1.25*em_pt, 0.008*Wread_pt)`。定义

```text
break_i = clamp(
    (gap_i_pt - gap_floor_pt) / max(gap_floor_pt, span_i_pt),
    0,
    1
)
horizontal_breaks = sum(break_i) / max(1, same_baseline_pairs)
```

`same_baseline_pairs` 是上述相邻 pair 的数量，`gap_i_pt`、`span_i_pt` 和 `gap_floor_pt` 的单位是 `pt`，`break_i` 和 `horizontal_breaks` 是 `[0,1]` 的无量纲比例。显式空格或单个 justified word gap 只贡献该 pair 的有限 `break_i`，不能单独形成 gutter。只有 L2 几何候选的硬守卫才能决定分栏。跨页、页眉页脚、公式、图注和被锁定的不可切分实体不进入 `G_body` 或 `same_baseline_pairs`。`mono`、`revisit`、`continuity` 和 `raw_vote` 最终都 clamp 到 `[0,1]`，不把 `pt` 或 `em_pt` 混入 raw 计数。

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
- 公式行高度超过正文 `1.35*em_pt`，且横向跨度超过同页正文中位宽的 `0.55 norm`。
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

`A_locked` 和 `G_graphic` 先做有限合并。只有同一类型、相邻边距不超过 `0.25*em_pt` 且合并后不跨越正文候选的对象才允许合并。全页背景、透明表单容器和重复 tiled image 先标记为背景，再从阻断集合中移除。

RAST 使用页面阅读方向坐标。`turn = 0` 使用宽乘高，`turn = 1` 和 `3` 交换轴，`turn = 2` 保持宽高。每个候选必须记录自己的 `turn`，不能把横向页的 gutter 直接复用到纵向页。

RAST 的候选边界和矩形面积在 `pt` 中计算，只有写入 `column_interval` 或区域 bbox 时才除以 `Wread_pt` 和 `Hread_pt` 转成 `norm`。设候选为 `C = [x0_pt, x1_pt] × [y0_pt, y1_pt]`，其宽度 `g_pt = x1_pt - x0_pt`，高度 `h_pt = y1_pt - y0_pt`。候选中心 `center_pt = (x0_pt + x1_pt) / 2`，中心归一化值为 `center_norm = center_pt / Wread_pt`。`em_pt` 由当前页正文 glyph 的中位 `Glyph.em` 得到。

`area_pt2(E)` 表示几何集合 `E` 的 union 面积，单位为 `pt²`，重复重叠部分只计算一次。`ink(r)` 是行 `r` 的非空 glyph ink union。若一个集合为空，`area_pt2(E) = 0pt²`。这些定义同时用于切片占用、`crossing_rows` 和 `locked_penalty`。

### 4.3 竖向空白矩形枚举和裁剪

候选竖向空白矩形的左右边界来自下列有序集合。

```text
X_pt = {0pt, Wread_pt}
     ∪ {left_pt(g), right_pt(g) for g in B_body}
     ∪ {left_pt(a), right_pt(a) for a in A_locked}
     ∪ {left_pt(g), right_pt(g) for g in G_graphic}
     ∪ {left_pt(m), right_pt(m) for m in M_margin}
```

候选枚举前先把 `X_pt` 映射为 `round(1e6 * x_pt / Wread_pt)` 的 `x_quantum`，量化精度为 `1e-6 norm`，再按量化值去重并还原为 `pt`。保留每箱中最小来源索引的稳定代表。只枚举满足以下条件的 `(x0_pt, x1_pt)`。

- `x1_pt - x0_pt >= max(1.25 * em_pt, 0.008 * Wread_pt)`。
- 矩形中心归一化值位于 `[0.18, 0.82] norm`，局部 caption band 可使用 `[0.20, 0.80] norm`。
- 矩形从正文带的上边界延伸到下边界，或由同一 caption band 的上下边界限制。
- 以 `C_core` 表示扣除交叉豁免区后的核心通道。普通正文候选要求 `ink_body ∩ C_core = ∅`。通栏标题、展示公式和短跨栏行先锁定为 `AtomicRegion` 并从 `B_body` 移除，不能作为核心通道的正文墨迹，也不能贡献 `crossing_rows`。

正文 crossing 只有一个受控例外。页面已由 L2.5 判定为局部异常页，且主栏模板已经在其他页面通过 L2 硬守卫时，允许对当前页使用降级 `C_soft`。`C_soft` 可以包含不超过 `0.20` 的 eligible body rows，候选只能继承已有主模板的列边界，不能由 crossing rows 新建分栏。普通页面、通栏标题、展示公式和短跨栏行不使用 `C_soft`。因此“无墨核心通道”和“异常页最多 20% crossing rows”分别属于标准分栏和已有模板回退，两者不能同时作为新 gutter 的证据。

裁剪按以下顺序进行。

1. 用页边界裁剪，边界单位为 `pt`。
2. 用 locked atomic region 的左右边和垂直跨度裁剪。矩形若穿过实体，缩短到实体边缘。缩短后不满足 `g_pt >= max(1.25*em_pt, 0.008*Wread_pt)` 的候选直接丢弃。
3. 用页眉页脚和页码带裁剪。边缘 artifact 的间隙不能成为正文 gutter。
4. 用正文行墨迹做连续性裁剪。标准候选的 `C_core` 内不得有 eligible body ink。若只剩局部异常页的 `C_soft`，必须计算 `crossing_rows / body_rows`，超过 `0.20` 的候选直接丢弃。
5. 用页面中轴、列宽中位数和局部 band 边界做最终裁剪。裁剪必须保留原始候选的稳定键。

候选按 `(turn, center_bin, -body_pairs, -support, x0_pt, x1_pt)` 稳定排序。`center_bin = floor(center_pt / em_pt)` 是无量纲整数。单位相同的候选同票时依次比较总证据降序、到页面中轴距离升序、bin 升序、`x0_pt` 升序。

### 4.4 RAST 评分和硬阈值

每个候选先在 `pt` 中建立 `C = [x0_pt, x1_pt] × [y0_pt, y1_pt]`，再计算以下无量纲量。设 `g_pt = x1_pt - x0_pt`、`h_pt = y1_pt - y0_pt`。`B_e` 是候选垂直跨度内的 eligible body rows，通栏标题、展示公式、短跨栏行、caption band 和页边缘 artifact 都已从 `B_e` 移除。

`body_pairs` 是 `B_e` 中左右两侧均有正文墨迹的行数，`independent_rows` 是这些行的不同 baseline ID 数量。设候选配对行的基线范围为 `[pair_y0_pt,pair_y1_pt]`，全页 eligible body 基线范围为 `[body_y0_pt,body_y1_pt]`，则

```text
body_height_raw =
    (pair_y1_pt - pair_y0_pt) / max(0.5pt, body_y1_pt - body_y0_pt)
body_height = clamp(body_height_raw, 0, 1)
```

`body_height_raw` 的分子和分母均为 `pt`，结果是无量纲实测比值。由于 baseline 带使用 `+em_pt` 边界项，`body_height_raw` 合法地可能略大于 `1.0`，例如 DentalGEN 的稳定实测值约为 `1.001`。`body_height` 是唯一进入评分和硬守卫的归一化量，定义为 `clamp(body_height_raw, 0, 1)`，范围固定为 `[0,1]`，因此该样本的评分值为 `body_height = 1.000`。诊断可以同时保留两个字段，但不得把原始实测比值当作评分项。

```text
channel                 C_core 的连续无墨通道分数
bilateral_text_density  gutter 两侧的正文行密度
edge_alignment          左右正文边界的对齐分数
aspect_ratio            候选竖向长宽比得分
penetration             候选垂直跨度贯穿正文带的分数
content_stream_vote     L1 Content Stream 投票项
struct_support          通过 MCID 的结构辅助分数
crossing_penalty        eligible body rows 的贯穿比例
locked_penalty          与锁定实体的面积交叠比例
```

量化分辨率为 `1e-6 norm`，换算到候选横向长度为 `Wread_pt * 1e-6 pt`。把 `C_core` 的垂直范围均分为

```text
K = min(256, max(32, ceil(h_pt / max(2*em_pt, 0.5pt))))
dy_pt = h_pt / K
slice_k = [y0_pt + k*dy_pt, y0_pt + (k+1)*dy_pt]
```

个切片。第 `k` 个切片的正文占用率为

```text
o_k = clamp(area_pt2(ink_body ∩ slice_k) / (g_pt * dy_pt), 0, 1)
channel = 1 - (sum(o_k) / K)
```

`area_pt2` 的单位为 `pt²`，因此 `o_k` 和 `channel` 都在 `[0,1]`。标准候选要求每个 `o_k = 0`，浮点实现允许的占用误差为 `1e-9 pt²`。

两侧正文带的宽度为

```text
s_pt = min(0.25*Wread_pt, max(6*em_pt, 4*g_pt))
d_left  = count(row ∈ B_e with ink in [x0_pt-s_pt, x0_pt]) / max(1, |B_e|)
d_right = count(row ∈ B_e with ink in [x1_pt, x1_pt+s_pt]) / max(1, |B_e|)
bilateral_text_density = sqrt(clamp(d_left,0,1) * clamp(d_right,0,1))
```

`d_left`、`d_right` 和 `bilateral_text_density` 是无量纲比例。对每个配对正文行 `r` 取左右 ink 边界 `L_r_pt` 和 `R_r_pt`，定义

```text
L_med_pt = median({L_r_pt})
R_med_pt = median({R_r_pt})
MAD_L_pt = median({abs(L_r_pt - L_med_pt)})
MAD_R_pt = median({abs(R_r_pt - R_med_pt)})
```

这些边界和平均绝对偏差的单位都是 `pt`。边界对齐分数为

```text
edge_alignment = 0.5 * (
    clamp(1 - MAD_L_pt / (0.8*em_pt), 0, 1)
  + clamp(1 - MAD_R_pt / (0.8*em_pt), 0, 1)
)
```

候选长宽比和正文贯穿度为

```text
aspect_ratio = clamp(((h_pt / g_pt) - 4) / (12 - 4), 0, 1)
penetration  = clamp(
    (min(y1_pt, body_y1_pt) - max(y0_pt, body_y0_pt))
    / max(0.5pt, body_y1_pt - body_y0_pt),
    0,
    1
)
```

`aspect_ratio` 要求 `h_pt / g_pt >= 4` 才能进入候选。`penetration` 的分子和分母都是 `pt`，结果无量纲。`body_y0_pt` 和 `body_y1_pt` 是当前 `turn` 的 eligible body baseline 带外边界。

`crossing_rows = |{r ∈ B_e : area_pt2(ink(r) ∩ C) > 1e-9 pt²}|`，`body_rows = |B_e|`。`content_stream_vote` 使用 3.2 的 `raw_vote`，并在写入 RAST 前 clamp 到 `[0,1]`。`struct_support = min(1, tagged_body_pairs / 3)`，其中 `tagged_body_pairs` 是通过 MCID 双向校验且在 gutter 两侧形成配对的正文行数。无 StructTree 或无映射时 `struct_support = 0`，不扣分。

令

```text
crossing_penalty = crossing_rows / max(1, body_rows)
locked_penalty   = clamp(
    area_pt2(C ∩ A_locked) / max(1pt², area_pt2(C)),
    0,
    1
)
score0 = 0.25*channel
       + 0.20*bilateral_text_density
       + 0.15*edge_alignment
       + 0.10*aspect_ratio
       + 0.15*penetration
       + 0.10*content_stream_vote
       + 0.05*struct_support
score = clamp(score0 - 0.30*crossing_penalty - 0.50*locked_penalty, 0, 1)
```

所有评分项和权重均为无量纲，权重和为 `1.00`。`crossing_rows` 只统计 `B_e` 中墨迹穿过 `[x0_pt,x1_pt]` 的行。标准新分栏要求 `crossing_rows = 0`、`channel = 1`、`locked_penalty = 0`。局部异常页回退要求 `0 < crossing_penalty <= 0.20`、`channel >= 0.80`、`locked_penalty = 0`，且只能继承已存在的主栏模板，不能单页新建 gutter。

总分只有在所有硬守卫通过时才有意义。接受阈值为 `score >= 0.78`，保留为候选的最低阈值为 `0.62`。低于 `0.78` 的候选不能改写整页列标记，只能作为诊断证据。

硬守卫固定如下。

- `body_pairs >= 3`。
- `independent_rows >= 4`，或 `body_height >= 0.60`。
- 配对正文左边界和右边界分别以中位数建模。内点必须满足左右边界均在 `0.8*em_pt` 内，内点数至少 `3` 且不低于原 body candidates 的一半。
- 中缝中心 spread、左右边界 spread 均不超过 `0.8*em_pt`。
- 标准新分栏要求 `channel = 1` 和 `crossing_rows = 0`。局部异常页只允许 `crossing_rows / body_rows <= 0.20`，并且必须满足 4.3 的 `C_soft` 继承条件。
- 候选不得穿过锁定实体。与实体仅在容差边界接触时也保留实体完整性。
- 候选左右区域各自至少包含两条正文基线，且每个区域的有效宽度不小于 `6*em_pt`。
- `h_pt / g_pt >= 4`、`penetration >= 0.60`、`bilateral_text_density >= 0.60`。
- 候选不能只由显式空格、单行 justified gap、页码、规则线或单个图片边缘产生。

已有 DentalGEN 第 3 页的中缝基线必须继续通过。真实稳定中缝约为 `a≈294.3–295.0pt`、`b≈306.2–306.5pt`、`b-a≈11.9pt`、`em≈8.9663pt`，因此 `(b-a)/em≈1.33`。一期门槛使用 `1.25*em_pt`，不使用会丢失该中缝的 `1.5*em_pt`。修复后的候选应接近 `center≈300.544pt`、`body_pairs=52`、`body_height_raw≈1.001`、`body_height=1.000`、`crossing_rows=0/64`。诊断日志只写脱敏样本 ID。

### 4.5 受约束 Recursive X-Y Cut

RAST 选出中缝后建立区域树。Recursive X-Y Cut 的切分顺序固定为先水平带，再在每个水平带内做垂直切分。每个切分候选必须同时满足几何约束和角色约束。

水平带规则如下。

- 带边界只能位于两条正文基线带之间，或 locked atomic region 的完整外边界。
- 带内不能切穿展示公式、Figure、Table、caption band、页眉、页脚和页码。
- 上下子区域各自必须含有正文、标题或完整 atomic region。空白边缘不能单独形成区域。
- 带高至少为 `1.5*em_pt`。包含展示公式或表格时使用其完整高度。
- 规则线和图片的空白间隔只有在同一带内有文字或结构证据时才可用于切分。

垂直切分规则如下。

- 切分位置来自已接受的竖向空白矩形或通过 MCID 校验的结构边界。
- 切分不能穿过 locked atomic region。穿过一个 `Figure`、`Table`、公式主体或 caption band 的候选直接拒绝。
- 左右子区域各自必须有两条正文基线或一个完整的 atomic region 加一条正文基线。
- 子区域的最小有效正文宽度为 `6em_pt`。当 `Wread_pt < 12*em_pt` 时整页保持单栏。若写入归一化诊断，该条件等价于 `Wread_norm < 12*em_pt / Wread_pt`。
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

页面宽高在 `0.5pt` 或 `0.002 norm` 内进入同一页宽簇。旋转必须精确相同。中缝中心在 `0.02 norm` 归一化宽度内进入同一 seam 簇，列宽中位数在 `0.03 norm` 归一化宽度内进入同一列宽簇。每个簇保存计数、加权票数、页面索引的最小值和最近窗口时间戳，使用 `BTreeMap` 或等价稳定结构。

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

页面与主模板的中缝中心偏差超过 `0.04 norm`、列宽偏差超过 `0.06 norm`、正文页比例低于 `0.35`、图形覆盖率超过 `0.55` 或出现单栏摘要、全幅图、附录标识时，标记为局部异常页。异常页保留自己的 L2 结果，主模板只作为低权重排序和诊断证据。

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
- RAST 的页级临时内存和精确超限分支见 5.5。布局候选最多 `4096` 个，保留候选最多 `128` 个。超限时页级降级为受限 Recursive X-Y Cut 或单栏，并记录 `LayoutBudgetExceeded`。
- 10000 页稠密文档的额外内存上界为 `O(window + batch + cluster_summary)`，不得出现 `O(page_count * glyph_count)` 分配。任何页级临时表在提交或丢弃后释放。

性能门槛为以下值。

- 单页 L2 计算目标为 p95 `<= 8 ms`，硬上限 `<= 25 ms`，不含首次启动 PDFium 和磁盘 IO。
- 106 页冷启动的 Tier 0 与基线相比增加不超过 `5%` 或 `2 ms`，取较宽的上限。
- 106 页 Tier 1 完整建索引的 p95 增加不超过 `5%` 或 `10 ms`。
- 10,000 页稠密压力样本不 OOM，不产生未界定增长，且单批峰值不超过现有 `peak_pending_pages` 与 `peak_batch_glyphs` 预算。

### 5.5 RAST 静态边界、优先级队列和 OOM 降级

RAST 先对输入做页级预检，再进行任何可增长分配。预检使用以下常量。

```text
N_max             = 8192  non-background obstacles
L_max             = 8192  eligible body line representatives
X_max             = 2 + 2*(N_max + L_max) = 32770 x_quantum values
K_work            = 4096  candidate priority-queue entries
K_keep            = 128   retained candidates
grid_side         = 2048  occupancy bitset side length
RAST_BYTES_LIMIT  = 16 * 1024 * 1024 = 16777216 bytes
```

`N_max` 统计合并后的 `A_locked ∪ G_graphic ∪ M_margin`。同一类型、同一连通保护区域只计算一次。`L_max` 统计由行 union 产生的 body line representatives，不能把单个 glyph 当作独立 RAST line。`X_pt` 量化后使用 `u32 x_quantum`，因此

```text
N_obstacle = |A_locked ∪ G_graphic ∪ M_margin| after finite merge
L_body     = number of body line representatives
```

其中 `N_obstacle` 和 `L_body` 都是页内非负整数，且预检分别与 `N_max`、`L_max` 比较。`X` 表示 `X_pt` 量化去重后的 `x_quantum` 集合。

```text
|X| <= 2 + 2*N_max + 2*L_max = 32770
```

成立于预检通过时。每个 `x_quantum` 只保留最小来源索引，去重后按 `(x_quantum, source_kind, source_index)` 稳定排序。若候选边界来自 `pt`，先计算 `x_quantum = round(1e6 * x_pt / Wread_pt)`，恢复时使用 `x_pt = x_quantum * Wread_pt / 1e6`。量化误差不超过 `0.5e-6 norm`，对应 `0.5e-6 * Wread_pt pt`。

候选优先级队列是有界最大堆。`score_upper_bound` 是当前候选在尚未扫描证据全部取最大值时的可达分数上界，先 clamp 到 `[0,1]`，因此不会因扫描顺序改变。`center_quantum = round(1e6 * center_norm)`，单位为 `x_quantum`。排序键固定为

```text
(score_upper_bound desc,
 body_pairs desc,
 penetration desc,
 turn asc,
 center_quantum asc,
 x0_quantum asc,
 x1_quantum asc)
```

堆容量为 `K_work`，保留结果按相同键截取前 `K_keep`。队列已满时继续扫描只允许替换现有低优先级候选，不得增长容量。每个候选、障碍和 line representative 的存储大小按包含 padding 的固定槽计算。RAST working set 的静态预算如下。

| 区域 | 槽数和槽大小 | 字节 |
| --- | --- | ---: |
| `X` 去重数组 | `32770 × 8` | `262160` |
| 障碍物槽 | `8192 × 128` | `1048576` |
| 行代表槽 | `8192 × 128` | `1048576` |
| 占用 bitset | `2048 × 2048 / 8` | `524288` |
| 候选优先级队列 | `4096 × 160` | `655360` |
| 保留候选和排序 scratch | `128 × 256` | `32768` |
| 固定栈、切片和扫描 scratch | 固定预算 | `4194304` |
| allocator、serde 和错误路径余量 | 固定预算 | `4194304` |
| **合计** |  | **`11960336`** |

实现必须把所有 RAST `Vec` 预分配为上述容量，禁止在扫描循环中隐式扩容。`11960336 bytes < RAST_BYTES_LIMIT`，剩余 `4816880 bytes` 是固定的页级边界检查预留，不能被工作数组或 allocator 隐式使用。实现可以在编译期写入等价的 `const` 断言

```rust
const RAST_BYTES: usize = 11_960_336;
const RAST_BYTES_LIMIT: usize = 16 * 1024 * 1024;
const _: () = assert!(RAST_BYTES <= RAST_BYTES_LIMIT);
```

working-set 判定是确定性的静态字节判定，不读取 OS RSS、进程峰值或 allocator 当前状态。协议中的每个槽大小已经包含实现所需的 padding，必须满足以下精确上界公式。

```text
RAST_BYTES =
    X_max * 8
  + N_max * 128
  + L_max * 128
  + (grid_side * grid_side / 8)
  + K_work * 160
  + K_keep * 256
  + 4_194_304
  + 4_194_304
  = 11_960_336 bytes
RAST_BYTES_LIMIT = 16_777_216 bytes
RAST_HEADROOM = RAST_BYTES_LIMIT - RAST_BYTES
               = 4_816_880 bytes
```

`RAST_HEADROOM` 仍是固定预算，不是允许隐式分配的额度。实现必须使每个实际槽的 `size_of` 加 padding 不超过表中槽大小，所有工作数组使用固定容量或 `try_reserve_exact` 一次性取得该容量，扫描循环禁止 `reserve`、递归堆增长、日志缓冲增长和临时位图复制。`RAST_BYTES <= RAST_BYTES_LIMIT` 是唯一的静态内存接受判定。`try_reserve_exact` 失败时按 `Allocation` 分支处理，但不能以 OS RSS 或未定义的“平台报告”替代该判定。

当 `N_obstacle > N_max`、`L_body > L_max` 或唯一量化后的 `|X| > X_max` 时，`streaming cut` 的输入、输出和算法必须固定。输入是 L0 的只读几何视图和可重启的边界迭代器 `BoundarySource`，包含页面 `Wread_pt`、`Hread_pt`、`em_pt`、`turn`、`B_body`、`A_locked`、`G_graphic`、`M_margin`、可选的已验证主栏模板，以及触发原因 `Preflight`、`Allocation` 或 `CandidateCap`。迭代器按 `(source_kind, source_index, edge_kind)` 稳定产生边界，扫描时只保留当前 `x0_quantum`、当前 `x1_quantum`、一个候选槽和固定深度 `8`、最多 `32` 个区域节点的工作栈。它先以饱和计数确认 `|X| > X_max`，再以 `round(1e6*x_pt/Wread_pt)` 量化、合并相同量化值并按递增顺序重新遍历，不能为了 streaming cut 把超限的 `X` 整体存入内存。

`BoundarySource` 的每个元素固定为 `{ source_kind, source_index, edge_kind, x_pt }`，其中 `source_kind` 的稳定顺序为 `Page`, `Body`, `Atomic`, `Graphic`, `Margin`，`edge_kind` 的稳定顺序为 `Left`, `Right`，`source_index` 是来源集合内的零基索引，`x_pt` 是有限 `pt`。它必须支持从头重启和相同输入的相同遍历结果。`StreamingCutResult` 的 `accepted_gutters[]`、`regions[]`、`fallback_code` 和 `diagnostics` 是唯一输出。`accepted_gutters[]` 预留容量为 `31`，`regions[]` 预留容量为 `32`，诊断只保存计数、触发原因和错误码，不复制 L0 glyph 或 graphic。

streaming cut 对每个活动区域按 `(x0_quantum, x1_quantum)` 字典序逐对扫描，使用与 4.4 相同的 `channel`、`penetration`、正文配对、锁定实体完整性和 `score >= 0.78` 硬守卫。每个活动区域只保留一个最高优先级候选，平票使用 5.5 的稳定键。输出协议固定为 `StreamingCutResult`，其 `accepted_gutters[]` 长度最多为 `31`，每个元素是 `Rect`，`regions[]` 长度最多为 `32`，每个区域沿用 4.5 的 `bbox`、`children`、`locked_entities`、`column_id`、`column_interval`、`reading_rank` 和 `evidence_mask` 字段，并附带 `fallback_code` 与 `diagnostics`。`accepted_gutters` 和区域 `bbox` 都是 `norm`，`regions` 的叶子不超过 `32`、树深不超过 `8`。输出不得改变 L0。若任一候选无法证明两侧正文、锁定实体、caption band 和最小区域宽度完整，或没有候选通过硬守卫，则丢弃本次候选，保留 `A_locked`，输出单栏 `[0,1]` 和 `fallback_code = SingleColumnEvidenceInsufficient`。该结果不使用 occupancy grid、RAST priority queue 或 C_soft 新建 gutter。只有已经存在且通过 L2.5 校验的主栏模板，才可在局部异常页回退时提供既有边界。

OOM 和预算分支必须精确到以下顺序。

1. `N_obstacle > N_max`、`L_body > L_max` 或去重后 `|X| > X_max` 时，返回 `LayoutBudgetExceeded::Preflight`。不分配 occupancy grid，不枚举候选。保留已锁定实体，执行上述无 RAST 的 `streaming cut` 受限 Recursive X-Y Cut。若没有安全切分，输出单栏。
2. 预检通过但任一固定槽 `try_reserve_exact` 失败时，立即释放已分配 RAST scratch，返回 `LayoutBudgetExceeded::Allocation`。静态 `RAST_BYTES` 已在预检中确认不超过 `RAST_BYTES_LIMIT`，因此不能再通过 OS RSS 或其他运行时内存指标改变判定。只允许一次无堆增长的 streaming cut，使用已经量化和排序的 `X`。streaming cut 不能证明两侧正文和 atomic region 完整性时输出单栏。
3. `K_work` 已满时不算 OOM。按优先级替换低分候选，最终只保留 `K_keep`。若候选扫描计数仍超过 `4*K_work`，停止扫描并返回 `LayoutBudgetExceeded::CandidateCap`，执行第 2 步的 streaming cut。
4. 任一降级路径都不得使用 `C_soft` 新建 gutter。只有 L2.5 已有主栏模板时，局部异常页才可以继承模板。所有降级结果写入 `fallback_code` 和诊断计数，不能改变 L0 glyph、graphic 或 source。

## 6. L3 二期插件接口

### 6.1 纯 Rust trait

L3 的插件接口必须是纯 Rust。插件不能接收 PDFium 句柄、前端对象、SQLite 连接或原始 PDF 路径。默认实现不得链接推理运行时。

```rust
pub const LAYOUT_HINT_SCHEMA: &str = "pdfx/layout-hint";
pub const LAYOUT_HINT_SCHEMA_VERSION: u16 = 1;
pub const COLUMN_TEMPLATE_SCHEMA: &str = "pdfx/column-template";
pub const COLUMN_TEMPLATE_SCHEMA_VERSION: u16 = 1;

pub trait LayoutHintProvider: Send + Sync {
    fn name(&self) -> &'static str;
    fn schema(&self) -> &'static str { LAYOUT_HINT_SCHEMA }
    fn schema_version(&self) -> u16 { LAYOUT_HINT_SCHEMA_VERSION }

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
    pub schema: &'static str,
    pub schema_version: u16,
    pub geometry_version: &'static str,
    pub paper_cache_version: &'static str,
    pub page_index: u32,
    pub rotation_deg: u16,
    pub document_template: Option<ColumnTemplateSummary>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ColumnTemplateSummary {
    pub schema: String,
    pub schema_version: u16,
    pub paper_cache_version: String,
    pub template_id: u64,
    pub page_cluster_id: u64,
    pub rotation_cluster_id: u8,
    pub seam_cluster_id: u64,
    pub page_width_pt: f64,
    pub page_height_pt: f64,
    pub rotation_deg: u16,
    pub seam_center_pt: Option<f64>,
    pub seam_center_norm: Option<f64>,
    pub seam_spread_pt: Option<f64>,
    pub seam_support: f32,
    pub column_count: u8,
    pub column_intervals: Vec<[f64; 2]>,
    pub column_widths_pt: Vec<f64>,
    pub column_width_agreement: f32,
    pub edge_alignment: f32,
    pub raw_order_support: f32,
    pub support_pages: u32,
    pub eligible_pages: u32,
    pub weighted_vote: f32,
    pub confidence: f32,
    pub source: ColumnTemplateSource,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum ColumnTemplateSource {
    GeometryL2,
    DocumentVoteL2_5,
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
    pub schema: String,
    pub schema_version: u16,
    pub geometry_version: String,
    pub paper_cache_version: String,
    pub page_index: u32,
    pub rotation_deg: u16,
    pub provider_name: String,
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

`LayoutHintContext.schema` 必须等于 `LAYOUT_HINT_SCHEMA`，`schema_version` 必须等于 `LAYOUT_HINT_SCHEMA_VERSION`，`geometry_version` 必须等于 `GEOMETRY_VERSION`，`paper_cache_version` 必须等于 `PAPER_CACHE_VERSION`。provider 的 `schema()`、`schema_version()`、`LayoutHintResult.schema` 和 `LayoutHintResult.schema_version` 必须四者完全相同，`LayoutHintResult.paper_cache_version` 也必须等于当前 context 的 `paper_cache_version`。实现只接受 `pdfx/layout-hint` 版本 `1` 和 `paper-23`，未知 schema、版本或 cache version 直接触发第 3 项版本守卫。

`ColumnTemplateSummary` 的全部字段都必须通过以下校验。`schema` 必须等于 `pdfx/column-template`，`schema_version` 必须等于 `1`，`paper_cache_version` 必须等于 `PAPER_CACHE_VERSION`。`template_id`、`page_cluster_id` 和 `seam_cluster_id` 是同一文档和 cache version 内稳定的无量纲整数，`rotation_cluster_id` 只能取 `0`、`1`、`2`、`3`，并与 `rotation_deg / 90` 相同。`page_width_pt`、`page_height_pt` 是大于 `0pt` 的有限值，`rotation_deg` 只能取 `0`、`90`、`180`、`270`。`seam_center_pt`、`seam_center_norm` 和 `seam_spread_pt` 必须同时为空或同时存在，存在时要求 `seam_spread_pt >= 0pt`、`abs(seam_center_norm - seam_center_pt / page_width_pt) <= 1e-6 norm`。`seam_support`、`column_width_agreement`、`edge_alignment`、`raw_order_support`、`weighted_vote` 和 `confidence` 均为 `[0,1]`。`column_count` 必须等于 `column_intervals.len()` 和 `column_widths_pt.len()`，范围为 `1..=8`。每个 interval 使用 `norm`，满足 `0 <= left < right <= 1`，按左边界严格递增且不能重叠。每个 `column_widths_pt[i]` 必须与 `(right-left) * page_width_pt` 相差不超过 `0.5pt`。`support_pages <= eligible_pages`，二者为页数整数。`source` 只能取 `GeometryL2` 或 `DocumentVoteL2_5`。任一校验失败时 `document_template` 置空，provider 仍可运行页面级无模板路径。

`LayoutHintResult` 的 `schema`、`schema_version`、`geometry_version`、`paper_cache_version`、`page_index`、`rotation_deg`、`provider_name`、`provider_version` 和 `boxes` 都参与确定性输出。`geometry_version`、`paper_cache_version`、`page_index` 和 `rotation_deg` 必须逐字段等于当前 `LayoutHintContext`，旋转只能是 `0`、`90`、`180` 或 `270`。`provider_name` 和 `provider_version` 使用不超过 128 字节的 UTF-8 标识，不能包含路径、空字节或当前时间。`boxes` 的每个框都继承当前页 `geometry_version` 和 `paper_cache_version`，由六项守卫逐框校验。`NoopLayoutHintProvider` 返回空 `boxes`，但仍返回固定 schema、版本、当前页 geometry、`paper-23`、页号、旋转、名称 `noop` 和版本 `0`，确保默认路径可验证且零权重。

`LayoutHintCategory` 至少包括 `ColumnBoundary`、`Heading`、`Figure`、`Table`、`Formula`、`Caption`、`Artifact` 和 `ReadingOrderEdge`。类别未知时拒绝该框。输出框必须按 `category`、`bbox` 的量化元组、`ordinal` 稳定排序。置信度使用 `[0,1]`，保留至少 6 位可复现的小数精度。

位图回调按需执行。回调必须带页面、归一化 bbox、最大边长和缩放。实现可以返回 `BitmapUnavailable`，插件必须把它视为页级无提示结果。位图只存在于调用栈或受限内存中，调用结束后释放，不能进入缓存、日志或 `papers.sqlite`。

### 6.2 默认实现和权重

默认 provider 是 `NoopLayoutHintProvider`。它返回空集合，不分配位图，不调用外部服务，不启动推理，不读取原始图像，不改变 Tier 0/Tier 1 延迟。默认权重为零，直到显式配置 provider、版本和验证开关。

任意 provider 的提示只能以候选票形式加入 L2。提示权重上限为 L2 总分的 `0.10`。提示不能越过 locked atomic region、列最小宽度、跨栏守卫、MCID 逐页校验或页面预算。

### 6.3 六项确定性误框回退守卫

以下六项守卫按固定编号执行。任一守卫失败，当前页丢弃该 provider 的全部提示并回到无插件的 L1/L2 结果。失败不会中止文档索引。

第 1 项和第 5 项使用 2.1.1 定义的 `page_norm² = 1.0 norm²`。对每个框 `b` 先计算 `area_norm²(b) = (b.right-b.left) * (b.bottom-b.top)`，再计算 `total_area_norm² = Σ area_norm²(b)`。因此下文的 `0.80 page_norm²` 和 `0.65 page_norm²` 分别是 `0.80` 和 `0.65` 的无量纲面积上限，不能用 `pt²` 面积直接比较。

1. **几何有效性守卫**。框必须有限、在 `[0,1]²` 内、面积大于 `1e-8 norm²`，且 `left < right`、`top < bottom`。
2. **类别和置信度守卫**。类别必须是已知枚举，`confidence < 0.60` 或置信度非有限的框全部拒绝。未知类别不能降级为正文。
3. **版本和页面守卫**。`LayoutHintResult.geometry_version`、`paper_cache_version`、`page_index`、`rotation_deg`、`schema = "pdfx/layout-hint"`、`schema_version = 1`、provider schema 和 `ColumnTemplateSummary` schema 必须与当前页及当前 cache version 一致。版本不匹配、schema 未知、页号越界、旋转不在四值集合或模板字段校验失败时回退。
4. **保护实体冲突守卫**。框若穿过 locked atomic region、页眉页脚页码或非背景 graphic，且重叠面积超过较小实体面积的 `0.15`，回退整页提示。
5. **规模和预算守卫**。单页框数超过 `128`、总框面积超过页面的 `0.80 page_norm²`、单框覆盖超过 `0.65 page_norm²`，或位图请求超出 `16 MiB`、`max_side > 1024 px` 时回退。
6. **确定性和运行守卫**。provider 超过 `20 ms` 页级预算、位图回调失败、重复调用输出 schema、版本、排序或字段不一致，或返回未排序重复 ordinal 时回退。

每次回退只记录守卫编号和错误码。日志不能记录提示框原文、图像 bytes 或原始文件名。

## 7. 输出、缓存和失败契约

### 7.1 L2 输出

页级输出至少包括以下字段。

```text
geometry_version
paper_cache_version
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

所有可持久化或跨层传递的页面几何、布局、模板和插件结果都必须带 `paper_cache_version = "paper-23"`。至少包括 `NormalizedPageGeometry`、页级 L2 输出、`LayoutHintContext`、`ColumnTemplateSummary`、`LayoutHintResult` 和 cache key。实现必须在载入每一层时逐字段比较 `geometry_version`、`paper_cache_version`、provider schema 和 schema version，任一字段不匹配即整条派生记录失效并从当前 L0 重新计算，不允许只复用其中的列、区域树或提示框。

`paper-23` 的失效规则如下。

- `paper-22` 的 `PageText`、列标记、块顺序和 layout diagnostics 不能复用。
- 任何 `paper_cache_version != "paper-23"` 的记录都视为不匹配。特别是 `paper-22` 不能作为 `paper-23` 的列模板、布局输出、提示结果或 cache hit。
- `visual-normalized-v1` 保持不变时，几何真源仍可以按字段校验后重建。任何坐标语义、旋转定义或四边形点序变化都必须升级为 `visual-normalized-v2`，不能伪装成 `paper-23`。
- provider schema、provider 名称、提示类别或 `paper_cache_version` 变化必须清除提示派生物。默认 Noop 不产生提示缓存。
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
| #52 | 窄中缝、justified 单栏假大空白、跨栏尾行 | 真实 gutter 通过 `1.25*em_pt` 和独立行守卫，假 gutter 被拒绝，#49 spanning tail 输出 `255` 和正确 union interval |
| #54 | 显式空格、尾随空格、规则线、表格三线和展示公式 | 空格不能隐藏中缝，单行 word gap 不能分栏，三线表、公式和 stroke 保持不可切分 |
| #55 | 三栏、全幅图、混排标题、摘要和单栏附录 | 三栏区域树稳定，跨栏标题和全幅对象保持 `255`，异常页不被主模板覆盖，附录回到单栏 |

每个 fixture 必须具备人工或脚本固定的 gold 输出。四旋转之间的几何归一化误差上限为 `1e-6 norm`，投影到 1x 画布的边界误差上限为 `0.25 px`。列 ID 必须精确匹配 gold。列区间端点误差上限为 `0.02 norm`。正文行的阅读顺序必须逐行相同。不可切分实体不得被切成两个区域。

以下专项门槛必须全部通过。

- 两栏真实 gutter 召回率 `1.00`，单栏 justified、显式空格和单 caption band 的假 gutter 数为 `0`。
- #49 跨栏尾行的 `column_id = 255`，其后续右列首行不能并入同一块。
- #51 并排 caption 至少保留左右各两条对应行。上下正文不能获得局部列编号。
- 公式、Figure、Table、三线表和页眉页脚保护框的 IoU 至少 `0.95`，遮罩不得覆盖真实非正文墨迹。
- 四旋转下两次独立冷跑的输出按规范字段字节相同。HashMap 遍历顺序变化不能影响结果。

### 8.3 真实脱敏样本

真实验收使用以下三类输入。

1. **DentalGEN 脱敏副本**。至少包含已有第 3 页窄中缝样本。必须重现 `a≈294.3–295.0pt`、`b≈306.2–306.5pt`、`center≈300.544pt`、`body_pairs=52`、`body_height_raw≈1.001`、`body_height=1.000` 和 `crossing_rows=0/64` 的稳定诊断范围。禁止把脱敏 PDF 名称、绝对路径或原始文本写入日志。
2. **Atlas 脱敏 73 页副本**。使用两个独立空库分别冷建两次，比较 73 页的页面、行、块、列区间、角色、区域树和缓存命中。既有基线三元组 `285/141/140` 必须按 fixture manifest 绑定的三个统计字段原样通过。第 70 页和第 73 页必须稳定，不能因跨页模板投票或批次边界波动。
3. **Unified Target-Domain 单栏对照**。每页声明单栏 gold。整页必须保持 `column_id = 0` 和 `[0,1]`，局部图注可按 #51 规则使用局部列。对照页不能因 L1 raw 回顶、StructTree 缺失或文档主模板而被提升为多栏。

三个样本集都必须比较冷启动与缓存命中。缓存命中输出与第一次冷建输出的几何、行、区域、块、角色和 column 字段逐字段一致。任何失败都必须给出页号、脱敏 sample ID、fallback code、硬守卫编号和耗时。

### 8.4 性能、延迟和内存验收

- 单页 L2 p95 `<= 8 ms`，单页硬上限 `<= 25 ms`。
- 106 页冷启动的 Tier 0 p95 相对基线不增加超过 `5%` 或 `2 ms`。
- 106 页 Tier 1 p95 相对基线不增加超过 `5%` 或 `10 ms`。
- 10,000 页稠密合成压力不 OOM。峰值 RSS 可以作为诊断报告，但不能作为 RAST working-set 的接受或拒绝判定。布局临时内存的确定性上界仍是每页 `16 MiB`，且不能随总页数线性乘 glyph 数增长。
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
- 文档 17 的 `1.25*em_pt` 真实 gutter、显式空格、局部 caption band、#49 spanning tail 和 #51 并排双图注要求在本文件中作为 L2 硬守卫继续有效。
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
