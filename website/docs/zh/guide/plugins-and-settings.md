# 插件、设置与快捷键

GitHunk 采用统一的插件入口（`githunk-plugin-api`），让内置面板、远程传输、Forge 集成与可选组件共享相同的注册与生命周期。

## 内置模块与插件

| 插件 / 模块 | Crate | 核心职责 | WebAssembly |
| --- | --- | --- | --- |
| Activity | `githunk-plugin-activity` | 跨仓库提交扫描、二进制缓存、热力图、统计图表、月度报告与独立设置页 | 支持 |
| Git CLI | `githunk-plugin-git-cli` | 集成到工作台的内置 Git CLI 子命令（`show`、`blame`、`log`、`ws`） | 支持 |
| Terminal | `githunk-plugin-terminal` + `githunk-plugin-terminal-pty` | 多标签分屏内嵌终端 UI（OSC 133 标记、搜索、路径/链接跳转、桌面端 `alacritty_terminal` OS PTY、Remote-SSH 流式 PTY 与 Web 端命令执行器） | UI 支持；本地 PTY 仅桌面 |
| Log Panel | `githunk-plugin-log-panel` | 底部控制台面板（Repo Log、App Log、Reflog 与终端标签宿主桥接） | 支持 |
| Code Review | `githunk-plugin-review-*` | 持久化审阅账本（`review_ledger`）、行内审阅卡片、Inspector 区段、月报合并与 Markdown 导出 | 支持 |
| Remote SSH / WS | `githunk-plugin-remote-*` | 零端口 SSH stdio-to-UDS 隧道、WebSocket RPC 客户端、远端流式 PTY 与远程连接对话框 | 客户端支持；SSH 仅原生 |
| Forge（GitHub / GitLab） | `githunk-plugin-forge-*` | OAuth PKCE / PAT 认证、PR/MR 与 Issues 查看、提交作者头像解析、`#123` / `!45` autolink 与免克隆 VFS 后端 | 无头 API/VFS |
| Desktop Pet | `githunk-plugin-pet` | 可选的自由漫游或状态栏桌宠，响应提交与专注状态 | 支持 |

## 设置页结构与插件配置隔离

每个插件通过 `SettingsStore` 管理自己的数据结构与默认值，全局 `AppSettings` 统一将各插件数据序列化至 `settings.json` 的 `plugins["<id>"]` 中，避免 `githunk-ui` 与具体插件耦合。

设置页面按 **通用（General）**、**外观（Appearance，内置明/暗配色主题、主题工作室、外部主题发现与字体设置）**、**仓库（Repository）**、各功能/插件专属设置页（每页内置实时启用/禁用开关，不再单设独立的「插件」页）以及 **快捷键（Shortcuts）** 组织；切换功能开关后会即时更新视图可见性、命令注册与导航标签，无需重启应用。

## 信息架构与日常导航

GitHunk 采用连续的三列可调整宽度布局：

- **左侧边栏**：独立可折叠的 **Local**、**Remote**、**Tags**、**Stashes**、**Worktrees**、**Submodules** 分组。
- **中央区域**：默认展示提交历史图谱；选中文件后切换至原生可变高 **Diff 查看器**、可编辑**文件预览**（保存时保留原始文本编码）或三模式**冲突编辑器**；另可随时打开独立的可实时编辑双栏 **Scratch Compare** 对比窗口。
- **右侧检查器**：展示变更文件树与提交面板；选中提交或双提交比较时展示元信息与 **A → B** 变更明细。
- **Hub 固定标签**：承载**工作区（Workspaces）**与嵌入式 **Activity**。

## 命令面板与快捷键

- 按 `Cmd/Ctrl + K` 打开命令面板（`githunk-command-palette`），支持 MRU 排序、异步惰性文件源与模糊匹配。
- 提交搜索在完整提交图谱中实时匹配、高亮并滚动定位，不过滤或重排图谱拓扑。
- 快捷键可在**设置 → 快捷键**中自定义，并持久化到配置目录的 `keymap.json`。
