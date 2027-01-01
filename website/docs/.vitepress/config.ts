import { defineConfig } from "vitepress";

export default defineConfig({
  title: "GitHunk",
  description:
    "Local-first Git GUI and code review workbench built with Rust, GPUI, and gix.",
  appearance: "dark",
  cleanUrls: true,
  head: [
    ["link", { rel: "icon", type: "image/svg+xml", href: "/logo.svg" }],
    ["meta", { name: "theme-color", content: "#0f111a" }],
    ["meta", { name: "robots", content: "index, follow" }],
    ["meta", { property: "og:type", content: "website" }],
    ["meta", { property: "og:site_name", content: "GitHunk" }],
    ["meta", { name: "twitter:card", content: "summary" }],
  ],
  themeConfig: {
    logo: "/logo.svg",
    siteTitle: "GitHunk",
    search: {
      provider: "local",
    },
    socialLinks: [
      { icon: "github", link: "https://github.com/jarven97/githunk" },
    ],
  },
  locales: {
    root: {
      label: "English",
      lang: "en-US",
      title: "GitHunk",
      description:
        "Local-first Git GUI and code review workbench built with Rust, GPUI, and gix.",
      head: [
        [
          "meta",
          {
            name: "keywords",
            content:
              "GitHunk, Git GUI, Git client, diff viewer, code review, commit graph, Remote-SSH, Rust, GPUI, gix, WebAssembly, cross-platform",
          },
        ],
        [
          "meta",
          {
            property: "og:title",
            content: "GitHunk — Local-first Git GUI & Code Review Workbench",
          },
        ],
        [
          "meta",
          {
            property: "og:description",
            content:
              "Local-first Git GUI and code review workbench built with Rust, GPUI, and gix.",
          },
        ],
        [
          "meta",
          {
            name: "twitter:title",
            content: "GitHunk — Local-first Git GUI & Code Review Workbench",
          },
        ],
        [
          "meta",
          {
            name: "twitter:description",
            content:
              "Local-first Git GUI and code review workbench built with Rust, GPUI, and gix.",
          },
        ],
      ],
      themeConfig: {
        nav: [
          { text: "Guide", link: "/guide/getting-started" },
          { text: "Architecture", link: "/architecture/" },
          { text: "Remote & Web", link: "/guide/remote-and-web" },
          { text: "Download", link: "/download" },
          {
            text: "Playground",
            link: "/playground/",
            target: "_blank",
            rel: "noopener noreferrer",
          },
        ],
        sidebar: [
          {
            text: "Guide",
            items: [
              { text: "Getting Started", link: "/guide/getting-started" },
              { text: "Core Features", link: "/guide/features" },
              { text: "Plugins, Settings & Shortcuts", link: "/guide/plugins-and-settings" },
              { text: "Remote-SSH & Web", link: "/guide/remote-and-web" },
              { text: "Download", link: "/download" },
            ],
          },
          {
            text: "Architecture (DeepWiki)",
            items: [
              { text: "Overview", link: "/architecture/" },
              { text: "Backend & Git Engine", link: "/architecture/backend-and-git" },
              { text: "Plugins & Host Services", link: "/architecture/plugins-and-shell" },
              { text: "UI, Native Diff & Performance", link: "/architecture/ui-and-diff" },
              { text: "Remote Protocol & Security", link: "/architecture/remote-protocol-and-security" },
            ],
          },
        ],
        footer: {
          message: 'Built with Rust, GPUI Kit, and gix. Licensed under Apache-2.0 · <a href="https://github.com/jarven97/githunk" target="_blank" rel="noreferrer">GitHub</a>.',
          copyright: "Copyright © GitHunk",
        },
      },
    },
    zh: {
      label: "简体中文",
      lang: "zh-CN",
      link: "/zh/",
      title: "GitHunk",
      description:
        "基于 Rust、GPUI 与 gix 打造的本地优先跨平台 Git 客户端与代码审阅工作台。",
      head: [
        [
          "meta",
          {
            name: "keywords",
            content:
              "GitHunk, Git 客户端, Git GUI, 代码审阅, Diff 视图, 提交图, 远程 SSH, Rust, GPUI, gix, WebAssembly, 跨平台",
          },
        ],
        [
          "meta",
          {
            property: "og:title",
            content: "GitHunk — 本地优先跨平台 Git 客户端与代码审阅工作台",
          },
        ],
        [
          "meta",
          {
            property: "og:description",
            content:
              "基于 Rust、GPUI 与 gix 打造的本地优先跨平台 Git 客户端与代码审阅工作台。",
          },
        ],
        [
          "meta",
          {
            name: "twitter:title",
            content: "GitHunk — 本地优先跨平台 Git 客户端与代码审阅工作台",
          },
        ],
        [
          "meta",
          {
            name: "twitter:description",
            content:
              "基于 Rust、GPUI 与 gix 打造的本地优先跨平台 Git 客户端与代码审阅工作台。",
          },
        ],
      ],
      themeConfig: {
        nav: [
          { text: "使用指南", link: "/zh/guide/getting-started" },
          { text: "架构文档", link: "/zh/architecture/" },
          { text: "远程与 Web", link: "/zh/guide/remote-and-web" },
          { text: "下载", link: "/zh/download" },
          {
            text: "在线体验",
            link: "/zh/playground/",
            target: "_blank",
            rel: "noopener noreferrer",
          },
        ],
        sidebar: [
          {
            text: "使用指南",
            items: [
              { text: "快速开始", link: "/zh/guide/getting-started" },
              { text: "核心特性", link: "/zh/guide/features" },
              { text: "插件、设置与快捷键", link: "/zh/guide/plugins-and-settings" },
              { text: "远程 SSH 与 Web", link: "/zh/guide/remote-and-web" },
              { text: "下载安装包", link: "/zh/download" },
            ],
          },
          {
            text: "架构文档 (DeepWiki)",
            items: [
              { text: "架构总览", link: "/zh/architecture/" },
              { text: "后端契约与 Git 引擎", link: "/zh/architecture/backend-and-git" },
              { text: "插件系统与宿主服务", link: "/zh/architecture/plugins-and-shell" },
              { text: "UI、原生 Diff 与性能设计", link: "/zh/architecture/ui-and-diff" },
              { text: "远程协议与安全模型", link: "/zh/architecture/remote-protocol-and-security" },
            ],
          },
        ],
        docFooter: {
          prev: "上一页",
          next: "下一页",
        },
        outline: {
          label: "页面导航",
        },
        lastUpdated: {
          text: "最后更新于",
        },
        langMenuLabel: "切换语言",
        returnToTopLabel: "回到顶部",
        sidebarMenuLabel: "菜单",
        darkModeSwitchLabel: "主题",
        footer: {
          message: '基于 Rust、GPUI Kit 与 gix 打造，采用 Apache-2.0 协议 · <a href="https://github.com/jarven97/githunk" target="_blank" rel="noreferrer">GitHub</a>。',
          copyright: "Copyright © GitHunk",
        },
      },
    },
  },
});
