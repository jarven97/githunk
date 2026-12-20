# GitHunk

GitHunk 是一款使用 **Rust**、**GPUI Kit** 和 **gix** 打造的跨平台 Git 客户端与代码审阅工具，提供 **macOS / Windows 桌面端**、**WebAssembly 浏览器端** 与 **远程无头服务端（`githunk-server`）**，主打原生高性能、完整工作区管理、安全的远程协作以及流畅的代码审阅体验。

## 核心特性

- **多仓库标签与 Workspaces**：支持固定 Hub 页、Chrome 风格工作区标签组、多仓库切换，以及非活跃仓库即时回收（`WARM_INACTIVE_REPO_BUDGET = 0`）与透明按需唤醒，兼顾多项目切换与极低常驻内存。
- **Git 图谱与分支管理**：左侧 Sidebar 独立管理 Local、Remote、Tags、Stashes、Worktrees 与 Submodules；中央区域默认展示由进程内 `gix` 驱动的高性能提交图谱，支持实时搜索导航、Branch Solo/Filter、双提交 A→B 对比与单文件历史/Blame。
- **代码审阅与内联冲突解决**：支持桌面端 Tree-sitter / Web 端纯 Rust `syntect` 语法高亮 Diff、Hunk/行级暂存与丢弃、只读文件预览、内联冲突编辑器（含撤销/保存快捷键），以及持久化审阅账本（`review_ledger`，支持代码摘录、评论编辑/解决与 Markdown 导出）。
- **WebAssembly 浏览器端与演示仓库**：基于 GPUI Kit 编译为 `wasm32`，直接复用共享 `AppShell`（`crates/workbench` + `crates/ui`），在浏览器内提供完整工作台、提交图谱、Diff 审阅、Reflog、操作日志（RepoLog）与远程终端能力；内置纯内存演示仓库（Demo Repository），进入页面无需配置本地仓库或附加参数，即可一键创建、重置并体验完整 Git 审阅流程。
- **v2.0 实用微内核插件架构与 GitHub / GitLab Forge 集成**：抽出零具体业务实现依赖的契约层 `crates/plugin_api`（`PluginHost`、`CommandBus`、`EventBus`、强类型 `CommandMarker` / `SettingKey` / `ServiceKey` 与 `FileIconRegistry`），配合 `CompositeBackendRouter` + `OriginBackendProvider` 与 `DispatchCommand` 全局快捷键系统，实现插件完全不依赖 `githunk-workbench` / `githunk-ui`；支持可插拔文件树图标主题（内置 `BuiltinIconPackPlugin` + VS Code 兼容 JSON/SVG 主题）、内置模块插件化（`PetPlugin`、`ActivityPlugin`、`TerminalPlugin`、`LogPanelPlugin`）以及按插件家族组织的顶层业务插件 `plugins/forge/*`（GitHub/GitLab OAuth/PAT、PR/MR 与 Issues、审阅账本推送、`#123`/`!45` 自动链接、`ForgeContextKey` 自注册跨插件服务）与 `plugins/remote/*`（`RemoteTransportProvider` / `RemoteRegistry` / `RemoteSessionKey` 与 Remote-SSH）。
- **远程服务与 VS Code 级安全模型**：
  - **SSH 零端口模式**：通过 `githunk-server proxy` 经 SSH stdin/stdout 桥接本机受限 UDS（`0700` 目录、`0600` socket、`peer_cred().uid()` 校验），客户端强制 `StrictHostKeyChecking=yes` 与 `BatchMode=yes`，不在远端开放 TCP 监听端口。
  - **Web 服务安全加固**：`githunk-server web` 默认仅绑定 `127.0.0.1:4173` 并自动生成 256-bit 随机连接令牌；支持 `--auth-token-file`、`HttpOnly; SameSite=Strict` Cookie 弹窗鉴权、登录限流（60s / 10 次失败返回 `429`）、CSWSH `Origin` 校验、路径边界检查与 `GitCli` 受限模式（默认禁用仓库 `fsmonitor`、hooks 与 `sshCommand`）。
- **Activity 活动与月度报告**：内置跨仓库活动分析，提供提交热力图、趋势图表、月度报告、按作者/仓库筛选与二进制磁盘缓存；隐藏时自动延迟扫描并在空闲后回收内存。
- **内嵌终端与命令面板**：基于 `alacritty_terminal` 的多标签 PTY 终端（支持 16ms 高吞吐输出合并、运行中关闭确认与折叠最小化），以及类 VS Code 的全局命令面板（MRU 排序、仓库/分支/操作快速直达）。
- **桌面伴侣（Desktop Pet）**：支持独立透明浮窗（FreeRoam）与状态栏停靠（Docked）两种栖息模式，响应 Git 事件、专注计时（Focus Session）、成长等级与成就图鉴；窗口失焦或隐藏时自动暂停环境刷新以保证零空转开销。
- **国际化与主题**：内置英文（`en`）与简体中文（`zh-CN`），支持多套深/浅色主题与自动更新。

## 技术栈与环境要求

- **Rust**：`1.100.0`（由 `rust-toolchain.toml` 锁定，Edition `2024`）
- **UI 框架**：`gpui-kit 1.0.0`（原生桌面 + `wasm32` Web 渲染）
- **Git 引擎**：`gix =0.91.0` + `gix-imara-diff 0.3.4` + `GitCli` 封装
- **远程与 Web 服务**：`axum 0.8` + `hyper 1` + `tokio-tungstenite` + 二进制增量帧协议（`zstd` / `deflate`）
- **终端内核**：`alacritty_terminal 0.26.0`
- **许可证**：`Apache-2.0`（workspace 全局禁止 `unsafe` 代码）

## 架构概览

![GitHunk 分层架构图](./docs/architecture.svg)

三条核心运行链路：

1. **桌面本地模式**：`apps/desktop` 作为组合根组装 `DesktopAppHost`、`CompositeBackendRouter`（注册 `StaticOriginBackendProvider` + `crates/git_core`）并向共享 `AppShell` 通过 `.with_plugin(...)` 注入 `PetPlugin`、`ActivityPlugin`、`TerminalPlugin`、`LogPanelPlugin`、`SshRemotePlugin` 与 `ForgePlugin`（`apps/web` 按平台能力注入跨平台插件，无需核心 `#[cfg]` 耦合），驱动原生 `terminal`、托盘/Dock 与独立桌宠浮窗。
2. **桌面远程模式（SSH / UDS）**：`plugins/remote/ui` 的 `RemotePlugin`（`SshRemotePlugin`）自动向 `CompositeBackendRouter` 注册 `RemoteRegistry`（含 `SshOriginBackendProvider`）并自注册 `RemoteSessionKey`，经 `plugins/remote/client`（强制 `StrictHostKeyChecking=yes`、`BatchMode=yes`）通过 SSH 启动远端 `githunk-server proxy`，以 stdin/stdout 桥接本机受限 UDS（`0700`/`0600` + `peer_cred().uid()`）与常驻 `daemon` 通信，远端不开放 TCP 端口，帧传输使用 `FrameDecoder` + `zstd`。
3. **浏览器 Web 模式与演示仓库**：`githunk-server web`（`axum 0.8` + `tokio-tungstenite`）提供静态 WASM 资源、`/api/auth`（256-bit 令牌 + 限流 + `HttpOnly; SameSite=Strict` Cookie）及 `/ws`（CSWSH `Origin` 校验 + `SessionAuth` + `deflate` + `path_safety` + `GitCli::restricted()`）；浏览器内的 `apps/web` 直接运行共享 `AppShell`（`syntect` 语法高亮），可登录连接真实仓库，或切换至纯内存 `DemoRepoBackend` 本地运行演示仓库。

## Workspace 结构

### 应用入口（`apps/`）

| 路径 | 包名 | 职责 |
| --- | --- | --- |
| `apps/desktop` | `githunk` | macOS / Windows 原生桌面壳层：主窗口生命周期、托盘/Dock、自启/热键、CLI 单实例 IPC、桌宠浮窗、`DesktopAppHost` 与插件装配 |
| `apps/web` | `githunk-web` | WebAssembly 前端壳层、Cookie 令牌登录弹窗、WebSocket RPC 接入与交互式内存演示仓库 |
| `apps/server` | `githunk-server` | 远程无头服务端，提供 `daemon`（UDS）、`proxy`（SSH 桥接）与 `web`（HTTP/WS）子命令 |

### 核心库（`crates/`）

| 路径 | 包名 | 职责 |
| --- | --- | --- |
| `crates/git_types` | `githunk-git-types` | 与 `git_core` 解耦的纯 Git 领域类型（WASM 兼容） |
| `crates/backend` | `githunk-backend` | `BackendRouter`、`CompositeBackendRouter`、`OriginBackendProvider`、`AppServices`、异步抽象与纯内存 `DemoRepoBackend` |
| `crates/platform` | `githunk-platform` | 跨平台宿主抽象（`AppHost`、`HostCapabilities`、`NoopAppHost`、系统 Keychain）与本地/内存存储 |
| `crates/plugin_api` | `githunk-plugin-api` | 零具体业务实现依赖的微内核插件契约层（`WorkbenchPlugin`、`PluginHost`、`CommandBus`、`EventBus`、`FileIconRegistry`、强类型 `CommandMarker` / `SettingKey` / `ServiceKey`） |
| `crates/ui` | `githunk-ui` | 跨平台（含 WASM）共享 UI 组件、`DispatchCommand` Action、插件快捷键注册、主题、状态、设置与国际化（`locales`） |
| `crates/workbench` | `githunk-workbench` | 跨平台（含 WASM）共享工作台微内核 `AppShell`、`LogPanelPlugin`、事件广播、视图槽位与实时刷新 |
| `crates/git_core` | `githunk-git-core` | 仓库发现、快照/状态、进程内 `gix` 历史与 Diff、暂存/提交、受限 `GitCli`、文件监听与进程级 `RLIMIT_NOFILE` 提升 |

### 插件（`plugins/`）

| 路径 | 包名 | 职责 |
| --- | --- | --- |
| `plugins/remote/proto` | `githunk-plugin-remote-proto` | 纯 RPC 二进制帧协议、`FrameDecoder`、压缩、消息转换与路径安全校验（供 `apps/server` 与客户端共用，零 GUI 依赖） |
| `plugins/remote/api` | `githunk-plugin-remote-api` | 传输无关远程契约层（`RemoteTransportProvider`、`RemoteRegistry`、`RemoteSessionProvider`、`RemoteSessionKey`） |
| `plugins/remote/client` | `githunk-plugin-remote-client` | 远程客户端实现，支持原生 UDS/SSH 与 `wasm32` WebSocket RPC（含 RepoLog 记录） |
| `plugins/remote/ui` | `githunk-plugin-remote-ui` | 可插拔 Remote 工作台插件（`RemotePlugin` / `SshRemotePlugin` + `SshOriginBackendProvider`，自注册 `RemoteSessionKey`） |
| `plugins/forge/api` | `githunk-plugin-forge-api` | 托管平台无关抽象（`ForgeProvider`、`ForgeRegistry`、`ForgeContextProvider`、`ForgeContextKey`、OAuth Device Flow / PKCE、Autolink 解析与 Git Data API） |
| `plugins/forge/github` | `githunk-plugin-forge-github` | GitHub / GitHub Enterprise 适配器（REST + GraphQL、OAuth Device Flow、Git Data 原子提交） |
| `plugins/forge/gitlab` | `githunk-plugin-forge-gitlab` | GitLab / 自托管 GitLab 适配器（REST v4、OAuth PKCE、Repository Commits 原子提交） |
| `plugins/forge/vfs` | `githunk-plugin-forge-vfs` | 零 Clone 虚拟工作区（内存 Overlay、SHA 缓存、草稿持久化与冲突保留） |
| `plugins/forge/ui` | `githunk-plugin-forge-ui` | 可插拔 Forge 工作台插件（`ForgePlugin`：OAuth 认证、PR/MR 与 Issues 弹窗、审阅账本推送、自动链接装饰与自注册 `ForgeContextKey`） |
| `crates/review_model` | `githunk-review-model` | 与 UI 解耦的 Diff 行模型、提交图谱布局与审阅会话模型 |
| `crates/review_ledger` | `githunk-review-ledger` | 持久化审阅账本、已阅文件追踪、评论存储与 Markdown 导出 |
| `crates/file_tree` | `githunk-file-tree` | 变更文件树与仓库文件树构建、排序与语言图标映射 |
| `crates/activity` | `githunk-activity` | 跨仓库提交扫描、磁盘缓存、热力图、统计图表与月度报告视图 |
| `crates/pet` | `githunk-pet` | 桌面宠物状态机、物理/骨骼动画、成长系统、浮窗与状态栏视图 |
| `crates/terminal` | `githunk-terminal` | 基于 `alacritty_terminal` 的内嵌 PTY 终端会话与视图 |
| `crates/executor` | `githunk-executor` | 后台任务池、取消令牌、最新任务槽与仓库写操作互斥门控 |
| `crates/external_apps` | `githunk-external-apps` | 检测并调用外部编辑器/终端打开仓库或文件 |
| `crates/updater` | `githunk-updater` | 自动更新检查、下载校验与安装编排 |
| `crates/logger` | `githunk-logger` | 应用日志（`app_log`）与仓库操作日志（`oplog`） |
| `crates/xtask` | `githunk-xtask` | 驱动 `cargo web` / `cargo web-build` / `cargo web-bundle` 的零依赖任务工具 |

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

### 构建、测试与校验

```bash
# 仅构建 WebAssembly 产物到 apps/web/pkg
cargo web-build

# 检查 WASM32 编译兼容性
cargo check --locked --target wasm32-unknown-unknown -p githunk-web

# 构建整个 workspace
cargo build --locked --workspace

# 运行全部测试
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

# 打包 Web 独立静态资源包（等同于 cargo web-bundle）
scripts/bundle.sh web

# 校验发布脚本与打包逻辑
for script in scripts/*.sh; do bash -n "$script"; done
python3 -m py_compile scripts/*.py
python3 scripts/test-release-packaging.py
```

GitHub Release 工作流会自动构建并发布 macOS（`aarch64` / `x86_64`）与 Windows（`x86_64` / `aarch64`）桌面安装包、Web 分发包（`GitHunk-<version>-web.tar.gz`）以及 `githunk-server` 独立二进制（`linux-x86_64`、`macos-aarch64`、`macos-x86_64`、`windows-x86_64`）。

## 数据与配置目录

- **macOS**：`~/Library/Application Support/dev.GitHunk.GitHunk`
- **Windows**：`%APPDATA%/GitHunk`

## 贡献与开发规范

AI 编程助手与开发者在修改代码前，请先阅读 [`AGENTS.md`](./AGENTS.md) 中的依赖边界、WASM 兼容要求、安全模型与性能规范。
