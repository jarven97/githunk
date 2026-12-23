# UI、原生 Diff 与性能设计

所有 UI crate 统一通过 `gpui-kit 1.1.0`（`gpui-pre`、`component`、`assets`）使用 GPUI，采用语义主题 token、`rem` 尺寸体系以及 `rust-i18n` 多语言机制（所有 crate 的 `en.yml` 与 `zh-CN.yml` key 保持 1:1 一致）。

## 可复用纯 UI 积木

| Crate | 用途 |
| --- | --- |
| `githunk-diff` | 仅依赖 `githunk-util` 与 `gpui-kit` 的可变高虚拟化 Diff 组件：工具栏、概览尺、搜索、Viewport、Markdown Diff、Image Diff、三模式冲突编辑器以及无头文档/投影/选区引擎。 |
| `githunk-commit-graph` | 虚拟化提交历史图谱组件，支持列拖拽排序、作者筛选、引用折叠栈、延迟悬停提示与搜索高亮。 |
| `githunk-file-tree` | 纯 UI 文件树与列表组件，支持 Tree ↔ List 切换、零分配自然排序、搜索与语言图标。 |
| `githunk-command-palette` | 通用命令与文件搜索面板，支持 `PaletteLazySource`、MRU 排序、VS Code 词边界模糊匹配以及内嵌/弹窗双模式。 |
| `githunk-comment-ui` | 跨插件共享的审阅与 PR/MR 评论卡片与讨论线程组件。 |

## Diff 与提交工作流核心设计

- **原生 Diff 引擎**：`githunk-core` 使用 `gix-imara-diff 0.3.4` 计算结构化 diff；`githunk-diff` 独立负责虚拟化渲染与选区。
- **语法高亮**：`tree-sitter`（含 `arborium-vue` 与 `arborium-scss`）集中在 `githunk-ui/src/syntax.rs` 注册，`githunk-workbench` 不直接依赖 `tree-sitter`。
- **非破坏性图谱搜索**：提交搜索在完整提交图谱中匹配、高亮并定位选中提交，不隐藏或重排图谱。
- **显式 A → B 比较**：双提交比较明确标注 base 与 target 方向，支持一键交换，并同步展示双方元信息与变更文件树。

## 性能与空闲资源约束

- **空闲零轮询**：不引入高频主线程定时器，文件刷新完全由作用域化的文件监听事件驱动。
- **视图可见性门控**：订阅高频状态的视图（`PetOverlayView`、`PetFloatingWindowView`、`PetStatusBarView`、`PetGrowthCardView`、`ActivityView`）在隐藏时跳过 `cx.notify()`，仅标脏待重新可见时合并刷新。
- **有界可回收缓存**：
  - 非活跃仓库标签默认 `WARM_INACTIVE_REPO_BUDGET = 0`，切换标签时立即 park（有未提交草稿或进行中任务时受保护），释放快照、历史、UI 缓存与 `gix` 句柄。
  - 隐藏的 `ActivityView` 仅标记仓库为脏，避免后台全量扫描，并在超过 `ACTIVITY_VIEW_IDLE_TTL` 后自动释放。
  - 终端高频 PTY 输出按 16ms 帧率合并通知，默认回滚行数上限为 `DEFAULT_SCROLLBACK_LINES = 3_000`。
- **渲染热路径纪律**：顶层 `render` 与同步辅助方法在状态未变化时通过轻量标量/指针键短路，避免重复分配。
