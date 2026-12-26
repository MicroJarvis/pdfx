# PDFX

macOS 优先的原版 PDF 阅读器。设计以 [00 架构基线](docs/00-architecture-baseline.md) 为准。

M1-S1 提供 Tauri v2 桌面空窗口、React / TypeScript 前端和 Rust 共享契约。此阶段不打开 PDF、不连接网关、不读写资料库。pdf-worker 是单独的二进制入口，接入 PDFium 前始终拒绝工作。

## 本地开发

在仓库根目录使用 Rust stable（edition 2024，含 rustfmt 和 Clippy）、Node.js 与 npm。macOS 需安装 Xcode 命令行工具。首次验证环境为 Apple Silicon、Rust 1.100.1、Node.js 25.8.1、npm 11.19.1。

```sh
npm ci
npm run tauri -- dev
```

单独预览前端可运行 `npm run dev`，开发服务器固定监听 127.0.0.1:1420。

## 质量检查

```sh
npm ci
npm run typecheck
npm test
npm run build
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --locked
npm run tauri -- build --no-bundle
```

最后一项重新构建前端并将静态资源嵌入 macOS 可执行文件 `target/release/pdfx`。此阶段不生成安装包，不做发布签名或公证。

## 模块与契约

| 路径 | 职责 |
| --- | --- |
| src-tauri | 桌面窗口和本地内容安全策略，尚未开放业务命令 |
| src/reader、src/ipc | 阅读空态、WebView 输入校验 |
| contracts | Rust 页序、几何、IPC 错误及流状态机，生成 TypeScript 类型 |
| crates/geometry | 有效可见页到固有旋转后归一化坐标的转换 |
| crates/pdf-worker、crates/paper | PDFium 子进程和学术解析的预留边界 |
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
