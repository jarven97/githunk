# 快速开始

GitHunk 同时支持 **macOS**、**Windows** 以及 **WebAssembly 浏览器端**，各端复用同一套 Rust `AppShell`。

## 在浏览器中立即体验

直接打开 [GitHunk 中文 Playground](/zh/playground/){target="_self" rel="external"}，无需安装即可在内存演示仓库中体验提交图谱、Diff 审阅、暂存提交、演示终端与命令面板。

## 桌面端上手

1. 前往 [下载页](/zh/download) 获取对应平台的最新安装包。
2. 打开单个 Git 仓库，或直接选择一个包含多个子仓库的文件夹作为 **Workspace** 统一管理。
3. 按下 `Cmd/Ctrl + K` 呼出全局命令面板，快速切换仓库、分支与常用 Git 操作。

## 从源码构建

项目通过 `rust-toolchain.toml` 锁定工具链（`Rust 1.100.0`，Edition `2024`，全局禁止 `unsafe`）：

```bash
# 运行原生桌面端
cargo run --locked -p githunk

# 编译 WebAssembly 并连接本地仓库运行
cargo web -- --root /path/to/repo
```
