---
layout: home

hero:
  name: "GitHunk"
  text: "Local-first Git GUI & Code Review Workbench"
  tagline: "Built with Rust, GPUI Kit, and gix for large repositories, fast diff review, zero-port Remote-SSH, and a full WebAssembly Playground."
  image:
    src: /logo.svg
    alt: GitHunk
  actions:
    - theme: brand
      text: Launch Playground
      link: /playground/
      target: _blank
      rel: noopener noreferrer
    - theme: alt
      text: Download Desktop
      link: /download
    - theme: alt
      text: Read the Guide
      link: /guide/getting-started
    - theme: alt
      text: GitHub
      link: https://github.com/jarven97/githunk

features:
  - icon: ⚡
    title: Native Speed for Huge Repos
    details: Powered by in-process gix and imara-diff with virtualized lists, instant tab switching, and zero-budget inactive repo eviction.
  - icon: 🌿
    title: Commit Graph & Multi-Repo Workspaces
    details: Chrome-style workspace tab groups, branch solo/filtering, A→B commit comparison, file history, blame, worktrees, and submodules.
  - icon: 🔍
    title: Deep Diff Review & Conflict Editor
    details: Unified pure-Rust syntect highlighting with zero-flicker viewport-local coloring, live editable split compare, hunk/line staging, inline conflict editor, and review ledger.
  - icon: 🔐
    title: Zero-Port Remote-SSH & Web
    details: VS Code–grade SSH proxy over restricted Unix domain sockets without exposing remote TCP ports, plus a hardened WebSocket server.
  - icon: 🧩
    title: Microkernel Plugin Architecture
    details: Decoupled plugin API powering GitHub & GitLab Forge integration, Activity reports, embedded PTY terminal, log panel, and custom icon themes.
  - icon: 🐾
    title: Built-in Desktop Pet & Daily Routines
    details: Free-roam or docked companion that reacts to Git activity and focus sessions with zero idle overhead when hidden.
---

<div class="gh-section">
  <PlaygroundBanner />
</div>

<div class="gh-section">
  <DownloadSection />
</div>
