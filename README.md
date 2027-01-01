# GitHunk

GitHunk 是一款使用 **Rust**、**GPUI Kit** 和 **gix** 打造的跨平台 Git 客户端与代码审阅工具，提供 **macOS / Windows / Linux 桌面端**、**WebAssembly 浏览器端** 与 **远程无头服务端（`githunk-server`）**，主打原生高性能、完整工作区管理、安全的远程协作以及流畅的代码审阅体验。

## 核心特性

- **多仓库标签与 Workspaces**：支持固定 Hub 页、Chrome 风格工作区标签组、多仓库切换，以及非活跃仓库即时回收（`WARM_INACTIVE_REPO_BUDGET = 0`）与透明按需唤醒，兼顾多项目切换与极低常驻内存。
- **Git 图谱与分支管理**：左侧 Sidebar 独立管理 Local、Remote、Tags、Stashes、Worktrees 与 Submodules；中央区域默认展示由进程内 `gix` 驱动的高性能提交图谱，支持实时搜索导航、Branch Solo/Filter、双提交 A→B 对比与单文件历史/Blame。
- **原生 Diff 审阅、可编辑对比与冲突解决**：
  - 桌面端与 WebAssembly 端统一采用纯 Rust **`syntect` + `two-face`** 语法高亮，大文件首帧通过 `LocalFallbackHighlighter` 对可见 128 行分块即时上色，同时在 `GithunkExecutorPool::Compute` 后台去重解析完整文件并静默精修，彻底消除闪烁。
  - 支持单文件 ↔ 多文件 Diff 平滑视口锚定切换（`DiffViewportAnchor`）、Hunk/行级暂存与丢弃、可就地编辑并保留编码的文件预览、三模式内联冲突编辑器，以及独立可实时编辑双栏 **Scratch Compare** 窗口（支持 JSON 格式化、文件拖拽与撤销/重做）。
  - 持久化**审阅账本（Review Ledger）**，支持代码摘录、行内评论编辑/解决与一键导出 Markdown。
- **WebAssembly 浏览器端与演示仓库**：基于 GPUI Kit 编译为 `wasm32`，直接复用共享 `AppShell`（`crates/workbench` + `crates/ui`），在浏览器内提供完整工作台、提交图谱、Diff 审阅、Reflog、操作日志（RepoLog）与远程终端能力；内置纯内存演示仓库（Demo Repository），无需配置本地仓库或附加参数即可一键体验完整 Git 审阅流程。
- **微内核插件架构与 GitHub / GitLab Forge 集成**：抽出零具体业务实现依赖的契约层 `crates/plugin_api`（`PluginHost`、`CommandRegistry`、`EventBus`、强类型 `CommandMarker` / `SettingKey` / `ServiceKey` 与 `FileIconRegistry`）与内置宿主契约 `crates/shell_services`，实现插件完全不依赖 `githunk-workbench` / `githunk-ui`；覆盖内置模块（`Activity`、`Terminal`、`LogPanel`、`Pet`、`GitCli`）以及按家族组织的顶层插件 `plugins/forge/*`（GitHub/GitLab OAuth/PAT、PR/MR 与 Issues、审阅账本推送、`#123`/`!45` 自动链接、免克隆 VFS 后端）、`plugins/remote/*` 与 `plugins/review/*`。
- **远程服务与零端口安全模型**：
  - **SSH 零端口模式**：通过 `githunk-server proxy` 经 SSH stdin/stdout 桥接本机受限 UDS（`0700` 目录、`0600` socket、`peer_cred().uid()` 校验），客户端强制 `StrictHostKeyChecking=yes` 与 `BatchMode=yes`，不在远端开放 TCP 监听端口，并支持远程流式 PTY 终端。
  - **Web 服务安全加固**：`githunk-server web` 默认仅绑定 `127.0.0.1:4173` 并自动生成 256-bit 随机连接令牌；支持 `--auth-token-file`、`HttpOnly; SameSite=Strict` Cookie 弹窗鉴权、登录限流（60s / 10 次失败返回 `429`）、CSWSH `Origin` 校验、路径边界检查与 `GitCli::restricted()` 受限模式。
- **Activity 活动与月度报告**：内置跨仓库活动分析，提供提交热力图、趋势图表、月度报告、按作者/仓库筛选与二进制磁盘缓存；隐藏时自动延迟扫描并在空闲后回收内存。
- **内嵌分屏终端与命令面板**：基于 `alacritty_terminal` 的多标签分屏 PTY 终端（支持 OSC 133 命令标记、终端内搜索、Cmd+Click 路径/链接跳转、16ms 高吞吐输出合并与运行中关闭确认），以及类 VS Code 的全局命令面板（MRU 排序、异步惰性文件源、仓库/分支/操作快速直达）。
- **桌面伴侣（Desktop Pet）**：支持独立透明浮窗（FreeRoam）与状态栏停靠（Docked）两种栖息模式，响应 Git 事件、专注计时（Focus Session）、成长等级与成就图鉴；窗口失焦或隐藏时零空转开销。
- **国际化与统一外观主题**：内置英文（`en`）与简体中文（`zh-CN`），提供独立的**外观（Appearance）**设置页，支持多套内置明/暗配色主题、主题编辑工作室、外部主题发现与自定义字体。

## 技术栈与环境要求

- **Rust**：`1.100.0`（由 `rust-toolchain.toml` 锁定，Edition `2024`）
- **UI 框架**：`gpui-kit 1.2.0`（原生桌面 + `wasm32` Web 渲染）
- **Git 引擎**：`gix =0.91.0` + `gix-imara-diff 0.3.4` + `GitCli` 封装
- **语法高亮**：`syntect 5.3.0` + `two-face 0.4.5`（桌面端与 WASM 端统一）
- **远程与 Web 服务**：`axum 0.8` + `hyper 1` + `tokio-tungstenite` + 二进制增量帧协议（`zstd` / `deflate`）
- **终端内核**：`alacritty_terminal 0.26.0`
- **许可证**：`Apache-2.0`（workspace 默认全局 `unsafe_code = "forbid"`）

## 架构概览

GitHunk 是由 **46 个 crate** 组成的严格分层工作区（Layer 0 → Layer 6），由 `cargo run --locked -p githunk-xtask -- dep-audit` 自动校验全部 15 条架构边界规则。

![GitHunk 分层架构图](./docs/architecture.svg)

三条核心运行链路：

1. **桌面本地模式**：`apps/desktop` 作为组合根组装 `DesktopAppHost`、`BackendRouter`（注册 `githunk-local-backend` + `githunk-git-core`）并向共享 `AppShell` 注入内置与业务插件，驱动原生 PTY 终端、托盘/Dock 与独立桌宠浮窗；耗时计算（语法高亮、Diff 解析/合并、Blame 高亮、Diff 搜索、Markdown 渲染、文件树构建）统一下沉至 `GithunkExecutorPool::Compute`。
2. **桌面远程模式（SSH / UDS）**：`plugins/remote/ui` 经 `crates/remote_client`（强制 `StrictHostKeyChecking=yes`、`BatchMode=yes`）通过 SSH 启动远端 `githunk-server proxy`，以 stdin/stdout 桥接本机受限 UDS（`0700`/`0600` + `peer_cred().uid()`）与常驻 `daemon` 通信，远端不开放 TCP 端口，帧传输使用 `FrameDecoder` + `zstd`。
3. **浏览器 Web 模式与演示仓库**：`githunk-server web`（`axum 0.8` + `tokio-tungstenite`）提供静态 WASM 资源、`/api/auth`（256-bit 令牌 + 限流 + `HttpOnly; SameSite=Strict` Cookie）及 `/ws`（CSWSH `Origin` 校验 + `SessionAuth` + `deflate` + `path_safety` + `GitCli::restricted()`）；浏览器内的 `apps/web` 直接运行共享 `AppShell`，可登录连接真实仓库，或切换至纯内存 `githunk-demo-backend` 本地体验演示仓库。

## Workspace 结构（46 Crates）

### 应用入口（`apps/`）

| 路径 | 包名 | 职责 |
| --- | --- | --- |
| `apps/desktop` | `githunk` | macOS / Windows / Linux 原生桌面壳层：窗口生命周期、托盘/Dock（Linux `ksni`）、自启/热键、Secret Service、CLI 单实例 IPC、桌宠浮窗、`DesktopAppHost` 与插件装配 |
| `apps/web` | `githunk-web` | WebAssembly 前端壳层、Cookie 令牌登录弹窗、WebSocket RPC 接入与交互式内存演示仓库 |
| `apps/server` | `githunk-server` | 远程无头服务端，提供 `daemon`（UDS）、`proxy`（SSH 桥接）与 `web`（HTTP/WS）子命令 |

### 核心、后端与纯 UI 积木（`crates/`）

| 路径 | 包名 | 职责 |
| --- | --- | --- |
| `crates/util` | `githunk-util` | 零内部依赖的通用工具函数与字符串/路径辅助 |
| `crates/logger` | `githunk-logger` | 应用日志（`app_log`）与仓库操作日志（`oplog`） |
| `crates/plugin_core` | `githunk-plugin-core` | 零外部依赖的无头 `ServiceKey` 与带归属保护的 `ServiceRegistry` |
| `crates/core` | `githunk-core` | 与 `git_core`/UI 解耦的共享领域模型、Diff 引擎、提交图谱布局、编码检测与纯算法（WASM 兼容） |
| `crates/platform` | `githunk-platform` | 跨平台宿主抽象（`AppHost`、`HostCapabilities`、`NoopAppHost`、系统 Keychain）与本地/内存存储 |
| `crates/executor` | `githunk-executor` | 隔离任务线程池（含 `Compute` 池与 `spawn_oneshot`）、取消令牌、最新任务槽与写操作互斥门控 |
| `crates/backend` | `githunk-backend` | 纯契约层：`RepoBackend`、异步读/写/高级/监听 trait、`BackendRouter`、`AppServices`（零具体实现与平台依赖） |
| `crates/git_core` | `githunk-git-core` | 纯原生 Git 引擎：进程内 `gix` 历史/状态/Diff、受限 `GitCli`、事件驱动文件监听（零 `githunk-backend` 依赖） |
| `crates/local_backend` | `githunk-local-backend` | 本地磁盘后端实现，将 `githunk-git-core` 适配为 `githunk-backend` |
| `crates/demo_backend` | `githunk-demo-backend` | 纯内存演示仓库后端（仅限 `githunk-web` 与 `dev-dependencies`） |
| `crates/remote_proto` | `githunk-remote-proto` | 二进制帧 RPC 协议、`FrameDecoder`、压缩（`zstd`/`deflate`）与路径安全校验 |
| `crates/remote_client` | `githunk-remote-client` | 远程客户端实现，支持原生 UDS/SSH 与 `wasm32` WebSocket RPC |
| `crates/external_apps` | `githunk-external-apps` | 无头检测并调用外部编辑器/终端打开仓库或文件 |
| `crates/updater` | `githunk-updater` | 无头自动更新检查、下载校验与安装编排 |
| `crates/motion` | `githunk-motion` | 共享动效曲线、滚动条动效与过渡原语 |
| `crates/theme` | `githunk-theme` | 内置明/暗配色主题、主题工作室状态与外部主题发现 |
| `crates/diff` | `githunk-diff` | 原生可变高虚拟化 Diff 引擎：统一 `syntect` 零闪烁高亮、视口锚定、实时双缓冲对比、Markdown/Image Diff 与三模式冲突编辑器 |
| `crates/file_tree` | `githunk-file-tree` | 纯 UI 文件树与平铺列表组件、零分配自然排序与语言图标映射 |
| `crates/commit_graph` | `githunk-commit-graph` | 虚拟化提交历史图谱组件，支持列拖拽排序、作者筛选与搜索高亮 |
| `crates/command_palette` | `githunk-command-palette` | 通用命令与文件搜索面板（`PaletteLazySource`、MRU 与词边界模糊匹配） |
| `crates/comment_ui` | `githunk-comment-ui` | 跨插件共享的审阅与 PR/MR 评论卡片与讨论线程组件 |
| `crates/plugin_api` | `githunk-plugin-api` | 唯一统一微内核插件契约层（`WorkbenchPlugin`、`PluginHost`、命令/事件/视图/设置/图标注册表） |
| `crates/shell_services` | `githunk-shell-services` | 仅供 `githunk-workbench` 与内置面板共享的宿主服务契约 |
| `crates/ui` | `githunk-ui` | 跨平台共享 UI 组件、快捷键注册、Blame/文件预览视图、状态、设置与国际化（`locales`） |
| `crates/workbench` | `githunk-workbench` | 跨平台共享工作台微内核 `AppShell`、标签页生命周期、设置面板与实时刷新 |
| `crates/xtask` | `githunk-xtask` | 驱动 `cargo web` / `web-build` / `web-bundle`、`dep-audit` 与 `plugin-matrix` 的工具 crate |

### 插件家族（`plugins/`）

| 路径 | 包名 | 职责 |
| --- | --- | --- |
| `plugins/activity` | `githunk-plugin-activity` | 跨仓库提交扫描、磁盘缓存、热力图、统计图表、月度报告与独立设置页 |
| `plugins/git_cli` | `githunk-plugin-git-cli` | 内置 Git CLI 子命令插件（`show`、`blame`、`log`、`ws`） |
| `plugins/log_panel` | `githunk-plugin-log-panel` | 底部控制台面板（Repo Log、App Log、Reflog 与终端标签宿主桥接） |
| `plugins/pet` | `githunk-plugin-pet` | 桌面宠物状态机、物理/骨骼动画、成长系统、浮窗与状态栏视图 |
| `plugins/terminal` | `githunk-plugin-terminal` | 多标签分屏内嵌终端 UI（OSC 133、搜索、链接跳转与远程 PTY 集成） |
| `plugins/terminal_pty` | `githunk-plugin-terminal-pty` | 无头原生 OS PTY 会话封装（基于 `alacritty_terminal`） |
| `plugins/remote/api` | `githunk-plugin-remote-api` | 传输无关远程契约层（`RemoteTransportProvider`、`RemoteRegistry`、`RemoteSessionKey`） |
| `plugins/remote/ui` | `githunk-plugin-remote-ui` | Remote 工作台插件（Remote-SSH 连接管理、流式 PTY 与远端会话入口） |
| `plugins/forge/api` | `githunk-plugin-forge-api` | 托管平台无关抽象（`ForgeProvider`、`ForgeRegistry`、OAuth / PKCE、Autolink 与 Git Data API） |
| `plugins/forge/github` | `githunk-plugin-forge-github` | GitHub / GitHub Enterprise 适配器（REST + GraphQL、OAuth Device Flow、Git Data 原子提交） |
| `plugins/forge/gitlab` | `githunk-plugin-forge-gitlab` | GitLab / 自托管 GitLab 适配器（REST v4、OAuth PKCE、Repository Commits 原子提交） |
| `plugins/forge/vfs` | `githunk-plugin-forge-vfs` | 免克隆虚拟工作区（内存 Overlay、SHA 缓存、草稿持久化与冲突保留） |
| `plugins/forge/ui` | `githunk-plugin-forge-ui` | Forge 工作台插件（OAuth 认证、PR/MR 与 Issues、提交作者头像解析、审阅账本推送与自动链接） |
| `plugins/review/api` | `githunk-plugin-review-api` | 无头代码审阅契约与共享数据模型 |
| `plugins/review/ledger` | `githunk-plugin-review-ledger` | 持久化审阅账本、已阅文件追踪、评论存储与 Markdown 导出 |
| `plugins/review/remote` | `githunk-plugin-review-remote` | 审阅账本的远程同步与 RPC 桥接 |
| `plugins/review/ui` | `githunk-plugin-review-ui` | 行内代码审阅卡片、Gutter 标记、导出模板与 Inspector 集成 |

## 快速开始

### 桌面端

```bash
# 运行桌面应用
cargo run --locked -p githunk
```

### Web 端（本地开发与体验）

首次运行前确保已安装 `wasm32-unknown-unknown` target（`rustup target add wasm32-unknown-unknown`）：

```bash
# 一键编译 WASM 并启动 Web 服务端（自动校验匹配 Cargo.lock 的 wasm-bindgen-cli）
cargo web --root /path/to/repo

# 使用令牌文件并指定监听地址（适合反向代理或局域网访问）
cargo web --root /path/to/repo --listen 0.0.0.0:4173 --auth-token-file /path/to/token

# 仅限本机开发免令牌启动（非 loopback 地址会被服务端拒绝）
cargo web --root /path/to/repo --without-connection-token

# 只读模式启动
cargo web --root /path/to/repo --read-only
```

启动后在浏览器打开 `127.0.0.1:4173`：

- 输入终端打印的连接令牌即可通过 `HttpOnly` Cookie 登录并访问目标仓库；
- 也可以在登录界面直接点击 **创建演示仓库（Create Demo Repository）**，无需本地仓库或令牌即可在内存中体验 Diff 审阅、暂存与提交。

### 构建、测试与质量门禁

```bash
# 仅构建 WebAssembly 产物到 apps/web/pkg
cargo web-build

# 检查 WASM32 编译兼容性
cargo check --locked --target wasm32-unknown-unknown -p githunk-web

# 架构边界审计（校验全部 46 个 crate 的 15 条边界规则）与插件编译矩阵
cargo run --locked -p githunk-xtask -- dep-audit
cargo run --locked -p githunk-xtask -- plugin-matrix --offline

# 构建与测试整个 workspace
cargo build --locked --workspace
cargo test --locked --workspace

# 代码格式与 Lint 检查
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
```

## 打包与发布

```bash
# 打包 macOS 桌面应用
scripts/bundle.sh macos

# 打包 Windows 桌面应用
scripts/bundle.sh windows

# 打包 Linux 桌面应用（生成 .tar.gz 及 install.sh / .desktop）
scripts/bundle.sh linux

# 打包 Web 独立静态资源包（等同于 cargo web-bundle）
scripts/bundle.sh web

# 校验发布脚本与打包逻辑
for script in scripts/*.sh; do bash -n "$script"; done
python3 -m py_compile scripts/*.py
python3 scripts/test-release-packaging.py
```

GitHub Release 工作流会自动构建并发布 macOS（`aarch64` / `x86_64`）、Windows（`x86_64` / `aarch64`）与 Linux（`x86_64` / `aarch64`）桌面安装包、Web 分发包（`GitHunk-<version>-web.tar.gz`）以及 `githunk-server` 独立二进制（`linux-x86_64`、`macos-aarch64`、`macos-x86_64`、`windows-x86_64`）。

## 数据与配置目录

- **macOS**：`~/Library/Application Support/dev.GitHunk.GitHunk`
- **Windows**：`%APPDATA%/GitHunk`
- **Linux**：`$XDG_CONFIG_HOME/githunk`（默认 `~/.config/githunk`）与 `$XDG_DATA_HOME/githunk`（默认 `~/.local/share/githunk`）；CLI 默认安装到 `~/.local/bin/githunk`，凭据存储使用 Freedesktop Secret Service（`secret-tool`）

## 贡献与开发规范

AI 编程助手与开发者在修改代码前，请先阅读 [`AGENTS.md`](./AGENTS.md) 中的依赖边界、WASM 兼容要求、安全模型与性能规范。
