# PDFX

macOS 优先的原版 PDF 阅读器。设计以 [00 架构基线](docs/00-architecture-baseline.md) 为准。

M1-S2 接通独立 PDFium 子进程与虚拟阅读器。桌面版用系统选择器打开本地 PDF，支持翻页、连续滚动、缩放与适应页宽。保留原版位图和只读快照，不连接网关、不读写资料库。详见 [PDFium 安装、离线验证与许可边界](docs/05-pdfium-reader.md)。

M1-S3 在同一快照上按视口优先建立逐字和阅读顺序索引。页脚显示状态，缓存仅写应用私有目录。详见 [文字索引、测法和实测记录](docs/06-text-index.md)。

文献库可连接 [Zotero 7 本地只读 API](docs/08-zotero-readonly.md)，通过整份 PDF 的 SHA-256 找回同一版本的阅读记录。

## Apple Silicon 本机安装

[本地签名、安装与离线复验](docs/14-m3-s4-license-and-packaging.md) 说明如何构建自包含的 PDFX.app 和 PDFX.dmg。安装版内含渲染库，无需执行开发环境安装脚本。仅供本机使用，未公证。见[第三方声明](THIRD_PARTY_NOTICES.md)。

## 本地开发

在仓库根目录使用 Rust stable（edition 2024，含 rustfmt 和 Clippy）、Node.js 与 npm。macOS 需安装 Xcode 命令行工具。首次验证环境为 Apple Silicon、Rust 1.100.1、Node.js 25.8.1、npm 11.19.1。

```sh
scripts/install-pdfium.sh
npm ci --no-fund
npm run tauri -- dev
```

开发和测试首次运行需安装固定版本的 macOS arm64 动态库。同一用户下已缓存且校验通过时无需重复安装。单独预览前端可运行 `npm run dev`，开发服务器固定监听 127.0.0.1:1420。浏览器预览不具备本地文档权限。

## 质量检查

```sh
npm ci --no-fund
npm run typecheck
npm test
npm run build
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
npm run tauri -- build --no-bundle
```

最后一项重新构建前端并将静态资源嵌入 macOS 可执行文件 `target/release/pdfx`。同目录的 `pdfx-pdf-worker` 也须保留。此阶段不生成安装包，不做发布签名或公证。

## 模块与契约

| 路径 | 职责 |
| --- | --- |
| src-tauri | 桌面窗口、原生选文件、会话管理和受限二进制 IPC |
| src/reader、src/ipc | 虚拟页面、瓦片调度和 WebView 输入校验 |
| contracts | Rust 页序、几何、IPC 错误及流状态机，生成 TypeScript 类型 |
| crates/geometry | 有效可见页到固有旋转后归一化坐标的转换 |
| crates/pdf-worker、crates/paper | PDFium 子进程、宿主管理器与私有索引缓存、分栏和逻辑文字映射 |
| crates/assistant | 限定 Magpie 数字回环端点并核对实际对端，尚未实现 HTTP 握手 |
| crates/library | 开放伴生 JSON 的一基页序读写转换 |
| tests | Rust 和 TypeScript 共用的契约向量与前端单测 |

变更 Rust 契约后运行以下命令，审查 `contracts/bindings.ts` 差异并一并提交。普通测试会检查绑定是否最新。

```sh
PDFX_UPDATE_BINDINGS=1 cargo test -p pdfx-contracts typescript_bindings
npm run typecheck
npm test
```

每条流由一个 Rust 所有者串行推进。取消应答只表示是否取得取消权，停止 I/O 后调用 `finish_cancel`。提交取得优先权后只能由 `finish_commit` 结束。仅发布转换方法首次返回的终态，查询 `terminal()` 只读。
