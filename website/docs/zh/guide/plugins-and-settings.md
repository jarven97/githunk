# 插件、设置与快捷键

GitHunk 采用统一的插件入口（`githunk-plugin-api`），让内置面板、远程传输、Forge 集成与可选组件共享相同的注册与生命周期。

## 内置模块与插件

| 插件 / 模块 | Crate | 核心职责 | WebAssembly |
| --- | --- | --- | --- |
| Activity | `githunk-plugin-activity` | 跨仓库提交扫描、二进制缓存、热力图、统计图表、月度报告与独立设置页 | 支持 |
| Terminal | `githunk-plugin-terminal` + `githunk-plugin-terminal-pty` | 多标签内嵌终端 UI（桌面端为 `alacritty_terminal` OS PTY，Web 端为命令执行器） | UI 支持；PTY 仅桌面 |
| Log Panel | `githunk-plugin-log-panel` | 底部控制台面板（Repo Log、App Log、Reflog 与终端标签宿主桥接） | 支持 |
| Code Review | `githunk-plugin-review-*` | 持久化审阅账本（`review_ledger`）、行内审阅卡片、Inspector 区段、月报合并与 Markdown 导出 | 支持 |
| Remote SSH / WS | `githunk-plugin-remote-*` | 零端口 SSH stdio-to-UDS 隧道、WebSocket RPC 客户端与远程连接对话框 | 客户端支持；SSH 仅原生 |
| Forge（GitHub / GitLab） | `githunk-plugin-forge-*` | OAuth PKCE / PAT 认证、PR/MR 与 Issues 查看、`#123` / `!45` autolink 与免克隆 VFS 后端 | 无头 API/VFS |
| Desktop Pet | `githunk-plugin-pet` | 可选的自由漫游或状态栏桌宠，响应提交与专注状态 | 支持 |

## 插件设置隔离

每个插件通过 `SettingsStore` 管理自己的数据结构与默认值，全局 `AppSettings` 统一将各插件数据序列化至 `settings.json` 的 `plugins["<id>"]` 中，避免 `githunk-ui` 与具体插件耦合。

在**设置 → 插件**中启用或禁用插件时，工作台会动态更新视图可见性、命令注册与导航标签，无需重启应用。

## 信息架构与日常导航

GitHunk 采用连续的三列可调整宽度布局：

- **左侧边栏**：独立可折叠的 **Local**、**Remote**、**Tags**、**Stashes**、**Worktrees**、**Submodules** 分组。
- **中央区域**：默认展示提交历史图谱；选中文件后切换至原生可变高 **Diff 查看器**、只读**文件预览**或三模式**冲突编辑器**。
- **右侧检查器**：展示变更文件树与提交面板；选中提交或双提交比较时展示元信息与 **A → B** 变更明细。
- **Hub 固定标签**：承载**工作区（Workspaces）**与嵌入式 **Activity**。

## 命令面板与快捷键

- 按 `Cmd/Ctrl + K` 打开命令面板（`githunk-command-palette`），支持 MRU 排序、异步惰性文件源与模糊匹配。
- 提交搜索在完整提交图谱中实时匹配、高亮并滚动定位，不过滤或重排图谱拓扑。
- 快捷键可在**设置 → 快捷键**中自定义，并持久化到配置目录的 `keymap.json`。
