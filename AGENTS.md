# AGENTS.md

本文件为 GitHunk 仓库的 AI 编程助手指南，适用于根目录及其所有子目录。除非用户明确要求，遵循本文与仓库内规范，不要自行扩大任务范围。

## 项目概览

GitHunk 是一个使用 Rust、GPUI Kit 和 gix 开发的跨平台桌面 Git 客户端，当前面向 macOS 和 Windows。

- Rust edition：2024
- Rust toolchain：由 `rust-toolchain.toml` 锁定为 `1.100.0`
- UI：`gpui-kit =0.13.0`（启用 `tree-sitter-languages`）
- Git 库：`gix =0.91.0`
- 当前版本：`0.0.1-beta.1`
- 许可证：`Apache-2.0`
- unsafe code：workspace 禁止（`unsafe_code = "forbid"`）

## 开始工作前

1. 阅读本文件，并先用 `git status --short` 确认工作区状态；不要覆盖或清理用户已有改动。
2. 修改 GPUI Kit 代码前，阅读 `.agents/skills/gpui-kit/SKILL.md` 和 `.agents/skills/gpui-kit/references/coding-guides.md`。
3. 新增或修改界面、布局、配色、组件、交互状态、动效或界面文案前，完整阅读 `.agents/skills/gpui-kit-design-guides/references/design-guides.md`。
4. 上述 skill 与 guide 是规范性约束，不是可选参考。不得凭训练记忆或相似项目猜测 GPUI Kit API；先搜索当前依赖源码和仓库中的真实用法。
5. 新界面或视觉方向先给用户设计方案并等待确认，再实现代码。修复局部视觉问题时保持现有结构和控件位置，做最小范围修正。

## Workspace 与依赖边界

| Crate | 包名 | 职责 |
| --- | --- | --- |
| `crates/logger` | `githunk-logger` | 共享应用日志 (`app_log`) 与仓库操作日志 (`oplog`) |
| `crates/executor` | `githunk-executor` | 后台任务池、取消令牌 (`CancellationToken`)、`LatestTaskSlot` 与写操作互斥门控 |
| `crates/external_apps` | `githunk-external-apps` | 检测与调用外部编辑器、终端和系统文件管理器 |
| `crates/review_model` | `githunk-review-model` | 与 UI 解耦的 diff 行模型、diff 引擎、提交图布局和审阅会话 |
| `crates/review_ledger` | `githunk-review-ledger` | 持久化审阅账本、已阅文件状态、评论存储与 Markdown 导出 |
| `crates/file_tree` | `githunk-file-tree` | 变更文件树与仓库文件树构建、排序与语言图标映射 |
| `crates/git_core` | `githunk-git-core` | 仓库发现、状态、进程内 `gix` 历史与 diff、暂存/提交、Git CLI 和事件驱动文件监听 |
| `crates/terminal` | `githunk-terminal` | 内嵌 PTY 终端视图与会话管理（基于 `alacritty_terminal`） |
| `crates/updater` | `githunk-updater` | 版本检查、下载校验与更新安装编排 |
| `crates/pet` | `githunk-pet` | 桌面宠物模型、状态机、骨骼/物理动画、成长系统、独立浮窗与状态栏视图 |
| `crates/activity` | `githunk-activity` | 跨仓库提交扫描、二进制缓存、热力图、统计图表、月度报告与 Activity 视图 |
| `crates/app` | `githunk` | GPUI Kit 桌面应用、状态编排、工作区/标签组、命令面板、界面、设置、国际化和系统集成 |

保持清晰的依赖边界：

- `githunk-logger`、`githunk-executor`、`githunk-external-apps`、`githunk-review-model`、`githunk-review-ledger`、`githunk-git-core`、`githunk-updater` 保持与 GPUI 解耦，不要将 GPUI 类型放进这些 crate。
- 应用及 UI crate（`githunk`、`githunk-file-tree`、`githunk-terminal`、`githunk-pet`、`githunk-activity`）只通过 `gpui-kit` 使用 GPUI，不要新增直接的 `gpui` 依赖。
- 共享依赖和版本集中在根 `Cargo.toml` 的 `[workspace.dependencies]`；不要绕过 workspace 配置，也不要手动编辑 `Cargo.lock`。

## 常用命令

在仓库根目录执行：

```bash
# 启动桌面应用
cargo run --locked -p githunk

# 构建整个 workspace
cargo build --locked --workspace

# 格式化
cargo fmt --all
cargo fmt --all -- --check

# 与 CI 一致的测试和 lint
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings

# 按 crate 快速迭代
cargo test --locked -p githunk-logger
cargo test --locked -p githunk-executor
cargo test --locked -p githunk-external-apps
cargo test --locked -p githunk-review-model
cargo test --locked -p githunk-review-ledger
cargo test --locked -p githunk-file-tree
cargo test --locked -p githunk-git-core
cargo test --locked -p githunk-terminal
cargo test --locked -p githunk-updater
cargo test --locked -p githunk-pet
cargo test --locked -p githunk-activity
cargo test --locked -p githunk
```

修改发布脚本后，运行 CI 中的打包校验：

```bash
for script in scripts/*.sh; do bash -n "$script"; done
python3 -m py_compile scripts/*.py
python3 scripts/test-release-packaging.py
```

本地生成应用包：

```bash
scripts/bundle.sh macos
scripts/bundle.sh windows
```

跨平台工具链或 NSIS 不可用时，打包脚本可能以退出码 0 跳过。必须检查输出产物，不能仅凭退出码声称打包成功。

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
- 提交历史优先走进程内 `gix` `rev_walk`，减少子进程启动开销。
- 优先复用 `git_core`、`review_model` 和 `review_ledger` 的现有能力，新增跨 crate 能力时保持错误类型和公共 API 边界清晰。

### 性能与空闲资源约束

- **空闲零空转**：不得引入高频主线程轮询定时器。文件监听必须使用事件驱动通道；窗口失焦或视图隐藏时，宠物环境动画与观察者通知必须暂停或抑制。
- **视图可见性门控**：任何 `cx.observe(...)` 订阅后台控制器或高频状态源的子视图（如 `PetOverlayView`、`PetFloatingWindowView`、`PetStatusBarView`、`PetGrowthCardView`、`ActivityView`），在不可见时必须跳过 `cx.notify()` 或仅标脏待可见时合并刷新。
- **缓存必须有界且可回收**：
  - 非活跃仓库标签默认 `WARM_INACTIVE_REPO_BUDGET = 0`，切换标签时立即 park（有未提交草稿或进行中任务时受保护），并调用 `evict_tab_ui_caches` 与 `evict_cached_repo` 释放快照、历史、UI 缓存与 `gix` 句柄。
  - 隐藏的 `ActivityView` 不得在后台触发全量扫描（使用 `mark_repo_dirty` 延迟刷新），并在超过 `ACTIVITY_VIEW_IDLE_TTL` 后自动释放。
  - 宠物活动摘要缓存仅保留轻量 digest，不在常驻内存中保留完整提交数组。
  - 终端高频 PTY 输出按 16ms 帧率合并通知，并限制默认回滚行数（`DEFAULT_SCROLLBACK_LINES = 3_000`）。
- **渲染热路径避免重复分配**：`GitHunk::render` 及其同步辅助（如 `sync_pet_runtime`）在状态未变化时应通过轻量标量/指针键零分配短路，复杂区域保持独立缓存子视图隔离。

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
- 新增用户可见文本使用 `t!`，并同步维护 `crates/app/locales/en.yml` 与 `crates/app/locales/zh-CN.yml`，确保 key 完全一致。
- 文案只提供决策所需信息，不复述明显状态，也不在多个面板重复同一读值。
- 不要为了修复局部对齐问题移动控件或重构整个面板；平台特定问题优先做平台特定修正。

## 编码与测试约定

- 使用 Rust 2024 语法和 rustfmt 默认格式；Clippy 警告必须清零。
- 遵守仓库规范：不写注释来解释显而易见的代码，只在约束或原因不易理解时添加简短说明。
- 不添加任务不需要的抽象、兼容层、配置项或错误处理。
- 公共数据结构、错误和 API 应保持窄而明确；避免暴露内部实现细节。
- 新增行为或修复 bug 时必须同时添加回归单元测试。纯模型和 Git 逻辑使用普通 `#[test]`；GPUI 上下文或交互测试使用 `#[gpui_kit::test]` 并遵循本地 gpui-kit testing guide。
- Git 测试使用系统临时目录中的独立仓库，并在结束时清理；不要操作用户的真实仓库。
- 修改设置或最近仓库逻辑时，保留平台路径约定：macOS 使用 `~/Library/Application Support/dev.GitHunk.GitHunk`，Windows 使用 `%APPDATA%/GitHunk`；Linux 暂不支持。

## 完成前检查

根据改动范围执行并报告实际结果：

- [ ] Rust 改动：`cargo fmt --all -- --check`
- [ ] Rust 改动：`cargo test --locked --workspace`
- [ ] Rust 改动：`cargo clippy --locked --workspace --all-targets -- -D warnings`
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
