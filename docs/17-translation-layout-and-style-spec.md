# PDFX 翻译布局与样式规范 v1.1

本文件把翻译覆盖层的几何、缓存和样式行为固定为可执行契约。每条规则都对应实现中的断言或回归测试。没有证据时系统保守地保留原文区域。

## 1. 坐标与旋转契约

- PDFium 原始矩形使用归一化视觉坐标 `[left, top, right, bottom]`，四个边界均为有限数，且 `left < right`、`top < bottom`。
- `Glyph.turn` 只能取 0、1、2、3，表示顺时针四分之一转。`frame` 负责把 glyph 投影到阅读方向，`readingRect` 只撤销页面旋转。
- 文字、遮罩、限制框必须在同一阅读坐标系计算。页面旋转只允许同步旋转三者，不得改变 PDF 原始墨迹。
- `PageText::validate`、`geometryVersion` 校验和四旋转浏览器回归必须拒绝越界、NaN、反向矩形和错误页号。

## 2. 单栏、双栏和多栏判定

- 行先按基线分组，再按图形交叠、标题、表格短单元、展示公式和规则线分出不可作为正文列证据的 band。
- 真实 gutter 必须有连续空白宽度至少 `1.5em`，候选两侧各至少三条配对正文基线，并且至少四条独立基线，或覆盖正文基线高度的 60%。显式空格 glyph 和单行 justified word gap 不计入 gutter。
- 候选同票按总证据降序、到页面中轴距离升序、bin 升序排序。排序不得依赖 `HashMap` 迭代顺序。
- 证据不足时每条行都写入 `column_id = 0`、`column_interval = [0, 1]`。确认的双栏保持左列 0、右列 1，跨栏行使用 255。
- `justified_single_column_line_keeps_stretched_word_gaps`、`synthetic_two_column_page_assigns_columns_and_keeps_blocks_isolated` 和 PDFium 双栏回归覆盖这组不变量。新增单栏假中缝 fixture 必须证明零假 gutter、单块全宽。

## 3. 行、段、标题和首行缩进

- 行切分只能在确认的列边界、对象边界或真实段落边界发生。普通词间空白不能制造列边界。
- 数字标题、图表标题、规则线、表格短单元和展示公式必须在段落连接前隔离。标题保留原有对齐。
- 多行普通正文只有在首行 ink.x 比后续正文左缘前进 `0.6em` 到 `4em` 时才生成 CSS `text-indent`。顶格段的缩进为 0，不为中文文本强加 2em。
- 缩进与 justify、fitFlow、单列及四种旋转一起验证。首行超出真实墨迹 union 时必须降级到可容纳字号。

## 4. 文字框与遮罩解耦

- 遮罩覆盖每个原始 ink run，并可按相邻真实墨迹切成多个片段。遮罩 hull 不得成为文字布局宽度。
- `flowLeft`、`flowRight` 和 `flowWidth` 只能由所有真实 ink union 与同栏硬边界求交得到。图形或邻栏限制只约束遮罩和逐行保护。
- `flowWidth` 与源墨迹 union 的误差必须不超过 1px。R4 蓝矩形、`x=y`、展示公式以及右栏行必须保持零损伤。
- `paperColors`、`rowMasks`、局部图形、对角 Table 3 和外置公式编号回归覆盖该契约。

## 5. 正交障碍、对齐和行内元素

- `constrain` 只有在当前行与障碍物的正交投影真实重叠时才裁剪对应方向。水平裁剪要求 `line.top < obstacle.bottom` 且 `line.bottom > obstacle.top`。竖直裁剪使用对应的 x 投影。
- 对角障碍不得裁掉整条长边。障碍物与当前行仅点接触或完全分离时保持原 limit。
- 同基线粗体头、斜体片段、数学片段和合字必须保留原顺序及来源索引。`inlineLineSlices` 使用单调游标切片，不得用重复短词的 `indexOf` 重新定位。

## 6. 字号和纵向收敛

- 流式文字先以真实 ink 高度和列宽计算，再由唯一的 fitFlow owner 写入字号。不得读取前一轮 DOM 尺寸再回写可用框。
- 公式节点、文本节点和 descender 都必须在同一 flow box 内。尺寸误差按最终浏览器像素测量，允许上限为 1px。
- Chrome 与 WKWebView 使用相同产物、字体加载完成后再测量，并连续观察直到几何稳定。

## 7. 富文本、公式与撇号样式签名

- `trunk's`、`trunk’s`、`models'`、`models’`、`don't`、`don’t`、`doesn't`、`we're`、`they've` 和 `James’s` 属于普通英文，必须完整送入模型且不得生成 PX 占位符。
- `f'(x)`、`x'` 和其他数学 prime 继续整体保护。公式、引用、LaTeX 命令和受保护标记仍按原顺序一次消费。
- 源 `<b>`、`<strong>`、`<i>`、`<em>` 事件形成有序样式签名。回包若完全丢失或改变源签名，不得进入 READY 或替换有效缓存。规范化标签统一入库为 `<strong>` 和 `<em>`。
- 嵌入字体子集、Bold、SemiBold、Medium、Italic 和 Oblique 必须稳定映射到 Glyph 样式。数学 Glyph 不得被普通正文规则吞并。
- shield 单测、样式签名缓存单测、局部粗体丢签名拒绝测试和保留签名渲染测试是门禁。

## 8. 视图交互

- 原文画布永远不移动。原址译文只写入经过像素取样确认的墨迹区域，双栏视图保留原文和译文各自的页面坐标。
- 流式、完成、失败、取消和重试必须绑定完整 requestId、streamId、epoch。旧事件不得改变新状态。
- 四旋转下点击、对话框、键盘焦点、遮罩和公式节点的几何必须一致。Chrome 和 WKWebView 回归不允许零尺寸、跨栏溢出或未保护原墨迹。

## 9. 缓存版本与验证门禁

- 文字缓存版本为 `paper-17/mask-10`，流式翻译路由为 `translation-v6-flow`。旧版本、旧半宽、无样式和撇号污染缓存必须自动失效并重算。
- 版本变化不得修改真实 PDF、跟踪 PDF 或真实 `papers.sqlite`。验证只能使用独立空库和脱敏副本。
- Atlas 脱敏 2612.12474v1 的 73 页必须在两个独立空库各冷建两次，逐字段比较索引、页面行、块、区间和角色序列，70、73 页不得波动。
- 交付门禁按默认 zsh、Homebrew Node v25 和 npm11 串行执行 11 项命令。门禁报告必须逐项记录结果、63/63 PDF SHA 与字节、31/31 纳秒 mtime、锁文件、SBOM/audit、`git diff --check` 和洁净树状态。
