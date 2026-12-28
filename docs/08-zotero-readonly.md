# 在 PDFX 中打开 Zotero 7 的本地附件

1. 启动 Zotero，在「设置 → 高级」允许本机其他应用与 Zotero 通信。在 PDFX 文献库点「连接 Zotero」。连接只在用户操作时发起。刷新重新读取个人库题录、标签和集合。
2. 在「筛选集合」切换来源或集合。搜索可输入标题、作者、标签、DOI、arXiv 标识符或文件名。点题名或「查看 PDF」查看本地附件。第一次需要在系统弹窗中选中 Zotero 数据目录下的 `storage` 文件夹，授权只在当前进程内有效。
3. 点具体文件名打开。多附件分别核验。已打开且完成 PDFium 索引的 PDF 支持正文检索。Zotero 行仅在本次核验摘要后显示该摘要的正文命中，刷新后需要重新核验。未下载、外部链接或路径不符时可先在 Zotero 下载，或用「打开 PDF」手选。
4. 同一完整 SHA-256 自动共用阅读位置、一个标签页、批注和会话。字节不同时，即使 DOI、含版本的 arXiv ID 或规范化标题相同，也只显示候选。需要时点「仅关联题录」记录两个摘要之间的快捷入口，可以解除。关联不会迁移笔记、复用坐标或修改用户编辑的题录。候选使用本地标题、标签、文件名和已有索引开头 512 个字符中的标识符提示。

## 数据边界

对照 [Local API 说明](https://www.zotero.org/support/dev/web_api/v3/local_api) 和 [Zotero 7.0.15 实现](https://github.com/zotero/zotero/blob/7.0.15/chrome/content/zotero/xpcom/localAPI/server_localAPI.js)。Rust 在固定数字回环端口 23119 上发 GET。默认主机为 `127.0.0.1`，地址解析器只认该字面量、`[::1]` 和固定映射至 IPv4 回环的 `localhost`。使用直接 TCP 连接并核对对端，不经 DNS、代理或重定向。没有 Web API 回退。

先读 `/api/` 核对 v3，按需读取 `/api/users/0/` 下的 collections、items、指定条目的 children 和附件的 file/view/url。分页只在原资源上重建偏移，检查总数、重复键、版本和 next，忽略外部 alternate。每次连接及响应最多 4 秒，单次操作网络预算 20 秒、32 MiB，单页 4 MiB，每类资源至多 100 页，每页 100 条，单条目至多 16 份 PDF。实例 ID 仅在服务提供时核对。分页与文件读取之间没有共同事务，库变化后需要刷新。

仅接收受管理的本地 PDF。授权根、附件键、单个文件名共同确定路径，纯文本 file URL 只作一致性核对。macOS 使用 O_NOFOLLOW_ANY，校验文件身份、大小、修改时间、扩展名、类型和文件头。上限 256 MiB。打开前重新读取并核对全量摘要，原生进程将同一份内存字节交给 PDFium 子进程。绝对路径、原始 HTTP 响应和文件系统报错留在 Rust 侧。题录没有文档授权能力。PDFX 自有目录存放阅读记录、索引和批注，WebView 本地存储保留问答及用户确认的关联。个人库之外的群组、链接文件、云端下载和双向写回不在此入口范围内。

## 离线复验

在 macOS 14 及以上的 Apple Silicon 机器使用已缓存的固定版 PDFium、构建依赖和 Xcode 命令行工具。下列命令从仓库根目录串行执行。静态检索应无匹配，退出码为 1。

```sh
git grep -iF 'zotero.sqlite' -- crates src src-tauri/src
cargo test --offline --locked -p pdfx zotero -- --nocapture
npm_config_offline=true npm ci --no-fund
npm test -- tests/zotero.test.ts
npm run build
cargo build --offline --locked -p pdfx-pdf-worker
cargo build --offline --locked -p pdfx --features reader-smoke
node tests/zotero-smoke.mjs
```

脚本创建两个独立的临时 HOME、随机 WebView 配置标识及临时端口的 Zotero 和 Magpie 回环 Mock。只替代外部服务和目录选择，实际使用 React Reader、原生 IPC、PDFium、PDFX 存储及目录轮询。两个方向各运行两次进程，检查 403 后恢复、集合筛选、检索、标签复用、候选手动关联和隔离、批注 SVG 路径与颜色、Markdown、问答、页面画布、缩放模式、Portal 来源页、归一化裁区及重绘像素。输出包含请求清单、文档摘要和每份夹具的纳秒修改时间。原件比对包括末尾仅多一个字节的对照版本。

测试专用 C 观测器仅加载到本次调试程序及继承环境的子进程，统计 open、stat、lstat 和 sqlite3_open_v2 中针对模拟库名和边车文件的调用，另以 PDF、PDFium 和 PDFX 目录库作为正控。若未观察到正控或哨兵命中，测试失败。观测范围限这些动态符号，无法覆盖所有内核调用或独立系统服务。没有运行真实 Zotero，也不会访问真实活库。调试夹具授权和端口覆写仅在 debug 且显式启用 reader-smoke 时编入。
