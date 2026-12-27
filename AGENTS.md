# AGENTS.md

本文件为 GitHunk 仓库的 AI 编程助手指南，适用于根目录及其所有子目录。除非用户明确要求，遵循本文与仓库内规范，不要自行扩大任务范围。

## 项目概览

GitHunk 是一个使用 Rust、GPUI Kit 和 gix 开发的跨平台 Git 客户端与代码审阅工具，包含桌面端（macOS / Windows）、WebAssembly 前端（`apps/web`）以及远程无头 RPC/Web 服务端（`apps/server`，支持 Linux / macOS / Windows）。

- Rust edition：2024
- Rust toolchain：由 `rust-toolchain.toml` 锁定为 `1.100.0`
- UI：`gpui-kit 1.1.0`（`gpui-pre`、`component`、`assets`）
- Git 库：`gix =0.91.0` + `gix-imara-diff 0.3.4` + `GitCli`
- 终端内核：`alacritty_terminal 0.26.0`
- 当前版本：`0.0.1-beta.1`
- 许可证：`Apache-2.0`
- unsafe code：workspace 默认禁止（`unsafe_code = "forbid"`），仅 `apps/desktop` 与 `plugins/pet` 因局部平台 FFI 设为 `unsafe_code = "deny"`

## 开始工作前

1. 阅读本文件，并先用 `git status --short` 确认工作区状态；不要覆盖或清理用户已有改动。
2. 修改 GPUI Kit 代码前，阅读 `.agents/skills/gpui-kit/SKILL.md` 和 `.agents/skills/gpui-kit/references/coding-guides.md`。
3. 新增或修改界面、布局、配色、组件、交互状态、动效或界面文案前，完整阅读 `.agents/skills/gpui-kit-design-guides/references/design-guides.md`。
4. 上述 skill 与 guide 是规范性约束，不是可选参考。不得凭训练记忆或相似项目猜测 GPUI Kit API；先搜索当前依赖源码和仓库中的真实用法。
5. 新界面或视觉方向先给用户设计方案并等待确认，再实现代码。修复局部视觉问题时保持现有结构和控件位置，做最小范围修正。

## Workspace 与依赖边界

### 应用入口（`apps/`）

| 路径 | 包名 | 职责 |
| --- | --- | --- |
| `apps/desktop` | `githunk` | macOS / Windows 原生桌面壳层：主窗口生命周期、托盘/Dock、自启/热键、CLI/单实例 IPC、桌宠浮窗、`DesktopAppHost` 与本地/SSH 路由 |
| `apps/web` | `githunk-web` | `wasm32-unknown-unknown` 前端入口（`start_web` / `start_demo`）、`index.html` Cookie 令牌登录弹窗与演示仓库入口 |
| `apps/server` | `githunk-server` | 远程无头服务端：`daemon`（UDS 守护进程）、`proxy`（SSH stdio-to-UDS 桥接）、`web`（`axum` HTTP/WebSocket 服务） |

### 核心库（`crates/`）

| 路径 | 包名 | 职责 |
| --- | --- | --- |
| `crates/util` | `githunk-util` | 零 `githunk-*`/GPUI/`serde` 依赖的纯通用工具库：搜索（`CompiledSearchQuery`/`CompiledLineQuery`/VS Code 词边界模糊匹配）、URL 编解码与安全校验、Hex 工具、零分配自然排序、UTF-8 文本/行替换/词法路径/格式化、Markdown 围栏与转义（仅依赖 `regex`、零 feature flag，WASM 兼容） |
| `crates/core` | `githunk-core` | 与 `git_core`/UI 解耦的共享领域模型、Diff 引擎（`gix-imara-diff`）、提交图布局与纯算法（WASM 兼容） |
| `crates/diff` | `githunk-diff` | 仅依赖 `githunk-util`、零 feature flag 的通用 GPUI Kit 可变高虚拟化 Diff 组件（含 Toolbar、Overview、搜索、Viewport、Markdown Diff、Image Diff、三模式冲突编辑器）与无头文档/投影/选区引擎（WASM 兼容） |
| `crates/command_palette` | `githunk-command-palette` | 仅依赖 `gpui-kit`、`githunk-util`、`rust-i18n` 的通用命令与文件搜索面板组件（泛型 Action、`PaletteLazySource`、MRU、内嵌/弹窗双模式，WASM 兼容） |
| `crates/commit_graph` | `githunk-commit-graph` | 基于 `gpui-kit`、`githunk-core`、`githunk-util` 的可复用虚拟化提交历史图谱组件（独立于 `githunk-ui` / `githunk-plugin-api` / `githunk-backend`，含列拖拽、作者筛选、引用折叠栈、延迟悬停提示与搜索高亮，WASM 兼容） |
| `crates/comment_ui` | `githunk-comment-ui` | 跨插件共享的审阅/PR 评论卡片与讨论线程 UI 组件（WASM 兼容） |
| `crates/motion` | `githunk-motion` | 仅依赖 `gpui-kit` 的零 `githunk-*` 共享原生 GPUI 动效原语库（WASM 兼容） |
| `crates/backend` | `githunk-backend` | 纯后端契约层：`BackendRouter`、`AppServices`、`snapshot_builder`、异步/同步仓库与活动抽象及轻量 `Noop`/`Memory` 占位（零具体后端实现、零 `githunk-platform` 依赖，WASM 兼容） |
| `crates/local_backend` | `githunk-local-backend` | 本地仓库后端适配层：将 `githunk-git-core` 适配为 `githunk-backend`（`LocalRepoBackend`、`LocalAsyncGitService`、`LocalAsyncActivityBackend` 与 `LocalFileAsyncPersistenceStore`，非 WASM） |
| `crates/demo_backend` | `githunk-demo-backend` | 纯内存演示仓库后端（`DemoRepoBackend`、`DemoAsyncGitService`、`fixtures`），仅由 `apps/web` 与测试 `[dev-dependencies]` 引入（WASM 兼容） |
| `crates/platform` | `githunk-platform` | 宿主与存储抽象（`AppHost`、`HostCapabilities`、`NoopAppHost` 及本地/内存 store） |
| `crates/ui` | `githunk-ui` | 跨平台（含 WASM）共享 UI 组件、主题、状态、设置、快捷键与国际化（`locales`） |
| `crates/workbench` | `githunk-workbench` | 跨平台（含 WASM）共享完整工作台 `AppShell`、工作区/标签编排、命令面板、实时刷新与共享集成测试 |
| `crates/plugin_core` | `githunk-plugin-core` | 零外部依赖无头插件服务契约（`ServiceKey`、`ServiceRegistry`，支持 `provide_protected` 与跨插件归属保护） |
| `crates/plugin_api` | `githunk-plugin-api` | 唯一统一 UI 插件入口（`WorkbenchPlugin`、`PluginHost`、`PluginHandle`、命令/CLI/视图/设置/事件/图标/Diff 扩展注册表，零内置面板宿主契约） |
| `crates/shell_services` | `githunk-shell-services` | `workbench` 与内置面板模块之间的宿主运行时契约（`activity_report`、`host_backends`（`HostTerminalExecutor`、`HostActivityBackend`、`MailmapPreferenceProvider`）、`panel_navigator`，WASM 兼容） |
| `crates/remote_proto` | `githunk-remote-proto` | 二进制帧协议、`FrameDecoder` 增量解码、`zstd`/`deflate` 压缩、RPC v1 消息、共享类型转换与 `path_safety` 边界校验 |
| `plugins/remote/api` | `githunk-plugin-remote-api` | 无头远程会话与传输注册契约（仅依赖 `githunk-plugin-core`，零 `gpui-kit` 依赖） |
| `crates/remote_client` | `githunk-remote-client` | `RemoteClient` / `RemoteAsyncGitService` / `RemoteRepoBackend`，支持原生 UDS/SSH、多路复用桌面 WS 与 `wasm32` WebSocket RPC |
| `plugins/remote/ui` | `githunk-plugin-remote-ui` | 远程连接插件 UI（SSH / HTTPS / WSS 连接对话框与后端提供者） |
| `plugins/forge/api` | `githunk-plugin-forge-api` | 无头 Forge 契约、OAuth PKCE (`getrandom`)、受限 `curl` 传输与脱敏 HTTP 日志（零 `gpui-kit` 依赖） |
| `plugins/forge/github` | `githunk-plugin-forge-github` | GitHub REST/GraphQL Provider（无头，零 `gpui-kit` 依赖） |
| `plugins/forge/gitlab` | `githunk-plugin-forge-gitlab` | GitLab REST v4 Provider（无头，零 `gpui-kit` 依赖） |
| `plugins/forge/vfs` | `githunk-plugin-forge-vfs` | 免克隆远程 Forge 虚拟仓库后端（无头，零 `gpui-kit` 依赖） |
| `plugins/forge/ui` | `githunk-plugin-forge-ui` | Forge 插件 UI（PR/MR/Issues 侧栏、多账号、autolink 装饰与克隆对话框） |
| `crates/git_core` | `githunk-git-core` | 纯 Git 引擎（零 `githunk-backend` 依赖）：仓库发现、状态、进程内 `gix` 历史与 diff、暂存/提交、受限/常规 `GitCli`、事件驱动文件监听与进程级 `resource_limits` |
| `plugins/review/ledger` | `githunk-plugin-review-ledger` | 持久化审阅账本、异步存储抽象（基于 `githunk-executor`，零 `githunk-backend` 依赖）、本地分片存储与 Markdown 导出 |
| `plugins/review/remote` | `githunk-plugin-review-remote` | Review 远程 RPC 适配层（`RpcAsyncReviewStore` / `RemoteAsyncReviewStore` / `WebSocketAsyncReviewStore` 与服务端 `LocalServerReviewRpcHandler`，解耦 `githunk-remote-client` 与 `githunk-server` 对账本的直接依赖） |
| `plugins/review/api` | `githunk-plugin-review-api` | 无头 Review 插件契约层（`ReviewStoreServiceKey`、月报纯数据/导出模型与账本类型再导出，零 `gpui-kit` 依赖） |
| `plugins/review/ui` | `githunk-plugin-review-ui` | 内置 Code Review 插件（注入 `AsyncReviewStore`、注册命令与设置段） |
| `plugins/log_panel` | `githunk-plugin-log-panel` | 内置底部控制台与日志面板插件（Repo Log、App Log、Reflog 与终端标签宿主桥接，WASM 兼容） |
| `crates/file_tree` | `githunk-file-tree` | 仅依赖 `githunk-util`、零 feature flag 的纯 UI 文件树与列表组件（Tree↔List 切换、自然排序、搜索与语言图标，WASM 兼容） |
| `plugins/activity` | `githunk-plugin-activity` | 跨仓库提交扫描、二进制缓存、热力图、统计图表、月度报告、Activity 设置页与 Activity 视图 |
| `plugins/pet` | `githunk-plugin-pet` | 桌面宠物模型、状态机、骨骼/物理动画、成长系统、独立浮窗与状态栏视图 |
| `plugins/terminal` | `githunk-plugin-terminal` | 跨平台（含 WASM）内嵌终端视图与会话管理 |
| `plugins/terminal_pty` | `githunk-plugin-terminal-pty` | 无头桌面原生 OS PTY 引擎（基于 `alacritty_terminal`，零 `gpui-kit`/`githunk-plugin-terminal`/`githunk-backend` 依赖，非 WASM；GPUI 适配层归属 `plugins/terminal/src/pty_host.rs`） |
| `crates/executor` | `githunk-executor` | 后台任务池、取消令牌 (`CancellationToken`)、`LatestTaskSlot`、写操作互斥门控及无领域异步原语（`BoxFuture`、`AsyncDeliveryRunner`） |
| `crates/external_apps` | `githunk-external-apps` | 检测与调用外部编辑器、终端和系统文件管理器 |
| `crates/updater` | `githunk-updater` | 无头版本检查、下载校验与更新安装原语（零 `gpui-kit` 依赖，GPUI 窗口状态归属 `apps/desktop/src/updater_host.rs`） |
| `crates/logger` | `githunk-logger` | 共享应用日志 (`app_log`) 与仓库操作日志 (`oplog`) |
| `crates/xtask` | `githunk-xtask` | 零外部依赖任务编排工具，驱动 `cargo web` / `cargo web-build` / `cargo web-bundle` / `plugin-matrix` / `dep-audit` |

保持清晰的依赖边界：

- **GPUI 解耦边界**：`githunk-util`、`githunk-logger`、`githunk-executor`、`githunk-external-apps`、`githunk-updater`、`githunk-plugin-terminal-pty`、`githunk-core`、`githunk-backend`、`githunk-local-backend`、`githunk-demo-backend`、`githunk-platform`、`githunk-plugin-core`、`githunk-plugin-forge-api`、`githunk-plugin-forge-github`、`githunk-plugin-forge-gitlab`、`githunk-plugin-forge-vfs`、`githunk-plugin-remote-api`、`githunk-remote-proto`、`githunk-remote-client`、`githunk-plugin-review-api`、`githunk-plugin-review-ledger`、`githunk-plugin-review-remote`、`githunk-git-core`、`githunk-xtask`、`githunk-server` 保持与 GPUI 解耦，不要将 GPUI 类型放进这些 crate。
- **GPUI 封装边界**：应用及 UI crate（`githunk`、`githunk-web`、`githunk-diff`、`githunk-command-palette`、`githunk-commit-graph`、`githunk-comment-ui`、`githunk-motion`、`githunk-shell-services`、`githunk-ui`、`githunk-workbench`、`githunk-file-tree`、`githunk-plugin-terminal`、`githunk-plugin-pet`、`githunk-plugin-activity`、`githunk-plugin-log-panel`、`githunk-plugin-review-ui`、`githunk-plugin-remote-ui`、`githunk-plugin-forge-ui`）只通过 `gpui-kit` 使用 GPUI，不要新增直接的 `gpui` 依赖。
- **WASM32 兼容边界**：`githunk-util`、`githunk-core`、`githunk-diff`、`githunk-command-palette`、`githunk-commit-graph`、`githunk-comment-ui`、`githunk-motion`、`githunk-backend`、`githunk-demo-backend`、`githunk-platform`、`githunk-plugin-api`、`githunk-shell-services`、`githunk-remote-proto`、`githunk-remote-client`、`githunk-plugin-review-api`、`githunk-plugin-review-ledger`、`githunk-plugin-review-remote`、`githunk-plugin-log-panel`、`githunk-file-tree`、`githunk-plugin-activity`、`githunk-plugin-pet`、`githunk-plugin-terminal`、`githunk-ui`、`githunk-workbench` 与 `githunk-web` 必须保持 `wasm32-unknown-unknown` 编译通过。不要向这些 crate 引入 `gix`、原生 `tokio` 运行时、`notify`、`alacritty_terminal` 或直接的本地文件系统/子进程依赖。
- **架构依赖审计边界**：由 `cargo run --locked -p githunk-xtask -- dep-audit` 强制守护 19 条依赖边界规则（`apps/desktop` 零 `githunk-diff`/`alacritty_terminal` 直接依赖、`githunk-git-core`/`githunk-plugin-review-ledger` 零 `githunk-backend` 依赖、`githunk-backend` 零 `githunk-platform`/具体后端依赖、`githunk-plugin-api` 与非宿主插件隔离 `githunk-shell-services`、`githunk-demo-backend` 仅限 `githunk-web` 与测试、`githunk-web` 零原生 crate 传递依赖、禁止非法跨插件家族依赖含 `pet`/`activity`/`terminal`、`githunk-plugin-review-api`/`githunk-updater`/`githunk-plugin-terminal-pty` 无头零 `gpui-kit` 依赖、`githunk-ui` 零 `githunk-git-core` 依赖、`githunk-workbench` 零 `tree-sitter` 直接依赖及零内置插件依赖（含 `dev-dependencies`）、全仓零直接 `gpui` 依赖、全部 25 个无头 crate 零 `gpui-kit` 依赖、R18 独立 UI 组件纯度与 R19 `githunk-ui` 隔离）。
- **Workspace 依赖管理**：共享依赖和版本集中在根 `Cargo.toml` 的 `[workspace.dependencies]`；不要绕过 workspace 配置，也不要手动编辑 `Cargo.lock`。

## 常用命令

在仓库根目录执行：

```bash
# 启动桌面应用
cargo run --locked -p githunk

# 启动 Web 端（自动检查/安装匹配 Cargo.lock 的 wasm-bindgen-cli，编译 WASM 并启动服务端）
cargo web --root /path/to/repo

# 仅编译 WebAssembly 产物到 apps/web/pkg
cargo web-build

# 打包 Web 独立分发包（scripts/bundle-web.sh）
cargo web-bundle

# 单独运行服务端（daemon / proxy / web）
cargo run --locked -p githunk-server --features embedded-web -- web

# 检查 WASM32 编译兼容性
cargo check --locked --target wasm32-unknown-unknown -p githunk-web

# 构建整个 workspace
cargo build --locked --workspace

# 格式化
cargo fmt --all
cargo fmt --all -- --check

# 与 CI 一致的测试、架构边界审计和 lint
cargo run --locked -p githunk-xtask -- dep-audit
cargo run --locked -p githunk-xtask -- plugin-matrix --offline
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings

# 按 crate 快速迭代
cargo test --locked -p githunk-core
cargo test --locked -p githunk-backend
cargo test --locked -p githunk-remote-proto
cargo test --locked -p githunk-remote-client
cargo test --locked -p githunk-server
cargo test --locked -p githunk-workbench
cargo test --locked -p githunk-git-core
cargo test --locked -p githunk-plugin-review-ledger -p githunk-plugin-review-api -p githunk-plugin-review-ui
cargo test --locked -p githunk-file-tree
cargo test --locked -p githunk-plugin-activity
cargo test --locked -p githunk-plugin-pet
cargo test --locked -p githunk-plugin-terminal
cargo test --locked -p githunk
```

修改发布脚本后，运行 CI 中的打包校验：

```bash
for script in scripts/*.sh; do bash -n "$script"; done
python3 -m py_compile scripts/*.py
python3 scripts/test-release-packaging.py
```

本地生成应用与分发包：

```bash
scripts/bundle.sh macos
scripts/bundle.sh windows
scripts/bundle.sh web
```

跨平台工具链、NSIS 或 `wasm-bindgen-cli` 不可用时，打包脚本可能跳过或报错。必须检查输出产物，不能仅凭退出码声称打包成功。`wasm-bindgen-cli` 版本必须与 `Cargo.lock` 中的 `wasm-bindgen` 版本严格一致。

## 核心架构约束

### 仓库、Worktree 与工作区

- `RepoContext` 同时保存 `work_dir`、`git_dir`、`common_dir` 和父仓库栈；仓库入口需要支持嵌套目录、符号链接、linked worktree 和子模块。
- 应用以 `common_dir` 标识一个仓库标签页。切换 `git worktree` 应在同一标签页内更新活动上下文，不要创建重复仓库标签页。
- `Working Tree` 是暂存/未暂存变更的审阅来源；`Worktree` 专指 `git worktree`，两者不得混用。
- 文件选择、diff、提交草稿、已审阅状态和历史结果必须按 worktree 或异步代次（`generation`）隔离，避免旧请求覆盖新状态。
- Hub 页为固定入口，承载 Workspaces 与嵌入式 Activity；仓库标签支持工作区折叠分组。

### 异步与 Git 操作

- 文件监听、仓库读取、历史和 diff 加载使用后台执行器（`githunk-executor` / GPUI background executor），不在渲染路径执行阻塞 I/O。
- 异步结果写回前必须检查标签页、worktree 和 `generation` 是否仍然有效。
- 复用 `GitCli` 执行外部 Git 命令。它负责清理可能污染仓库上下文的环境变量、检查退出码并保留 stderr；不要在应用层直接用 shell 拼接命令或绕过它。
- 服务端与不受信任仓库上下文默认使用 `GitCli::restricted()`，禁用 `core.fsmonitor`、`core.hooksPath`、`diff.external`、`uploadpack.packObjectsHook`、`filter.*`、`protocol.ext.allow=never` 及 repo-local `.git/config` 中的 `core.sshCommand`、`credential.helper`、`remote.*.uploadpack|receivepack`、`submodule.*.update`（同时保留合法宿主全局 `~/.gitconfig` 的 SSH/凭证配置）；服务端 `CloneRepository` 禁止非空 `options.custom_flags`。仅在用户显式启用 `--trust-repo-hooks` 时才放开仓库 hooks。
- 提交历史优先走进程内 `gix` `rev_walk`，减少子进程启动开销。
- 优先复用 `git_core`、`core`、`backend` 和 `review_ledger` 的现有能力，新增跨 crate 能力时保持错误类型和公共 API 边界清晰。

### 远程连接、Web 与安全约束

- **SSH / UDS 零端口架构**：`githunk-server daemon` 监听受限本地 UDS（目录 `0700`、socket `0600`，连接时校验 `peer_cred().uid()`）；`githunk-server proxy` 仅通过 SSH stdin/stdout 桥接 UDS，不暴露 TCP 端口。客户端 `SshProxyConfig` 强制 `StrictHostKeyChecking=yes` 与 `BatchMode=yes`。
- **Web 模式（VS Code 对齐）**：`githunk-server web` 默认仅监听 `127.0.0.1:4173`，并由操作系统 CSPRNG 自动生成 256-bit 连接令牌。绑定非 loopback 地址时，禁止使用 `--without-connection-token`（启动即拒绝）；生产环境应使用 `--auth-token-file` 避免命令行参数暴露给进程列表。
- **Web 鉴权与防滥用**：`POST /api/auth` 校验令牌并具备滑动窗口限流（60 秒内 10 次失败返回 `429`），成功后签发 `HttpOnly; SameSite=Strict` 会话 Cookie（HTTPS 下附加 `Secure`）；`POST /api/logout` 清除会话。
- **WebSocket、响应头与帧限制**：`/ws` 握手强制校验 `Origin` 与 `Host` 防止 CSWSH（非法 Origin 返回 `403`）；静态资源与 API 响应默认携带 `COOP: same-origin`、`COEP: require-corp` 与 `Cache-Control: no-store`。每条连接维护独立 `SessionAuth`（常量时间比对），未认证阶段强制 `MAX_UNAUTH_FRAME_SIZE = 64 KiB`；通信采用增量零拷贝 `FrameDecoder`（`MAX_FRAME_SIZE = 64 MiB`，`MAX_IN_FLIGHT = 128`）与单写者 `mpsc` 批量发送，原生端支持 `zstd`、Web 端支持 `deflate`。
- **路径边界校验**：远端与 Web 端所有仓库及文件相对路径必须通过 `githunk-remote-proto::path_safety`（`validate_repo_relative_path`、`validate_root_path`、`canonicalize_within_root`）验证，防止路径穿越和越权访问。
- **Web 演示仓库**：`DemoRepoBackend`（`crates/demo_backend`）为纯内存实现，不读写服务端文件系统或发起远端 RPC。Web 端支持在登录弹窗或工作台内无需 URL 参数直接创建并重置演示仓库，完整支持 Stage / Unstage / Commit 交互。

### 性能与空闲资源约束

- **空闲零空转**：不得引入高频主线程轮询定时器。文件监听必须使用事件驱动通道；窗口失焦或视图隐藏时，宠物环境动画与观察者通知必须暂停或抑制。
- **视图可见性门控**：任何 `cx.observe(...)` 订阅后台控制器或高频状态源的子视图（如 `PetOverlayView`、`PetFloatingWindowView`、`PetStatusBarView`、`PetGrowthCardView`、`ActivityView`），在不可见时必须跳过 `cx.notify()` 或仅标脏待可见时合并刷新。
- **缓存必须有界且可回收**：
  - 非活跃仓库标签默认 `WARM_INACTIVE_REPO_BUDGET = 0`，切换标签时立即 park（有未提交草稿或进行中任务时受保护），并调用 `evict_tab_ui_caches` 与 `evict_cached_repo` 释放快照、历史、UI 缓存与 `gix` 句柄。
  - 隐藏的 `ActivityView` 不得在后台触发全量扫描（使用 `mark_repo_dirty` 延迟刷新），并在超过 `ACTIVITY_VIEW_IDLE_TTL` 后自动释放。
  - 宠物活动摘要缓存仅保留轻量 digest，不在常驻内存中保留完整提交数组。
  - 终端高频 PTY 输出按 16ms 帧率合并通知，并限制默认回滚行数（`DEFAULT_SCROLLBACK_LINES = 3_000`）。
- **渲染热路径避免重复分配**：`AppShell::render` 及其同步辅助（如 `sync_pet_runtime`）在状态未变化时应通过轻量标量/指针键零分配短路，复杂区域保持独立缓存子视图隔离。

## 界面与产品约束

GitHunk 的信息架构遵循 GitKraken 的功能模型，而不是仅模仿外观：

- 左侧 Sidebar：Tags、Stashes、Remote、Local、Worktrees、Submodules，各组独立折叠。
- 中央区域：默认显示提交历史图谱；选择文件后切换到 Diff、只读文件预览或内联冲突编辑器。
- 右侧 Inspector：变更文件树和提交面板；提交详情与双提交比较使用对应详情视图。
- 三列通过原生 resizable panel 分隔，保持连续的窗口工作区，不要引入空白断层或重新增加 Changes/History 模式切换。
- 提交搜索是在完整图谱中实时匹配、导航并揭示选中提交，不过滤或重排图谱。
- 双提交比较必须明确 A→B 方向，支持交换，并展示双方元数据、变更文件树和统一 diff。

实现界面时：

- 优先使用 GPUI Kit 原生 `Sidebar`、`TabBar`、`Tree`、`Diff`、`Resizable` 等组件。
- 使用语义主题 token 和 rem 尺寸体系，不写死十六进制颜色或 `rgb(...)`。
- 重复列表元素使用领域数据生成的稳定 `ElementId`，不要使用列表下标。
- 覆盖 hover、focus、selected、disabled、loading 和危险操作状态。
- 新增用户可见文本使用 `t!`，并同步维护 `crates/ui/locales/en.yml` 与 `crates/ui/locales/zh-CN.yml`（或对应子 crate 的 `locales/`），确保 key 完全一致。
- 文案只提供决策所需信息，不复述明显状态，也不在多个面板重复同一读值。
- 不要为了修复局部对齐问题移动控件或重构整个面板；平台特定问题优先做平台特定修正。

## 编码与测试约定

- 使用 Rust 2024 语法和 rustfmt 默认格式；Clippy 警告必须清零。
- **单文件行数上限（≤ 1,000 行）**：所有 `.rs` 源文件控制在 1,000 行以内。新增文件不得超过 1,000 行；修改已超标的存量文件时优先按功能职责拆分为子模块，不得继续膨胀。
- 遵守仓库规范：不写注释来解释显而易见的代码，只在约束或原因不易理解时添加简短说明。
- 不添加任务不需要的抽象、兼容层、配置项或错误处理。
- 公共数据结构、错误和 API 应保持窄而明确；避免暴露内部实现细节。
- 新增行为或修复 bug 时必须同时添加回归单元测试。纯模型、协议和 Git 逻辑使用普通 `#[test]`；GPUI 上下文或交互测试使用 `#[gpui_kit::test]` 并遵循本地 gpui-kit testing guide。
- Git 测试使用系统临时目录中的独立仓库，并在结束时清理；不要操作用户的真实仓库。
- 修改设置或最近仓库逻辑时，保留平台路径约定：macOS 使用 `~/Library/Application Support/dev.GitHunk.GitHunk`，Windows 使用 `%APPDATA%/GitHunk`；桌面端暂不支持 Linux（`githunk-server` 支持 Linux）。

## 完成前检查

根据改动范围执行并报告实际结果：

- [ ] Rust 改动：`cargo fmt --all -- --check`
- [ ] Rust 改动：`cargo test --locked --workspace`
- [ ] Rust 改动：`cargo clippy --locked --workspace --all-targets -- -D warnings`
- [ ] WASM / Web / 共享 crate 改动：`cargo check --locked --target wasm32-unknown-unknown -p githunk-web`
- [ ] UI 改动：启动应用，在真实界面验证主路径、边界状态和回归；按设计指南完成审查
- [ ] 国际化改动：确认英文与简体中文 key 一致
- [ ] 打包脚本改动：运行 shell 语法、Python 编译和发布打包测试
- [ ] Windows 专属行为：明确说明仅完成交叉编译/CI 验证，还是经过真实 Windows 运行验证
- [ ] 检查最终 diff，确认没有无关文件、临时产物或用户改动被覆盖

## Git 操作

- 不要自动提交、推送、创建 PR 或改写历史；用户明确要求后再执行。
- 保持 `main` 分支线性提交历史，按功能/步骤做原子提交；不要引入无必要的 merge commit。
- 不要在未经确认的情况下 force push。
- 修改文件前检查工作区；遇到冲突或陌生改动先调查，不要用 reset、clean 或 checkout 丢弃。
- 发布 tag 使用 `v` 前缀并与 workspace 版本一致；工具链始终读取 `rust-toolchain.toml`，不要浮动版本。
