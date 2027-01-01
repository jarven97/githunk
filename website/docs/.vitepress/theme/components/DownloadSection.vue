<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { useData } from "vitepress";

interface ReleaseAsset {
  url: string;
  sha256: string;
  size: number;
}

interface LatestResponse {
  available: boolean;
  version: string | null;
  notes: string;
  pub_date: string | null;
  assets: Record<string, ReleaseAsset>;
}

interface PlatformCard {
  key: string;
  title: string;
  subtitle: string;
  badge: string;
}

const { lang } = useData();
const isZh = computed(() => lang.value.toLowerCase().startsWith("zh"));

const loading = ref(true);
const release = ref<LatestResponse | null>(null);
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

function formatSize(bytes?: number): string {
  if (!bytes || !Number.isFinite(bytes)) return "";
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function assetFor(key: string): ReleaseAsset | undefined {
  return release.value?.assets?.[key];
}

const playgroundHref = computed(() =>
  isZh.value ? "/zh/playground/" : "/playground/",
);

onMounted(async () => {
  detectedKey.value = detectPlatformKey();
  try {
    const resp = await fetch("/api/latest", { headers: { Accept: "application/json" } });
    if (resp.ok) {
      release.value = (await resp.json()) as LatestResponse;
    }
  } catch {
    release.value = null;
  } finally {
    loading.value = false;
  }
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
          <template v-if="release?.available && release.version">
            {{
              isZh
                ? `最新版本 v${release.version} · 自动匹配当前系统`
                : `Latest release v${release.version} · Native builds for macOS, Windows & Linux`
            }}
          </template>
          <template v-else-if="loading">
            {{ isZh ? "正在获取最新版本信息…" : "Checking latest release…" }}
          </template>
          <template v-else>
            {{
              isZh
                ? "桌面安装包即将上架，现在即可直接体验浏览器端 Playground。"
                : "Desktop installers are being published. Try the full in-browser Playground right now."
            }}
          </template>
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
          <a
            v-if="assetFor(item.key)"
            class="gh-dl-btn"
            :href="`/download/${item.key}`"
          >
            {{ isZh ? "立即下载" : "Download" }}
            <span v-if="assetFor(item.key)?.size" class="gh-dl-size">
              {{ formatSize(assetFor(item.key)?.size) }}
            </span>
          </a>
          <span v-else class="gh-dl-soon">
            {{ isZh ? "即将提供" : "Coming soon" }}
          </span>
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

.gh-dl-size {
  font-weight: 400;
  opacity: 0.88;
  font-size: 0.8rem;
}

.gh-dl-soon {
  display: inline-block;
  padding: 6px 12px;
  border-radius: 8px;
  font-size: 0.82rem;
  color: var(--vp-c-text-3);
  background: var(--vp-c-bg-alt);
  border: 1px dashed var(--vp-c-border);
}
</style>
