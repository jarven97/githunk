# GitHunk

GitHunk 是一款使用 **Rust**、**GPUI Kit** 和 **gix** 打造的跨平台桌面 Git 客户端与代码审阅工具，面向 **macOS** 与 **Windows**，主打原生高性能、完整工作区管理与流畅的本地代码审阅体验。

## 核心特性

- **多仓库标签与 Workspaces**：支持固定 Hub 页、Chrome 风格工作区标签组、多仓库切换，以及非活跃仓库即时回收（`WARM_INACTIVE_REPO_BUDGET = 0`）与透明按需唤醒，兼顾多项目切换与极低常驻内存。
- **Git 图谱与分支管理**：左侧 Sidebar 独立管理 Local、Remote、Tags、Stashes、Worktrees 与 Submodules；中央区域默认展示由进程内 `gix` 驱动的高性能提交图谱，支持实时搜索导航、Branch Solo/Filter、双提交 A→B 对比与单文件历史/Blame。
- **代码审阅与内联冲突解决**：支持基于 Tree-sitter 的语法高亮 Diff、Hunk/行级暂存与丢弃、只读文件预览、内联冲突编辑器（含撤销/保存快捷键），以及持久化审阅账本（`review_ledger`，支持代码摘录、评论编辑/解决与 Markdown 导出）。
- **Activity 活动与月度报告**：内置跨仓库活动分析，提供提交热力图、趋势图表、月度报告、按作者/仓库筛选与二进制磁盘缓存；隐藏时自动延迟扫描并在空闲后回收内存。
- **内嵌终端与命令面板**：基于 `alacritty_terminal` 的多标签 PTY 终端（支持 16ms 高吞吐输出合并、运行中关闭确认与折叠最小化），以及类 VS Code 的全局命令面板（MRU 排序、仓库/分支/操作快速直达）。
- **桌面伴侣（Desktop Pet）**：支持独立透明浮窗（FreeRoam）与状态栏停靠（Docked）两种栖息模式，响应 Git 事件、专注计时（Focus Session）、成长等级与成就图鉴；窗口失焦或隐藏时自动暂停环境刷新以保证零空转开销。
- **国际化与主题**：内置英文（`en`）与简体中文（`zh-CN`），支持多套深/浅色主题与自动更新。

## 技术栈与环境要求

- **Rust**：`1.100.0`（由 `rust-toolchain.toml` 锁定，Edition `2024`）
- **UI 框架**：`gpui-kit =0.13.0`（含 `tree-sitter-languages`）
- **Git 引擎**：`gix =0.91.0` + `GitCli` 封装
- **终端内核**：`alacritty_terminal 0.25.1`
- **许可证**：`Apache-2.0`（workspace 全局禁止 `unsafe` 代码）

## Workspace 结构

| Crate | 包名 | 职责 |
| --- | --- | --- |
| `crates/app` | `githunk` | GPUI Kit 桌面应用入口、状态编排、工作区、设置、主题、国际化与系统集成 |
| `crates/git_core` | `githunk-git-core` | 仓库发现、快照/状态、进程内 `gix` 历史与 Diff、暂存/提交、`GitCli` 与事件驱动文件监听 |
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

## 快速开始

在仓库根目录执行：

```bash
# 运行桌面应用
cargo run --locked -p githunk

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
# 打包 macOS 应用包
scripts/bundle.sh macos

# 打包 Windows 应用包
scripts/bundle.sh windows

# 校验发布脚本与打包逻辑
for script in scripts/*.sh; do bash -n "$script"; done
python3 -m py_compile scripts/*.py
python3 scripts/test-release-packaging.py
```

## 数据与配置目录

- **macOS**：`~/Library/Application Support/dev.GitHunk.GitHunk`
- **Windows**：`%APPDATA%/GitHunk`

## 贡献与开发规范

AI 编程助手与开发者在修改代码前，请先阅读 [`AGENTS.md`](./AGENTS.md) 中的依赖边界、架构约束与性能规范。
