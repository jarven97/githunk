---
layout: home

hero:
  name: "GitHunk"
  text: "本地优先的 Git 客户端与代码审阅工作台"
  tagline: "基于 Rust、GPUI Kit 与 gix 打造，面向超大仓库原生流畅体验、高效 Diff 审阅、零端口 Remote-SSH 与完整 WebAssembly 在线体验。"
  image:
    src: /logo.svg
    alt: GitHunk
  actions:
    - theme: brand
      text: 启动在线 Playground
      link: /zh/playground/
      target: _blank
      rel: noopener noreferrer
    - theme: alt
      text: 下载桌面端
      link: /zh/download
    - theme: alt
      text: 阅读使用指南
      link: /zh/guide/getting-started
    - theme: alt
      text: GitHub
      link: https://github.com/jarven97/githunk

features:
  - icon: ⚡
    title: 超大仓库原生极速
    details: 进程内 gix 与 imara-diff 驱动，虚拟列表渲染、秒级标签切换，以及非活跃仓库即时回收机制。
  - icon: 🌿
    title: 提交图谱与多仓库工作区
    details: Chrome 风格工作区标签组、分支 Solo/过滤、双提交 A→B 对比、单文件历史、Blame、Worktrees 与 Submodules。
  - icon: 🔍
    title: 深度 Diff 审阅与冲突解决
    details: 桌面与 Web 统一纯 Rust syntect 零闪烁局部语法高亮、可实时编辑双栏对比、Hunk 与行级暂存、内联冲突编辑器及可导出审阅账本。
  - icon: 🔐
    title: 零端口 Remote-SSH 与 Web 服务
    details: 对齐 VS Code 安全模型的 SSH + 受限 UDS 代理，远端不开放 TCP 监听端口，同时提供安全加固的 WebSocket 服务端。
  - icon: 🧩
    title: 微内核插件架构
    details: 解耦的插件契约层驱动 GitHub / GitLab Forge 集成、Activity 月度报告、内嵌 PTY 终端、日志面板与自定义图标主题。
  - icon: 🐾
    title: 内置桌面伴侣与每日作息
    details: 支持自由浮窗与状态栏停靠两种栖息模式，响应 Git 活动与专注计时，隐藏时零空转开销。
---

<div class="gh-section">
  <PlaygroundBanner />
</div>

<div class="gh-section">
  <DownloadSection />
</div>
