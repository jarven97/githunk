# 架构总览

GitHunk 是由 **43 个 crate** 组成的模块化 Rust 工作区（分布在 `apps/`、`crates/`、`plugins/`），围绕严格分层、零端口远程执行以及同时编译到原生桌面端和 `wasm32-unknown-unknown` 的统一 `AppShell` 构建。

## 分层 Crate 拓扑

```text
Layer 0（零内部依赖）
  githunk-util · githunk-logger · githunk-plugin-core · githunk-xtask

Layer 1（领域模型 / 异步原语 / 纯 UI 积木）
  githunk-core · githunk-platform · githunk-executor
  githunk-diff · githunk-file-tree · githunk-command-palette
  githunk-comment-ui · githunk-plugin-forge-api

Layer 2（纯契约 / 原生 Git 引擎 / 独立组件）
  githunk-backend · githunk-git-core · githunk-commit-graph
  githunk-external-apps · githunk-updater
  githunk-remote-proto · githunk-plugin-forge-{github,gitlab}

Layer 3（4 个对称后端 / 统一插件入口 / 审阅账本）
  githunk-local-backend · githunk-demo-backend
  githunk-remote-client · githunk-plugin-forge-vfs
  githunk-plugin-api · githunk-plugin-review-ledger · githunk-plugin-remote-api

Layer 4（共享 UI / 内置宿主契约 / 插件 UI / 原生 PTY）
  githunk-shell-services · githunk-ui
  githunk-plugin-activity · githunk-plugin-terminal · githunk-plugin-terminal-pty
  githunk-plugin-pet · githunk-plugin-log-panel · githunk-plugin-remote-ui · githunk-plugin-forge-ui
  githunk-plugin-review-api · githunk-plugin-review-remote

Layer 5（工作台 / 无头服务端 / 审阅 UI）
  githunk-workbench · githunk-server · githunk-plugin-review-ui

Layer 6（组合根）
  githunk (apps/desktop) · githunk-web (apps/web)
```

## DeepWiki 深度文档索引

- [后端契约与 Git 引擎](/zh/architecture/backend-and-git) — `githunk-backend`、`githunk-git-core` 与 `githunk-executor` 如何解耦契约、原生 Git 与并发调度。
- [插件系统与宿主服务](/zh/architecture/plugins-and-shell) — `githunk-plugin-api`、`githunk-shell-services` 与 15 条 `dep-audit` 边界规则。
- [UI、原生 Diff 与性能设计](/zh/architecture/ui-and-diff) — `githunk-diff`、`githunk-commit-graph`、可见性门控观察者与有界缓存机制。
- [远程协议与安全模型](/zh/architecture/remote-protocol-and-security) — 二进制帧协议、SSH stdio-to-UDS 零端口隧道、Web 鉴权与路径安全。

## 核心架构边界

| 边界 | 约束规则 |
| --- | --- |
| 无 GPUI 依赖 crate | `githunk-util`、`githunk-logger`、`githunk-executor`、`githunk-external-apps`、`githunk-updater`、`githunk-plugin-terminal-pty`、`githunk-core`、`githunk-backend`、`githunk-local-backend`、`githunk-demo-backend`、`githunk-platform`、`githunk-plugin-core`、`githunk-plugin-forge-{api,github,gitlab,vfs}`、`githunk-plugin-remote-{api,proto,client}`、`githunk-plugin-review-{api,ledger,remote}`、`githunk-git-core`、`githunk-xtask` 与 `githunk-server` 不依赖 `gpui-kit`。 |
| GPUI 封装边界 | UI crate 仅通过 `gpui-kit` 使用 GPUI，禁止直接依赖 `gpui`。 |
| Unsafe 策略 | Workspace 默认强制 `unsafe_code = "forbid"`；仅 `apps/desktop` 因局部 macOS/Windows 平台 FFI 放宽为 `"deny"`。 |
| 文件模块化 | 所有 `.rs` 源文件控制在 `1,000` 行以内，按语义职责拆分子模块。 |
| 自动化审计 | `cargo run --locked -p githunk-xtask -- dep-audit` 对全部 43 个 crate 强制执行 15 条依赖边界规则。 |

## 组合根（`apps/`）

| 路径 | 包名 | 目标平台 | 职责 |
| --- | --- | --- | --- |
| `apps/desktop` | `githunk` | macOS / Windows | 窗口生命周期、托盘/Dock、自启、全局热键、CLI/IPC、桌宠浮窗、`DesktopAppHost` 与本地/SSH 路由 |
| `apps/web` | `githunk-web` | `wasm32-unknown-unknown` | `start_web` / `start_demo`、URL 语言识别（`?lang=`、`/zh/`、`/en/`、`/playground`）、令牌登录弹窗与纯内存演示仓库 |
| `apps/server` | `githunk-server` | Linux / macOS / Windows | `daemon`（UDS 守护进程）、`proxy`（SSH stdio-to-UDS 桥接）与 `web`（`axum` HTTP/WebSocket 服务） |
