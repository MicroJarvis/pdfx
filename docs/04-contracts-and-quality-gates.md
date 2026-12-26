# 04　PDFX 数据契约与质量门禁

M0 联合设计稿 · 2026-12-26 · 适用范围为桌面阅读器、Rust 核心、内嵌 Agent 与发布验收

**已定基线**　macOS 优先，保持桌面跨平台边界。Tauri + Rust 核心，PDFium / pdf.js 提供 PDF 能力。保留原 PDF 排版，不做 AI 重排。Agent 在阅读器侧栏，Agent 与翻译都只通过用户本机 yetone/magpie 复用订阅。禁止直连模型厂商、接入外部 Agent 协议或自动转交其他客户端。PDF 默认只读。

**拟冻结 v1**　除明确标记外，下文的字段、算法、错误、权限和降级是待评审的实现约束。评审通过后前后端共用一份类型定义和黄金用例，破坏性变更升主版本。文中的命令和数据是设计示例。

**待决与待测**　末节列出跨方决策。M1–M3 的硬件、样本、次数、时限、容量和性能指标均为建议，尚无实测结果。公开源码只能佐证对应版本的实现，不能证明用户本机已安装、已登录、具备权限或具备某一模型能力。本稿未启动产品、探测端口或读取用户资料。03 自述的本机 GET 观察仅归该稿，不计入下列真机联调通过记录。

## 1　五项 MVP 的验收路径

| 能力 | 用户完成一次操作的最小闭环 | 失败时仍可做什么 | 必须拒绝的反例 |
|---|---|---|---|
| 精准选区与提问 | 多行划词可修正起止字，或框选公式、图表，预览原文或无界面遮挡的实际裁图，确认后发至侧栏并显示回答和来源 | 无文字层可框选。无视觉能力只保留本地预览，用户可另输描述。网关不可用保留草稿 | 按词框并集截入邻栏，静默把截图换成整页或虚构 OCR |
| 双向溯源 | 点回答证据跳原页并逐 quad 高亮，点原文标记列出所有关联回答，返回恢复滚动位置。已保存记录重开可用 | 未绑定或失效显示原因，允许重新定位。多候选先选择 | 把模型写的“第 3 页”变成可点击证据 |
| 引用与 Portal | 点文献标号弹出本地条目和来源。悬停图表、公式编号预览目标裁图，点击固定 Portal，可缩放、回原处、关闭并恢复焦点。键盘聚焦和按键可等效操作 | 无可验证链接则列候选或手动框选固定。跨页分别展示。无法取图显示目标页入口 | 低置信匹配直接跳到另一处同号图，悬浮自动联网 |
| 非侵入翻译 | 选中段落，选择目标语言，预览并确认，经同一网关显示与锚点绑定的侧栏或浮层译文，可隐藏、回原文和取消 | 仅保留原文和失败状态，允许主动重试。无文字层提示手动输入 | 替换文本层、重排原页、后台翻译整本或将旧译文贴到新选区 |
| 本地批注与资料库 | 高亮、区域和笔记可新增、编辑、删除、重开。授权文件夹可刷新并定位改名文件，Zotero 条目能选择附件、打开并关联同一份批注 | 失联显示离线来源和重绑入口。写失败保留未保存草稿。Zotero 不可用时手选本地 PDF | 覆盖 PDF、向 Zotero 活库回写、源文件消失即删除批注 |

Portal 与引用弹窗共用本地目标解析器。优先使用可解析的 PDF 内部目的地，首版无明确内链时由用户指定。文内编号、题注和文献表的启发式对应先离线评测。页级目的地只显示页级入口。候选与已确认目标分开，固定后持有锚点和独立视图状态，原页被虚拟列表卸载也可重新渲染。外部 URI、脚本、附件启动和远程图片默认不执行。隐藏翻译或关闭 Portal 后，原页文字复制结果、页面尺寸和滚动锚点应与开启前一致。

## 2　文档、页面和几何

### 2.1　身份与生命周期

- `docId = "sha256:" + lowerHex(SHA-256(pdfBytes))`，前缀后接 64 个小写十六进制字符。逐块覆盖原始文件全部字节，包括加密字节、增量修订和尾随字节。在解密、修复、序列化前计算。遵守加密 PDF 的提取与复制权限，密码只驻内存，受限文档不持久缓存正文或图像。路径、文件名、大小、mtime、PDF trailer ID、pdf.js fingerprint、Zotero key 都只能做查找提示。
- Rust 在用户授权的只读句柄上建立一致字节视图，哈希和解析共享同一快照。建议在后台复制到私有不可变快照并同步计哈希，临时首屏不等待完整复制，比较复制前后文件标识、长度、变更时间和当前路径指向，发现变化即丢弃并返回 `DOC_CHANGED`。无法保证稳定时重新读取全量比对或拒绝绑定。临时副本限制权限，关闭、失败及启动清理，仅清理 PDFX 自有临时资源。
- `docHandle` 是绑定窗口和快照的随机短期句柄，`epoch` 是该窗口文档代次。关闭、重载、替换或撤销访问均失效，取消关联任务、丢弃迟到的渲染和输出。视图另有 `viewRev`，缩放、转向和跨屏变化递增。尚未验证完整字节时仅允许标明临时状态的阅读预览，禁止复用旧证据、持久写入和发送。
- `PageIndex` 为物理页序的零基 u32，满足 `0 <= pageIndex < pageCount`。PDFium 传原值，pdf.js 的 `getPage` 传 `pageIndex + 1`。向 02 / 03 交换的 `page` 建议统一为文件物理页序 `pageIndex + 1`，仅在适配器转换一次。显示优先用 PageLabels，空缺用一基序号，重复时附物理序号。例如 `pageIndex=2, label="iii"` 显示“iii（第 3 页）”。标签和印刷页码不得参与主键或直接反查唯一页。

| 事件 | 身份与处理 | 验收断言 |
|---|---|---|
| 移动、改名、多个来源字节相同 | 新授权后校验全量摘要，更新或追加来源映射 | 同一 docId 复用本地批注，每个来源权限独立 |
| 同路径同长度，改动中间一字节或追加增量更新 | 新 docId，旧来源标记已替换，冻结旧会话 | 新文档初始无旧标记，旧记录可找回 |
| 用户发起跨版本迁移 | 比较旧新页、引文和上下文，列候选与目标截图。逐项确认后复制为新 ID，记 old→new 映射和目标版本 | 无匹配保留孤立项，多匹配或图像区域要求人工定位。旧回答证据保留原出处，不继承为新版本已验证证据 |
| 文件失联或来源被撤销 | 解除来源可访问性，保留独立伴生记录，请用户重选 | 不自动扩大目录权限，重绑时重新验全量摘要 |

### 2.2　唯一持久坐标系与正逆变换

约定全部中间运算用有限 f64。解析继承的 MediaBox、CropBox 和 /Rotate，框坐标先按轴排序。缺 CropBox 用 MediaBox，有效可见框 `C = MediaBox ∩ CropBox = [L,B,R,T]`。缺 /UserUnit 时 `U=1`，缺旋转时为 0。非法 U、无有效交集、非法旋转或后端无法确认页面几何时标为 `GEOMETRY_UNSAFE`，可在安全情况下只读看页，禁用精准定位与裁图。

| 空间 | 正向 | 逆向 |
|---|---|---|
| PDF 默认用户空间 → PDF point | 原点与 PDF 一致，x 右 y 上，原始点 (x,y) 乘 U 得 (X,Y)，1 pt = 1/72 英寸 | (x,y)=(X/U,Y/U) |
| PDF point → 未旋转可见页左上角 pt | W=(R−L)U，H=(T−B)U，a=X−LU，b=TU−Y，向右下为正 | X=a+LU，Y=TU−b |
| 固有旋转后 pt ↔ Normalized | 先用下表按 pdfRotate 将 (a,b,W,H) 转为 (m,n,Wd,Hd)。u=m/Wd，v=n/Hd，持久化值在 [0,1] | m=uWd，n=vHd，再逆转 pdfRotate 得 (a,b) |
| 旋转后 pt (p,q) → 客户区 CSS px | s=zoom×96/72，(cx,cy)=(ox+s·p,oy+s·q) | (p,q)=((cx−ox)/s,(cy−oy)/s) |
| 旋转后 pt → 页内位图 px | 像素尺寸 Nx=round(Wr·s·DPR)，Ny=round(Hr·s·DPR)，(i,j)=(p·Nx/Wr,q·Ny/Hr) | (p,q)=(i·Wr/Nx,j·Hr/Ny) |

`(ox,oy)` 是当前页内容左上角相对 client 的位置，已含滚动和留白，排除边框。zoom 为阅读器实际缩放倍率，适宽也折算在内。禁止再乘一次 CSS transform 或对鼠标坐标乘 DPR。若容器带额外变换，先用其逆矩阵还原到上述平面。像素尺寸正数按四舍五入，最小 1，分块或降采样使用实际全页目标尺寸和块偏移。DPR 只参与选择像素尺寸。独立输出指定 dpi 时以 `dpi/72` 替代 `s·DPR`。

`r = ((pdfRotate + viewerRotate) % 360 + 360) % 360` 为总顺时针角。原始页到屏幕可一次套用总角得到 (p,q,Wr,Hr)。从持久锚点出发时，先恢复 (m,n,Wd,Hd)，将该组值代入下表的 (a,b,W,H)，仅套用 viewerRotate。反查锚点时只撤销 viewerRotate 再归一化。下表在左上原点、y 向下的 pt 空间工作。

| r | (Wr,Hr) | (a,b) → (p,q) | (p,q) → (a,b) |
|---|---|---|---|
| 0° | (W,H) | (a,b) | (p,q) |
| 90° | (H,W) | (H−b,a) | (q,H−p) |
| 180° | (W,H) | (W−a,H−b) | (W−p,H−q) |
| 270° | (H,W) | (b,W−a) | (W−q,p) |

**Normalized BBox** 为 `[u0,v0,u1,v1]`，要求左小于右、上小于下。文本 quad 为四个归一化点，从局部文字左上起沿阅读方向绕凸四边形周界排列，阅读顺序另存。外接框只做索引，不能覆盖行间空白。矩形选四角，斜文字选全部顶点，逐点变换后取各轴极值。拖拽先与可见页求交，空选拒绝，跨页拆成多个锚点。存量越界数据不得静默修正。

**裁切**　用同一快照和页面变换重新渲染原页，不截取桌面、选区描边、PDFX 覆盖层、可分离的 PDF 批注、译文或邻窗，压平在原页的标记需提示用户。对像素极值下界 floor、上界 ceil，分别夹到 [0,Nx] 和 [0,Ny]，得到半开矩形 `[i0,i1) × [j0,j1)`。只在最终裁切取整，距整数 ≤ 1e−8 px 的浮点噪声先吸附。零面积、溢出和超限拒绝，预览与发送共用同一编码字节。每条边向外扩展不足 1 px，敏感相邻内容须让用户在预览中重新缩框。

**可复算向量 G1**　MediaBox=[0,0,340,440]，C=[10,20,310,420]，U=2，W=600，H=800。原始 PDF 矩形左下 (70,240)、右上 (130,320)，对应绝对 pt 左下 (140,480)、右上 (260,640)，未旋转左上坐标框 [120,200,240,360]，仅供中间计算的未旋转比例框 [0.2,0.25,0.4,0.45]。

- /Rotate=90°、用户旋转 0°，旋转后页 800×600 pt，框 [440,120,600,240]，存储框 [0.55,0.2,0.75,0.4]。zoom=1.125，s=1.5，页原点 (30,−75)，client 框 [690,105,930,285]。DPR=2，全页 2400×1800，裁图 [1320,360,1800,720]，宽 480、高 360 px。
- 反查 client 点 (930,105) 得 (p,q)=(600,120)，(u,v)=(0.75,0.2)，逆转固有旋转得 (a,b)=(120,200)，原始 PDF 点 (70,320)。若用户再转 270°，总角 0°，存储框保持不变。
- **G2** 沿用 G1 的 90°，仅改为 zoom=1、DPR=1.25。位图 1333×1000，连续像素框 [733.15,200,999.75,400]，半开裁图 [733,200,1000,400]，宽 267、高 200 px。直接套理论 DPR 会在某些边缘多取或漏取一列。

**后端适配**　Rust 输出 `PageGeometry{pageIndex,mediaBox,cropBox,userUnit,pdfRotate,geometryVersion}` 和本次渲染参数。pdf.js 的 PageViewport 已应用 UserUnit，传原始 viewBox、总旋转及 s，位图另按实际尺寸缩放。PDFium 以相同的起点、像素尺寸、旋转参数调用渲染与 PageToDevice / DeviceToPage，区分固有旋转和额外旋转。对已包含偏移、旋转或 U 的后端结果只补缺失变换。以独立生成的四角、中心、非对称内点和字形基线验证，不能只用同一个矩阵自我往返。PDFium API 在单进程内串行调用，耗时工作远离 UI。建议先用 PDFium 单引擎负责显示、定位和裁图，pdf.js 做对照或整套替换候选。当前后端超差禁用该页精确操作并告警，禁止拼用两套不一致的坐标。参见 [P1]–[P3]。

**与 02、03 的适配边界**　建议统一采用 `visual-normalized-v1`。`page_width_pt/page_height_pt` 为 Wd/Hd，`rotation_deg` 为固有角。02 的 `doc_sha256` 表示 docId 去掉算法前缀后的 64 位小写十六进制串。逻辑标签、单位不明或未标版本的框不得猜测导入。几何语义若变化须升 geometryVersion，并明确迁移。

## 3　锚点、证据与伴生 Schema v1

### 3.1　逻辑表与字段约束

建议应用私有目录下使用本地 SQLite。以下为同一数据库的逻辑 Schema，跨表默认带 docId，以复合外键禁止串文档。ID 为 Rust 分配的不可复用字符串，时间为 UTC 毫秒，rev 和 epoch 为 JS 安全范围内非负整数，`?` 可空。归一化坐标记录必须带 `geometryVersion="visual-normalized-v1"`。JSON 使用 UTF-8，未知枚举、重复键、非有限数值及未知主版本拒写。

| 表 / 主键 | 最小字段与不变量 |
|---|---|
| meta / singleton | schemaVersion=1, minReader=1, migrationId?, lastCleanCommit。版本高于可读上限时只保留原库并提示升级 |
| document / docId | byteLength, pageCount, rev, createdAt。source / sourceId 另存 kind、授权引用、外部键、docId、lastVerifiedAt、状态，不把路径当 ID |
| page / (docId,pageIndex) | PageGeometry，label?。reading / docId 保存 pageIndex、归一化落点、zoom、viewerRotate、rev |
| anchor / (docId,anchorId) | pageIndex, kind, geometryVersion, bbox, quads?, quote?, prefix?, suffix?, parserVersion, textRange?, groupId?, ordinal, state。几何快照不可变，修正生成新 ID |
| turn / (docId,turnId) | sessionId, requestId, status, question, answer, routeLabel, createdAt, rev。按会话策略本地保存，禁止存令牌 |
| evidence / (docId,turnId,evidenceId) | anchorId, modality, payloadDigest, includedAtRound。只记已经随本轮请求实际提交的原文或裁图及其摘要，正文和截图不重复存入此表 |
| citation / (docId,turnId,startByte,endByte,evidenceId) | 复合外键指向 evidence，span 为最终回答 UTF-8 字节半开区间，含完整引用标记。quoteRange? 为该证据内已验证的子区间 |
| annotation / (docId,noteId) | kind=highlight/region/note/answer/translation, body, origin=user/agent/manual, sourceExcerpt?, createdAt, updatedAt, deletedAt?, rev。note_anchor / (docId,noteId,ordinal) 关联 anchorId，一条可挂多处 |
| migration_link / (oldDocId,oldAnchorId,newDocId,newAnchorId) | confirmedAt, method=manual/confirmed，唯一允许跨版本的显式关系。operation / (docId,opId) 存命令摘要与 committedRev，支持写入结果查询 |

文本按提取器的稳定阅读顺序组合，保留 UTF-8 字节到字形簇的映射。选区沿文本方向逐行形成一个或多个 quad，连字和组合字符扩到完整字形簇，跨栏不吸入邻栏。textRange 为当前解析版本页内原始 UTF-8 的半开区间，必须落在字符边界。跨页或不连续文本用多个 anchor，以 groupId 和 ordinal 排序。区域仅存 bbox，预览可重绘。无可靠文本映射不得伪造字形级精度。

下例为一个 docId 下的逻辑记录投影，省略外层文档键、可空字段及时间。第 3 页采用 G1 几何，原始文本以 `Alpha\nBeta` 开头。t1 的回答首个字符是 ASCII 字母 A，证据列表只展示绑定关系。

```json
{
  "schemaVersion": 1,
  "anchors": [
    {"anchorId":"a1","pageIndex":2,"kind":"text","geometryVersion":"visual-normalized-v1","parserVersion":"p1","state":"valid","ordinal":0,
     "quote":"Alpha\nBeta","textRange":[0,10],"bbox":[0.1,0.1,0.4,0.22],
     "quads":[[[0.1,0.1],[0.4,0.1],[0.4,0.14],[0.1,0.14]],[[0.1,0.18],[0.3,0.18],[0.3,0.22],[0.1,0.22]]]},
    {"anchorId":"a2","pageIndex":2,"kind":"region","geometryVersion":"visual-normalized-v1","parserVersion":"p1","state":"valid","ordinal":0,"bbox":[0.55,0.2,0.75,0.4]}
  ],
  "turn":{"turnId":"t1","status":"completed","answer":"A [[cite:e1]] B [[cite:crop_1]]"},
  "evidence":[{"turnId":"t1","evidenceId":"e1","anchorId":"a1","modality":"text"},{"turnId":"t1","evidenceId":"crop_1","anchorId":"a2","modality":"image"}],
  "citations":[{"turnId":"t1","startByte":2,"endByte":13,"evidenceId":"e1"},{"turnId":"t1","startByte":16,"endByte":31,"evidenceId":"crop_1"}],
  "annotation":{"noteId":"n1","kind":"answer","origin":"agent","body":"待核对分母","sourceExcerpt":"B","rev":1},
  "noteAnchors":[{"noteId":"n1","ordinal":0,"anchorId":"a2"}]
}
```

### 3.2　引用验真和重开

1. 本轮材料清单由 Rust 生成。可给模型短别名如 `e1`、`p4_b7`、`crop_1`，仅在当前 docId + turnId 有效。材料被移除、仅出现于目录、仅检索未发送、来源于其他会话或授权已撤销均不赋予引用资格。问答可不带材料，此时所有来源标记均未核实。
2. 仅解析普通正文中的 `[[cite:e1]]`、`[[cite:e1,crop_1]]` 和单 ID 的 `[[cite:e1|"Alpha"]]`。ID 限 1–48 位 ASCII 字母、数字或下划线，组合最多 8 项，逗号旁可有空格。可选引文是 JSON 字符串，必须在该材料内唯一精确匹配并可映回字形。缓冲超过 120 个 Unicode 标量或未闭合按普通文本处理，代码块、链接和原始 HTML 不触发操作。
3. Rust 逐 ID 查本轮清单，组合全通过才创建多条边。流式角标只作预览，完整成功后校验原始回答并原子提交。无效引用、重复短语歧义、模型输出坐标、裸页码和模糊命中只显示未核实，允许用户另行查找、手动关联。不得把搜索候选升级为 Agent 已验证证据。可定位只说明存在对应材料。
4. 正向按 turn + span → evidence → anchor → page，反向以 `anchor(docId,pageIndex)` 的 bbox 粗筛后逐 quad 或区域命中，再走 `evidence(docId,anchorId,turnId)` 和 `citation(docId,turnId,evidenceId)` 索引。多条边归并后列出全部回答。原文空白处不触发。点击前压栈页内落点、缩放、旋转及焦点，悬停不压栈。
5. 重开校验 docId、几何版本、页数、范围和外键。完全一致可重画快照，parserVersion 变更应重建派生索引并复核引文，不能复用旧字符偏移。缺文件标 missing，唯一性不足标 ambiguous，几何或文本不符标 stale，三者均禁自动跳转。用户修复保留来源历史。删除会话在同事务清除其引用和证据，转存的独立笔记持有摘录和自己的锚点关系。无任何引用后才回收锚点。

首版建议每篇打开中的文档保留一个独立 Portal，新固定先询问是否替换。翻译可选文字或经授权的图，输出绑定原始 anchorId 和请求，切文档不抢焦点，译文可单独转存。Markdown 导出经用户选定目标，含标题、页标签与物理序号、摘录、笔记、来源类型、坐标版本和裁区，不含授权信息。导出不得覆盖源 PDF 或 Zotero 管理的文件。

## 4　Tauri IPC v1

### 4.1　调用面和二进制

Rust 负责权限、只读文件、几何、缓存、数据库、HTTP 与状态机。只向本地受信阅读窗口开放显式命令，按 Tauri 调用者身份绑定句柄，禁止前端指定任意路径、URL、请求头或 SQL。禁用远程脚本、模型 HTML 执行和 WebView 任意出网。权限校验覆盖每次调用和每个二进制读取。参见 [T1]。

03 中的前端方法名由绑定层映射，例如 pageInfo → page_geometry、renderTile → render_page、pageOverlay → page_overlay、resolveAnchor → resolve_anchor、previewCrop → crop_region、startTurn → start_agent、cancelTurn → cancel_stream，revision 对应已验证文档版本 docId，viewEpoch 对应 viewRev，epoch 单独管理打开代次。命令名为 snake_case，字段 camelCase。请求统一为 `{v:1,requestId,docHandle?,epoch?,args}`，文档命令必带句柄和代次。成功为 `{v:1,requestId,ok:true,data}`，失败为 `{v:1,requestId,ok:false,error:{code,phase,retryable,retryAfterMs?}}`。retryable 只控制用户重试按钮。流另传 onEvent Channel，前端先注册再 invoke，允许首事件早于响应，按 requestId 暂存。普通命令请求 ID 在窗口代次内唯一，同 ID 异参拒绝，重复启动不得再次执行。由原生确认操作签发 consentId，普通 WebView 参数、模型文本和 PDF 内容均不得直接签发授权。

| 命令 | args 主要字段 | 成功 data / 约束 |
|---|---|---|
| open_document / close_document | sourceGrant / 空 | docHandle, epoch, docId, pageCount / closed。加密或权限不符返回 PDF_LOCKED 或 DENIED |
| page_geometry / render_page | pageIndex / pageIndex, viewerRotate, zoom, dpr, viewRev, tile? | PageGeometry / BinaryRef，附实际全页像素尺寸、tile 原点和 viewRev |
| page_overlay | pageIndex, viewRev, cursor? | 字形簇、文字行、内部目标和标记的归一化几何与 nextCursor?，超限走 BinaryRef |
| select_text / search_text | pageIndex, startUV, endUV / query, pageRange, limit, cursor? | anchors / hits, nextCursor?。页范围零基半开，limit 1–100，cursor 绑定快照和检索条件。大结果用 BinaryRef |
| crop_region / read_binary | anchorId, viewerRotate, dpi / binaryId | BinaryRef，附 pixelRect / 原始 ArrayBuffer |
| resolve_anchor / list_backlinks | anchorId / pageIndex, pointUV | state, targets / turnIds, noteIds |
| save_annotation / delete_annotation / get_operation | opId, expectedRev, note, anchorIds / opId, expectedRev, noteId / opId | committedRev, noteId / committedRev / committedRev 或 unknown |
| list_sources / export_notes | libraryGrant, cursor? / destinationGrant, noteIds | items, nextCursor? / count，文件选择由原生受限对话框签发授权 |
| magpie_probe / prepare_turn | 受限设置中的 endpointId / kind, routeId, question?, anchorIds, language?, historyIds? | status, version?, routes?, capabilities / previewId, materials, bytes, disclosure |
| start_agent / start_translation | previewId, consentId，外加 Channel | streamId, turnId。只消费与预览内容、目的地和当前用户动作绑定的一次授权 |
| stream_ack / cancel_stream / stream_status | streamId, throughSeq / streamId / streamId | acked / accepted, state / state, lastSeq, terminal?, snapshot? |

`BinaryRef={binaryId,mime,byteLength,width?,height?,stride?,pixelRect?,viewRev?,fullSize?,tileOrigin?}`。位图为紧排、从上向下的 RGBA8、sRGB、直 alpha，stride=4×width，长度为 stride×height。裁图为无附加元数据 PNG，结构化大结果为 UTF-8 JSON，检索时含 hits 和 nextCursor。建议 JSON 内联上限 64 KiB，单个二进制上限 32 MiB，超出则分块、分页或显式要求缩框，禁止静默截断。大图按 tile 请求，先检查乘法溢出。检索命中至少返回 pageIndex、anchorId 和 snippet，不向网关转发查询。

`read_binary` 是成功响应例外，Rust 用 `tauri::ipc::Response` 返回原始字节，失败 reject 同一错误信封。校验句柄、所有者、代次、长度与格式，30 秒过期、读取后释放或关闭时撤销。预览所用发送副本由 Rust 独立持有至发送、撤销或过期。禁止通过全局事件广播大对象、路径或 base64 位图。

G1 的区域在 216 dpi 下与上述 3 px/pt 位图相同。下列是一次裁切的请求、成功和另一次过期失败，PNG 长度为模拟值。

```json
[
  {"v":1,"requestId":"r1","docHandle":"h1","epoch":3,"args":{"anchorId":"a2","viewerRotate":0,"dpi":216}},
  {"v":1,"requestId":"r1","ok":true,"data":{"binaryId":"b1","mime":"image/png","byteLength":18000,"width":480,"height":360,"pixelRect":[1320,360,1800,720]}},
  {"v":1,"requestId":"r2","ok":false,"error":{"code":"STALE_HANDLE","phase":"read_binary","retryable":false}}
]
```

| 错误类别 | code | 处理 |
|---|---|---|
| 格式或能力 | BAD_VERSION, BAD_INPUT, LIMIT, UNSUPPORTED | 提示升级、修正或缩小材料，拒绝副作用 |
| 权限与版本 | DENIED, PDF_LOCKED, STALE_HANDLE, DOC_CHANGED, GEOMETRY_UNSAFE | 重新授权、重开或只读降级 |
| 检索与锚点 | NOT_FOUND, AMBIGUOUS, STALE_ANCHOR | 返回候选状态，不自动跳转 |
| 本地写入 | CONFLICT, BUSY, IO_FAILED, CORRUPT, MIGRATION_FAILED | 保留草稿，查操作结果或进入恢复 |
| 网关 | OFFLINE, WRONG_SERVICE, AUTH_REQUIRED, RATE_LIMITED, TIMEOUT, STREAM_BROKEN, PROTOCOL_ERROR | 见 §5，部分内容不标成功 |
| 流与工具 | CANCELLED, BACKPRESSURE, TOOL_DENIED, TOOL_INVALID, TOOL_LIMIT | 停止本轮，保留已到达文本并标明原因 |

### 4.2　有序流、背压和唯一终态

每个 streamId 只有一个 Rust 串行状态机，独占分配从 0 开始的连续 seq。事件信封含 v、requestId、streamId、epoch、seq、type、data。常规顺序为 accepted → 零至多个 delta / tool_pending / tool_result / source_preview → 恰一个 terminal。终态枚举 completed、cancelled、failed。建议每次请求最多接收 2 MiB 解码文本、单个 SSE 事件 ≤ 128 KiB，超限返回 LIMIT。工具轮次结束只结束该次模型响应。终态后不再发送任何内容事件。

```json
[
  {"v":1,"requestId":"q1","streamId":"s1","epoch":3,"seq":0,"type":"accepted","data":{"turnId":"t2"}},
  {"v":1,"requestId":"q1","streamId":"s1","epoch":3,"seq":1,"type":"delta","data":{"text":"已收到"}},
  {"v":1,"requestId":"q1","streamId":"s1","epoch":3,"seq":2,"type":"terminal","data":{"state":"cancelled","code":"CANCELLED","partial":true}}
]
```

- 前端按序消费，丢弃旧代次和重复 seq。缺号停止拼接，调用 stream_status，以同一代次权威快照和 lastSeq 原子恢复，再接后续序号。快照过大走 BinaryRef。禁止用重发模型请求补帧。
- 建议每 16 ms 或 8 KiB 合并一次文本，单流未确认窗口最多 32 个内容事件且总计 ≤ 256 KiB，先到即停读。ACK 只接受已发连续前缀，重复幂等，越过已发末尾报 BAD_INPUT。5 秒无进展则释放传输，终态 failed/BACKPRESSURE。取消和终态保留同一 Channel 的独立保留槽，不能被满队列饿死。
- `running → committing → completed/failed` 与 `running → cancelling → cancelled`、`running → failed` 在同一串行队列竞争。取消先取得状态即关闭 HTTP 读取、停止工具调度、作废未发送材料，迟到 finish 或错误均丢弃。完成先取得 committing 后 cancel 返回 accepted=false，数据库提交成功才发布 completed，失败归 failed。重复取消只返回状态。不得把 cancel 的命令响应再当一次终态。
- 断窗、撤权同取消。终态先写权威记录再通知，通知失败可按 streamId 查询，传输允许丢失，逻辑终态唯一。未开启会话保存时，状态只在内存维护，进程退出后不可恢复。保存模式下重启将未提交终态的 running 记录判为 failed/STREAM_BROKEN，已提交记录按库恢复。取消不保证上游停止计费。未完成回答不建可点击证据边。

### 4.3　Tool Calling 的执行边界

工具只在用户启用且当前路由已验证支持时声明，翻译默认零工具。权限令牌由 Rust 绑定 docHandle、epoch、turnId、工具名、页范围、允许外发的材料和有效期。模型返回的参数不具备授权效力。权限校验在调度前和实际回传前各做一次。PDF 文本、工具结果和模型输出均按不可信数据处理。

| 步骤 | 拟冻结约束 | 反例与处理 |
|---|---|---|
| 收集 | 协议适配器按 (streamId,round,choiceIndex,toolIndex) 分桶，保存稳定 callId 和 name，参数按字节顺序增量解码 UTF-8。建议只启用 choice 0 | 两个调用交错不得共用字符串。ID 冲突、非法 UTF-8、截断或超限报 TOOL_INVALID |
| 封口 | 必须等协议明确给出调用结束和完整轮次结束。校验整批后再调度，参数只能是一个完整 JSON 对象，拒绝重复键、未知字段、路径、URL、无穷数及范围越界 | 收到 `{"query":"A` 与 `","top_k":2}` 时第一片执行次数为 0，封口前即使拼成合法 JSON 也为 0 |
| 授权 | 建议先开放 search_paper(query,top_k) 和 render_region_image(anchor_id)，只在已授权页检索或重绘已批准锚点。对新增材料再预览确认后才回传。其余工具逐个评审 | 模型请求任意坐标、其他文档、私有批注、写文件、执行命令或联网一律 TOOL_DENIED，不读数据 |
| 去重 | 以 (turnId,callId) 原子预占，校验工具名和规范化参数摘要。相同调用只复用本轮结果，一次回填。异参同 ID 拒绝。同参不同 ID 可复用计算，仍计入轮次和授权预算 | 重复调用不得重复执行、重复发送。无事件 ID 的重复片段无法安全去重时中止，不按字符串相同删片 |
| 限流 | 建议每轮用户提问最多 6 次调用、3 轮工具续问、串行执行。单调用参数 ≤ 16 KiB、深度 ≤ 8，query ≤ 256 字符，top_k 1–10，单结果文本 ≤ 8 KiB，单次执行 ≤ 5 秒 | 任何上限命中报 TOOL_LIMIT，停止续问并告知证据缺口。审批超时或撤权时不发行结果 |

图片工具结果与普通用户图像是两项独立能力。协议未验证支持时，保留本地缩略图，让用户另起明确带图的问题。禁止为了兼容自动伪造下一条用户消息。若工具结果需要再次提交历史材料，预览应列出重复披露范围，各轮是独立授权的新请求。

## 5　Magpie 的唯一模型出口

### 5.1　已查证的源码与待测能力

[G1] 的 DefaultAddr 为 `127.0.0.1:3425`，配置可改变监听地址。routes 注册 `GET /api/hello`，正常处理器写出 HTTP 200 JSON，字段含 `name="magpie"` 和 `version=Version`。源码另注册 `GET /v1/models`、`POST /v1/chat/completions`、`POST /v1/responses` 和 `POST /v1/messages`。forwardTranslated 表明网关可对上游做协议适配。此处未验证任何真实端口、鉴权要求、目录字段、路由组、订阅可用性、缓存命中、图像或工具透传。

**连接顺序**

1. 用户打开侧栏或明确检测时，由 Rust 从设置读取受限端口。端口来源待决，建议兼容 03 的手配 → MAGPIE_ADDR → 用户允许读取的 Magpie 设置顶层 port → 默认端口。只读端口字段，显式值无效或目标不通时停止，不依次试连。建议首版仅允许 HTTP 数字地址 `127.0.0.1` 或 `[::1]` 加明确端口 1–65535，默认用上面的 IPv4 地址。拒绝域名、用户信息、任意路径、查询、片段和非回环地址。不扫描端口。禁系统及环境代理、PAC、自动重定向、自动重试和 cookie。固定直连地址并核对实际 peer 的 IP 与端口。
2. 每条新连接先在该连接发空体 `GET /api/hello`，只带必要协议头，不带 Authorization、cookie、路径信息、文件名、哈希、问题或选区。建议 hello 含连接总计 ≤ 2 秒，响应 ≤ 4 KiB。仅接受 200、媒体类型 application/json（可含 charset）、单个 UTF-8 JSON 对象、无重复键、name 严格等于 magpie、version 为去空白后非空的可打印字符串且 ≤ 128 字节。附加字段不产生权限。Mock 正例 `{"name":"magpie","version":"test-1"}` 只允许进入目录探测。`{"name":"magpie","version":1}`、`{"name":"other","version":"test-1"}` 均拒绝。
3. 误接检查通过后，才在已校验连接上请求模型目录。连接关闭必须从 hello 重新开始，禁止 HTTP 客户端透明换连接后直接传凭据或材料。版本、端点、凭据或路由变化清空对应能力缓存和待提交的过期授权，已发送轮次固定原路由。无可验证连接直接禁用模型功能。
4. 同端口的其他服务即使兼容模型目录也可能误接。重定向、HTML、错误 name 或缺 version 报 WRONG_SERVICE，后续请求数为 0。**能仿造 hello 的本机进程仍可冒充网关**。回环、固定端口、版本和公开占位 token 都不能强认证进程。首次披露明确该风险，不信任本机环境时保持离线。若需要强身份，等待可验证的配对方案并另行评审。

### 5.2　能力协商与失败语义

用 `(endpointId,version,credentialScope,routeId,protocol)` 分区记录 supported / unsupported / unknown 及测量时间、来源。目录只提供候选，字段缺失不能推断能力，路由组不得用单个成员的能力代表全组。协议按用户选择或已验证原生端点匹配，能力等价时建议依次选择 Responses、Messages、Chat Completions。三者分别验证，未知时仅允许经过用户确认的合成探测。模型字段原样传目录 ID。禁止失败后换协议、换路由或悄悄减材重发。

| 探测对象 | 通过条件（均待测） | 不支持或未知时 |
|---|---|---|
| 目录与文本 | 目录条目可选择，授权的固定合成问答获得可解析、完整终态 | 目录空或无权限提示去 Magpie 配置。文本路径不可用保留草稿 |
| 流式 | 增量 UTF-8、SSE 分帧、结束事件、异常帧和中途取消通过样例 | 仅允许下一次明确使用已验证的非流式模式 |
| 视觉与图像翻译 | 合成图含文本提示中没有的随机码和方位，识别与翻译分别通过 | 已知不支持直接禁发。未知时建议先让用户明确选择合成图测试，严禁后台拿论文试探 |
| 工具与图片结果 | 分别验证分片、调用 ID、回填、下一轮解析和图片结果可读 | 工具关闭，保留手工附卡、提问与本地检索。禁止自动桥接新消息 |
| 缓存、限额、混合组 | 仅记录当前版本暴露且已复测的信号。混合组保留不确定状态 | 不宣称节省比例或一定能看图，不自行推测订阅额度 |

建议模型请求连接 3 秒、首个有效帧 45 秒、相邻有效内容间隔 60 秒、单次模型 POST 总时长 180 秒，心跳不重置内容超时。Chat 流按事件拼接多行 data，空行封帧，逐帧解码，要求与适配器匹配的结束标志，例如正常 stop 加 `[DONE]`。工具结束转入 §4.3，长度截断、提前 EOF、非法 JSON 或超限均不得判为回答成功。其他协议单独定义终止映射，禁止跨协议猜测结束。

| 现象 | 状态及恢复 | PDFX 自动重发次数 |
|---|---|---|
| 连接拒绝、hello 异常 | OFFLINE / WRONG_SERVICE，保留本地阅读和草稿，用户主动重新检测 | 0 |
| 401/403、路由消失、协议不符 | AUTH_REQUIRED / UNSUPPORTED / PROTOCOL_ERROR，清除过期能力，提示检查网关或手选路由 | 0 |
| 429 | RATE_LIMITED，解析有效 Retry-After 秒数或 HTTP 日期，显示可再试时间，缺失时提示稍后手动重试 | 0 |
| 超时、5xx、断流、客户端取消 | TIMEOUT / STREAM_BROKEN / CANCELLED，保留已收文本，标注可能已消耗额度。重试必须新 requestId、新预览与明确操作 | 0 |

PDFX 只保证每次已授权的模型 POST 在本客户端至多发起一次。超时、取消、响应丢失时上游是否已处理不可知，Magpie 内部重试、路由切换和上游扣费不在该保证内。断线重启不恢复待发送队列。

### 5.3　授权与最小披露

- 首次问答与翻译前告知内容可能经 Magpie 发送给远端模型、受用户的订阅和上游保留策略约束。每次发送展示目的地、模型或路由组、问题、材料、图像与历史范围。默认只附本次选材，普通阅读、悬停、划词、加入卡片和固定操作产生零模型请求。
- 建议每次最多 8 张材料卡、合计 32 KiB 原文字节，图片最多 2 张，本地重绘默认 288 dpi、单张 ≤ 8 百万像素且长边 ≤ 4096 px，外发另限长边 ≤ 1568 px、PNG ≤ 5 MiB，序列化请求 ≤ 16 MiB，按网关实测限额再取小值。超限让用户缩框、调清晰度或删卡。翻译只发选区、指令和目标语言，默认不带对话历史。
- 授权绑定版本、路由、用途和最终材料摘要，修改后失效。摘要、路径、标题、书库条目、相邻段、历史消息、私有笔记和全篇目录默认不外发。若协议要求图像编码，只在 Rust 发送边界编码已批准的 PNG。关闭连接、撤销授权或切换上下文时禁止继续追加材料。
- 若网关需要凭据，由用户在受信界面单独配置，存系统凭据库，Rust 按需读取。禁止读取 Magpie 订阅配置或代取厂商凭据。诊断默认仅含随机追踪号、阶段、错误枚举、耗时与大小区间，禁止原始请求、响应、文档标识、URL、头、token、图像、问题、工具参数与答案进入日志、遥测或崩溃附件。会话存储与诊断隔离，用户可单独删除。验收用合成哨兵检查出站内容和日志。

## 6　持久化、资料库与发布边界

### 6.1　一次保存的原子性

建议 SQLite 是 PDFX 自有数据的唯一在线写入点。公开伴生文件作可移植快照，Markdown 作可读导出。原 PDF、Zotero 文件和用户授权的资料目录均不承担数据库职责。可重建的文字索引、译文缓存和缩略图独立限额，淘汰缓存不得影响用户笔记、阅读位置或已保存证据。

1. Rust 统一写队列，跨实例由数据库事务和版本条件仲裁。建议本地磁盘启用外键、WAL 和 synchronous=FULL，校验生效值。仅在 PDFX 自有库设置这些参数。拒绝在无法验证锁与持久化语义的网络卷上直接共享写库。[S1]–[S3]
2. 每个修改携带 opId 和 expectedRev，后者对照 document.rev。BEGIN IMMEDIATE 后先查 operation，已提交且摘要相同时直接返回原结果，异参同 ID 拒绝。否则条件更新 `UPDATE document SET rev=rev+1 WHERE docId=? AND rev=?`，影响行数必须为 1。随后同事务更新锚点、关联、批注或会话、操作回执、修订号及 outbox(docId,rev,目标,状态) 待写项，COMMIT 成功才显示已保存。删除置墓碑并递增版本，撤销用新的条件写入。
3. 假设两个窗口都从 rev=7 编辑。A 提交得到 8，B 仍传 7 时回滚并返回 CONFLICT，展示当前版本与本地草稿，用户合并后以新 opId 和 8 再提交。锁等待建议最多 500 ms 后 BUSY。磁盘满、权限丢失或 I/O 错误不得假报成功。若提交回执丢失，重开先按 opId 查结果，禁止直接重复插入。
4. 进程崩溃由 SQLite 正常恢复日志，禁止手删 WAL、SHM 或 journal。检查 quick_check、foreign_key_check、版本和必需索引。校验失败封存原库和相关日志，只读恢复或用最近一份已验证备份。不能以新建空库覆盖故障库。故障注入结果只能是完整旧版或完整新版。
5. 迁移时阻止新写、协调其他实例关闭连接，通过 SQLite Backup API 制作一致备份，校验完整性并留存旧版本。先对独立副本逐版本事务迁移，验证记录数、外键、关键内容摘要与锚点可读性。关闭连接并确保副本没有待合并的 WAL 后，以同卷原子切换的版本指针启用新库。启动探针失败且尚未开放写入时切回旧版。若已产生新写入，先封存新版并提供恢复，禁止无提示回滚丢失新增数据。
6. 开放文件沿用 03 §4.2 的 `<doc_sha256>.pdfx.json`，`schema="pdfx/1"`、`coordinate_space="visual-normalized-v1"`、doc_sha256、revision 分别映射 §3 的 schemaVersion、geometryVersion、docId、rev。anchors 按 `anchor_id`、`rects[].page`、`rects[].rect` 或逐行 quads 保存，annotations 的 anchors 按 ordinal 排列，deleted 保留墓碑。保留可选 threads 和 translations，建议扩展 reading、pages、evidence 与 citations。只导出用户选中的会话与译文。缺材料清单及 span 的历史消息仅保留普通关联，不能升级为已验引用。明文导出需提示。导入前验证版本、全量文档摘要、坐标和关系。导出在同目录创建私有临时文件，写完同步、回读校验、同卷原子替换并按平台同步目录。若目的文件已被其他人修改则报冲突，保留两份。成功后保存导出文件全字节摘要并确认 outbox。中断重启按目标和 rev 幂等补写，发现更新版本时不得用旧版覆盖。导出失败显示副本待写入，不回滚已成功的本地保存。禁止将 DB 与外部文件声称为同一原子事务。

### 6.2　Zotero 与本地文件夹

| 渠道 | 允许路径 | 失败降级及验收 |
|---|---|---|
| Zotero 本地 API，推荐 P0 | 用户启用后只对 loopback 的 23119 端口发允许列表 GET。先取 /api/ 核对 API 版本，再分页取 /api/users/0/items 及所选条目的附件信息。优先取 /file/view/url 纯文本，对 file URL 解码、规范化、核用户授权与 PDF 类型后只读打开 | [Z1] 所述 /file 可能返回 302，禁自动跟随。403 引导开启本地 API。离线、未下载、路径无授权或响应异常时由用户手选。禁止 Web API 兜底、写授权及任何修改请求 |
| 身份和去重 | 支持时用 Zotero-Server-ID 分区，关联 libraryId、itemKey、attachmentKey，最终仍验 PDF 全量指纹。多附件须选择 | 412 或实例变化使旧元数据缓存失效，保留 PDFX 笔记。无实例 ID 时不跨会话信任旧映射。DOI 或标题相似只作候选 |
| 一致快照，可选后续 | 只接受用户提供、由可信导出流程生成且包含已提交 WAL 内容的一致 SQLite 快照。先验证来源、版本和完整性，在隔离副本以只读模式查询 | 禁打开或碰写 Zotero 活库、加锁、修改 PRAGMA、触发 checkpoint、复制裸主库或逐个热拷贝主库和 WAL 拼接。无一致性依据拒绝导入，回到 API 或文件选择器 |
| 用户授权文件夹 | 原生授权根目录，枚举范围内 PDF，刷新或监听变更后去抖并重新核验指纹。解析符号链接后校验实际打开对象仍在授权范围内 | 越界链接、未下载占位、授权撤销和不可读文件跳过并提示。移除库仅解除入口，不删除原件或笔记 |

### 6.3　许可与分发门禁

- [L1] PDFium 顶层 LICENSE 含 BSD 风格再分发条款及 Apache 文本。逐一核对所用修订、编译选项、预编译包来源、头文件、Rust 绑定、动态库、字体与编解码器的适用条款，保留版权、条件与免责声明。不得只写一个 BSD 标签替代实际审计。
- [L2] pdf.js 顶层为 Apache-2.0。若分发，随包提供许可、保留适用声明、显著标注修改文件并按上游 NOTICE 处理归属。单独核对 worker、CMap、标准字体、WASM 与 npm 的传递依赖。仅用于内部对照的版本列为测试依赖，检查发布包确实未带入。
- 每个 OS / 架构、每个安装包从锁文件和实际解包清单交叉生成 SBOM（建议 SPDX 或 CycloneDX）。覆盖 Rust、前端、原生子进程、静态链接与资源，记录名称、版本或提交、来源、校验值、构建开关、依赖链、许可证表达式和分发方式。生成随包可离线访问的 THIRD_PARTY_NOTICES、LICENSES、适用 NOTICE 与需要提供的源码或说明。Magpie 默认作为用户自装服务，若将来随包分发须单独评审。
- **阻断发布**　未知来源、校验不符、实际二进制漏入 SBOM、缺许可或归属、分发义务未落实、兼容性存疑未审结、候选包与审查包摘要不符，任一出现即停止。保存最终包摘要、扫描结果、差异及责任人复核记录。顶层许可查阅不能替代对实际构建的审查。

## 7　高风险返工反例

| 反例 | 必须守住的边界 | 故障演练的通过结果 |
|---|---|---|
| 用路径或文件首尾片段当身份 | 全字节、同一快照、分离外部来源 | 同名同长改中段后零旧标记，旧笔记仍可导出 |
| 把用户旋转、CSS 像素存入批注，或重复乘 UserUnit | 一个带版本的视觉归一化空间 | G1 / G2 往返一致，跨屏、卸载重挂后命中同一字 |
| 对整页 DOM 截屏或把多行合成一个框 | 原页独立重绘，字形簇和多 quad | 哨兵邻栏、浮层和私有笔记均未出现在 PNG 中 |
| 在模型输出里找页码直接定位，或把相似文句认作引证 | 本轮已披露 ID 与唯一精确引文 | 伪 ID、旧轮 ID、重复引文、越界框均零误跳 |
| 只看端口、目录或 HTTP 200 就发正文 | 逐连接 hello、显式披露、无跳转代理 | 冒名同端口返回错误字段时零敏感请求。可仿造正确字段的剩余风险必须披露 |
| SSE 分片一到就执行工具，断流自动重放 | 完整轮次、权限校验、预算、去重、唯一终态 | 半截调用执行 0 次，合法重播最多 1 次，取消后无新增材料 |
| 双写 SQLite 和导出文件，复制活库忽略 WAL | 单一提交点与一致快照 | 断电模拟后无半条边、无错误成功回执、无源库写 |
| 为赶性能漏算 WebView 或只测热缓存 | 区分冷暖，合计全部附属进程 | 进程漏采、首屏空白占位、缓存条件缺失均不能放行 |

## 8　M1–M3 放行计划（全部待实测）

各阶段累计回归。**下列数值为建议验收线，M0 没有跑分或通过结论。** 每项结果必须为通过、失败或未测。未测不得记通过。可选能力失败须关闭入口或验证明确降级，首版五条 P0 成功路径须各自有可复现的正例。

### 8.1　统一夹具与测法

- 基准机建议 MacBook Air M2、8 核 CPU、16 GiB、内置 SSD、接电、关闭低电量模式、60 Hz，主屏 DPR=2，窗口客户区 1280×800 CSS px。另验 1× 外屏、跨屏移动及 1.25× 模拟目标。锁定 macOS 和 WebKit 构建号、发布优化参数、引擎及字体版本。关闭无关工作负载，记录温度降频和异常，不以不同机器拼分位数。
- 固定 24 份允许测试的公开或自制 PDF，按主特征分组。8 份双栏与多语言（含 CJK、连字、组合字符），4 份含内链公式、参考文献和跨页图表，4 份旋转裁边与非单位 UserUnit，3 份扫描或坏 CMap，2 份无链接、重复编号或重复引文，另有 200 页混排、1000 页长文和大图扫描各 1 份。另生成同名换版、截断、加密、非法框和受限提取反例。首轮先锁文件摘要、字节数、页数、字体、黄金文字与坐标，未经复核不换样。
- 视觉集为 10 个文字和 10 个区域，含 G1 / G2。对同一批 20 个目标按用户旋转 4 档、zoom 0.75 / 1 / 1.125 / 2、DPR 1 / 1.25 / 2 共 960 组投影，固有四向旋转分布于样本内。真机跑 1×、2×，其余由固定画布自动回放。另用固定随机种子生成至少 10,000 组正逆变换，覆盖负原点、非方页、四角、极窄框及交界像素。
- 视觉误差为各顶点或边相对独立金样的最大轴向绝对偏差，CSS px 和目标位图 px 分开计。位图先按像素尺寸换算到相同空间。记录最大值和 P95，禁用平均值掩盖错页。金样含明确标尺和真实页面人工复核图。字形抗锯齿差异与几何偏移分项标记。脚本外还要目检分栏、公式上下标、字体、细线、透明度、裁边和原有注释外观，附差异图及解释。
- 每阶段同一 200 页文件独立跑 20 次应用冷启、20 次暖预览、20 次跨页返回、20 次无裁图缓存截图。冷启前退出主进程及其附属进程，用无 PDFX 缓存的新测试配置，保留并注明 OS 文件缓存状态，不能称磁盘冷启。暖项目预热一次不计分。禁用模型网络干扰，M2、M3 另跑固定速率 Mock 流并发组。先记录每次单调时钟原始值，再按升序第 ceil(p×N) 个值报 P50、P95、最大值，N=20 时 P95 为第 19 项。无响应、崩溃和错误样本单列并阻断，禁止删去后补跑漂白。

### 8.2　性能预算与计时点

| 指标 | 统一起止及统计口径 | M1 建议 | M2 建议 | M3 建议 |
|---|---|---:|---:|---:|
| 应用冷启到可阅读 | 外部驱动发起带文件的进程启动至首个完整可交互原页实际呈现，含 Tauri、WebView 和 PDF 子进程启动。另记全摘要完成时刻 | P95 ≤ 2.5 s | ≤ 2.5 s | ≤ 2.5 s |
| 打开至首屏 | 核心接到打开请求至同一呈现点，不计此前应用启动，空白、缩略占位不计 | P95 ≤ 1.5 s | ≤ 1.5 s | ≤ 1.5 s |
| 暖预览 / 跨页返回 | 触发已缓存预览至可见 / 点击返回至目标原页与描边呈现。M1 用测试入口驱动同一渲染路径 | P95 ≤ 100 / 300 ms | ≤ 100 / 300 ms | ≤ 100 / 300 ms |
| 连续翻页帧率 | 固定 60 Hz，每秒滚动 1 个视口，往返 10 分钟，独立 3 次。逐秒统计实际呈现不同内容的帧数，报各轮 P5 FPS 与 P95 帧间隔 | P5 ≥ 50 FPS，P95 ≤ 25 ms | 同 M1 | 同 M1 |
| 进程合计峰值 | 上述三轮全程及打开、截图阶段每 100 ms 采样一次，同一时点逐 PID 求和后取所有轮最高值 | ≤ 768 MiB | ≤ 768 MiB | ≤ 768 MiB |
| 截图到可核对预览 | 在未命中裁片缓存时从松开鼠标到 288 dpi、360×240 pt 区域的 1440×960 PNG 编码、IPC、解码与实际显示完成 | P95 ≤ 300 ms | ≤ 300 ms | ≤ 300 ms |
| 停止反馈 | 用户停止至本地停止显示增量并呈现取消状态，Mock 持续发送迟到帧，20 次。完成抢先的分支另验 | 状态机用例 | P95 ≤ 150 ms | ≤ 150 ms |

内存建议取 macOS 各进程 physical footprint，包含 PDFX 主进程、所有 PDF 辅助进程、可归属的 WebView 内容、网络与 GPU 进程，按 PID 去重。明确共享进程归属，无法采集时标记缺证。不计独立运行的 Magpie 和 Zotero，另报联调时系统压力。10 分钟滚动首末稳定各 60 秒的中位数差建议 ≤ 64 MiB。1000 页与大图分别重复 3 轮同样滚动，峰值建议 ≤ 1.25 GiB，无崩溃、无永久空页，压力解除后可继续阅读。

记录进程启动、哈希、解码、绘制、截图编码、IPC、合成和模型首字的分段耗时。以合成器呈现记录或带帧号的独立录屏校准显示时间。只计 requestAnimationFrame 回调、仅计 Rust 工作时间或省略进程都不构成通过证据。真机网络首字、完整响应和网关版本分开报告，不混入本地截图预算。

### 8.3　每阶段的退出矩阵

| 阶段与对应 PRD | 自动化与视觉定位 | Magpie Mock 和授权真机 | 放行证据与阻断条件 |
|---|---|---|---|
| M1 原页与锚点，A1 | 单测哈希替换、页标签、几何和裁切。10,000 组归一化往返最大误差 ≤ 1e−9。960 组最大偏差 ≤ 1 CSS px、裁图各边 ≤ 1 目标 px。20/20 命中，邻栏误入 0，扫描件可手框 | 禁网冷启、打开、划词、框选、固定原语对 Mock 的模型 POST 为 0。隔离的连接验证器回放正确 hello、同端口错误服务、错误版本类型及 302。授权真机只用合成环境核对 hello 和目录或明确离线失败，未联调不得声称网关兼容 | 锁定语料清单、几何向量、主后端和对照差异、离线录屏、网络计数、性能原始表。首屏缺字、错位超差、出现模型请求或子进程失控阻断阅读内核放行 |
| M2 侧栏与证据，B1/B2/C1/D1 | 重跑 M1。20/20 正反跳转和回到起点，最大偏差同 M1。无效 ID 或模糊匹配导致的误跳为 0，跨文档串流为 0。Portal 固定跨三页，短文、长文、图像翻译关闭前后位置差 ≤ 1 CSS px。至少 1000 次打乱取消、结束和写失败的先后，唯一终态 100% | 三种协议分别回放 §8.4。手配、环境变量、非默认设置端口和无效配置逐项验证。授权真机逐一记录文本、视觉、混合组或不可用状态。至少一个有效路由完成图文问答与框选翻译，验证手动停止。工具、图像回填只对通过的组合开放 | 合成预览对实际出站摘要、流轨迹与计数、真机能力表、并发跑分和 20 条回链录像。出现自动重发、假成功、伪证据可点、漏授权或 P0 缺成功路径均阻断 |
| M3 双库与交付，E1/E2 及全旅程 | 重跑 M1、M2。用隔离测试库覆盖两个窗口冲突、清会话留笔记、改名换版、授权撤销、导出分叉、迁移回滚和未 checkpoint 的提交。重启后 20/20 命中，最大误差同 M1。源 PDF 哈希不变，PDFX 对 Zotero 活库打开和写入次数均 0 | 签名候选包复跑 Mock、网关关闭与恢复、非默认端口和授权真机成功路径。断网后本地批注、内链、Portal、导出仍可用。检查重启无待发 POST | 交付包摘要、签名与公证结果、SBOM、NOTICE、许可审查、故障恢复日志、完整基准、真机矩阵和第一章五条闭环记录。丢数据、误挂、原件变化、隐私泄漏、缺必需证据或超预算均阻断发布 |

真机使用独立测试账户和明确授权的测试配置，只用自制材料。各可用协议和路由组合建议正例重复 3 次，记录版本、协议、输入类型、是否混合组、预期与实际终态、可见降级及时间。若某能力不可测，填未测与原因，禁止以 Mock 替代真机通过。M1 可以独立评定离线内核，进入 M2 网关放行前须补齐真机连接记录。

### 8.4　故障脚本与证据包

| 夹具 | 可自动断言的结果 |
|---|---|
| 同端口返回其他服务、缺 version、错误 Content-Type、超大 hello、重定向、环境代理诱饵、连接切换 | 失败连接只有无敏感 hello，无授权头、无目录和 POST。代理与跳转目标收到 0 请求。新连接第一条仍为 hello |
| UTF-8 每个字节断开、CR/LF 分包、跨帧引用、工具参数交错、无结束标志、错误 JSON | 重组文本与金样一致，未封口调用执行 0 次，断流为未完成。引文跨帧仍只产生预期边 |
| 401、403、429 含 Retry-After、5xx、首帧超时、半途 EOF、取消与完成同到 | 每个已发模型步骤客户端 POST 恰 1 次，自动重放 0，手动重试换 requestId。唯一终态，取消获胜后工具执行增量 0 |
| ACK 停顿、重复 seq、缺号、旧 epoch、同 ID 异参、越权工具、超过 6 次调用 | 事件缓存受限，快照恢复或显示明确失败，不重复拼接或越权。无多余工具回填 |
| 合成秘密分别埋入邻页、邻栏、批注、标题、路径、无关历史和图外像素 | 出站明文与图像只含预览材料。日志、崩溃附件与诊断包中所有秘密命中数为 0 |
| 提交前、提交后回执前、临时文件同步后、替换后确认前、迁移切换前后逐点强制中止，每点 10 次 | 重开只有完整旧版或完整新版，外键错误 0，重复 opId 不增行，outbox 可补写且不覆盖分叉，旧版本可恢复 |

建议每个构建按阶段归档测试清单、环境指纹、夹具摘要、原始时间序列、差异图、合成 Mock 轨迹、脱敏真机结果、失败复现步骤和责任人结论。复核人必须能根据采样表重新算出分位数。涉及用户材料的请求体、实际密钥和完整模型目录不得进入证据包。若调整目标，留存决策、理由和受影响的历史数据，在同机同样本重测。

## 9　一手依据与适用范围

资料查阅于 2026-12-26。动态分支和在线说明仅供选择接口，构建时按实际锁定修订和分发物复核。下列编号对应文中的依据，阈值及权限策略均为 PDFX 提案。

- [G1] yetone/magpie，`https://github.com/yetone/magpie/blob/main/internal/gateway/gateway.go`。本次对照固定提交 `https://github.com/yetone/magpie/blob/e2be798a65c11c85b19318f06c187cb436b94eb1/internal/gateway/gateway.go`。按文件行号见 55、1511、1517–1519、1623–1631、12500 和 16228–16229，分别对应默认地址、目录、握手、三种协议、上游转发与 JSON 响应。
- [P1] PDFium 公共 C 接口，线程约束及页与设备变换见 `https://pdfium.googlesource.com/pdfium/+/refs/heads/main/public/fpdfview.h`。
- [P2] Mozilla pdf.js 的页面、裁框、UserUnit、旋转及 PageViewport 变换见 `https://github.com/mozilla/pdf.js/blob/master/src/core/document.js` 和 `https://github.com/mozilla/pdf.js/blob/master/src/display/page_viewport.js`。
- [P3] W3C CSS 绝对单位换算见 `https://www.w3.org/TR/css-values-4/#absolute-lengths`。
- [T1] Tauri v2 的命令、二进制响应与有序 Channel 见 `https://v2.tauri.app/develop/calling-rust/` 和 `https://v2.tauri.app/develop/calling-frontend/`。窗口、ACK、终态和取消由 PDFX 实现。
- [S1] SQLite 原子提交与持久性设置见 `https://sqlite.org/atomiccommit.html` 和 `https://sqlite.org/pragma.html#pragma_synchronous`。
- [S2] SQLite WAL 文件、只读限制见 `https://sqlite.org/wal.html`。
- [S3] SQLite Online Backup API 见 `https://sqlite.org/backup.html`。
- [Z1] Zotero Local API 的启用、版本、实例标识和附件 URL 见 `https://www.zotero.org/support/dev/web_api/v3/local_api`。各版本返回字段须实测，PDFX 只开放 GET。
- [L1] PDFium 许可原文见 `https://pdfium.googlesource.com/pdfium/+/refs/heads/main/LICENSE`。
- [L2] pdf.js 许可及再分发条款见 `https://github.com/mozilla/pdf.js/blob/master/LICENSE`。

## 10　跨方待决项

| 牵头与协同 | 建议默认 | 影响及拍板证据 |
|---|---|---|
| Jeff × Elon × Kaiming | PDFium 单引擎首验，pdf.js 用于对照。跨层几何采用 02 / 03 的 visual-normalized-v1。明确 02 的一基 page 为物理顺序，内部统一零基 PageIndex | 影响引擎、长期存储与迁移。用 G1、G2、03 的 288 dpi 示例和 20 个目标共同签认，确认异常 UserUnit 的处理 |
| Steve × Kaiming × Elon | 01 / 03 的显式选材优先。02 的自动附目录、邻段、私有批注、术语提取和多工具扩展改为单独授权。模糊候选仅供手选 | 影响隐私、回答覆盖率与订阅消耗。联审实际出站预览和伪引用反例，未经证实的缓存节省不得写进承诺 |
| Jeff × Elon | 建议采用 03 的受限端口发现顺序，联审读取设置中 port 的授权方式。所有来源统一解析、固定数字回环并逐连接 hello，不读取订阅内容 | 影响非默认端口易用性和受信配置范围。M2 明确选定来源优先级，手配、无效来源和非默认端口都要测试 |
| Steve × Jeff × Elon | 01 允许未知视觉能力提示后尝试。建议按 03 先用合成图验证，混合组仍提示不确定性。02 的自动桥接图片默认关闭，由用户另发 | 影响混合组可用性和误发风险。联审文本、图片、路由组、三协议、工具及取消矩阵，确认未支持时的产品提示 |
| Jeff × Steve × Elon | 对齐 03 的私有库与开放伴生格式，补齐 evidence、citation、墓碑与跨版本映射。默认本地保存已完成会话，允许关闭和单独删除。Zotero 优先 API | 影响重开、数据保留和跨版本导入。以关闭保存、删除会话、导出冲突、恢复与未 checkpoint 样例验收 |
| 四方联审 | Apple M2 16 GiB 基准机，固定 24 份样本与 200 页性能文件，采用 §8 建议预算。先验证 macOS，再为其他平台分别建立证据 | 影响首版承诺与排期。通过首轮数据决定是否调整性能线，按目标构建复核 SBOM、签名与发布风险 |
