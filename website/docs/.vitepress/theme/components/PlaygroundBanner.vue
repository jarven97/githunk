<script setup lang="ts">
import { computed } from "vue";
import { useData } from "vitepress";

const { lang } = useData();
const isZh = computed(() => lang.value.toLowerCase().startsWith("zh"));
const playgroundHref = computed(() =>
  isZh.value ? "/zh/playground/" : "/playground/",
);
</script>

<template>
  <section class="gh-banner">
    <div class="gh-banner-copy">
      <span class="gh-banner-kicker">WebAssembly · GPUI Kit</span>
      <h2 class="gh-banner-title">
        {{
          isZh
            ? "无需安装，直接在浏览器体验完整工作台"
            : "Try the full workbench right in your browser"
        }}
      </h2>
      <p class="gh-banner-desc">
        {{
          isZh
            ? "GitHunk Playground 运行与桌面端完全共享的 Rust AppShell，内置内存演示仓库，支持提交图谱、Diff 审阅、暂存提交与命令面板。"
            : "GitHunk Playground runs the exact same Rust AppShell compiled to WebAssembly with an in-memory demo repository — explore the commit graph, diff review, staging, and command palette instantly."
        }}
      </p>
    </div>
    <a
      class="gh-banner-cta"
      :href="playgroundHref"
      target="_blank"
      rel="noopener noreferrer"
    >
      {{ isZh ? "打开中文 Playground →" : "Open Playground →" }}
    </a>
  </section>
</template>

<style scoped>
.gh-banner {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 24px;
  padding: 28px 32px;
  border-radius: 16px;
  background: linear-gradient(
    135deg,
    rgba(168, 85, 247, 0.14) 0%,
    rgba(45, 212, 191, 0.1) 100%
  );
  border: 1px solid rgba(192, 132, 252, 0.28);
}

.gh-banner-copy {
  max-width: 680px;
}

.gh-banner-kicker {
  display: inline-block;
  font-family: var(--vp-font-family-mono);
  font-size: 0.78rem;
  font-weight: 600;
  letter-spacing: 0.04em;
  text-transform: uppercase;
  color: #2dd4bf;
  margin-bottom: 8px;
}

.gh-banner-title {
  margin: 0;
  border: 0;
  padding: 0;
  font-size: 1.45rem;
  font-weight: 700;
  line-height: 1.3;
}

.gh-banner-desc {
  margin: 10px 0 0;
  color: var(--vp-c-text-2);
  font-size: 0.95rem;
  line-height: 1.6;
}

.gh-banner-cta {
  display: inline-flex;
  align-items: center;
  padding: 12px 22px;
  border-radius: 10px;
  font-weight: 600;
  font-size: 0.95rem;
  text-decoration: none;
  color: #ffffff;
  background: linear-gradient(135deg, #a855f7 0%, #0ea5e9 100%);
  white-space: nowrap;
  transition: transform 0.15s ease, opacity 0.15s ease;
}

.gh-banner-cta:hover {
  transform: translateY(-1px);
  opacity: 0.95;
}
</style>
