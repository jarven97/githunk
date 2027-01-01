# UI、原生 Diff 与性能设计

所有 UI crate 统一通过 `gpui-kit 1.2.0`（`gpui-pre`、`component`、`assets`、`syntect`）使用 GPUI，采用语义主题 token、`rem` 尺寸体系以及 `rust-i18n` 多语言机制（所有 crate 的 `en.yml` 与 `zh-CN.yml` key 保持 1:1 一致）。

## 可复用纯 UI 积木

| Crate | 用途 |
| --- | --- |
| `githunk-diff` | 依赖 `githunk-util`、`githunk-executor` 与 `gpui-kit` 的可变高虚拟化 Diff 组件：工具栏、概览尺、搜索、Viewport、Markdown Diff、Image Diff、可实时编辑双缓冲 Scratch Compare、三模式冲突编辑器以及无头文档/投影/选区引擎。 |
| `githunk-commit-graph` | 虚拟化提交历史图谱组件，支持列拖拽排序、作者筛选、引用折叠栈、延迟悬停提示与搜索高亮。 |
| `githunk-file-tree` | 纯 UI 文件树与列表组件，支持 Tree ↔ List 切换、零分配自然排序、搜索与语言图标。 |
| `githunk-command-palette` | 通用命令与文件搜索面板，支持 `PaletteLazySource`、MRU 排序、VS Code 词边界模糊匹配以及内嵌/弹窗双模式。 |
| `githunk-comment-ui` | 跨插件共享的审阅与 PR/MR 评论卡片与讨论线程组件。 |
| `githunk-theme` | 内置明/暗配色主题注册、主题编辑工作室与外部主题发现。 |
| `githunk-motion` | 统一动效曲线、滚动条过渡与交互动画原语。 |

## Diff 与提交工作流核心设计

- **原生 Diff 引擎**：`githunk-core` 使用 `gix-imara-diff 0.3.4` 计算结构化 diff；`githunk-diff` 独立负责虚拟化渲染、实时双缓冲编辑与选区。
- **零闪烁统一语法高亮**：桌面端与 WebAssembly 端统一在 `githunk-diff`（`SyntaxHighlighter`）中使用纯 Rust **`syntect` + `two-face`**。小文件在 `< 1ms` 内同步上色；大文件首帧通过 `LocalFallbackHighlighter` 仅对可见 128 行分块即时上色，同时向 `GithunkExecutorPool::Compute` 派发去重的全文件解析任务，若可见行颜色未变化则静默替换缓存不触发重绘。
- **单/多文件平滑视口锚定**：在单文件与多文件 Diff 视图间切换时捕获并恢复 `DiffViewportAnchor`（文件路径、侧别、行号与像素偏移），避免代码块跳动偏移。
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
