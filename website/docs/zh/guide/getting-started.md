# 快速开始

GitHunk 运行在 **macOS**、**Windows**、**Linux**（Wayland 与 X11）以及浏览器 **WebAssembly** 端，并在所有平台共享同一套 Rust `AppShell`（`crates/workbench`）。

## 浏览器免安装体验

直接打开 [GitHunk Playground](/zh/playground/){target="_blank" rel="noopener noreferrer"}，即可在不安装任何软件的情况下体验提交图谱、原生 Diff 视图、Hunk 暂存、冲突编辑器、内嵌演示终端与命令面板。

## 桌面端快速上手

1. 前往 [下载](/zh/download) 页面获取对应平台的安装包（`macos-aarch64-dmg`、`macos-x86_64-dmg`、`windows-x86_64`、`windows-aarch64`、`linux-x86_64` 或 `linux-aarch64`）。
2. 打开单个 Git 仓库，或选择包含多个仓库的父目录，一键作为**工作区（Workspace）**打开。
3. 按 `Cmd/Ctrl + K` 打开命令面板，快速切换仓库、分支、文件或执行命令。

GitHunk 以 `common_dir` 唯一标识一个仓库标签页；切换 `git worktree` 时会在同一标签页内更新活动上下文，不会重复打开标签页。

## 配置与状态存储路径

| 平台 | 配置与状态目录 |
| --- | --- |
| macOS | `~/Library/Application Support/dev.GitHunk.GitHunk` |
| Windows | `%APPDATA%/GitHunk` |
| Linux | `$XDG_CONFIG_HOME/githunk`（`~/.config/githunk`）与 `$XDG_DATA_HOME/githunk`（`~/.local/share/githunk`） |

每个插件的配置均独立保存在 `settings.json` 的 `plugins["<plugin-id>"]` 字段下，与核心外壳设置隔离。

## 从源码构建

工具链版本锁定在 `rust-toolchain.toml`（`Rust 1.100.0`，Edition `2024`，全工作区默认 `unsafe_code = "forbid"`）：

```bash
# 启动原生桌面端
cargo run --locked -p githunk

# 编译 WASM 并启动 Web 端（挂载本地仓库）
cargo web --root /path/to/repo

# 仅编译 WebAssembly 产物到 apps/web/pkg
cargo web-build

# 检查 WASM32 编译兼容性
cargo check --locked --target wasm32-unknown-unknown -p githunk-web
```

## 验证与质量门禁

仓库通过格式化、严格 Lint 以及 15 条自动化架构边界规则守护代码质量：

```bash
cargo fmt --all -- --check
cargo run --locked -p githunk-xtask -- dep-audit
cargo run --locked -p githunk-xtask -- plugin-matrix --offline
cargo test --locked --workspace
cargo clippy --locked --workspace --all-targets -- -D warnings
```

打包分发脚本：

```bash
scripts/bundle.sh macos
scripts/bundle.sh windows
scripts/bundle.sh linux
scripts/bundle.sh web
```

注意：`wasm-bindgen-cli` 版本必须与 `Cargo.lock` 中锁定的 `wasm-bindgen` 版本严格一致。
