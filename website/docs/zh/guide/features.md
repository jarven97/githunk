# 核心特性

## 多仓库工作区与极低内存占用

- **统一目录打开**：无论选中单个 Git 仓库还是包含多个子仓库的父目录，自动识别并以仓库或工作区打开。
- **Chrome 风格标签组**：通过配色标签组管理多个工作区，配合固定不可关闭的 Hub 标签页快速切换。
- **零常驻缓存回收**：切换或停放非活跃标签时即时释放 `gix` packfile 句柄，切回时透明按需唤醒。

## 提交图谱与分支工作流

- 由进程内 `gix`（gitoxide）驱动的高性能提交图谱。
- 左侧边栏独立呈现 **Local**、**Remote**、**Tags**、**Stashes**、**Worktrees** 与 **Submodules**。
- 支持实时搜索导航、分支 Solo/筛选、任意双提交 A→B 对比、单文件历史与 Blame。

## 代码审阅与内联冲突解决

- 桌面端与 WebAssembly 端统一采用纯 Rust **syntect** + **two-face** 语法高亮，配合首帧局部上色与 `GithunkExecutor` Compute 线程池异步解析，彻底消除闪烁。
- 支持单文件 ↔ 多文件 Diff 平滑视口锚定切换，以及可实时编辑双栏 **Scratch Compare** 对比窗口。
- 支持 Hunk / 行级暂存与丢弃，内置可撤销/保存的内联冲突编辑器。
- 持久化 **审阅账本（Review Ledger）**，记录代码摘录、评论状态并支持一键导出 Markdown。

## 微内核插件体系

- **GitHub & GitLab Forge**：支持 OAuth / PAT 登录、PR/MR 与 Issues 浏览、审阅账本推送及 `#123` / `!45` 自动链接。
- **Activity 活动与月度报告**：跨仓库提交热力图、趋势图表、作者别名合并与二进制磁盘缓存。
- **内嵌终端与命令面板**：基于 `alacritty_terminal` 的多标签分屏 PTY 终端（支持 OSC 133 命令标记、终端内搜索与 Remote-SSH 流式 PTY）与按 MRU 排序的全局命令面板。
- **桌面伴侣（Desktop Pet）**：支持透明浮窗与状态栏停靠，响应 Git 活动、专注计时与每日作息。
