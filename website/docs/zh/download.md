# 下载 GitHunk

<DownloadSection />

## 安装包校验与自动更新

每个正式桌面版本均附带 `SHA256SUMS.txt` 与 `latest.json` 清单，手动下载与内置自动更新器（`githunk-updater`）均会在安装前校验文件完整性。

### macOS

1. 下载对应芯片架构的 `.dmg` 安装包（Apple Silicon 选 `aarch64`，Intel Mac 选 `x86_64`）。
2. 打开磁盘镜像并将 **GitHunk.app** 拖入 `/Applications`。
3. 启动后可直接打开单个 Git 仓库，或选择包含多个子仓库的父目录自动以工作区打开。

### Windows

1. 下载对应架构的 NSIS 安装程序（`-setup.exe`）。
2. 运行安装向导即可完成桌面端与 CLI 注册。

## 想先免安装体验？

直接打开独立运行的 [WebAssembly Playground](/zh/playground/){target="_self" rel="external"}，在浏览器中免配置体验完整工作台与内存演示仓库。
