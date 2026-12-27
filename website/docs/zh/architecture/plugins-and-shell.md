# 插件系统与宿主服务

GitHunk 保持**唯一统一插件入口**，不将 Diff 插件与普通插件割裂。内置工作台面板通过独立的宿主服务契约 crate 与 `githunk-workbench` 通信，确保外部插件和 `githunk-ui` 免受内部高频变更影响。

## 三层契约分离

| Crate | 作用域 | 核心职责 |
| --- | --- | --- |
| `githunk-plugin-core` | 零外部依赖 | 无头 `ServiceKey` 与 `ServiceRegistry`，提供 `provide_protected` 跨插件归属保护。 |
| `githunk-plugin-api` | 唯一统一插件入口 | `WorkbenchPlugin`、`PluginHost`、`PluginHandle`、命令/CLI/视图/设置/事件/图标注册表，以及 Diff 渲染器与覆盖层扩展。 |
| `githunk-shell-services` | 内置宿主契约 | 仅在 `githunk-workbench` 与内置面板之间共享的运行时契约（`activity_host`、`activity_report`、`terminal`、`log_panel`、`inspector`、`panel_navigator`）。 |

非宿主 crate（`githunk-ui`、`githunk-plugin-pet`、`githunk-plugin-forge-*`、`githunk-plugin-remote-*`）禁止依赖 `githunk-shell-services`。

## 消除硬编码内置耦合

- `githunk-ui` 与 `githunk-workbench` 使用泛型标识（`AppTabId::Plugin`、`BottomPanelTab::Plugin`、`CommitDetailProps::plugin_section`），不针对具体插件硬编码分支。
- `githunk-plugin-activity` 拥有自身的 `ActivitySettings` 与设置页视图，并自动无损迁移旧版顶层 `activity` 配置。
- `githunk-plugin-review-ledger` 依赖 `githunk-executor` 而非 `githunk-backend`；`githunk-plugin-review-api` 保持完全无头，零 `gpui-kit` 依赖。
- `githunk-plugin-terminal-pty` 与 `githunk-updater` 保持无头原生 crate，GPUI 适配层归属 `apps/desktop/src/terminal_pty_host.rs` 与 `apps/desktop/src/updater_host.rs`。

## 自动化边界审计（`dep-audit`）

运行 `cargo run --locked -p githunk-xtask -- dep-audit` 会直接解析 `cargo metadata --format-version 1 --no-deps` 并校验全部 15 条边界规则：

| 规则 | 约束保障 |
| --- | --- |
| `R1-desktop-isolation` | `apps/desktop` 零 `githunk-diff` 与零直接 `alacritty_terminal` 依赖。 |
| `R2-git-core-purity` | `githunk-git-core` 不依赖 `githunk-backend`。 |
| `R3-backend-purity` | `githunk-backend` 不依赖 `githunk-platform`、`githunk-demo-backend` 或 `githunk-local-backend`。 |
| `R4-review-ledger-purity` | `githunk-plugin-review-ledger` 不依赖 `githunk-backend`。 |
| `R5-plugin-api-isolation` | `githunk-plugin-api` 不依赖 `githunk-shell-services`、`githunk-ui`、`githunk-workbench` 或具体插件。 |
| `R6-shell-services-scope` | `githunk-ui`、`githunk-plugin-pet`、`forge/*`、`remote/*` 不依赖 `githunk-shell-services`。 |
| `R7-demo-backend-scope` | `githunk-demo-backend` 仅作为 `githunk-web` 的常规依赖（其余处仅限 `dev-dependencies`）。 |
| `R8-cross-plugin-family` | 禁止非法跨插件家族依赖（仅允许 `review-remote` → `remote-{client,proto}` 桥接）。 |
| `R9-web-wasm-purity` | `githunk-web` 不得传递引入 `githunk-local-backend`、`githunk-plugin-terminal-pty`、`githunk-git-core` 或 `alacritty_terminal`。 |
| `R10-review-api-headless` | `githunk-plugin-review-api` 零 `gpui-kit`、`githunk-plugin-api`、`githunk-shell-services` 依赖。 |
| `R11-updater-headless` | `githunk-updater` 零 `gpui-kit` 依赖。 |
| `R12-ui-git-core-purity` | `githunk-ui` 不依赖 `githunk-git-core`。 |
| `R13-workbench-tree-sitter-isolation` | `githunk-workbench` 零直接 `tree-sitter` 依赖（语法注册留在 `githunk-ui`）。 |
| `R14-terminal-pty-headless` | `githunk-plugin-terminal-pty` 零 `gpui-kit`、`githunk-plugin-terminal`、`githunk-backend` 依赖。 |
| `R15-workbench-no-plugin-deps` | `githunk-workbench` 不依赖任何内置插件 crate（含 `dev-dependencies`）。 |

同时，`cargo run --locked -p githunk-xtask -- plugin-matrix --offline` 会校验桌面端 `githunk` 与 Web 端 `githunk-web` 共 16 组最小 feature 编译矩阵。
