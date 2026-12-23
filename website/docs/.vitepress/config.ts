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
  ],
  themeConfig: {
    logo: "/logo.svg",
    siteTitle: "GitHunk",
    search: {
      provider: "local",
    },
  },
  locales: {
    root: {
      label: "English",
      lang: "en-US",
      title: "GitHunk",
      description:
        "Local-first Git GUI and code review workbench built with Rust, GPUI, and gix.",
      themeConfig: {
        nav: [
          { text: "Guide", link: "/guide/getting-started" },
          { text: "Features", link: "/guide/features" },
          { text: "Remote & Web", link: "/guide/remote-and-web" },
          { text: "Download", link: "/download" },
          {
            text: "Playground",
            link: "/playground/",
            target: "_self",
            rel: "external",
          },
        ],
        sidebar: [
          {
            text: "Guide",
            items: [
              { text: "Getting Started", link: "/guide/getting-started" },
              { text: "Core Features", link: "/guide/features" },
              { text: "Remote-SSH & Web", link: "/guide/remote-and-web" },
              { text: "Download", link: "/download" },
            ],
          },
        ],
        footer: {
          message: "Built with Rust, GPUI Kit, and gix. Licensed under Apache-2.0.",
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
      themeConfig: {
        nav: [
          { text: "快速开始", link: "/zh/guide/getting-started" },
          { text: "核心特性", link: "/zh/guide/features" },
          { text: "远程与 Web", link: "/zh/guide/remote-and-web" },
          { text: "下载", link: "/zh/download" },
          {
            text: "在线体验",
            link: "/zh/playground/",
            target: "_self",
            rel: "external",
          },
        ],
        sidebar: [
          {
            text: "使用指南",
            items: [
              { text: "快速开始", link: "/zh/guide/getting-started" },
              { text: "核心特性", link: "/zh/guide/features" },
              { text: "远程 SSH 与 Web", link: "/zh/guide/remote-and-web" },
              { text: "下载安装包", link: "/zh/download" },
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
          message: "基于 Rust、GPUI Kit 与 gix 打造，采用 Apache-2.0 协议。",
          copyright: "Copyright © GitHunk",
        },
      },
    },
  },
});
