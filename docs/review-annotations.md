# Code Review 与批注功能现状与操作逻辑

本文档记录 GitHunk 当前版本中 Code Review 批注（Annotation / Comment）功能的整体形态、交互操作逻辑、数据模型、持久化机制及已知局限，便于团队查阅与后续迭代改造。

## 1. 功能定位与代码分布

GitHunk 的批注功能目前作为**本地 Code Review 工作流**的核心组成部分实现，由 **Diff 视图行内展示层** 与 **右侧检查器底部「审阅结论」面板（Review Bar）** 联动协作，并与「活跃度与 Review 统计」月度报表打通。

核心代码分布如下：

| 模块 / 文件 | 职责 |
| --- | --- |
| `crates/review_ledger/src/model.rs` | 定义审阅记录 `ReviewRecord`、草稿 `ReviewDraft`、批注 `ReviewComment`、分支书签 `BranchReviewBookmark` 及枚举（结论、严重级别、分类） |
| `crates/review_ledger/src/store.rs` | 本地持久化存储 `LocalReviewStore`（按月分片存储记录、草稿与书签的原子写入） |
| `crates/review_ledger/src/markdown.rs` | `format_review_markdown`，将审阅记录及批注格式化为结构化 Markdown 意见 |
| `crates/app/src/app/review.rs` | `ReviewWorkspace` 状态管理、审阅上下文解析、批注增删、草稿同步、分支增量审阅与书签推进、保存与导出 |
| `crates/app/src/app/render.rs` | 组装 `ReviewDiffLayer` 并挂载至 Diff 视图；在检查器底部按当前视图决定渲染 Review Bar 或 Commit Box |
| `crates/app/src/ui/diff_viewer.rs` | 将批注投影为 Diff 行内卡片（`DiffAnnotation`）与行号侧栏标记（`DiffGutterMarker`） |
| `crates/app/src/ui/commit_detail/review_bar.rs` | 渲染右侧检查器底部的「审阅结论」面板，包含结论选择、统计标签、总结输入框、批注编辑表单、书签开关及复制/保存按钮 |

---

## 2. 适用范围与进入方式

批注功能仅在存在有效 `ReviewContext` 时启用（详见 `GitHunk::review_context_for_tab`）：

- **单提交审阅（`ReviewTarget::Commit`）**：在提交图谱中选中任意单个提交。
- **范围对比审阅（`ReviewTarget::CommitRange`）**：
  - 在提交图谱中选择两个提交进行对比；
  - 在左侧边栏右键点击本地或远程分支，选择「增量审阅（自上次已审起）」或「相对基准分支审阅…」。
- **工作区模式（`ActiveDiff::Worktree`）**：查看未提交改动时，`review_context` 返回 `None`，Diff 视图不挂载批注层，右侧检查器底部显示 Commit Box 而非 Review Bar。

---

## 3. 端到端操作逻辑

### 3.1 进入审阅上下文

1. 选中单提交、双提交对比或发起分支审阅后，右侧检查器上半部分展示提交详情与改动文件列表，下半部分自动挂载「审阅结论」面板（Review Bar）。
2. Review Bar 与工作区模式下的 Commit Box 共用折叠状态（`dock.commit_box_collapsed`）与可拖拽高度（`dock.commit_box_height`）。
3. 切换审阅目标时，`sync_review_summary` 会自动按 `context.key` 从内存或本地 `drafts.json` 加载对应草稿，并同步「审阅总结」文本框内容。

### 3.2 在 Diff 视图中触发批注

1. 在提交详情文件列表中点击任意文件，打开中央区域的文本 Diff 视图。
2. `render_diff` 通过 `Diff::on_add_annotation` 监听 Diff 组件的添加批注交互（支持单行或选中多行范围，自动区分原文件 `original` 与修改后 `modified` 侧）。
3. 触发后构造 `CommentSelection { path, side, start_line, end_line }` 并调用 `begin_review_comment`：
   - 记录当前待编辑位置 `self.review.pending`；
   - 重置默认严重级别为 **建议（`Suggestion`）**、分类为 **其他（`General`）**；
   - 清空批注输入框并将焦点自动聚焦到输入框。

### 3.3 在右侧 Review Bar 中编写并添加批注

批注表单**不以 Diff 行内弹窗呈现**，而是渲染在右侧检查器底部的 Review Bar 内：

1. 表单顶部展示当前锚定位置，例如 `src/foo.rs · L10–L15`（单行为 `L10`，无行号时显示「文件级」）。
2. 在多行文本框中输入批注正文（正为空时点击提交不会保存，仅重新聚焦输入框）。
3. 选择**严重级别**（2×2 按钮网格）：
   - `阻断`（`Blocker`，红色 `danger`）
   - `一般`（`Major`，黄色 `warning`）
   - `建议`（`Suggestion`，蓝色 `info`，默认）
   - `备注`（`Note`，灰色 `muted_foreground`）
4. 选择**问题分类**（3 列按钮网格）：
   - `缺陷`（`Bug`）、`安全`（`Security`）、`性能`（`Performance`）、`设计`（`Design`）、`风格`（`Style`）、`测试`（`Test`）、`其他`（`General`，默认）。
5. 点击「添加批注」执行 `save_review_comment`：
   - 生成 `ReviewComment` 追加到当前 `ReviewDraft.comments`；
   - 清除 `pending` 状态与输入框内容；
   - 自动将当前草稿持久化到 `drafts.json`。
6. 点击「取消」则丢弃 `pending` 状态并收起表单。

### 3.4 Diff 行内展示与删除

批注写入草稿后，`review_diff_layer` 会将当前审阅目标下带 `start_line` 的批注实时投影回 Diff 视图：

- **行号侧栏标记（Gutter Marker）**：在对应文件的目标侧（`original` / `modified`）起始行显示一个 `8px` 圆形色点，颜色与严重级别一致，悬浮/标签取批注首行文本。
- **行内批注卡片（Inline Annotation）**：在对应起始行下方插入圆角边框卡片，包含严重级别 `Tag`、分类文字、正文内容，以及右上角的「删除批注（×）」按钮。
- **删除批注**：点击卡片右上角 `×` 触发 `delete_review_comment`，从当前草稿移除该批注并重新写入 `drafts.json`。
- **统计联动**：Review Bar 头部徽章实时显示批注总数与「已审 X/Y 文件」进度，展开区域内按严重级别分组展示非零计数。

### 3.5 审阅总结、导出与保存

1. **选择审阅结论**：在 Review Bar 顶部三列按钮中切换 `通过`（`Approved`）、`有意见通过`（`Commented`，默认）、`需修改`（`ChangesRequested`），每次切换立即持久化草稿。
2. **填写审阅总结**：在「审阅总结」多行文本框中输入整体意见，变更会实时同步至内存草稿。
3. **复制 Markdown 意见**：
   - 当草稿包含至少一条批注或非空总结时，底部复制图标按钮可用。
   - 点击后调用 `format_review_markdown` 生成结构化 Markdown（包含仓库名、目标提交/分支范围、结论与各级别计数、总结、按文件分组并按行号排序的批注列表）写入剪贴板。
4. **保存审阅**：
   - 点击「保存审阅」执行 `save_review`，统计当前提交/范围涉及的作者（`reviewees`）、覆盖提交数、增删行数及已审文件进度，构建 `ReviewRecord`。
   - 调用 `LocalReviewStore::save_record` 按月写入记录分片文件。
   - 若处于分支增量审阅上下文且开启了「推进 `<branch>` 审阅书签至 `<oid>`」开关（默认开启），同步更新 `bookmarks.json`。
   - 从内存 `self.review.drafts` 移除当前草稿并清空总结输入框，通知活跃度视图刷新月度报表，并弹出「审阅已保存」提示。

---

## 4. 数据模型与本地持久化

所有本地 Review 数据均由 `LocalReviewStore` 以 JSON 格式原子写入（先写 `.tmp` 并 `sync_all`，再 `rename` 替换）：

- **默认存储目录**：
  - macOS：`~/Library/Application Support/dev.GitHunk/reviews/`
  - Windows：`%APPDATA%\GitHunk\reviews\`
  - 其他 Unix：`~/.githunk/reviews/`
- **文件结构**：
  - `drafts.json`：进行中的审阅草稿列表。草稿键规则为 `commit:<common_dir_sha256_prefix>:<oid>` 或 `range:<common_dir_sha256_prefix>:<base_oid>..<target_oid>`。
  - `bookmarks.json`：分支增量审阅书签，记录各分支上次已审提交 `last_reviewed_oid` 及基准分支。
  - `records-YYYY-MM.json`：已保存的审阅记录，按创建时间的年月分片存储，供「活跃度与 Review 统计 → 报表」按时间范围聚合查询。

---

## 5. 当前实现局限与待改进点

以下为基于当前代码核实的行为特征与已知局限，可作为后续体验优化的清单：

1. **触发与编辑区域分离，且未自动展开面板**
   - 在 Diff 行上触发批注后，编辑框出现在右侧检查器底部的 Review Bar 中，视线需要从代码区跳转至右下角。
   - 若此时右侧检查器（`inspector_collapsed`）或底部 Review Bar（`commit_box_collapsed`）处于折叠状态，`begin_review_comment` 不会自动展开面板，用户可能看不到已打开的批注输入框。
2. **仅支持新增与删除，缺少编辑与状态流转**
   - 已添加的批注在 Diff 卡片上仅提供「删除」操作，暂不支持二次编辑正文、修改严重级别/分类，也不支持切换「已解决（`resolved`）」状态。
3. **数据模型预留字段尚未接入 UI**
   - `ReviewComment` 已定义 `code_excerpt`（代码摘录）、`target_author`（被审作者）、`resolved`（已解决标志）以及无行号的文件级批注；但当前创建批注时 `code_excerpt` 与 `target_author` 均写入 `None`，且 UI 没有提供添加文件级批注的入口。
4. **保存后 Diff 不回显历史批注，且未清理磁盘草稿**
   - `review_diff_layer` 仅从内存 `self.review.drafts` 读取批注，不会加载 `records-YYYY-MM.json` 中已保存的 `ReviewRecord`。点击「保存审阅」后，Diff 中的批注卡片会立刻消失，无法在 Diff 视图中回看历史审阅意见。
   - `save_review` 仅执行了 `self.review.drafts.remove(&context.key)`，未同步调用 `self.review.store.remove_draft(&context.key)`，导致再次切换到同一提交/范围时可能重新从 `drafts.json` 载入已提交过的旧草稿。
5. **多行批注仅锚定在起始行**
   - `CommentSelection` 与 `ReviewComment` 虽然记录了 `start_line` 和 `end_line`，但投影到 Diff 视图（`ReviewAnnotationData`）时仅使用 `start_line` 作为挂载位置，卡片上未展示行号范围（如 `L10–L15`）。
6. **暂不支持工作区（Working Tree）批注**
   - 在提交前自审工作区改动时无法使用批注功能。
