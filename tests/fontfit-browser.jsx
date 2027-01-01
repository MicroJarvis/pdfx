import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { flushSync } from "react-dom";
import { PageTranslation } from "../src/reader/PageTranslation";
import { pointsToCss } from "../src/reader/layout";
import "../src/reader/annotations/annotations.css";
import "../src/reader/translate.css";
import "../src/reader/citation-portal.css";
import "../src/reader/reader.css";
import "katex/dist/katex.min.css";

// De-identified PDFium ink in visual points (612 × 792), rounded to 0.01 pt.
// First and last vertical guard, then each line's left/top/right/bottom.
const pages = [
  [
    [194.3, 577.35, [58.61,200.11,294.76,208.25], [58.75,211.14,294.58,219.21], [58.64,222.1,260.56,230.16]],
    [194.3, 577.35, [58.69,253.9,273.81,264.61]],
    [244.45, 577.35, [58.08,274.66,295.25,283.63], [58.63,286.62,294.66,295.58], [58.79,298.57,294.45,307.54], [59.01,310.53,294.34,319.49], [58.79,322.48,294.76,331.45], [58.44,334.44,295.75,343.39]],
    [194.3, 577.35, [58.68,354.73,190.48,364.55]],
    [293.28, 577.35, [58.29,372.81,294.62,381.78], [58.44,384.77,295.46,393.73], [58.87,396.72,295.05,405.69], [58.77,408.68,189.83,417.64]],
    [293.28, 579.68, [58.23,425.18,295.25,434.22], [58.63,437.22,294.66,446.18], [58.77,449.17,295.8,458.14], [58.92,461.13,294.33,470.1], [58.88,473.08,294.34,482.04], [58.77,485.04,294.45,494.01], [58.44,496.99,203.43,505.96]],
    [293.28, 577.35, [70.57,509.22,295.46,518.44], [58.79,521.28,295.79,530.24], [58.62,533.24,294.62,542.2], [58.78,545.19,292.05,554.16]],
    [586.01, 734.15, [58.64,608.47,295.93,615.49], [58.63,620.46,294.56,629.48], [58.53,631.8,295.82,641.75], [58.29,644.2,294.94,653.38], [58.55,655.71,294.72,665.66], [58.35,667.66,294.62,677.61], [58.53,680.29,294.33,689.24], [58.88,692.24,294.33,701.2], [58.7,703.95,294.55,713.16]],
    [293.28, 577.35, [317.36,300.71,553.14,308.85], [317.36,311.74,553.24,319.81], [317.37,322.69,553.42,330.76], [317.37,333.56,553.14,341.72], [317.58,342.37,529.11,352.68]],
    [293.28, 577.35, [317.3,380.21,553.42,389.17], [317.28,392.16,527.16,401.13]],
    [293.28, 577.35, [317.41,409.84,553.35,416.85], [317.41,421.87,553.34,430.22], [317.28,433.83,553.7,442.8], [317.5,445.79,553.09,454.75], [317.62,457.74,553.69,464.67], [317.44,469.7,553.6,478.04], [317.49,481.65,553.1,490.62], [317.38,493.6,553.1,502.57], [317.63,505.56,553.28,514.53], [317.62,517.52,553.79,526.48], [317.4,529.47,525.08,538.44]],
    [293.28, 734.15, [317.24,547.15,553.35,556.19], [317.63,559.18,553.3,568.14], [317.39,571.14,553.35,580.1], [317.1,583.09,553.29,592.06], [317.3,595.05,554.2,604.01], [317.41,607.0,520.51,615.97]],
    [293.28, 734.15, [329.25,620.51,553.38,629.37], [317.61,632.46,553.69,641.43], [317.28,644.42,553.2,653.39], [317.38,656.37,554.21,665.34], [317.63,668.33,554.67,677.3], [317.62,680.29,553.18,689.25], [317.41,692.24,553.69,701.21], [317.45,704.15,521.58,713.16]],
  ],
  [
    [179.88, 503.15, [59.0,442.28,294.83,451.21], [58.79,454.31,294.54,463.28], [58.7,466.27,295.79,475.24], [58.67,478.23,294.73,487.19], [58.63,490.18,288.64,499.15]],
    [524.34, 560.83, [58.55,526.39,294.45,536.34], [58.63,538.9,295.44,547.98], [58.35,550.92,294.33,559.93]],
    [587.44, 734.15, [58.96,589.66,294.33,599.97], [58.75,602.28,294.6,611.25], [58.59,614.24,279.92,623.2]],
    [592.87, 734.15, [70.59,626.53,294.9,636.49], [58.66,639.16,286.53,648.12]],
    [592.87, 734.15, [58.64,656.29,294.55,665.34], [58.78,668.33,295.92,677.3], [58.74,680.29,294.56,689.25], [58.75,692.19,294.42,701.21], [58.75,704.2,294.34,713.16]],
    [169.16, 503.15, [317.28,202.0,553.21,211.95], [317.38,214.4,505.73,223.58]],
    [179.88, 734.15, [317.43,538.25,505.36,548.06]],
    [524.07, 734.15, [317.38,560.73,553.59,569.58], [317.63,572.69,553.09,581.64], [317.62,584.64,554.19,593.61], [317.63,596.6,553.09,605.56], [317.41,608.55,553.3,617.52], [317.57,620.51,553.2,629.48], [317.69,632.46,554.18,641.43], [317.49,644.42,553.31,653.39], [317.3,656.37,553.3,665.34], [317.34,668.33,553.09,677.3], [317.62,680.29,553.41,689.25], [317.51,692.24,554.21,701.2], [317.54,704.2,540.34,713.16]],
  ],
];

// Fixed stress translations, independent of the model and its cache.
const copy = [
  [
    "Figure 2. <b>模型按序列组合任务。</b>可变数量的输入和输出视图可以来自多个不同相机。我们在同一序列中混合不同类型的图像和深度估计，详见 Sec. 4.1。",
    "3. Atlas 逐帧自回归模型",
    "我们的目标是设计一个能够处理从重建到生成的全谱系任务的模型（Fig. 1）。我们基于这样一种理念，即仅凭视图即可表征场景。模型应能接收数量可变、类型各异的输入视图，并生成数量可变的输出视图，这些输出视图既与输入视图保持一致，彼此之间也保持一致。",
    "3.1. 自回归扩散",
    "Atlas 是一种自回归扩散模型，以先前的视图为条件，通过扩散过程生成序列中的每个视图。这与自回归视频模型以及分块扩散语言模型的做法类似。",
    "<b>自回归序列。</b>Atlas 处理由文本、图像和深度图共同构成的序列。图像和深度图可以附带相机位姿、时间戳或两者。序列将输入和输出统一起来，输入放在前面，输出则是该序列的续写。不同的顺序定义了不同的任务，例如根据视角合成新图像、生成视频和估计深度 (Fig. 2)。",
    "形式上，一个序列由一系列块 $b_1, …, b_{N+M}$ 组成，其中前 $N$ 个块为输入，后 $M$ 个块为输出。每个块包含数量不等的词元。每个输出块依赖于它之前的块，因此我们进行如下因式分解：",
    "<b>扩散。</b>我们采用整流（<i>rectified flow</i>）对每个条件分布进行建模，在干净图像与高斯噪声之间建立直线路径。对于任意时间步，模型根据先前所有视图以及当前带噪观测预测速度场。在训练时，我们为每个视图独立采样时间步，对速度误差进行加权。采样时从纯噪声出发，沿速度场逐步更新视图，直到获得干净的最终结果。",
    "Figure 3. <b>注意力掩码。</b>在推理阶段（a），带噪块关注缓存中的干净块，并在生成后加入该缓存。在训练阶段，扩散强制（b）采用因果掩码，并对所有目标视图添加噪声。我们的教师强制方法（c）为每个块保留一个干净副本 $b$ 和一个含噪副本 $\\tilde{b}$，以更好地匹配推理过程。",
    "先前的块保持无噪声状态（Fig. 3a）。在序列逐步延长的过程中，它们进入可供新视图使用的缓存，使每个生成的视图都对后续视图施加约束。",
    "<b>块因果注意力。</b>Atlas 采用块因果注意力掩码，其中每个词元关注其所在块及所有先前的块。该掩码支持在推理时使用键值缓存（Fig. 3a）。我们仅计算一次每个已去噪块的键和值，并在处理后续块时复用它们。双向模型无法使用键值缓存，因为后续视图会改变先前视图的键和值。Atlas 训练时的原生上下文长度为 46 万个词元。模型可以同时处理数十个高清视图，而无需重新计算已经生成的内容。为了进一步降低推理成本，我们在生成时仅保留必要的历史信息。我们发现这种方法对最终生成质量的影响很小。",
    "<b>教师强制训练。</b>在训练期间，我们需要一种与块因果推理兼容的注意力模式。一种解决方案是扩散强制（Fig. 3b），其中每个输出均独立加噪，并关注先前所有带噪块。然而，这与推理时的情况并不一致，因为在推理期间，模型只能看到先前已经完成去噪的块。为了避免这种差异影响长期生成的一致性，我们必须在训练过程中准确重现推理时的上下文条件。",
    "我们采用教师强制解决这一问题。在该方法中，每个块的带噪副本通过注意力机制关注所有先前块的干净副本。我们将同一序列的两份副本拼接起来，并将注意力限制在允许的区域内。这样就能在一次前向传播中并行处理多个目标视图，同时确保训练与推理的条件一致，且不会增加推理阶段的开销。",
  ], [
    "<b>相机条件。</b>我们使用每个图像块的位置和方向表示视图，并将它们编码进注意力机制。每一对相机之间的相对关系由坐标变换唯一确定，因此同一场景可以在不同的参考系中表示。",
    "将每个图像块与一个位姿关联，表示对应相机的位置和朝向。具体坐标约定见下方（Fig. 5）。RICE 对其进行变换。",
    "相对位姿与图像块的对应关系由相机决定。不同视角之间的位置约束通过注意力分数传递，从而支持针孔相机。",
    "UCPE [114] 使用类似的方法来表示旋转，同时保留俯仰与横滚角度信息。",
    "<b>相机信息缺失。</b>在训练数据和真实场景中，无法保证每个视图都有完整的相机参数。我们在这里讨论信息缺失的情况，并将没有位姿的视图与其他观测共同编码。",
    "通过反射变换 $S=diag(1,1,1,-1)$。由于 $det S=-1$，任何两台真实相机都无法通过该变换相互关联。",
    "3.3. 将视图合成作为三维的预训练任务",
    "视图即一切，因此我们将三维视为一种形式的视图，并对模型进行后训练，使其能够输入和输出带相机位姿的深度图。我们将深度视为一种新模态，与彩色图像在序列中组合，并在预测深度的同时预测高斯基元。我们将模型称为 Atlas-3D。尽管高质量的三维数据稀缺，我们仍然发现，视图合成预训练对三维任务具有很强的迁移效果。该模型保留了视图合成能力，同时可以通过视图之间的对应关系推断场景的三维几何。我们针对每个像素预测颜色、不透明度、尺度和旋转，并将这些参数用于后续渲染。在附录中，我们给出了详细的训练配置、数据处理过程和额外的评估结果。",
  ],
];

const entries = pages.map((page, p) => page.map(([top, bottom, ...rows], i) => {
  const lines = rows.map(([l,t,r,b]) => [l/612,t/792,r/612,b/792]);
  const bbox = [0,1,2,3].map(k => (k<2 ? Math.min : Math.max)(...lines.map(line => line[k])));
  const split = .5008;
  const singleColumn = bbox[0] < split && bbox[2] > split;
  const columnId = singleColumn ? 255 : Number(bbox[0] >= split);
  const columnInterval = singleColumn ? [0,1] : columnId ? [split,1] : [0,split];
  const origInkLeft = Math.min(...lines.map(line => line[0]));
  const origInkRight = Math.max(...lines.map(line => line[2]));
  const heading = rows.length === 1;
  const limits = rows.map(() => [columnInterval[0],top/792,columnInterval[1],bottom/792]);
  return { block: { bbox, lines, limits, turn:0, heading, columnId, columnInterval, origInkLeft, origInkRight },
    state: { phase:"completed", text:copy[p][i] } };
}));
// Also exercise real single-column semantics (column 0, no divider). Reuse
// complete prose, caption and math translations with wide, inset source ink.
const single = [2,8,6].map(i => {
  const { block, state } = entries[0][i];
  const x = v => 72/612 + 2*(v - (i === 8 ? 317 : 58)/612);
  const dy = i === 8 ? 80/792 : 0; // place the caption between the two paragraphs
  const widen = ([l,t,r,b]) => [x(l),t+dy,x(r),b+dy];
  return { block: { ...block, bbox:widen(block.bbox), lines:block.lines.map(widen),
    limits:block.limits.map(([,t,,b]) => [0,t,1,b]), columnId:0, columnInterval:[0,1],
    origInkLeft:x(block.origInkLeft), origInkRight:x(block.origInkRight) }, state };
});
const sheets = [...entries,single];

// Match VisualNormalizedV1. Ink and guards turn with the raster, whereas
// columnInterval and the independent reference boxes stay in reading order.
function visual({block,state}, turn) {
  const spin = ([l,t,r,b]) => [[l,t,r,b], [1-b,l,1-t,r], [1-r,1-b,1-l,1-t], [t,1-r,b,1-l]][turn];
  return { block: { ...block, turn, bbox:spin(block.bbox), lines:block.lines.map(spin), limits:block.limits.map(spin) }, state };
}

const errors = [];
window.addEventListener("error", e => errors.push(e.message));
const report = console.error;
console.error = (...args) => { errors.push(args.join(" ")); report(...args); };
const root = createRoot(document.querySelector("#root"));
const frame = () => new Promise(resolve => requestAnimationFrame(resolve));

function Tile({width, height}) {
  return <canvas data-view="1" width={Math.ceil(width)} height={Math.ceil(height)} style={{width,height}}
    ref={canvas => {
      if (!canvas) return;
      const ctx = canvas.getContext("2d");
      ctx.fillStyle = "white";
      ctx.fillRect(0,0,canvas.width,canvas.height);
    }} />;
}

function inspect(section, p, scale, turn) {
  const frame = section.getBoundingClientRect();
  const page = new DOMRect(0,0,turn%2 ? frame.height : frame.width,turn%2 ? frame.width : frame.height);
  const read = rect => {
    const l = rect.left-frame.left, t = rect.top-frame.top, r = rect.right-frame.left, b = rect.bottom-frame.top;
    switch (turn) {
      case 1: return new DOMRect(t,frame.width-r,rect.height,rect.width);
      case 2: return new DOMRect(frame.width-r,frame.height-b,rect.width,rect.height);
      case 3: return new DOMRect(frame.height-b,l,rect.height,rect.width);
      default: return new DOMRect(l,t,rect.width,rect.height);
    }
  };
  const bounds = el => read(el.getBoundingClientRect());
  const paragraphs = [...section.querySelectorAll(".page-paragraph")];
  const rects = [];
  const alignment = [];
  const sizes = [], lengths = [], issues = [];
  let scroll = 0, bottom = 0, rightOverflow = 0, overlap = 0, guard = 0, ranges = 0, math = 0;
  if (paragraphs.length !== sheets[p].length) issues.push("paragraph-count");
  for (const [i,{block,state}] of sheets[p].entries()) {
    const paragraph = paragraphs[i];
    const ink = paragraph.querySelector(".page-ink");
    const node = ink.querySelector(":scope > span");
    const box = bounds(ink), textBox = bounds(node);
    const flow = paragraph.querySelector(".page-flow");
    const flowText = paragraph.querySelector(".page-flow-text");
    const rotation = new DOMMatrix(getComputedStyle(paragraph).transform);
    if (flow !== ink || flowText !== node || paragraph.querySelectorAll(".page-ink").length !== 1 ||
        rotation.a !== [1,0,-1,0][turn] || rotation.b !== [0,1,0,-1][turn]) issues.push([i,"flow-direction"]);
    const style = getComputedStyle(node);
    const size = parseFloat(style.fontSize);
    const fragments = [];
    const flowWalker = document.createTreeWalker(node, NodeFilter.SHOW_TEXT);
    while (flowWalker.nextNode()) {
      const textNode = flowWalker.currentNode;
      if (textNode.parentElement?.closest(".katex, .page-math")) continue;
      const flowRange = document.createRange();
      flowRange.selectNodeContents(textNode);
      const parts = Array.from(flowRange.getClientRects(), read);
      if (textNode.data.trim() && (!parts.some(r => r.width && r.height) ||
          !textNode.parentElement.checkVisibility({opacityProperty:true,visibilityProperty:true}))) issues.push([i,"hidden-run"]);
      fragments.push(...parts);
    }
    const visibleFragments = fragments.filter(rect => rect.width && rect.height);
    const rowMap = new Map();
    for (const rect of visibleFragments) {
      const key = Math.round(rect.top);
      const row = rowMap.get(key) ?? { left: rect.left, right: rect.right };
      row.left = Math.min(row.left, rect.left);
      row.right = Math.max(row.right, rect.right);
      rowMap.set(key, row);
    }
    const rows = [...rowMap.values()];
    const lastRow = rows.at(-1);
    const nonLastRightError = rows.slice(0, -1).reduce((max, row) => Math.max(max, Math.abs(row.right - box.right)), 0);
    alignment.push({
      heading: block.heading,
      column: block.columnId,
      interval: block.columnInterval,
      justify: style.textAlign === "justify",
      textAlign: style.textAlign,
      textAlignLast: style.textAlignLast,
      textIndent: style.textIndent,
      left: box.left,
      right: box.right,
      flowLeft: box.left,
      flowRight: box.right,
      flowWidth: box.width,
      textLeft: textBox.left,
      textRight: textBox.right,
      textWidth: textBox.width,
      origInkLeft: page.left + block.origInkLeft * page.width,
      origInkRight: page.left + block.origInkRight * page.width,
      origInkWidth: (block.origInkRight - block.origInkLeft) * page.width,
      rows: rows.length,
      nonLastRightError,
      lastLeft: lastRow?.left ?? box.left,
      lastRight: lastRow?.right ?? box.left,
    });
    if (style.visibility !== "visible" || !node.checkVisibility({opacityProperty:true}) ||
        getComputedStyle(ink,"::after").content !== "none") issues.push([i,"hidden"]);
    if (!block.heading) sizes.push(size);
    const actual = node.cloneNode(true);
    for (const formula of actual.querySelectorAll("[aria-label]")) formula.replaceWith(formula.ariaLabel);
    const expected = state.text.replace(/<\/?[bi]>|\$/g, "");
    lengths.push([...actual.textContent].length);
    if (actual.textContent !== expected || /\\[()]/.test(node.textContent)) issues.push([i,"copy"]);
    const masks = [...paragraph.querySelectorAll(".page-mask")];
    if (!masks.length || !masks.every(mask => getComputedStyle(mask).backgroundColor === "rgb(255, 255, 255)" && getComputedStyle(mask).opacity === "1")) issues.push([i,"paper"]);
    if (![node,ink].every(el => getComputedStyle(el).overflow === "visible")) issues.push([i,"clipped"]);
    const [l,t,r,b] = block.bbox;
    const next = sheets[p].find(other => other.block.columnId === block.columnId && other.block.bbox[1] > b);
    // Independent of the painted container. Never grant more than the mask
    // bleed, half the inter-block gap, or the next protected original pixel.
    const limit = Math.min(block.limits.at(-1)[3], next ? (b + next.block.bbox[1])/2 : 1);
    const safeBottom = page.top + Math.min(limit*page.height,b*page.height + 3.5);
    const lane = block.columnInterval.map(x => page.left+x*page.width);
    const walker = document.createTreeWalker(node,NodeFilter.SHOW_TEXT);
    const content = [];
    while (walker.nextNode()) {
      const range = document.createRange();
      range.selectNodeContents(walker.currentNode);
      content.push(...Array.from(range.getClientRects(), read));
    }
    ranges += content.length;
    const formulas = [...node.querySelectorAll(".katex, .katex-html, .katex-base, .page-math")];
    math += formulas.length;
    content.push(...formulas.map(bounds));
    const expressions = [...node.querySelectorAll(".katex[aria-label], .page-math")];
    if (expressions.length !== (state.text.match(/\$[^$]+\$/g) ?? []).length || expressions.some(el => {
      const style = getComputedStyle(el);
      return style.whiteSpace !== "nowrap" || style.textAlign !== "left" || el.getClientRects().length !== 1 ||
        !el.checkVisibility({opacityProperty:true,visibilityProperty:true}) || !bounds(el).width;
    })) issues.push([i,"math"]);
    if (content.some(r => r.left < box.left-.25 || r.right > box.right+.25 ||
        r.top < box.top-.25 || r.bottom > box.bottom+.25)) issues.push([i,"range-fit"]);
    if (!content.length || !content.some(rect => rect.width && rect.height)) issues.push([i,"empty"]);
    const maskBoxes = masks.map(bounds);
    const extent = [box,...content,...maskBoxes];
    const low = Math.min(...extent.map(rect => rect.top)), high = Math.max(...extent.map(rect => rect.bottom));
    if (extent.some(rect => rect.left < lane[0]-.5 || rect.right > lane[1]+.5) || low < page.top+t*page.height-3.5) issues.push([i,"bounds"]);
    rightOverflow = Math.max(rightOverflow, ...extent.map(rect => Math.max(0, rect.right - lane[1])));
    if (block.lines.some(([x,y,u,v]) => !maskBoxes.some(m => {
      return m.left <= x*page.width+.5 && m.right >= u*page.width-.5 &&
        m.top <= y*page.height+.5 && m.bottom >= v*page.height-.5;
    }))) issues.push([i,"line-mask"]);
    if (!block.heading && !maskBoxes.some(m => {
      return m.left <= page.left+l*page.width+.5 && m.right >= page.left+r*page.width-.5 &&
        m.top <= page.top+t*page.height+.5 && m.bottom >= page.top+b*page.height-.5;
    })) issues.push([i,"mask"]);
    const actualBottom = Math.max(...content.map(rect => rect.bottom));
    const tail = document.createRange();
    tail.selectNodeContents(node.lastChild);
    const last = [...tail.getClientRects()].map(read).at(-1);
    if (!last?.width || !last.height || last.bottom > safeBottom+.5 || last.bottom > box.bottom+.5) issues.push([i,"tail"]);
    if (content.some(r => r.left < box.left-.5 || r.right > box.right+.5 || r.top < box.top-.5)) issues.push([i,"ink"]);
    if (flow && flowText) {
      const flowBox = bounds(flow);
      const expectedLeft = page.left + Math.max(block.origInkLeft, block.columnInterval[0]) * page.width;
      const expectedRight = page.left + Math.min(block.origInkRight, block.columnInterval[1]) * page.width;
      if (Math.abs(flowBox.left - expectedLeft) > 1 || Math.abs(flowBox.right - expectedRight) > 1 ||
          Math.abs(flowBox.width - (expectedRight - expectedLeft)) > 1 ||
          Math.abs(textBox.left - expectedLeft) > 1 || Math.abs(textBox.right - expectedRight) > 1 ||
          Math.abs(textBox.width - (expectedRight - expectedLeft)) > 1) issues.push([i,"flow-ink"]);
    }
    bottom = Math.max(bottom,high-safeBottom,actualBottom-box.bottom);
    scroll = Math.max(scroll,node.scrollHeight-node.clientHeight,ink.scrollHeight-ink.clientHeight);
    guard = Math.max(guard,block.limits[0][1]*page.height-low,high-page.top-block.limits.at(-1)[3]*page.height);
    // Independent raster bounds include the upper limit of the product,
    // which is above the equation number used by the text layer.
    if (p < 2 && !block.columnId) {
      const [start,end] = p ? [560.83,587.44] : [567,596];
      guard = Math.max(guard, Math.min(high,page.top+end*scale)-Math.max(low,page.top+start*scale));
    }
    guard = Math.max(guard,high-page.top-734.15*scale);
    for (const other of rects) if (other.column === block.columnId) overlap = Math.max(overlap,other.high-low);
    rects.push({ column:block.columnId, low, high, size, excess:high-safeBottom });
  }
  if (!section.querySelector("strong") || !section.querySelector(".katex-html") || (!p && !section.querySelector("em"))) issues.push("format");
  if (p === 0 && (!section.textContent.includes("Figure 2") || !section.textContent.includes("(Fig. 2)") || !section.textContent.includes("Sec. 4.1"))) issues.push("fixture-text");
  const min = Math.min(...sizes), max = Math.max(...sizes);
  return { min,max,ratio:max/min,cap:8.97*scale,scroll,bottom,right:rightOverflow <= .5 ? 0 : rightOverflow,overlap,guard,ranges,math,lengths,issues,rects,alignment };
}

window.fixture = async (mode,zoom,stream,rotation) => {
  const turn = rotation ?? 0;
  const scale = pointsToCss * zoom, width = (turn%2 ? 792 : 612)*scale, height = (turn%2 ? 612 : 792)*scale;
  const displayed = rotation === undefined ? entries : sheets.map(sheet => sheet.map(entry => visual(entry,turn)));
  if (mode === "original") {
    flushSync(() => root.render(<Tile width={width} height={height}/>));
    await frame();
    return document.querySelectorAll(".page-ink,.page-mask").length;
  }
  const render = partial => flushSync(() => root.render(<StrictMode>
    <div className={mode === "dual" ? "page-pair" : "page-single"}>
      {mode === "dual" && <main className="viewport"><Tile width={width} height={height}/></main>}
      <div key={mode} className="viewport">
        {displayed.map((blocks,p) => <section key={p} style={{position:"relative",width,height}}>
          <Tile width={width} height={height}/>
          <PageTranslation queue={{ entries:() => partial ? blocks.map(({block}) => ({block,state:{phase:"streaming",text:"译文"}})) : blocks }}
            pdfRotate={turn*90} width={width} height={height} pageIndex={p+2}/>
        </section>)}
      </div>
    </div>
  </StrictMode>));
  if (stream) { render(true); await frame(); }
  render(false);
  await frame();
  await document.fonts.ready;
  let last, stable = 0;
  for (let n=0; n<30; n++) {
    await frame();
    if (errors.length) throw Error(errors.join(","));
    const sections = [...document.querySelectorAll(".viewport:last-child section")];
    const metrics = sections.map((section,p) => inspect(section,p,scale,turn));
    const key = JSON.stringify(metrics);
    if (key !== last || document.fonts.status !== "loaded") stable = 0;
    else if (++stable === 2) return metrics;
    last = key;
  }
  throw Error("unstable geometry");
};

// Five full rows followed by one short source row. Keep the paragraph in
// one flow even while its first translated token is still incomplete.
window.spanningCaption = async mode => {
  const width = 816, height = 1056;
  const lines = [554,553,554,552,553,161].map((right,i) =>
    [58/612,(196+11*i)/792,right/612,(205+11*i)/792]);
  const block = { turn:0, columnId:255, columnInterval:[58/612,554/612], heading:false,
    lines, bbox:[lines[0][0],lines[0][1],lines[0][2],lines[5][3]],
    limits:lines.map(() => [0,192/792,1,264/792]) };
  const text = "<b>Figure 5.</b> 比较不同条件下的视图生成结果。<b>Top:</b> 给出输入相机的观测图像，所有方法采用相同的输入条件与采样顺序。" +
    "<b>Middle:</b> 在相同的相机轨迹下，使用 $G_\\Omega$ 预测每个视图，逐步加入先前生成的图像作为上下文。" +
    "<b>Bottom:</b> 对比方法分别处理每一帧，无法保持不同相机之间场景内容的一致性。最后一组结果不使用任何先前观测，采用独立生成。";
  const render = state => flushSync(() => root.render(<StrictMode>
    <div className={mode === "dual" ? "page-pair" : "page-single"}>
      {mode === "dual" && <main className="viewport"><Tile width={width} height={height}/></main>}
      <div key={mode} className="viewport"><section style={{position:"relative",width,height}}>
        <Tile width={width} height={height}/>
        <PageTranslation queue={{entries:() => [{block,state}]}} width={width} height={height} pageIndex={0}/>
      </section></div>
    </div></StrictMode>));
  render({phase:"streaming",text:"译文"});
  await frame();
  const streaming = document.querySelectorAll(".page-flow-justify").length;
  render({phase:"completed",text});
  await frame();
  await document.fonts.ready;
  await frame();
  await frame();
  const section = document.querySelector("section");
  const flow = section.querySelector(".page-flow-justify");
  const style = getComputedStyle(flow);
  const box = flow.getBoundingClientRect(), page = section.getBoundingClientRect();
  const walker = document.createTreeWalker(flow,NodeFilter.SHOW_TEXT);
  const range = document.createRange(), rows = new Map();
  const ink = [...flow.querySelectorAll(".katex,.katex-html,.katex-base")].map(el => el.getBoundingClientRect());
  while (walker.nextNode()) {
    range.selectNodeContents(walker.currentNode);
    const rects = [...range.getClientRects()];
    ink.push(...rects);
    if (walker.currentNode.parentElement.closest(".katex")) continue;
    for (const rect of rects) {
      const row = rows.get(rect.top) ?? {left:rect.left,right:rect.right};
      row.left = Math.min(row.left,rect.left);
      row.right = Math.max(row.right,rect.right);
      rows.set(rect.top,row);
    }
  }
  const tail = flow.lastChild;
  range.setStart(tail,tail.length-7);
  range.setEnd(tail,tail.length);
  const final = [...rows.values()].at(-1);
  return { streaming, paragraphs:section.querySelectorAll(".page-paragraph").length,
    inks:section.querySelectorAll(".page-ink").length, weight:style.fontWeight,
    strong:[...flow.querySelectorAll("strong")].map(el => [el.textContent,getComputedStyle(el).fontWeight]),
    math:flow.querySelector(".katex[aria-label]")?.ariaLabel,
    align:style.textAlign, lastAlign:style.textAlignLast, rows:rows.size,
    rightError:Math.max(...[...rows.values()].slice(0,-1).map(row => Math.abs(row.right-page.left-554*pointsToCss))),
    lastLeft:Math.abs(final.left-page.left-58*pointsToCss), lastGap:box.right-final.right,
    tail:range.toString(), tailRuns:range.getClientRects().length,
    overflow:ink.some(r => r.top<box.top-.25 || r.bottom>box.bottom+.25 || r.left<box.left-.25 || r.right>box.right+.25)
      || flow.scrollHeight>flow.clientHeight || flow.scrollWidth>flow.clientWidth || box.bottom>page.top+264*pointsToCss };
};

// Atlas p3, block 5. PDFium visual points (six decimals), including the
// narrow eraser midpoint between the last short row and the other column.
window.atlasShortRow = async (mode, zoom, spanning = false) => {
  const normalize = ([l,t,r,b]) => [l/612,t/792,r/612,b/792];
  const lines = [
    [58.287449,372.812561,294.619049,381.778900],
    [58.437637,384.768555,295.459747,393.734894],
    [58.873039,396.723572,295.051605,405.689911],
    [58.768990,408.678558,189.826981,417.644897],
  ].map(normalize);
  const limits = [
    [0,293.281158,305.958939,577.351288],
    [0,293.281158,306.369812,577.351288],
    [0,293.281158,306.165741,577.351288],
    [0,237.756226,253.617470,577.351288],
  ].map(normalize);
  const block = { turn:0, columnId:0, columnInterval:[0,306.496451/612], heading:false,
    lines, limits, bbox:[lines[0][0],lines[0][1],lines[1][2],lines[3][3]] };
  const width = 612*pointsToCss*zoom, height = 792*pointsToCss*zoom;
  // Replay the same eraser midpoint on a 255 span with its actual right
  // peer present. A known outside neighbour must not look like a graphic.
  if (spanning) block.columnId = 255;
  const peer = normalize([317.407959,409.84,553.35,416.85]);
  const queue = { entries:() => [{ block, state:entries[0][4].state },
    {block:{bbox:peer,lines:[peer],turn:0,columnId:1},state:{phase:"queued"}}] };
  flushSync(() => root.render(<div className={mode === "dual" ? "page-pair" : "page-single"}>
    {mode === "dual" && <main className="viewport"><Tile width={width} height={height}/></main>}
    <div className="viewport"><section style={{position:"relative",width,height}}>
      <Tile width={width} height={height}/>
      <PageTranslation queue={queue} width={width} height={height} pageIndex={2}/>
    </section></div></div>));
  await document.fonts.ready;
  await frame(); await frame();
  const section = document.querySelector("section");
  const page = section.getBoundingClientRect();
  const expected = [58.287449,295.459747,295.459747-58.287449].map(n => n*pointsToCss*zoom);
  const read = selector => {
    const r = section.querySelector(selector).getBoundingClientRect();
    return [r.left-page.left,r.right-page.left,r.width];
  };
  return { expected, flow:read(".page-flow"), text:read(".page-flow-text"),
    hull:section.querySelectorAll(".page-flow-mask").length };
};

// Paint the actual PDFium tile at 1:1 device pixels. Leave the right-hand
// translation queued, including when a legal 255 tail extends below it.
window.peerPage = async ({blocks,raster:[width,height]}, compressed, mode) => {
  const data = new Blob([Uint8Array.from(atob(compressed), c => c.charCodeAt(0))]);
  const rgba = await new Response(data.stream().pipeThrough(new DecompressionStream("deflate"))).arrayBuffer();
  const draw = node => node?.getContext("2d").putImageData(new ImageData(new Uint8ClampedArray(rgba),width,height),0,0);
  const tile = <canvas ref={draw} width={width} height={height} data-view="1" />;
  const queue = { entries:() => blocks.map(block => ({ block, state:block.columnId===1 ? {phase:"queued"} :
    {phase:"completed", text:block.source.startsWith("A COMMON") ? "比较全部场景中的实验结果。" : "新场景。"} })) };
  const dual = mode === "dual";
  flushSync(() => root.render(<div className={dual ? "page-pair" : "page-single"}>
    {dual && <main className="viewport">{tile}</main>}
    <div className="viewport"><section style={{position:"fixed",left:dual ? width : 0,top:0,width,height}}>
      {tile}<PageTranslation queue={queue} width={width} height={height} pdfRotate={blocks[0].turn*90} pageIndex={0}/>
    </section></div></div>));
  await document.fonts.ready;
  await frame(); await frame();
  const section = document.querySelector("section");
  const box = section.getBoundingClientRect();
  if (box.top || box.left !== (dual ? width : 0)) throw Error("Unexpected translation origin");
  return section.querySelectorAll(".page-ink").length;
};

window.elonRowMaskProbe = async (mode, turn, rightStart = 340) => {
  const base = { upper:[55/612,538/792,560/612,550/792], right:[rightStart/612,542.95/792,(rightStart+160)/612,552.95/792] };
  const rotate = (rect,n) => { for (let i=0;i<n;i++) rect=[rect[1],1-rect[2],rect[3],1-rect[0]]; return rect; };
  const visual = turn%2 ? [792,612] : [612,792];
  const upper = rotate(base.upper,turn), right = rotate(base.right,turn);
  const width=visual[0],height=visual[1];
  const paint = (canvas, rect, color) => { const ctx=canvas.getContext('2d'); ctx.fillStyle=color;
    ctx.fillRect(rect[0]*width,rect[1]*height,(rect[2]-rect[0])*width,(rect[3]-rect[1])*height); };
  const tile = <canvas width={width} height={height} data-view="1" ref={canvas => { if (canvas) {
    const ctx=canvas.getContext('2d'); ctx.fillStyle='#fff'; ctx.fillRect(0,0,width,height);
    paint(canvas,rotate([(rightStart-1)/612,545/792,rightStart/612,548/792],turn),'#0066ff');
    paint(canvas,rotate([rightStart/612,545/792,(rightStart+4)/612,549/792],turn),'#cc0000');
  } }} />;
  const make = (rect, columnId, state, source) => ({ block:{ turn:0, columnId, columnInterval:[0,1], heading:false,
    lines:[rect], bbox:rect, limits:[rect], source }, state });
  const queue={entries:()=>[make(upper,0,{phase:'completed',text:'UPPER TRANSLATED'},'UPPER'),
    make(right,1,{phase:'queued'},'RIGHT')]};
  flushSync(()=>root.render(<div className={mode==='dual'?'page-pair':'page-single'}>{mode==='dual'&&<main className="viewport"><canvas width={width} height={height} data-view="1" /></main>}
    <div className="viewport"><section style={{position:'fixed',left:0,top:0,width,height}}>{tile}<PageTranslation queue={queue} width={width} height={height} pdfRotate={0} pageIndex={0}/></section></div></div>));
  await document.fonts.ready; for(let i=0;i<5;i++) await frame();
  const section=document.querySelector('section'), page=section.getBoundingClientRect();
  return {width,height, page:[page.left,page.top], upper:rotate([(rightStart-1)/612,545/792,rightStart/612,548/792],turn).map((v,i)=>v*(i%2?height:width)),
    right:rotate([rightStart/612,545/792,(rightStart+4)/612,549/792],turn).map((v,i)=>v*(i%2?height:width)),
    visible:!!section.querySelector('.page-ink'), masks:section.querySelectorAll('.page-mask').length,
    maskRects:[...section.querySelectorAll('.page-mask')].map(n=>{const r=n.getBoundingClientRect();return [r.left-page.left,r.top-page.top,r.right-page.left,r.bottom-page.top]})};
};

window.elonRowMaskPixels = async (png, probe) => {
  const img=new Image(); img.src='data:image/png;base64,'+png; await img.decode();
  const c=document.createElement('canvas'); c.width=img.width; c.height=img.height; const g=c.getContext('2d'); g.drawImage(img,0,0);
  const data=g.getImageData(0,0,c.width,c.height).data;
  const at=([l,t])=>{const x=Math.max(0,Math.min(c.width-1,Math.round(probe.page[0]+l))); const y=Math.max(0,Math.min(c.height-1,Math.round(probe.page[1]+t))); const i=(y*c.width+x)*4; return [...data.slice(i,i+4)];};
  const [ul,ut]=probe.upper, [rl,rt]=probe.right;
  const upper=at([ul,ut]), right=at([rl,rt]);
  return {upper,right,upperBlue:upper[2]>180&&upper[0]<80,rightRed:right[0]>150&&right[1]<100,visible:probe.visible,maskCount:probe.masks};
};

window.peerPixels = async (masked, painted, turn) => {
  const section = document.querySelector("section");
  const {left,width,height} = section.getBoundingClientRect();
  const decode = async png => {
    const img = new Image();
    img.src = "data:image/png;base64,"+png;
    await img.decode();
    const canvas = document.createElement("canvas");
    canvas.width=width; canvas.height=height;
    const ctx = canvas.getContext("2d");
    ctx.drawImage(img,-left,0);
    return new Uint32Array(ctx.getImageData(0,0,width,height).data.buffer);
  };
  const original = section.querySelector("canvas").getContext("2d").getImageData(0,0,width,height).data;
  const src = new Uint32Array(original.buffer);
  const [mask,paint] = await Promise.all([masked,painted].map(decode));
  let peer=0, damage=0, upper=0, tail=0, upperResidual=0, tailResidual=0, translated=0;
  for (let i=0;i<src.length;i++) {
    const x=i%width, y=Math.floor(i/width);
    const row = [y,width-1-x,height-1-y,x][turn];
    if (row<440 || row>560) continue;
    const r = original[4*i], b = original[4*i+2];
    if (mask[i]!==paint[i]) translated++;
    if (b>r) {
      peer++;
      if (mask[i]!==src[i] || paint[i]!==src[i]) damage++;
    } else if (r>b) {
      tail++;
      if (mask[i]!==0xffffffff) tailResidual++;
    } else if (r<255) {
      upper++;
      if (mask[i]!==0xffffffff) upperResidual++;
    }
  }
  return {peer,damage,upper,tail,upperResidual,tailResidual,translated};
};
