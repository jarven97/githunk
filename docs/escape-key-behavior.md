# Escape (`Esc`) 按键行为说明

本文档记录 GitHunk 当前所有 `Esc` 键的拦截顺序、作用域绑定、逐层退回逻辑及相关源码位置，便于后续统一演进或排查快捷键冲突。

## 总览：事件处理优先级（由内到外）

当用户按下 `Esc` 时，按键按以下优先级从最内层焦点控件向外冒泡；命中任意一层并消费事件后即停止传播：

1. **内置终端与组件级浮层**（Terminal / Command Palette / Dialog / Popover / Combobox / PopupMenu）
2. **专用搜索框上下文**（`CommitSearch` / `DiffSearch` / `SidebarSearch`）
3. **主窗口全局兜底链**（`GitHunk` → `CloseDiff`）

## 1. 内置终端与组件级浮层

| 场景 | 实现机制 | 源码位置 | 具体行为 |
| --- | --- | --- | --- |
| 内置终端（Terminal） | `TerminalView::handle_key_down` + `encode_terminal_keystroke` | `crates/terminal/src/keymap.rs:189`<br>`crates/terminal/src/lib.rs:481-486` | 终端获得焦点且不处于 IME 组合态时，直接向 PTY 写入 `0x1b` 并调用 `cx.stop_propagation()`，不触发外层关闭逻辑 |
| 命令面板（Command Palette） | `gpui-kit` 的 `Command` + `Dialog::keyboard(true)` | `crates/app/src/ui/command_palette.rs:1168-1182`<br>`crates/app/src/app/command_palette.rs:4-28` | 第 1 次 `Esc` 清空非空搜索词；搜索框已空时再按 `Esc` 关闭弹窗，并经 `on_close` 重置 `command_palette_open = false` |
| 通用弹窗（Dialog） | `gpui-kit` `Dialog` 默认键盘处理 | 各 `open_*_dialog` 调用处 | 焦点在弹窗内时直接关闭弹窗 |
| 弹出层 / 下拉选择（Popover / Combobox） | `gpui-kit` 组件内置处理 | 分支切换器、仓库切换器、作者筛选器、收起态侧边栏 Flyout 等 | 关闭当前展开的浮层或下拉菜单 |
| 右键菜单（PopupMenu） | `gpui-kit` `PopupMenu` 内置处理并派发 `DismissEvent` | `crates/app/src/ui/sidebar/menu.rs:64`<br>`crates/app/src/ui/commit_graph/body.rs:1228` | 关闭当前菜单；若展开了二级子菜单，需按两次 `Esc`（先关子菜单再关主菜单） |

## 2. 专用搜索框上下文（`KeyBinding`）

快捷键统一注册于 `crates/app/src/app/mod.rs:1159-1163`，当焦点位于对应 `key_context` 内时优先触发：

| `key_context` | Action | 挂载位置 | 处理函数 | 具体行为 |
| --- | --- | --- | --- | --- |
| `CommitSearch` | `ClearCommitSearch` | `crates/app/src/ui/commit_graph/mod.rs:576` | `GitHunk::clear_commit_search`（`crates/app/src/app/history.rs:994`） | 关闭提交搜索浮层（`commit_search_open = false`）、清空输入框与查询词、焦点交还主窗口（`self.focus_handle`） |
| `DiffSearch` | `CloseDiffSearch` | `crates/app/src/ui/diff_search.rs:941` → `crates/app/src/app/render.rs:4196` | `GitHunk::close_focused_diff_search`（`crates/app/src/app/diff_trees.rs:2133`） | 若左侧或右侧 Diff 搜索输入框有焦点，仅关闭该侧搜索栏；否则关闭两侧搜索栏；焦点交还主窗口 |
| `SidebarSearch` | `ClearSidebarSearch` | `crates/app/src/ui/sidebar/render.rs:211` | `GitHunk::clear_sidebar_search`（`crates/app/src/app/history.rs:1062`） | 清空当前侧边栏分组的搜索框与过滤词、恢复原有折叠态、焦点交还主窗口 |

## 3. 主窗口全局兜底链（`GitHunk` → `CloseDiff`）

快捷键注册于 `crates/app/src/app/mod.rs:1164`，监听与执行逻辑位于 `crates/app/src/app/render.rs:4144-4180`。

每次按下 `Esc` 按以下顺序检测，**命中第一条即执行并返回**（实现逐层退回）：

1. **关闭侧边栏右键菜单**
   - 调用 `sidebar_view.dismiss_context_menu(cx)`。
   - 若存在打开的菜单则关闭并返回。
2. **文本 Diff / 文件预览视图内的逐层退出**（前提：`app.is_showing_text_diff(cx)` 为真）
   1. 若任意 Diff 搜索栏处于打开状态（`diff_search.is_any_open()`）→ 调用 `close_all_diff_searches` 关闭全部 Diff 搜索栏并返回。
   2. 若存在多处匹配高亮选中（`Cmd/Ctrl+D` 触发，`diff_search.has_multi_selection()`）→ 调用 `clear_diff_multi_selection` 清除多选并返回。
   3. 若开启了 Blame 视图（`file_tree_diff.diff_blame_enabled`）→ 调用 `reset_blame_view` 退出 Blame 并返回。
3. **退出 Diff / 文件预览，返回提交图**
   - 若当前活动标签页的中央视图为 `CenterView::Diff` 或 `CenterView::FilePreview` → 调用 `show_graph(cx)` 切回 `CenterView::Graph`（同时重置 Blame 与预览缓存）。
4. **退出提交选中 / 对比状态，返回工作区变更视图**
   - 若当前已在 `CenterView::Graph`，但 `selected_commit().is_some()`、`comparison_target().is_some()` 或 `!selected_commits().is_empty()` → 调用 `select_working_tree(cx)` 清空提交选中与对比状态，右侧检查器切回工作区变更面板。

## 4. 尚未接入 `Esc` 的区域

以下交互区域目前仅支持鼠标点击按钮关闭或取消，尚未接入上述 `Esc` 链：

- **仓库文件树搜索框**（`SidebarPanel::FileTree` 下的 `repo_files_search_input`）：未挂载 `SidebarSearch` 或独立的 `Esc` 清空动作。
- **Diff 文件历史面板**（`file_tree_diff.file_history_open`）：仅通过面板关闭按钮关闭，未加入 `CloseDiff` 兜底链。
- **Code Review 评论编辑框**（`review_bar.rs` 中的 `on_cancel_comment`）：仅通过取消按钮退出编辑态。
- **Graph 的 Solo / Hide 过滤横幅**（`graph-solo-banner`）：仅通过横幅关闭按钮或右键菜单退出，未加入 `Esc` 兜底链。

## 5. 现有相关测试

- 命令面板两段式 `Esc`：`crates/app/src/tests/command_palette.rs`（`command_palette_escape_clears_query_then_closes_dialog`）
- Diff 搜索与返回提交图、退出提交详情：`crates/app/src/tests/diff_and_commit.rs`
- 侧边栏右键菜单与侧边栏搜索框 `Esc`：`crates/app/src/tests/sidebar.rs`
- Graph 右键菜单与子菜单 `Esc`：`crates/app/src/tests/commit_graph.rs`
