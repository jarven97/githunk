# GitHunk Rust 源码重构评估报告与分步重构计划

> 评估基准时间：2026-12-02（只读扫描，未修改任何源码）  
> 扫描范围：`crates/` 下全部 **3 个 crate**、**51 个 `.rs` 文件**、总计 **58,109 行**（`review_model` / `git_core` / `githunk`）。

## 概览

| 评估维度 | 扫描结论 | 关键指标 |
| --- | --- | --- |
| 超长文件（> 500 行） | 共 **21 个**（另有 1 个恰好 500 行） | 合计占全仓代码量 90% 以上；内联 `#[cfg(test)]` 占约 2 万行 |
| 循环依赖 | Crate 级 **无环**；模块级 **4 处闭环** | 最大闭环为 `app <-> ui::*` 的 **11 模块强连通分量** |
| 过大结构体（≥ 12 字段） | 共 **11 个** | `GitHunk` 达 **88 个字段**，`WorktreeReview` 达 **41 个字段** |
| 过长函数（> 100 行） | 生产函数 **50 个**；测试函数 **22 个** | 生产最长为 `paint_history`（**810 行**）与 `GitHunk::render`（**588 行**） |
| 可见性暴露过多 | 二进制 crate `crates/app` 广泛滥用 `pub` | `repo_tab.rs` 含 **133 个 `pub` 项** 与 **16 个 `pub` 字段** |

---

## 一、超长文件清单（> 500 行）

按总行数降序排列（业务行 / 测试行由静态解析 `#[cfg(test)]` 块统计得出）：

| # | 文件 | 总行数 | 业务行 | 测试行 | 当前承担的主要职责 |
| :-: | --- | --: | --: | --: | --- |
| 1 | [main.rs](../crates/app/src/main.rs) | 15,163 | 6,594 | 8,569 | 应用入口、全局 Action/快捷键、88 字段 God Object `GitHunk`、标签页/Worktree/Submodule 生命周期、快照与文件监听、历史/搜索/筛选/比较/Diff 加载与缓存、全部 Git 写操作编排、设置与自定义命令、顶层界面渲染，以及 8,500+ 行集成 UI 测试 |
| 2 | [commit_graph.rs](../crates/app/src/ui/commit_graph.rs) | 10,120 | 6,319 | 3,801 | 提交图谱视图实体 `CommitGraphBodyView`、文本与作者首字母 LRU 缓存、Ref/分支/Stash 徽章解析与绘制、作者筛选器、列宽拖拽缩放、边沿占位轨道与渐变遮罩、810 行主绘制管线 `paint_history`、弯折与虚线几何、Tooltip 命中与滚动条 |
| 3 | [sidebar.rs](../crates/app/src/ui/sidebar.rs) | 3,925 | 3,276 | 649 | 左侧边栏视图 `SidebarView`、6 大分组（Tags/Stashes/Remote/Local/Worktrees/Submodules）缓存与模糊过滤、远程分支检出解析、展开态/折叠态/骨架屏渲染、453 行条目渲染 `render_entry`、317 行全分组右键菜单构建 |
| 4 | [repo_tab.rs](../crates/app/src/state/repo_tab.rs) | 3,386 | 1,937 | 1,449 | 仓库标签页状态 `RepoTab`（20 字段）与按 worktree 隔离的大状态 `WorktreeReview`（41 字段）：快照缓存、工作区选择/Diff/已审阅、提交草稿、历史分页/Solo/Hide/颜色锚定、单提交与双提交比较缓存、搜索与作者筛选状态 |
| 5 | [updater.rs](../crates/app/src/updater.rs) | 2,041 | 1,620 | 421 | Semver 解析与比较、GitHub API/Web/Atom 发布源解析与 Manifest 评估、`curl` 流式下载与取消令牌、SHA-256 校验、检查周期持久化、全局更新状态机 `UpdateState`、跨平台安装 helper 与 PowerShell 脚本生成 |
| 6 | [terminal.rs](../crates/app/src/ui/terminal.rs) | 1,811 | 1,232 | 579 | 嵌入式 PTY 会话（`alacritty_terminal`）、事件代理与生命周期管理、`TerminalView` 焦点/IME 输入法处理、键盘转义编码、ANSI 颜色映射、293 行 `TerminalElement::prepaint` 网格排版与绘制 |
| 7 | [commit_menu.rs](../crates/app/src/ui/commit_menu.rs) | 1,748 | 1,748 | 0 | 提交右键菜单事实推导 `CommitMenuFacts`、分支/远程/标签/重写/自定义命令菜单装配、Solo/Hide 子菜单构建、分支重命名/创建/删除/Worktree/提交信息编辑/硬重置等模态弹窗 |
| 8 | [commit_store.rs](../crates/git_core/src/commit_store.rs) | 1,697 | 984 | 713 | 提交历史模型（`CommitInfo`/`CommitHistory`/`CommitPair`）、`HistoryError`、Solo/Hide 可见性规则、分页/全量与多 Stash reflog 历史加载、流式解析器 `HistoryParser`、拓扑重排、stash 辅助父提交归一、提交文件与搜索匹配 |
| 9 | [file_tree.rs](../crates/app/src/ui/file_tree.rs) | 1,377 | 844 | 533 | 变更文件树与平铺列表视图切换、目录树构造与展开 ID 编码、变更状态映射、骨架屏，以及 445 行的主渲染与暂存/取消暂存交互 |
| 10 | [diff_tree.rs](../crates/git_core/src/diff_tree.rs) | 1,315 | 454 | 861 | `DiffError`/`FileDiff` 定义、工作区/暂存区/单提交/双提交/提交对比工作区的 Blob 读取（含大文件与符号链接处理）、内容指纹哈希与 diff 生成 |
| 11 | [repository.rs](../crates/git_core/src/repository.rs) | 1,292 | 640 | 652 | `SnapshotError`、快照数据结构（`RepoSnapshot`/`WorktreeInfo`/`StashInfo`/`RemoteInfo`）、快/全量/工作区快照加载、分支/标签/Stash/Reflog 指纹计算、4 线程并行 worktree 脏状态与 ahead/behind 扫描 |
| 12 | [operations.rs](../crates/git_core/src/operations.rs) | 1,238 | 412 | 826 | `ResetMode` 与全部 Git 写命令封装（stage/unstage/commit/branch/remote/tag/reset/revert/cherry-pick/pull/push/worktree/patch） |
| 13 | [graph_layout.rs](../crates/review_model/src/graph_layout.rs) | 1,158 | 577 | 581 | 与 UI 解耦的提交图谱车道布局算法（`GraphLayout`/`GraphRow`）、检查点穿越车道缓存、HEAD/WIP/Stash 0 号车道预留、Solo 模式颜色锚定 |
| 14 | [settings.rs](../crates/app/src/settings.rs) | 909 | 500 | 409 | 主题/语言偏好、分支分组正则规则（`BranchGroupingRules`）编译与缓存键、应用配置 JSON 序列化/反序列化、跨平台临时文件原子落盘 |
| 15 | [workspace_dock.rs](../crates/app/src/ui/workspace_dock.rs) | 883 | 883 | 0 | 基于 GPUI Kit Dock 的三列+底部面板容器编排、自定义 `WorkspaceTabGroupRenderer`/`WorkspaceDockRenderer`、4 个 Panel 封装类（Sidebar/Center/Inspector/Bottom）、侧边栏拖拽折叠阈值联动 |
| 16 | [log_panel.rs](../crates/app/src/ui/log_panel.rs) | 737 | 737 | 0 | 底部三标签面板外壳（Terminal / Repo Log / App Log）、仓库操作日志筛选复制列表渲染（253 行）、应用动作与耗时日志列表渲染（214 行） |
| 17 | [commit_detail.rs](../crates/app/src/ui/commit_detail.rs) | 667 | 667 | 0 | 右侧 Inspector 提交详情与双提交（含工作区）A→B 对比视图、提交元信息卡片、变更文件树区域（224 行 `file_tree_section`） |
| 18 | [sidebar_branches.rs](../crates/app/src/ui/sidebar_branches.rs) | 616 | 288 | 328 | 分支分组规则正则编译与缓存、多级目录树构建与分支行扁平化输出 |
| 19 | [update_view.rs](../crates/app/src/update_view.rs) | 584 | 472 | 112 | 独立更新弹窗窗口生命周期管理与多阶段 UI（检查中/预发布确认/下载进度/就绪安装/错误态）渲染 |
| 20 | [cli_runner.rs](../crates/git_core/src/cli_runner.rs) | 559 | 352 | 207 | `CliError`、登录 Shell 环境变量捕获与清洗、`GitCli` 进程执行/标准输入流式写入/超时与操作日志记录 |
| 21 | [diff_engine.rs](../crates/review_model/src/diff_engine.rs) | 522 | 244 | 278 | `BlobDiff`、`gix` 块级 diff 收集器、二进制探测与超限跳过逻辑、统一补丁行构建 |

> 边界参考：[oplog.rs](../crates/git_core/src/oplog.rs) 恰好 **500 行**（业务 384 行 + 测试 116 行），负责内存与按日落盘的仓库操作日志及旧文件清理，暂未超过 500 行阈值，可暂缓拆分。

---

## 二、高耦合点诊断

### 2.1 循环依赖分析

- **Crate 级依赖**：严格保持单向无环（`app -> git_core -> review_model`，且 `app -> review_model`），符合工作区约束。
- **模块级依赖**：存在 **4 处强连通分量（SCC）/ 双向依赖闭环**：

```mermaid
flowchart LR
  subgraph S1["SCC 1: app 根模块与 UI 反向耦合 (11 模块环)"]
    app["app (main.rs)"] --> ui_mod["app::ui"]
    app --> ui_sidebar["app::ui::sidebar"]
    ui_mod --> ui_others["commit_box / commit_graph / diff_viewer / file_tree / settings / welcome / workspace_dock / commit_detail"]
    ui_detail["app::ui::commit_detail"] --> ui_mod
    ui_sidebar --> app
    ui_others --> app
  end

  subgraph S2["SCC 2: git_core 内部三模块闭环"]
    repo["repository.rs:175"] --> actions["commit_actions.rs:4"]
    actions --> store["commit_store.rs:11"]
    store --> repo
  end

  subgraph S3["SCC 3: 更新状态与窗口互依"]
    updater["updater.rs:1057"] <--> uview["update_view.rs:20"]
  end

  subgraph S4["SCC 4: 事件与托盘互依"]
    events["events.rs:15"] <--> tray["tray.rs:10"]
  end
```

1. **`app`（[main.rs](../crates/app/src/main.rs)）↔ 9 个 UI 子模块（共 11 个模块的强连通分量）**：
   - `main.rs` 使用全量 `ui::*` 组件；
   - 反过来，[commit_box.rs:9](../crates/app/src/ui/commit_box.rs#L9)、[commit_detail.rs:15](../crates/app/src/ui/commit_detail.rs#L15)、[commit_graph.rs:38](../crates/app/src/ui/commit_graph.rs#L38)、[diff_viewer.rs:9](../crates/app/src/ui/diff_viewer.rs#L9)、[file_tree.rs:15](../crates/app/src/ui/file_tree.rs#L15)、[settings.rs:1](../crates/app/src/ui/settings.rs#L1)、[sidebar.rs:27](../crates/app/src/ui/sidebar.rs#L27)、[welcome.rs:11](../crates/app/src/ui/welcome.rs#L11)、[workspace_dock.rs:22](../crates/app/src/ui/workspace_dock.rs#L22) 均直接反向导入 `crate::GitHunk`（以及根模块常量/类型如 `SIDEBAR_*`、`CommitGraphColumn`、`CustomCommandInput`、`BranchGroupingRuleInput` 与全局 Action），并在交互事件中直接调用 `GitHunk` 方法。
   - 此外 `app::ui` 与 `app::ui::commit_detail` 也存在互依：`ui/mod.rs` 导出 `commit_detail`，而 [commit_detail.rs:100](../crates/app/src/ui/commit_detail.rs#L100) 调用父模块聚合导出的 `crate::ui::FileTreeView` / `commit_items_all_expanded` / `path_from_file_tree_id`。
2. **`git_core` 内部 3 模块闭环（`repository -> commit_actions -> commit_store -> repository`）**：
   - [repository.rs:175](../crates/git_core/src/repository.rs#L175) 调用 `crate::commit_actions::load_remote_url`；
   - [commit_actions.rs:4](../crates/git_core/src/commit_actions.rs#L4) 依赖 `crate::commit_store::CommitInfo` 及 `crate::HistoryError`；
   - [commit_store.rs:11](../crates/git_core/src/commit_store.rs#L11) 依赖 `crate::repository::RemoteInfo`；
   - 加之 `lib.rs` 扁平重导出，形成 `['git_core', 'git_core::commit_actions', 'git_core::commit_store', 'git_core::diff_tree', 'git_core::repository']` 5 模块 SCC。
3. **`app::events` ↔ `app::tray`**：[events.rs:15](../crates/app/src/events.rs#L15) 引用 `crate::tray`，[tray.rs:10](../crates/app/src/tray.rs#L10) 引用 `crate::events::{self, AppAction}`。
4. **`app::updater` ↔ `app::update_view`**：[updater.rs:1057](../crates/app/src/updater.rs#L1057) 直接调用 `crate::update_view::open_first(cx)`，[update_view.rs:20](../crates/app/src/update_view.rs#L20) 依赖 `crate::updater::{self, Phase}`。

### 2.2 过大结构体（≥ 12 字段）

| 结构体 | 字段数 | 可见性 / 公开字段数 | 定义位置 | 问题分析 |
| --- | --: | --- | --- | --- |
| `GitHunk` | **88** | `pub`（0 个 `pub` 字段） | [main.rs:416-515](../crates/app/src/main.rs#L416-L515) | 典型 God Object，混杂标签页管理、各类输入框/搜索栏/下拉框实体及订阅、图谱滚动画布与列宽、三棵文件树与 Diff LRU 缓存、设置页表单、文件监听与抑制定时器、会话恢复队列、底部 3-Tab 日志与终端会话 |
| `WorktreeReview` | **41** | 私有（0 个 `pub` 字段） | [repo_tab.rs:143-190](../crates/app/src/state/repo_tab.rs#L143-L190) | 混杂工作区变更与 Diff、提交草稿、历史分页/图谱布局/Solo-Hide/基色映射、单提交与双提交比较缓存、提交搜索/侧边栏搜索/作者筛选缓存 |
| `RepoTab` | **20** | `pub`（**12 个 `pub` 字段**） | [repo_tab.rs:111-135](../crates/app/src/state/repo_tab.rs#L111-L135) | 超过半数字段裸露给 `main.rs` 与 UI 直接读写（详见 2.4 节） |
| `RepoSnapshot` | **17** | `pub`（17 个 `pub` 字段） | [repository.rs:62-86](../crates/git_core/src/repository.rs#L62-L86) | 快照 DTO（属跨 crate 公共 API，重构时保留字段签名不变） |
| `CommitGraphBodyView` | **15** | `pub(crate)` | [commit_graph.rs:1022-1039](../crates/app/src/ui/commit_graph.rs#L1022-L1039) | 图谱绘制视口实体，持有帧数据、滚动句柄、悬停/手势状态与文本缓存句柄 |
| `CommitMenuFacts` | **14** | 私有 | [commit_menu.rs:49-79](../crates/app/src/ui/commit_menu.rs#L49-L79) | 右键菜单推导上下文（可随 `commit_menu` 拆分子模块保持内聚） |
| `SidebarEntry` | **14** | 私有 | [sidebar.rs:171-186](../crates/app/src/ui/sidebar.rs#L171-L186) | 边栏列表项展示与动作元数据 |
| `CommitGraphBodyState` | **14** | 私有 | [commit_graph.rs:986-1001](../crates/app/src/ui/commit_graph.rs#L986-L1001) | 图谱内部交互状态 |
| `TerminalView` | **13** | `pub(crate)` | [terminal.rs:252-269](../crates/app/src/ui/terminal.rs#L252-L269) | 终端实体（PTY 会话、IME、选区、网格与边界状态） |
| `SidebarKey` | **12** | 私有 | [sidebar.rs:90-103](../crates/app/src/ui/sidebar.rs#L90-L103) | 边栏缓存失效判别键 |
| `CommitTextEpoch` | **12** | 私有 | [commit_graph.rs:152-165](../crates/app/src/ui/commit_graph.rs#L152-L165) | 图谱文本缓存版本键 |

### 2.3 过长生产函数（> 100 行）

静态扫描共发现 **50 个生产函数超过 100 行**（完整清单如下，按行数降序）：

| # | 行数 | 函数名 | 所属类型 / 上下文 | 位置 |
| :-: | --: | --- | --- | --- |
| 1 | 810 | `paint_history` | 自由函数 | [commit_graph.rs:3170-3979](../crates/app/src/ui/commit_graph.rs#L3170-L3979) |
| 2 | 588 | `render` | `impl Render for GitHunk` | [main.rs:5902-6489](../crates/app/src/main.rs#L5902-L6489) |
| 3 | 480 | `render` | `impl Render for CommitGraphBodyView` | [commit_graph.rs:1206-1685](../crates/app/src/ui/commit_graph.rs#L1206-L1685) |
| 4 | 453 | `render_entry` | 自由函数 | [sidebar.rs:1950-2402](../crates/app/src/ui/sidebar.rs#L1950-L2402) |
| 5 | 445 | `render` | 自由函数 | [file_tree.rs:326-770](../crates/app/src/ui/file_tree.rs#L326-L770) |
| 6 | 363 | `render` | 自由函数 | [commit_graph.rs:1694-2056](../crates/app/src/ui/commit_graph.rs#L1694-L2056) |
| 7 | 326 | `render` | 自由函数 | [ui/settings.rs:122-447](../crates/app/src/ui/settings.rs#L122-L447) |
| 8 | 317 | `build_sidebar_context_menu` | 自由函数 | [sidebar.rs:2751-3067](../crates/app/src/ui/sidebar.rs#L2751-L3067) |
| 9 | 311 | `build` | 自由函数 | [commit_menu.rs:407-717](../crates/app/src/ui/commit_menu.rs#L407-L717) |
| 10 | 302 | `new` | `impl GitHunk` | [main.rs:651-952](../crates/app/src/main.rs#L651-L952) |
| 11 | 293 | `prepaint` | `impl Element for TerminalElement` | [terminal.rs:948-1240](../crates/app/src/ui/terminal.rs#L948-L1240) |
| 12 | 275 | `render_diff` | 自由函数 | [diff_viewer.rs:10-284](../crates/app/src/ui/diff_viewer.rs#L10-L284) |
| 13 | 265 | `load_history` | `impl GitHunk` | [main.rs:3254-3518](../crates/app/src/main.rs#L3254-L3518) |
| 14 | 253 | `render_repo_log_sections` | 自由函数 | [log_panel.rs:271-523](../crates/app/src/ui/log_panel.rs#L271-L523) |
| 15 | 225 | `open_remote_dialog` | 自由函数 | [remote_dialog.rs:79-303](../crates/app/src/ui/remote_dialog.rs#L79-L303) |
| 16 | 224 | `file_tree_section` | 自由函数 | [commit_detail.rs:402-625](../crates/app/src/ui/commit_detail.rs#L402-L625) |
| 17 | 214 | `render_app_log_sections` | 自由函数 | [log_panel.rs:524-737](../crates/app/src/ui/log_panel.rs#L524-L737) |
| 18 | 212 | `render_collapsed` | 自由函数 | [sidebar.rs:3068-3279](../crates/app/src/ui/sidebar.rs#L3068-L3279) |
| 19 | 203 | `layout_graph_with_options` | 自由函数 | [graph_layout.rs:374-576](../crates/review_model/src/graph_layout.rs#L374-L576) |
| 20 | 200 | `render` | 自由函数 | [log_panel.rs:71-270](../crates/app/src/ui/log_panel.rs#L71-L270) |
| 21 | 181 | `render` | 自由函数 | [welcome.rs:12-192](../crates/app/src/ui/welcome.rs#L12-L192) |
| 22 | 181 | `run_commit_operation` | `impl GitHunk` | [main.rs:4746-4926](../crates/app/src/main.rs#L4746-L4926) |
| 23 | 179 | `collect_clamped_edge_rails` | 自由函数 | [commit_graph.rs:2947-3125](../crates/app/src/ui/commit_graph.rs#L2947-L3125) |
| 24 | 172 | `apply_history_inner` | `impl RepoTab` | [repo_tab.rs:1402-1573](../crates/app/src/state/repo_tab.rs#L1402-L1573) |
| 25 | 156 | `commit_context_menu` | `impl GitHunk` | [main.rs:2538-2693](../crates/app/src/main.rs#L2538-L2693) |
| 26 | 146 | `fitted_commit_text` | 自由函数 | [commit_graph.rs:5301-5446](../crates/app/src/ui/commit_graph.rs#L5301-L5446) |
| 27 | 146 | `build_ref_slot_badges` | 自由函数 | [commit_graph.rs:4933-5078](../crates/app/src/ui/commit_graph.rs#L4933-L5078) |
| 28 | 144 | `open_name_dialog` | 自由函数 | [commit_menu.rs:1332-1475](../crates/app/src/ui/commit_menu.rs#L1332-L1475) |
| 29 | 140 | `render_expanded_header` | 自由函数 | [sidebar.rs:1438-1577](../crates/app/src/ui/sidebar.rs#L1438-L1577) |
| 30 | 138 | `render_header` | 自由函数 | [sidebar.rs:1580-1717](../crates/app/src/ui/sidebar.rs#L1580-L1717) |
| 31 | 137 | `run_custom_command` | `impl GitHunk` | [main.rs:4609-4745](../crates/app/src/main.rs#L4609-L4745) |
| 32 | 135 | `solo_submenu` | 自由函数 | [commit_menu.rs:724-858](../crates/app/src/ui/commit_menu.rs#L724-L858) |
| 33 | 135 | `render_comparison` | 自由函数 | [commit_detail.rs:132-266](../crates/app/src/ui/commit_detail.rs#L132-L266) |
| 34 | 133 | `tokenize` | 自由函数 | [custom_commands.rs:121-253](../crates/app/src/custom_commands.rs#L121-L253) |
| 35 | 132 | `prepare_ref_slot_with_mode` | 自由函数 | [commit_graph.rs:5160-5291](../crates/app/src/ui/commit_graph.rs#L5160-L5291) |
| 36 | 126 | `render` | 自由函数 | [commit_box.rs:10-135](../crates/app/src/ui/commit_box.rs#L10-L135) |
| 37 | 124 | `encode_terminal_keystroke` | 自由函数 | [terminal.rs:1530-1653](../crates/app/src/ui/terminal.rs#L1530-L1653) |
| 38 | 124 | `render_toolbar_breadcrumb` | `impl GitHunk` | [main.rs:5677-5800](../crates/app/src/main.rs#L5677-L5800) |
| 39 | 121 | `body` | `impl UpdateView` | [update_view.rs:253-373](../crates/app/src/update_view.rs#L253-L373) |
| 40 | 120 | `load_comparison_diff` | `impl GitHunk` | [main.rs:2940-3059](../crates/app/src/main.rs#L2940-L3059) |
| 41 | 117 | `branch_section` | 自由函数 | [commit_menu.rs:985-1101](../crates/app/src/ui/commit_menu.rs#L985-L1101) |
| 42 | 116 | `actions` | `impl UpdateView` | [update_view.rs:55-170](../crates/app/src/update_view.rs#L55-L170) |
| 43 | 116 | `open_worktree_dialog` | 自由函数 | [commit_menu.rs:1606-1721](../crates/app/src/ui/commit_menu.rs#L1606-L1721) |
| 44 | 111 | `render_groups` | 自由函数 | [sidebar.rs:1247-1357](../crates/app/src/ui/sidebar.rs#L1247-L1357) |
| 45 | 111 | `fit_text_highlighted` | 自由函数 | [commit_graph.rs:5563-5673](../crates/app/src/ui/commit_graph.rs#L5563-L5673) |
| 46 | 111 | `main` | `examples/performance_probe.rs` | [performance_probe.rs:17-127](../crates/app/examples/performance_probe.rs#L17-L127) |
| 47 | 107 | `apply_snapshot` | `impl RepoTab` | [repo_tab.rs:1806-1912](../crates/app/src/state/repo_tab.rs#L1806-L1912) |
| 48 | 106 | `new` | `impl WorkspaceDock` | [workspace_dock.rs:598-703](../crates/app/src/ui/workspace_dock.rs#L598-L703) |
| 49 | 102 | `render_sidebar` | 自由函数 | [sidebar.rs:1143-1244](../crates/app/src/ui/sidebar.rs#L1143-L1244) |
| 50 | 101 | `paint_ref_slot_with_style` | 自由函数 | [commit_graph.rs:4628-4728](../crates/app/src/ui/commit_graph.rs#L4628-L4728) |

> 测试函数（共 22 个 > 100 行）中的前 5 热点集中在 UI 端到端集成测试：`run_sidebar_collapse_and_expand`（282 行）、`run_bottom_panel_switches_between_terminal_repo_log_and_app_log`（195 行）、`run_commit_comparison_through_the_ui`（194 行）、`commit_menu_solo_branch_with_associated_remote_and_hide`（193 行）、`run_stash_apply_pop_and_push_update_graph_and_differentiate_apply_from_pop`（171 行），均位于 `main.rs`。

### 2.4 可见性暴露过多（`pub` 滥用）

#### （1）二进制 crate `crates/app` 广泛混用 `pub`

`crates/app` 仅为二进制 crate（无 `lib.rs`），内部符号对外部完全不可见，但大量模块仍使用裸 `pub` 而非 `pub(crate)` / `pub(super)`：

| 文件 | `pub` 项 | `pub` 字段 | `pub(crate)` 项 | 主要问题 |
| --- | --: | --: | --: | --- |
| [repo_tab.rs](../crates/app/src/state/repo_tab.rs) | **133** | **16** | 5 | 全文几乎全部方法/类型标为 `pub`，且 `RepoTab` 12 个内部状态字段裸露 |
| [updater.rs](../crates/app/src/updater.rs) | **36** | 0 | 0 | 更新器全部类型与操作函数均为 `pub` |
| [events.rs](../crates/app/src/events.rs) | **10** | 0 | 0 | 全局事件枚举与派发函数均为 `pub` |
| [ui/mod.rs](../crates/app/src/ui/mod.rs) | **9** | 0 | 4 | UI 聚合导出混用 `pub` 与 `pub(crate)` |
| [settings.rs](../crates/app/src/settings.rs) | 0 | **8** | 20 | 顶层用 `pub(crate)`，结构体字段仍为 `pub` |
| [sidebar_branches.rs](../crates/app/src/ui/sidebar_branches.rs) | 0 | **7** | 0 | `pub(super)` 结构体的字段却标为 `pub` |
| [custom_commands.rs](../crates/app/src/custom_commands.rs) | 0 | **4** | 12 | `pub(crate)` 结构体的字段仍标为 `pub` |
| [update_view.rs](../crates/app/src/update_view.rs) | 4 | 0 | 0 | 窗口入口使用 `pub` |
| 其余 UI/辅助模块 | 1–2/文件 | 0 | — | 顶层渲染入口 `render`/`GitHunk` 等均标为 `pub` |

其中 **`RepoTab` 的 12 个 `pub` 字段**在生产代码中的直接跨模块访问统计如下：

| `RepoTab` 字段 | `main.rs` 命中数 | 其它文件命中数 | 重构建议 |
| --- | --: | --- | --- |
| `active_worktree` | 56 | `commit_graph.rs`(3), `commit_menu.rs`(2), `sidebar.rs`(4) | 收口为 `pub(crate)` 只读 getter + 显式切换方法 |
| `id` | 48 | `commit_graph.rs`(3), `commit_menu.rs`(2), `sidebar.rs`(4) | 改为 `pub(crate)` 只读 getter |
| `error` | 39 | `commit_menu.rs`(4) | 改为 `set_error` / `clear_error` 方法 |
| `generation` | 30 | — | 改为 `bump_generation()` 等受控方法 |
| `snapshot` | 20 | `commit_graph.rs`(2), `commit_menu.rs`(1), `sidebar.rs`(6) | 收口为只读引用 / 受控变更入口 |
| `notice` | 22 | `log_panel.rs`(1), `sidebar.rs`(2) | 改为 `set_notice` / `clear_notice` 方法 |
| `busy` | 18 | `commit_graph.rs`(1) | 改为状态守卫方法 |
| `path` | 5 | — | 改为 `pub(crate)` 只读 getter |
| `loading` | 2 | `sidebar.rs`(1) | 改为 `pub(crate)` 只读 getter |
| `parent_stack` | 2 | — | 改为 `pub(crate)` 只读 getter |
| `common_dir` | **0** | — | 可直接收紧为私有或 `pub(crate)` |
| `working_tree_loading` | **0** | — | 可直接收紧为私有或 `pub(crate)` |

#### （2）库 crate `git_core` 与 `review_model` 的公开边界现状（需保持兼容）

- [git_core/src/lib.rs](../crates/git_core/src/lib.rs#L1-L48)：同时以 `pub mod` 暴露全部 12 个子模块并在根部 `pub use` 扁平重导出；实际 `crates/app` 除 `git_core::oplog`（10 处直接模块路径引用）外，对其余 11 个子模块的直接路径访问为 **0**；`status::StatusError` 为 `pub` 但未在 `lib.rs` 重导出且外部引用为 **0**。
- [review_model/src/lib.rs](../crates/review_model/src/lib.rs#L1-L12)：全部 4 个子模块均为 `pub mod`，除 `review_model::diff_engine`（3 处直接访问）外其余 3 个子模块直接引用为 **0**。
- **兼容准则**：为严格遵守“**纯重构，不改变任何现有外部行为和接口签名**”，本计划中 **`git_core` 与 `review_model` 现有所有 `pub mod`、`pub use` 导出路径与公开类型/字段签名全部原样保留**，不删除、不收窄库 crate 对外契约；可见性收紧仅作用于二进制 crate `crates/app` 内部。

---

## 三、分步重构计划（按风险从低到高）

> **每步通用验证门禁（严格串行验证，确认无误再进入下一步）**：
> 1. 保持所有外部行为、UI 交互及公开 API 签名 100% 不变；
> 2. 每完成一个 Step 运行：
>    - `cargo fmt --all -- --check`
>    - `cargo clippy --locked --workspace --all-targets -- -D warnings`
>    - `cargo test --locked --workspace -- --test-threads=1`

---

### 阶段 1（极低风险）：剥离内联 `#[cfg(test)]` 单元测试

不改动任何生产逻辑和函数体，仅利用 Rust 目录模块 `mod.rs` + `#[cfg(test)] mod tests;`（配合 `use super::*;`）迁移测试代码，率先清除约 **19,000+ 行**测试堆积。

- [ ] **Step 1.1：拆分 `git_core` 与 `review_model` 的大型测试模块**
  - **新建 / 变更文件**：
    - `crates/git_core/src/diff_tree.rs` → `diff_tree/mod.rs`（454 行）+ `diff_tree/tests.rs`（861 行）
    - `crates/git_core/src/operations.rs` → `operations/mod.rs`（412 行）+ `operations/tests.rs`（826 行）
    - `crates/git_core/src/commit_store.rs` → `commit_store/mod.rs`（984 行）+ `commit_store/tests.rs`（713 行）
    - `crates/git_core/src/repository.rs` → `repository/mod.rs`（640 行）+ `repository/tests.rs`（652 行）
    - `crates/review_model/src/graph_layout.rs` → `graph_layout/mod.rs`（577 行）+ `graph_layout/tests.rs`（581 行）
  - **职责边界**：各 `mod.rs` 只保留生产类型与算法；`tests.rs` 只承载 `#[cfg(test)]` 单元测试，模块导出路径与可见性完全不变。

- [ ] **Step 1.2：拆分 `crates/app` 中的内联测试**
  - **新建 / 变更文件**：
    - `crates/app/src/main.rs`（移出 8,569 行测试）→ 新建 `crates/app/src/tests/`：
      - `tests/mod.rs`（公共测试夹具 `test_repo`、`mount_repo`、`with_test_context`）
      - `tests/sidebar.rs`（侧边栏折叠、搜索、分组、右键菜单、Remote 操作测试）
      - `tests/commit_graph.rs`（图谱布局、Solo/Hide、搜索跳转、双提交比较、Stash 刷新测试）
      - `tests/diff_and_commit.rs`（工作区选文件、Diff 加载、暂存/提交、操作日志测试）
      - `tests/tabs_and_worktree.rs`（多标签页切换/排序/恢复、Worktree/Submodule、拖拽测试）
      - `tests/bottom_panel.rs`（底部 Terminal / Repo Log / App Log 面板切换测试）
    - `crates/app/src/ui/commit_graph.rs` → `ui/commit_graph/mod.rs` + `ui/commit_graph/tests.rs`（剥离约 3,600 行）
    - `crates/app/src/state/repo_tab.rs` → `state/repo_tab/mod.rs` + `state/repo_tab/tests.rs`（剥离约 1,400 行）
    - `crates/app/src/ui/sidebar.rs` → `ui/sidebar/mod.rs` + `ui/sidebar/tests.rs`（剥离 649 行）
    - `crates/app/src/ui/file_tree.rs` → `ui/file_tree/mod.rs` + `ui/file_tree/tests.rs`（剥离 533 行）
    - `crates/app/src/updater.rs` → `updater/mod.rs` + `updater/tests.rs`（剥离 421 行）
    - `crates/app/src/settings.rs` → `settings/mod.rs` + `settings/tests.rs`（剥离 409 行）
    - `crates/app/src/ui/sidebar_branches.rs` → `ui/sidebar_branches/mod.rs` + `ui/sidebar_branches/tests.rs`（剥离 328 行）
  - **预期收益**：`diff_tree`、`operations`、`settings`、`sidebar_branches` 立即降至 ≤ 500 行；`main.rs` 减重 56%，`commit_graph` 减重 37%。

---

### 阶段 2（低风险）：独立错误类型、共享数据模型，解除外围循环与内部 `pub` 滥用

仅迁移错误/数据定义、依赖反转回调以及调整二进制 crate 内部可见性，不涉及业务流程改写。

- [ ] **Step 2.1：独立 `git_core` 错误定义与远程基础能力，打破 `git_core` 三模块闭环**
  - **新建文件**：
    - `crates/git_core/src/error.rs`：集中放置 `CliError`、`ContextError`、`StatusError`、`SnapshotError`、`HistoryError`、`DiffError`、`CommitActionError`、`RewriteError`。
    - `crates/git_core/src/remote.rs`：集中放置只依赖 `cli_runner` + `context` 的 `RemoteInfo`、`load_remote_url`、`remote_web_url`、`commit_url_from_remote`。
  - **修改文件**：`crates/git_core/src/lib.rs`、`repository/mod.rs`、`commit_actions.rs`、`commit_store/mod.rs`、`cli_runner.rs`、`context.rs`、`status.rs`、`diff_tree/mod.rs`、`rewrite.rs`（各原模块通过 `pub use` 原样保持旧路径兼容）。
  - **职责边界**：依赖彻底单向化：`error`/`context`/`cli_runner` → `remote`/`status` → `commit_store`/`repository`/`diff_tree` → `commit_actions`。

- [ ] **Step 2.2：解除 `app::events <-> app::tray` 与 `app::updater <-> app::update_view` 循环**
  - **修改文件**：
    - `crates/app/src/events.rs`、`crates/app/src/tray.rs`、`crates/app/src/main.rs`：`events.rs` 移除 `use crate::tray`，只保留事件与通道；托盘更新由 `main.rs` 收到事件后主动调用 `tray`。
    - `crates/app/src/updater/mod.rs`、`crates/app/src/update_view.rs`、`crates/app/src/main.rs`：`updater::init` 或状态机保存一个轻量窗口打开回调 `fn(&mut App)`（由 `main.rs` 传入 `update_view::open_first`），移除 `updater` 对 `update_view` 的直接依赖。

- [ ] **Step 2.3：收敛二进制 crate `crates/app` 内部滥用的 `pub`**
  - **修改文件**：`crates/app/src/state/repo_tab/mod.rs`、`updater/mod.rs`、`events.rs`、`settings/mod.rs`、`ui/mod.rs`、`ui/sidebar_branches/mod.rs`、`custom_commands.rs`、`update_view.rs`、`main.rs` 等。
  - **职责边界**：将仅用于 `crates/app` 内部的裸 `pub` 与字段收紧为 `pub(crate)` / `pub(super)`；先行隐藏 `RepoTab` 中外部 0 引用的 `common_dir` 与 `working_tree_loading`，在不破坏调用点前提下逐步为其余 `RepoTab` 字段收敛访问入口。

---

### 阶段 3（低~中风险）：拆离纯计算工具、解析器与图谱几何模块

优先切分独立算法、解析与缓存辅助，每份测试均有完整覆盖。

- [ ] **Step 3.1：细化 `commit_store`、`repository` 与 `graph_layout` 内部结构**
  - **新建 / 修改文件**：
    - `crates/git_core/src/commit_store/`：
      - `visibility.rs`（`VisibilityTarget`、`HistoryVisibility` 及 git 参数生成）
      - `parser.rs`（`HistoryParser`、单记录解析、拓扑重排 `topologically_order`、stash 辅助父提交归一 `normalize_stash_commits`）
      - `mod.rs`（对外公开数据结构与 `load_history*` / `load_commit_*` 编排入口）
    - `crates/git_core/src/repository/`：
      - `refs.rs`（`sidebar_refs`、分支/标签/Stash/Reflog 读取与指纹计算）
      - `worktrees.rs`（`WORKTREE_SCAN_WORKERS` 并发 worktree 状态、变更计数与 ahead/behind 扫描）
      - `mod.rs`（`RepoSnapshot` 与 fast/full/working-tree 加载入口）
    - `crates/review_model/src/graph_layout/mod.rs`：将 203 行的 `layout_graph_with_options` 拆分为私有辅助步骤（HEAD 预留、父提交路由、检查点记录）。

- [ ] **Step 3.2：按职责分层拆分 `crates/app/src/updater/`（1,620 行业务）**
  - **新建文件**：
    - `crates/app/src/updater/version.rs`（`Version` 解析/排序、`is_newer`、`needs_confirmation`）
    - `crates/app/src/updater/source.rs`（GitHub API/Web/Atom 解析、`Manifest`/`Release`/`Asset` 评估与挑选）
    - `crates/app/src/updater/download.rs`（`CancelToken`、`Body`、`curl` 请求、下载与 SHA-256 校验、目录管理）
    - `crates/app/src/updater/installer.rs`（安装器 CLI 参数解析、`installer_script`、进程等待）
  - **职责边界**：`updater/mod.rs` 仅保留 `UpdateState`/`Job`/`Phase` 状态机流转与调度逻辑（控制在 400 行内）。

- [ ] **Step 3.3：拆离 `commit_graph` 的纯几何、文本缓存与 Ref 徽章子模块**
  - **新建文件**：
    - `crates/app/src/ui/commit_graph/geometry.rs`（像素对齐、列宽缩放、可见行/车道、边沿占位 `collect_clamped_edge_rails`、弯折与虚线采样）
    - `crates/app/src/ui/commit_graph/ref_badges.rs`（`RefSlotMetadata`、`parse_commit_ref`、`build_ref_slot_badges`、`prepare_ref_slot_with_mode`、`compute_commit_branch_owners`、标签绘制）
    - `crates/app/src/ui/commit_graph/text_cache.rs`（`CommitTextCache`、`CommitTextEpoch`、`fitted_commit_text`、`fit_text_highlighted`、作者首字母与日期格式化）
    - `crates/app/src/ui/commit_graph/author_filter.rs`（`AuthorFilterItem` 与作者筛选控件）
    - `crates/app/src/ui/commit_graph/tooltip.rs`（`CommitGraphHover`、Tooltip 命中计算与浮层渲染）
  - **职责边界**：子模块之间保持单向调用，剥离约 3,500 行非主画布逻辑。

---

### 阶段 4（中风险）：拆分大型独立 UI 组件与 >100 行渲染函数

逐个组件拆解超大 `render`/`paint`/菜单/弹窗函数，对外组件函数签名保持不变。

- [ ] **Step 4.1：拆分 `commit_graph` 主画布与视口渲染**
  - **新建 / 修改文件**：
    - `crates/app/src/ui/commit_graph/paint.rs`：将 810 行的 `paint_history` 拆为阶段函数（行背景、车道连线、边沿占位遮罩、提交节点、WIP 行、列文本与 Ref 徽章），确保单函数 < 120 行。
    - `crates/app/src/ui/commit_graph/body.rs`：`CommitGraphBodyView` / `CommitGraphBodyState`，拆解 480 行 `render` 中的交互命中与滚动条绘制。
    - `crates/app/src/ui/commit_graph/mod.rs`：保留顶层容器 `render`（拆出搜索栏/可见性横幅/列头装配）。

- [ ] **Step 4.2：拆分 `crates/app/src/ui/sidebar/`（3,276 行业务）**
  - **新建文件**：
    - `crates/app/src/ui/sidebar/model.rs`（`SidebarKey`、`SidebarScope`、`SidebarEntry`、`SidebarTarget`、`SidebarGitAction`、`SidebarStashAction`、`resolve_remote_branch_checkout`）
    - `crates/app/src/ui/sidebar/cache.rs`（`GroupCache`、`SidebarCache` 分组构建与搜索过滤缓存）
    - `crates/app/src/ui/sidebar/menu.rs`（拆分 317 行 `build_sidebar_context_menu` 为各分组独立菜单构建器）
    - `crates/app/src/ui/sidebar/render.rs`（拆分 453 行 `render_entry`、212 行 `render_collapsed`、140 行 `render_expanded_header`、138 行 `render_header`）
  - **保留**：`ui/sidebar/mod.rs` 仅含 `SidebarView` 实体、动作分发与导出。

- [ ] **Step 4.3：拆分 `crates/app/src/ui/commit_menu/`（1,748 行）**
  - **新建文件**：
    - `crates/app/src/ui/commit_menu/facts.rs`（`CommitMenuScope`、`CommitMenuTarget`、`CommitMenuFacts`）
    - `crates/app/src/ui/commit_menu/visibility.rs`（`solo_submenu`、`hide_menu_entry` 及可见性菜单项）
    - `crates/app/src/ui/commit_menu/dialogs.rs`（`open_name_dialog`、`open_text_dialog`、`open_worktree_dialog`、删除/硬重置确认弹窗）
    - `crates/app/src/ui/commit_menu/mod.rs`（拆分 311 行 `build` 为提交/分支/标签/重写/自定义命令区块）

- [ ] **Step 4.4：拆分其余 500+ 行独立 UI 文件与长函数**
  - `crates/app/src/ui/terminal/` → `session.rs`（PTY 与事件代理）、`keymap.rs`（按键转义与 ANSI 配色）、`element.rs`（`TerminalElement` 拆分 293 行 `prepaint`）、`mod.rs`（`TerminalView`）。
  - `crates/app/src/ui/file_tree/` → `tree_builder.rs`（目录树构造、展开 ID、变更状态映射）、`mod.rs`（拆分 445 行 `render` 为工具栏/工作区变更树/提交文件树）。
  - `crates/app/src/ui/workspace_dock/` → `renderers.rs`、`panels.rs`、`mod.rs`（拆分 106 行 `WorkspaceDock::new`）。
  - `crates/app/src/ui/log_panel/` → `repo_log.rs`（253 行）、`app_log_view.rs`（214 行）、`mod.rs`。
  - `crates/app/src/ui/commit_detail/` → `comparison.rs`（135 行）、`files_section.rs`（224 行）、`mod.rs`。
  - 对 [diff_viewer.rs](../crates/app/src/ui/diff_viewer.rs)（275 行 `render_diff`）、[ui/settings.rs](../crates/app/src/ui/settings.rs)（326 行 `render`）、[remote_dialog.rs](../crates/app/src/ui/remote_dialog.rs)（225 行 `open_remote_dialog`）拆出私有子函数；为破除 `app::ui <-> app::ui::commit_detail` 互依，将 `FileTreeView` 与树辅助函数从 `ui/mod.rs` 下沉至 `ui/file_tree/` 并由 `commit_detail` 直接引用。

---

### 阶段 5（中~高风险）：重构状态核心 `RepoTab` 与 `WorktreeReview`

在 UI 组件结构清晰后整理应用状态核心，保持 `RepoTab` 全部现有对外方法签名与语义不变。

- [ ] **Step 5.1：按状态子域拆分 `crates/app/src/state/repo_tab/`（1,937 行业务）**
  - **新建文件**：
    - `crates/app/src/state/repo_tab/types.rs`（`SidebarFolderId`、`CenterView`、`Comparison`、`ActiveDiff`、`SidebarGroup`、`CommitAuthor`）
    - `crates/app/src/state/repo_tab/history.rs`（`HistoryReviewState`：封装历史分页、图谱布局、Solo/Hide 可见性、基色锚定，拆分 172 行 `apply_history_inner`）
    - `crates/app/src/state/repo_tab/diff.rs`（`DiffReviewState`：工作区选路、Diff 目标与内容、已审阅哈希、提交草稿）
    - `crates/app/src/state/repo_tab/selection.rs`（`CommitSelectionState`：单提交与双提交比较、文件列表 LRU 缓存）
    - `crates/app/src/state/repo_tab/search.rs`（`SearchFilterState`：提交搜索、侧边栏搜索、作者筛选与 `OnceLock` 索引）
  - **修改文件**：`crates/app/src/state/repo_tab/mod.rs`。
  - **职责边界**：`WorktreeReview` 从 41 个平铺字段重组为组合上述 4 个子状态；`apply_snapshot`（107 行）委派子状态各自复位或保留；`RepoTab` 剩余裸字段通过访问方法封装。

---

### 阶段 6（高风险，最后执行）：解构 `main.rs`、`GitHunk`（88 字段）与 `app <-> ui` 循环

先做零逻辑变动的物理分拆，再整理状态结构，最后按组件逐一断开反向依赖。

- [ ] **Step 6.1：按业务领域拆分 `impl GitHunk` 到 `crates/app/src/app/`（纯代码搬运）**
  - **新建文件**：
    - `crates/app/src/app/mod.rs`
    - `crates/app/src/app/types.rs`（`CommitGraphColumn`、`BottomPanelTab`、`CommitHistoryAction`、`AppTabId`、`AppTab`、`BranchSwitcherItem`、`CustomCommandInput`、`BranchGroupingRuleInput`、侧边栏宽度常量）
    - `crates/app/src/app/tabs.rs`（标签页管理、打开/恢复/关闭仓库、Worktree/Submodule 切换、最近仓库）
    - `crates/app/src/app/snapshot.rs`（`refresh_tab_inner`、延迟工作区扫描、`watch_active` 与内部操作监听抑制）
    - `crates/app/src/app/history.rs`（拆分 265 行 `load_history`、提交选中与比较、滚动 reveal、Solo/Hide、搜索与作者筛选）
    - `crates/app/src/app/diff_trees.rs`（工作区/提交/双提交 diff 缓存加载、三棵文件树同步）
    - `crates/app/src/app/git_ops.rs`（暂存/提交/amend、拆分 181 行 `run_commit_operation` 与 137 行 `run_custom_command`、分支切换、Remote、Stash、拆分 156 行 `commit_context_menu`）
    - `crates/app/src/app/settings_panels.rs`（设置项与规则输入、侧边栏/Inspector/底部面板与终端会话控制）
    - `crates/app/src/app/render.rs`（拆分 588 行 `GitHunk::render` 与 124 行 `render_toolbar_breadcrumb`、分支切换器渲染）
  - **结果**：[main.rs](../crates/app/src/main.rs) 瘦身为纯应用启动入口与全局 Action/Keymap 注册（< 300 行）。

- [ ] **Step 6.2：将 `GitHunk` 的 88 个字段聚合成 7 个内聚子状态结构体**
  - **拆分结构**：`TabState`、`CommitGraphUiState`、`FileTreeDiffState`、`SearchInputState`、`WatcherState`、`BottomPanelState`、`SettingsFormState`。
  - **效果**：拆解 302 行 `GitHunk::new` 为各子状态的独立构造器，消除全局字段混杂。

- [ ] **Step 6.3：渐进消除 `app <-> ui::*` 的 11 模块强连通环**
  - **第一批（零逻辑改动）**：将 `ui/*` 对根模块常量与辅助类型（`SIDEBAR_*`、`CommitGraphColumn`、`CustomCommandInput`、`BranchGroupingRuleInput`、全局 Action）的引用迁到 `app/types.rs` 或 `ui` 共享子模块，先与 `main.rs` 脱钩；
  - **第二批（按复杂度从低到高解除 `crate::GitHunk` 反向依赖）**：按 `welcome` → `commit_box` → `diff_viewer` → `settings` → `commit_detail` → `file_tree` → `workspace_dock` → `sidebar` → `commit_graph` 顺序，将 UI 渲染与回调改为接收只读视图模型 + 显式动作回调/命令分发，最终达成严格单向架构 `app -> ui -> state`。
