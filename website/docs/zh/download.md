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

### Linux

1. 下载对应架构的桌面归档包（`GitHunk-<version>-linux-x86_64.tar.gz` 或 `linux-aarch64.tar.gz`）。
2. 解压后运行 `./install.sh`（默认将可执行文件安装到 `~/.local/bin/githunk` 并注册 `.desktop` 快捷方式与应用图标；可指定 `PREFIX=/usr/local` 进行系统级安装）。
3. 原生支持 Wayland 与 X11、StatusNotifierItem（`ksni`）系统托盘以及 Freedesktop Secret Service（`secret-tool`）凭据存储。

## 想先免安装体验？

直接打开独立运行的 [WebAssembly Playground](/zh/playground/){target="_blank" rel="noopener noreferrer"}，在浏览器中免配置体验完整工作台与内存演示仓库。
