# 本地批注与伴生文件

划词或框选后，在材料卡片上选「高亮」或「区域批注」。选择颜色，可填写 Markdown，再点「保存批注」。左侧「批注」也能直接新建当前页笔记，按页和颜色筛选，点 P 页码定位原文。每份文档单独保留编辑草稿和选中项。关闭标签前请保存草稿。

回答旁的「添加到批注」保存可编辑的回答文本和已核实的引用快照。同一回答可有多个定位按钮。没有可用引用时保存当前页作为普通页面锚点。文本里的页码、未经核实的引用和批注内容都不能授权 Agent 读取或发送材料。

## 开放格式

原生进程在应用本地数据目录的 `annotations/` 下管理 UTF-8 明文文件 `<doc_sha256>.pdfx.json`。文件名使用整份原始 PDF 的 64 位小写十六进制 SHA-256。重新授权移动或改名的同一文件后沿用原有批注和阅读进度。原文件字节变化会产生新的文档身份。分享伴生文件前注意其中的摘录、回答和私人笔记。

```json
{
  "schema": "pdfx/1",
  "coordinate_space": "visual-normalized-v1",
  "doc_sha256": "426377988a1ac61fb58b5e0b323b22216f5853e0ccee2c9d6988a891fe286a2a",
  "revision": 1,
  "anchors": [
    { "anchor_id": "a_0", "rects": [{ "page": 2, "rect": [0.1, 0.2, 0.6, 0.4], "quads": [] }] }
  ],
  "annotations": [
    { "id": "a", "kind": "region", "color": "mint", "body": "**核对** 这张图", "excerpt": "", "anchors": ["a_0"] }
  ]
}
```

- `rects[0].page` 从 **1** 开始，必须是文档范围内的整数。内部与 IPC 用从 **0** 开始的 `pageIndex`。每个锚点对应一页，批注按顺序引用独立锚点。
- `rect` 依次为左、上、右、下，坐标在 0 到 1 之间，原点是应用 PDF 固有旋转后的视觉页面左上角。`quads` 保存文字的四角点序列。缩放、显示像素比和滚动都不改写坐标。
- `kind` 可取 `highlight`、`region`、`note`、`answer`。`color` 可取 `yellow`、`mint`、`blue`、`pink`。整页锚点使用 `[0,0,1,1]`。文字高亮的 `excerpt` 保留选中原文。
- 回答锚点可含 `citation`，记录原始证据与锚点 ID、文档身份、原始 epoch、解析版本、文本指纹和原回答 UTF-8 半开字节区间，可含引文和核实等级。可编辑正文中的标记显示为页码。历史快照只用于同一摘要下的定位，不依赖原会话句柄。

## 写入与恢复

写入时锁定单份文档，检查 `revision`，再以同目录私有临时文件写入、同步和原子重命名。Unix 上还同步父目录。每次提交后更新同目录的 `.bak` 副本。发生中断时不采纳临时文件。损坏文件改名为 `.corrupt.<时间戳>`，优先从通过校验的副本恢复。没有可用副本时保留损坏文件并显示空列表。未知版本和超过 32 MiB 的文件保留原样，读取批注失败不影响打开 PDF。

验证改名恢复时，可在构建调试版 PDF worker 后设置 `PDFX_ANNOTATION_TEST_WORKER="$PWD/target/debug/pdfx-pdf-worker"`，运行 `cargo test --locked -p pdfx annotations:: -- --nocapture`，同时验证 PDFium 两次实际打开的摘要。
