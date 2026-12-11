# Code Review 交互重构与导出设计方案

> 状态：Draft · 更新日期：2026-12-06  
> 关联模块：`crates/review_ledger`、`crates/activity`、`crates/app/src/app/review.rs`、`crates/app/src/app/tabs.rs`、`crates/app/src/ui/commit_detail/review_bar.rs`、`crates/app/src/ui/diff_viewer.rs`

## 1. 背景与当前痛点

GitHunk 目前已经具备较完整的本地评审数据底座（`LocalReviewStore`、`ReviewDraft`、`ReviewRecord`、`BranchReviewBookmark` 与 `format_review_markdown`），但在实际日常评审中存在以下显著体验瓶颈：

1. **窄侧栏承载过重表单**：`crates/app/src/ui/commit_detail/review_bar.rs` 将 `verdict_grid`（3 按钮）、`summary` 输入框、`composer`（评论框 + 4 个严重度按钮 + 7 个分类按钮）和保存/书签按钮全部堆叠在窄侧栏中。点击代码行评论时，视线必须离开 Diff 区并面对大量表单控件。
2. **阅读阶段与收尾阶段耦合**：`Verdict` 和 `Summary` 只在评审结束时填写一次，却长期占用侧栏核心空间；同时缺少专门的“评论导航列表”，无法快速在已写评论之间跳转。
3. **Markdown 导出缺少代码块与历史单条导出**：`crates/review_ledger/src/markdown.rs` 已预留 `code_excerpt` 渲染逻辑，但 `crates/app/src/app/review.rs` 保存评论时将其置为 `None`；且目前只支持在保存前的草稿栏复制到剪贴板，无法对已保存的每一条历史 `ReviewRecord` 单独导出 `.md` 文件。
4. **评审后无法回看或快速恢复现场**：
   - `save_review` 保存后会清空草稿，仓库 Commit 历史和 Diff 视图不会回显历史评审结论与评论。
   - 在 `Activity → 月度报告` 点击某条评审卡片跳转回仓库时，`crates/app/src/app/tabs.rs` 的 `open_review_record_target` 忽略了 `first_path`，且对于 `CommitRange` 仅定位到 `target_oid` 单个 Commit，没有恢复双端对比范围与上次的评审内容。

## 2. 设计目标与核心原则

参考 `local-review`、`Reviewable`、`GitButler (Butler Review)`、`Graphite`、`Kaleidoscope` 等工具的最佳实践，结合 GitHunk 现有的 `gpui-kit` 组件体系，确立四项核心原则：

- **Diff 优先**：阅读代码时把主区域留给 Diff，消除常驻重表单。
- **就地留评、零摩擦提交**：在代码行正下方就地展开评论输入框，默认带合理预设，`Cmd+Enter` 即写即存。
- **收尾集中、状态可回溯**：将结论、总结、增量书签、导出与保存统一收进 Finish Review Popover；点击历史评审记录可一键恢复完整评审现场。
- **高质量可分享产出**：每一条评审结果（进行中或历史记录）均可一键复制或导出包含代码块的规范 Markdown 文档。

## 3. 整体信息架构

将原 `review_bar.rs` 的职责拆解为 4 个协同模块：

| 模块 | 位置 | 核心职责 | 复用 `gpui-kit` 组件 |
| :--- | :--- | :--- | :--- |
| **顶部 Review Banner** | Diff 主视图顶部（固定 `h_9`） | 显示评审模式/范围、已读文件进度、问题计数、导出下拉与「完成评审」主按钮 | `h_flex`、`Tag`、`DropdownButton`、`Button` |
| **Diff 行内评论** | 代码行下方（就地展开） | 行内新建/编辑评论、渲染已写评论卡片、折叠已解决项 | `Textarea`、`DropdownButton`、`Tag`、`Icon` |
| **侧栏评审导航** | 检视侧栏（替换原 `review_bar`） | 文件已读勾选清单 + 评论导航列表（按严重度/状态过滤，点击定位代码行） | `TabBar::segmented`、`ScrollableElement` |
| **Finish Review Popover** | 顶部「完成评审」按钮下方弹出 | 选 Verdict、写 Summary、推进书签、更新/新建策略、复制与导出 `.md`、保存 | `Popover`、`Textarea`、`Button`、`Tag` |

## 4. 核心模块详细设计

### 4.1 顶部 Review Banner

**展示条件**：当处于单 Commit 评审、CommitRange 对比评审、分支增量评审或历史评审回放状态时，固定展示于 Diff 视图顶部（高度 `36px` / `h_9`，底部分割线 `border_b_1`）。

**布局结构（左 / 中 / 右）**：

- **左侧 — 评审上下文**：
  - 模式 `Tag`：`提交评审` / `分支增量` / `范围评审` / `历史回放`。
  - 范围描述：例如 `feat/review-ux → main` 或 `a1b2c3d..e4f5g6h`。
  - 增量提示（可选）：当基于 `BranchReviewBookmark` 启动增量评审时，显示轻提示 `上次审至 a1b2c3d`。
- **中部 — 进度与问题汇总**：
  - 文件进度：`4/12 文件` + 紧凑进度条。
  - 问题计数胶囊（仅数量 > 0 时渲染）：阻断（`colors.danger`）、一般（`colors.warning`）、建议（`colors.info`）。点击某类胶囊可直接切到侧栏「评论」Tab 并启用对应严重度筛选。
- **右侧 — 高频动作**：
  - `已读 (V)` 按钮：切换当前文件已读状态；标记已读后自动跳至下一个未读文件。
  - `导出` `DropdownButton`：
    - `复制 Markdown`
    - `导出为 .md 文件…`
  - `完成评审` 主按钮（`Button::primary()`）：附带未提交评论数量角标，点击展开 **Finish Review Popover**。

### 4.2 Diff 行内评论（Inline Composer & Comment Card）

#### 触发与范围选择
- 鼠标悬停 Diff 行号槽时显示 `+` 图标：
  - 单击：选中单行并就地展开评论框。
  - `Shift + 单击` 或拖拽行号：选中多行范围（`L42–L48`）并展开评论框。
- 键盘选中行后按 `C` 同样可就地展开评论框。

#### 行内编辑器（Inline Composer）
紧贴目标代码行下方插入卡片（`rounded_md`、`border_1`、`colors.info.opacity(0.45)`、`bg(colors.background)`）：

1. **顶栏（单行紧凑元数据）**：
   - 行号范围标签（如 `L42–L48`）或 `文件级评论`。
   - **严重度选择器**：紧凑 `DropdownButton`（带颜色圆点），默认 `建议（Suggestion）`。
   - **分类选择器**：紧凑 `DropdownButton`，默认 `General`。
   - 目标：无需任何前置点击即可直接输入正文。
2. **输入区**：
   - `Textarea` 自动聚焦，高度自适应（最小 3 行）。
   - `Cmd + Enter`（Windows/Linux `Ctrl + Enter`）直接保存，`Esc` 取消。
3. **底栏**：
   - 左侧轻提示：`已附带 N 行代码片段`（可点击切换是否包含上下文行）。
   - 右侧：`取消`（ghost）+ `添加评论` / `更新评论`（primary）。

#### 行内评论展示卡片（Inline Comment Card）
基于 `crates/app/src/ui/diff_viewer.rs` 已有的行投影（`review-comment:{id}`）扩展：

- 左侧 3px 严重度色条 + 顶部信息行（严重度 Tag、分类 Tag、行号范围、创建时间）+ 正文内容。
- Hover 时右上角显示操作图标：
  - **编辑**：就地切回 Inline Composer 修改正文、严重度与分类。
  - **标记已解决（Resolve）**：切换 `comment.resolved`；已解决的评论自动折叠为单行摘要条，点击可展开，减少遮挡代码。
  - **删除**：移除该评论并立即持久化草稿。

### 4.3 侧栏评审导航（Comments & Files Navigator）

替换原 `review_bar.rs` 中的常驻表单区域，将侧栏改造为纯阅读导航工具，通过 `TabBar::segmented()` 在两个视图间切换：

1. **文件清单（Files）**：
   - 每个变更文件左侧带已读勾选框，右侧显示该文件的未解决评论数徽章。
   - 支持一键折叠常见生成文件（如 `Cargo.lock`、`package-lock.json`、`*.min.js`）。
   - 支持快捷筛选：`全部` / `未读` / `有评论`。
2. **评论导航（Comments）**：
   - 顶部紧凑过滤条：`全部` / `未解决` / `阻断` / `一般`。
   - 按文件路径分组列出本次评审的全部评论（显示行号、严重度色点、首行预览与已解决状态）。
   - **点击任意评论**：自动切换对应文件并将 Diff 视图平滑滚动定位到该评论所在行。

### 4.4 Finish Review Popover

点击顶部 Review Banner 右侧「完成评审」后弹出（宽度 `380px–420px`）：

1. **评审结论（Verdict）**：3 列分段按钮（`通过` / `有意见通过` / `需修改`）。
   - 智能默认策略（仅在用户尚未手动切换过 Verdict 时生效）：存在未解决 `Blocker` 默认选中「需修改」；存在其他评论默认「有意见通过」；无评论默认「通过」。
2. **评审总结（Summary）**：多行 `Textarea`，实时自动同步草稿。
3. **统计与范围摘要**：一行紧凑展示 `已读 X/Y 文件 · 阻断 A / 一般 B / 建议 C`。
4. **增量书签开关**：分支增量评审模式下展示 `推进书签 {branch} → {short_oid}` 复选框。
5. **历史记录防重保护**：若当前会话由历史 `ReviewRecord` 恢复而来，展示提交方式切换：
   - `更新原评审记录`（默认，复用原 `record.id` 执行覆盖写入）
   - `另存为新评审`（生成新 `ledger_id`）
6. **底部操作栏**：
   - 左侧：`复制 MD`（图标按钮）、`导出 .md`（图标/紧凑按钮）。
   - 右侧：`保存评审` / `更新评审`（primary，支持 `Cmd + Enter`）。

## 5. 带代码块的 Markdown 导出设计

### 5.1 代码片段自动捕获（`code_excerpt`）

解决当前 `review.rs` 将 `code_excerpt` 置为 `None` 的问题：

- **捕获时机**：创建或更新行内评论时，由 Diff 视图层根据 `(path, side, start_line, end_line)` 同步提取代码片段并写入 `ReviewComment.code_excerpt`。
- **提取规则**：
  - 优先提取被选中的行区间（`start_line..=end_line`），并附带前后各 2 行上下文（默认上限 24 行，超出时保留首尾并插入省略提示，避免导出文件过度膨胀）。
  - 如果选区包含 Diff 增删行，保留行首 `+` / `-` / 空格前缀，便于以 `diff` 代码块直观呈现改动前后对比；如果选区全为上下文行或文件级预览，则保存纯源码并使用对应语言语法高亮。
  - 同步尝试填充 `ReviewComment.target_author`（单 Commit 直接取 Commit 作者；CommitRange 可取目标 Commit 或后续扩展 blame 作者）。
- **语言识别增强**：扩展 `crates/review_ledger/src/markdown.rs` 中的 `fence_language`，补充 `c`、`h`、`cpp`、`hpp`、`swift`、`java`、`kt`、`css`、`scss`、`html`、`vue`、`sql`、`proto`、`xml`、`dockerfile` 等常见后缀。

### 5.2 导出 Markdown 模板规范

导出内容采用清晰、可直接粘贴到 GitHub / GitLab / 飞书 / 钉钉 / Notion 或直接喂给 Coding Agent 的结构：

```markdown
# Code Review — `githunk` (`feat/review-ux`: `a1b2c3d..e4f5g6h`)

- **结论**：需修改（阻断 1 · 一般 1 · 建议 1 · 备注 0）
- **评审人**：Jarven
- **作者**：Alice
- **评审时间**：2026-12-06 16:45
- **覆盖范围**：12/12 文件 · 4 commits（+340 / -88）

## 总体意见
整体架构清晰，行内评论交互顺畅；历史记录回放后再次保存存在重复写入问题，建议先修复阻断项。

## `crates/app/src/app/review.rs`

### 1. [阻断][Bug] L552–L558（@Alice）
回放历史评审后再次保存会生成新的 `ledger_id`，导致月度报告中出现重复统计。建议在恢复历史记录时透传 `editing_record_id`，保存时执行 upsert。

```diff
  // crates/app/src/app/review.rs:552-558
  pub(crate) fn save_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
-     let record = self.build_record(&context, &draft, cx);
+     let record = self.build_record_with_id(&context, &draft, self.review.editing_record_id.clone(), cx);
      if let Err(error) = self.review.store.save_record(&record) {
```
```

### 5.3 全入口支持单条导出

1. **评审进行中（仓库视图）**：
   - 顶部 Review Banner 的 `导出` 下拉菜单；
   - Finish Review Popover 底部操作栏。
   - 均支持「复制 Markdown」与「导出 `.md` 文件」（复用 `cx.prompt_for_new_path` 弹出系统保存框，默认文件名：`review-{repo}-{target_short}-{YYYYMMDD}.md`）。
2. **历史评审记录（Activity 视图）**：
   - 在 `crates/activity/src/monthly_report.rs` 的 `render_review_list` 每张评审卡片右上角增加两个独立图标按钮（阻止冒泡，不触发卡片跳转）：
     - **复制 Markdown**：直接调用 `format_review_markdown(record)` 写入剪贴板并弹 Toast。
     - **导出 `.md` 文件**：调用 `on_export_file` 保存该条评审的独立 `.md` 文件。

## 6. 历史评审一键恢复与回看机制

解决“评审完成后历史里看不到、点回去无法还原现场”的问题：

### 6.1 点击评审卡片恢复完整现场
升级 `crates/app/src/app/tabs.rs` 中的 `open_review_record_target(record, first_path, window, cx)`：

1. **恢复目标仓库与异步挂起**：
   - 若目标仓库已打开，直接激活该 Tab；若未打开，调用 `open_repository` 并将 `(tab_id, record, first_path)` 存入 `pending_review_restore`，待历史加载完毕后自动执行恢复（与 `pending_reveal` 同模式）。
2. **恢复完整评审范围**：
   - `ReviewTarget::Commit { oid }`：选中并定位该 Commit。
   - `ReviewTarget::CommitRange { base_oid, target_oid, branch_name }`：清除旧选择后依次调用 `select_commit_for_comparison(base_oid)` 与 `select_commit_for_comparison(target_oid)` 还原双端对比视图，并恢复 `BranchReviewContext`。
3. **回填评审状态**：
   - 将 `record.verdict`、`record.summary`、`record.comments`、`record.viewed_files` 回填至 `ReviewWorkspace` 对应 `ReviewDraft`，同时记录 `editing_record_id = Some(record.id.clone())`。
   - 顶部 Review Banner 显示「历史回放」徽章，Diff 视图立即渲染全部历史行内评论。
4. **自动定位首个评论文件**：
   - 接入 `monthly_report.rs` 已传入的 `first_path`，自动选中该文件并滚动到第一条评论所在行。

### 6.2 防重复保存与数据兼容
- `ReviewRecord` 新增向后兼容字段：
  ```rust
  #[serde(default)]
  pub viewed_files: Vec<String>,
  ```
- `LocalReviewStore::save_record` 支持按 `record.id` 覆盖更新（保留 `created_at`，刷新 `updated_at`），避免历史回看微调后产生重复账目。

## 7. 键盘快捷键闭环

| 快捷键 | 作用域 | 行为 |
| :--- | :--- | :--- |
| `C` | Diff 视图 | 在当前聚焦行就地展开 Inline Composer |
| `Cmd + Enter` | Inline Composer / Finish Popover | 提交当前评论 / 保存评审 |
| `Esc` | Inline Composer / Finish Popover | 取消编辑 / 关闭浮层 |
| `V` | Diff 视图 | 切换当前文件已读状态；标记已读时自动跳至下一个未读文件 |
| `J` / `K` | 评审模式 | 切换到下一个 / 上一个变更文件 |
| `N` / `P` | 评审模式 | 跳转到下一条 / 上一条评审评论 |
| `Cmd + Shift + E` | 评审模式 | 导出当前评审为 `.md` 文件 |

## 8. 代码模块变更清单

| Crate / 文件 | 主要变更内容 |
| :--- | :--- |
| `crates/review_ledger/src/model.rs` | `ReviewRecord` 增加 `#[serde(default)] pub viewed_files: Vec<String>` |
| `crates/review_ledger/src/store.rs` | 确保 `save_record` 按 `id` 幂等覆盖（upsert） |
| `crates/review_ledger/src/markdown.rs` | 丰富导出元数据头（评审人/作者/时间/文件覆盖率）、支持 `diff` 代码块与扩展语言映射 |
| `crates/activity/src/monthly_report.rs` | 评审卡片右上角增加「复制 MD」「导出 `.md`」按钮，展开完整评论预览 |
| `crates/app/src/app/review.rs` | 增加 `editing_record_id`、`code_excerpt` 捕获、`restore_review_record`、`export_review_markdown_file`、编辑/解决评论方法 |
| `crates/app/src/app/tabs.rs` | 升级 `open_review_record_target` 接入 `first_path`、`CommitRange` 恢复与 `pending_review_restore` |
| `crates/app/src/ui/diff_viewer.rs` | 支持行号 `+` 触发、多行拖选/Shift 选区、就地 Inline Composer 与评论卡片编辑/折叠已解决 |
| `crates/app/src/ui/commit_detail/review_bar.rs` | 拆分为顶部 `review_banner.rs`、弹出式 `finish_review_popover.rs` 与侧栏评论导航 `review_navigator.rs` |

## 9. 分阶段实施路线

### Phase 1：数据层增强 + 带代码块 Markdown 导出 + 历史一键恢复
- [ ] `ReviewRecord` 新增 `viewed_files`，`LocalReviewStore::save_record` 支持按 `id` 更新。
- [ ] `review.rs` 在添加/编辑评论时自动捕获 Diff 代码片段写入 `code_excerpt` 并填充 `target_author`。
- [ ] 升级 `format_review_markdown`（元数据头 + `diff`/语言围栏代码块）。
- [ ] Activity 评审卡片增加单条「复制 MD」「导出 `.md`」按钮。
- [ ] 升级 `open_review_record_target` 实现 Commit/CommitRange、评论、总结、已读文件与首个评论文件的一键恢复（含异步加载挂起恢复）。

### Phase 2：顶部 Review Banner + Finish Review Popover
- [ ] 新增顶部 `ReviewBanner` 组件（模式徽章、进度、问题计数、导出下拉、「完成评审」入口）。
- [ ] 新增 `FinishReviewPopover`（智能默认 Verdict、Summary、书签开关、更新/另存切换、复制与导出 `.md`、保存）。
- [ ] 清理原 `review_bar.rs` 中的常驻 `verdict_grid` 与 `summary` 输入框。

### Phase 3：Diff 行内评论 + 侧栏评论导航 + 键盘流
- [ ] 在 `diff_viewer.rs` 实现行号 `+` 入口、多行选区、就地 `InlineComposer`、行内编辑与已解决折叠。
- [ ] 将侧栏评审面板重构为「文件已读清单 + 评论导航列表」，支持按严重度/状态过滤与点击跳转。
- [ ] 接入 `C` / `V` / `J` / `K` / `N` / `P` / `Cmd+Enter` / `Esc` 快捷键闭环。
