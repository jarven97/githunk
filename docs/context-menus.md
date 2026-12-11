# 右键菜单行为规范（Context Menus）

本文档记录 GitHunk 中各区域的右键菜单触发入口、统一复用规则及菜单项结构，便于后续迭代保持交互一致性。

## 核心一致性原则

1. **同一分支在任意入口右键菜单完全一致**：
   - 左侧栏「分支」面板中的本地分支 / 远程分支行
   - Graph 视图「分支栏（Ref）」的分支徽章及多引用展开下拉项
   - Graph 视图中指向该分支顶端的提交行（Graph Line / Description / Date / Author / Commit 列）
   - 上述三处统一通过 `ui::sidebar::build_unified_ref_context_menu`（内部调用 `ui::commit_menu::build_ref_menu` + `append_branch_review_menu`）构建，保证菜单项、禁用状态和快捷键行为 100% 同步。
2. **同一储藏（Stash）在左侧栏与 Graph 视图菜单一致**：
   - 统一通过 `ui::sidebar::build_stash_context_menu` 构建（应用、恢复、丢弃）。
3. **同一标签（Tag）在左侧栏与 Graph 视图菜单一致**：
   - 统一通过 `ui::commit_menu::build_ref_menu(..., RefMenuTarget::Tag(_))` 构建（推送标签、检出、创建分支、删除等）。

---

## 各区域右键菜单一览

### 1. 分支右键菜单（本地分支 / 远程分支）
- **触发位置**：左侧栏本地/远程分支、Graph 分支栏徽章、Graph 分支展开浮层、Graph 分支顶端提交行
- **实现位置**：`crates/app/src/ui/commit_menu/ref_menus.rs`、`crates/app/src/ui/sidebar/menu.rs`
- **主要菜单项**：
  - **本地分支**：检出分支、拉取（快进/合并/变基）、推送、设置上游、合并到当前分支、变基到当前分支、创建分支、重命名、复制分支名、仅显示（Solo）/ 隐藏（Hide）、删除分支、分支评审书签（增量评审 / 与基准对比 / 清除书签）。
  - **远程分支**：检出并跟踪、合并到当前分支、变基到当前分支、创建分支、复制分支名、仅显示（Solo）/ 隐藏（Hide）、删除远程分支、分支评审书签。

### 2. 普通提交右键菜单（无分支指向的提交行）
- **触发位置**：Graph 视图中未挂载分支徽章的提交行
- **实现位置**：`crates/app/src/ui/commit_menu/mod.rs`（`commit_menu::build`）
- **主要菜单项**：检出提交、创建分支、创建标签、遴选（Cherry-pick）、还原（Revert）、重置当前分支到此提交（Soft / Mixed / Hard）、与工作区对比、复制 SHA / 提交信息。

### 3. 工作区（WIP / 未提交变更）节点右键菜单
- **触发位置**：Graph 视图顶部未提交变更行
- **实现位置**：`crates/app/src/ui/commit_graph/mod.rs`（`working_tree_context_menu`）
- **主要菜单项**：储藏全部变更、全部暂存、全部取消暂存、丢弃全部未暂存变更。

### 4. 储藏（Stash）右键菜单
- **触发位置**：左侧栏「储藏」面板条目、Graph 视图储藏节点行
- **实现位置**：`crates/app/src/ui/sidebar/menu.rs`（`build_stash_context_menu`）
- **主要菜单项**：应用储藏（Apply）、恢复并删除储藏（Pop）、丢弃储藏（Drop）。

### 5. 标签（Tag）右键菜单
- **触发位置**：左侧栏「标签」面板条目、Graph 视图分支栏标签徽章
- **实现位置**：`crates/app/src/ui/commit_menu/ref_menus.rs`（`build_tag_menu`）
- **主要菜单项**：推送标签到远程、检出标签、从此标签创建分支、复制标签名、删除本地/远程标签。

### 6. 远程仓库分组 / 远程主机右键菜单
- **触发位置**：左侧栏「远程」折叠标题、远程主机节点（如 `origin`）
- **实现位置**：`crates/app/src/ui/sidebar/menu.rs`（`build_sidebar_context_menu`）
- **主要菜单项**：
  - 远程折叠标题：添加远程仓库…
  - 远程主机节点：拉取（Fetch）、编辑远程仓库…、复制 URL、仅显示 / 隐藏该远程、移除远程仓库。

### 7. Graph 表头右键菜单
- **触发位置**：Graph 视图列头（分支 / 图形 / 描述 / 日期 / 作者 / 提交）
- **实现位置**：`crates/app/src/ui/commit_graph/mod.rs`
- **主要菜单项**：各列显示/隐藏勾选（「描述」列固定显示）、重置列布局。

### 8. 文件树与提交变更文件右键菜单
- **触发位置**：右侧工作区未暂存/已暂存文件、提交详情文件列表、左侧仓库文件树
- **实现位置**：`crates/app/src/ui/commit_detail/files_section.rs`、`crates/file_tree/src/changed_files.rs`、`crates/file_tree/src/repo_files.rs`
- **主要菜单项**：暂存 / 取消暂存 / 丢弃变更（工作区文件）、使用默认应用打开、在 Finder 中显示、复制路径。
