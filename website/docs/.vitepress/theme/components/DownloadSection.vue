<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { useData } from "vitepress";

interface PlatformCard {
  key: string;
  title: string;
  subtitle: string;
  badge: string;
}

const { lang } = useData();
const isZh = computed(() => lang.value.toLowerCase().startsWith("zh"));

const detectedKey = ref<string>("macos-aarch64-dmg");

const platforms = computed<PlatformCard[]>(() => [
  {
    key: "macos-aarch64-dmg",
    title: "macOS (Apple Silicon)",
    subtitle: isZh.value ? "M1 / M2 / M3 / M4 · .dmg 安装包" : "M1 / M2 / M3 / M4 · .dmg disk image",
    badge: "aarch64",
  },
  {
    key: "macos-x86_64-dmg",
    title: "macOS (Intel)",
    subtitle: isZh.value ? "x86_64 · .dmg 安装包" : "x86_64 · .dmg disk image",
    badge: "x86_64",
  },
  {
    key: "windows-x86_64",
    title: "Windows (x64)",
    subtitle: isZh.value ? "64-bit · setup.exe 安装程序" : "64-bit · setup.exe installer",
    badge: "x86_64",
  },
  {
    key: "windows-aarch64",
    title: "Windows (ARM64)",
    subtitle: isZh.value ? "ARM64 · setup.exe 安装程序" : "ARM64 · setup.exe installer",
    badge: "aarch64",
  },
  {
    key: "linux-x86_64",
    title: "Linux (x64)",
    subtitle: isZh.value ? "64-bit · .tar.gz 归档包" : "64-bit · .tar.gz archive",
    badge: "x86_64",
  },
  {
    key: "linux-aarch64",
    title: "Linux (ARM64)",
    subtitle: isZh.value ? "ARM64 · .tar.gz 归档包" : "ARM64 · .tar.gz archive",
    badge: "aarch64",
  },
]);

function detectPlatformKey(): string {
  if (typeof navigator === "undefined") return "macos-aarch64-dmg";
  const ua = navigator.userAgent.toLowerCase();
  const platform = (navigator.platform || "").toLowerCase();
  if (ua.includes("windows") || platform.includes("win")) {
    return ua.includes("arm64") || ua.includes("aarch64")
      ? "windows-aarch64"
      : "windows-x86_64";
  }
  if ((ua.includes("linux") || platform.includes("linux")) && !ua.includes("android")) {
    return ua.includes("arm64") || ua.includes("aarch64")
      ? "linux-aarch64"
      : "linux-x86_64";
  }
  return "macos-aarch64-dmg";
}

const playgroundHref = computed(() =>
  isZh.value ? "/zh/playground/" : "/playground/",
);

onMounted(() => {
  detectedKey.value = detectPlatformKey();
});
</script>

<template>
  <section class="gh-download-wrap">
    <div class="gh-download-head">
      <div>
        <h2 class="gh-download-title">
          {{ isZh ? "下载 GitHunk 桌面端" : "Download GitHunk Desktop" }}
        </h2>
        <p class="gh-download-sub">
          {{
            isZh
              ? "自动匹配当前系统 · 点击直接获取最新版本安装包"
              : "Native builds for macOS, Windows & Linux · Always redirects to the latest release"
          }}
        </p>
      </div>
      <a
        class="gh-playground-pill"
        :href="playgroundHref"
        target="_blank"
        rel="noopener noreferrer"
      >
        {{ isZh ? "在浏览器中运行 Playground →" : "Launch Web Playground →" }}
      </a>
    </div>

    <div class="gh-download-grid">
      <div
        v-for="item in platforms"
        :key="item.key"
        class="gh-platform-card"
        :class="{ 'is-recommended': item.key === detectedKey }"
      >
        <div class="gh-card-top">
          <span class="gh-card-title">{{ item.title }}</span>
          <span class="gh-card-badge">{{ item.badge }}</span>
        </div>
        <p class="gh-card-sub">{{ item.subtitle }}</p>
        <div class="gh-card-footer">
          <a class="gh-dl-btn" :href="`/download/${item.key}`">
            {{ isZh ? "立即下载" : "Download" }}
          </a>
        </div>
      </div>
    </div>
  </section>
</template>

<style scoped>
.gh-download-wrap {
  margin: 28px 0 16px;
}

.gh-download-head {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-end;
  justify-content: space-between;
  gap: 16px;
  margin-bottom: 20px;
}

.gh-download-title {
  margin: 0;
  border: 0;
  padding: 0;
  font-size: 1.5rem;
  font-weight: 700;
  letter-spacing: -0.02em;
}

.gh-download-sub {
  margin: 6px 0 0;
  color: var(--vp-c-text-2);
  font-size: 0.95rem;
}

.gh-playground-pill {
  display: inline-flex;
  align-items: center;
  padding: 8px 16px;
  border-radius: 999px;
  font-size: 0.9rem;
  font-weight: 600;
  text-decoration: none;
  color: var(--vp-c-brand-1);
  background: var(--vp-c-brand-soft);
  border: 1px solid rgba(192, 132, 252, 0.35);
  transition: transform 0.15s ease, border-color 0.15s ease;
}

.gh-playground-pill:hover {
  transform: translateY(-1px);
  border-color: var(--vp-c-brand-1);
}

.gh-download-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(230px, 1fr));
  gap: 16px;
}

.gh-platform-card {
  display: flex;
  flex-direction: column;
  justify-content: space-between;
  padding: 18px 20px;
  border-radius: 14px;
  background: var(--vp-c-bg-soft);
  border: 1px solid var(--vp-c-border);
  transition: border-color 0.2s ease, transform 0.2s ease;
}

.gh-platform-card.is-recommended {
  border-color: rgba(192, 132, 252, 0.55);
  box-shadow: 0 0 0 1px rgba(192, 132, 252, 0.18);
}

.gh-platform-card:hover {
  transform: translateY(-2px);
}

.gh-card-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.gh-card-title {
  font-weight: 600;
  font-size: 1rem;
  color: var(--vp-c-text-1);
}

.gh-card-badge {
  font-family: var(--vp-font-family-mono);
  font-size: 0.72rem;
  padding: 2px 8px;
  border-radius: 6px;
  color: #2dd4bf;
  background: rgba(45, 212, 191, 0.12);
}

.gh-card-sub {
  margin: 8px 0 16px;
  font-size: 0.85rem;
  color: var(--vp-c-text-2);
}

.gh-card-footer {
  display: flex;
  align-items: center;
}

.gh-dl-btn {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  padding: 8px 14px;
  border-radius: 8px;
  font-size: 0.88rem;
  font-weight: 600;
  text-decoration: none;
  color: #ffffff;
  background: linear-gradient(135deg, #a855f7 0%, #0ea5e9 100%);
}
</style>
