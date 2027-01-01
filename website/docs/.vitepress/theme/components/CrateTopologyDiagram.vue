<script setup lang="ts">
import { computed } from "vue";
import { useData } from "vitepress";

type CrateKind = "headless" | "ui" | "app";

interface CrateItem {
  name: string;
  note?: string;
  kind: CrateKind;
}

interface TopologyLayer {
  level: string;
  titleEn: string;
  titleZh: string;
  crates: CrateItem[];
}

const { lang } = useData();
const isZh = computed(() => lang.value.toLowerCase().startsWith("zh"));

const layers: TopologyLayer[] = [
  {
    level: "Layer 0",
    titleEn: "Zero Internal Dependencies",
    titleZh: "零内部依赖",
    crates: [
      { name: "githunk-util", kind: "headless" },
      { name: "githunk-logger", kind: "headless" },
      { name: "githunk-plugin-core", kind: "headless" },
      { name: "githunk-xtask", kind: "headless" },
    ],
  },
  {
    level: "Layer 1",
    titleEn: "Domain Models, Executor & Pure UI Blocks",
    titleZh: "领域模型、异步调度与纯 UI 积木",
    crates: [
      { name: "githunk-core", kind: "headless" },
      { name: "githunk-platform", kind: "headless" },
      { name: "githunk-executor", kind: "headless" },
      { name: "githunk-plugin-forge-api", kind: "headless" },
      { name: "githunk-motion", kind: "ui" },
      { name: "githunk-theme", kind: "ui" },
      { name: "githunk-diff", kind: "ui" },
      { name: "githunk-file-tree", kind: "ui" },
      { name: "githunk-command-palette", kind: "ui" },
      { name: "githunk-comment-ui", kind: "ui" },
    ],
  },
  {
    level: "Layer 2",
    titleEn: "Pure Contracts, Native Git Engine & Providers",
    titleZh: "纯契约、原生 Git 引擎与独立组件",
    crates: [
      { name: "githunk-backend", kind: "headless" },
      { name: "githunk-git-core", kind: "headless" },
      { name: "githunk-external-apps", kind: "headless" },
      { name: "githunk-updater", kind: "headless" },
      { name: "githunk-remote-proto", kind: "headless" },
      { name: "githunk-plugin-forge-github", kind: "headless" },
      { name: "githunk-plugin-forge-gitlab", kind: "headless" },
      { name: "githunk-commit-graph", kind: "ui" },
    ],
  },
  {
    level: "Layer 3",
    titleEn: "4 Symmetric Backends, Unified Plugin API & Review Ledger",
    titleZh: "4 个对称后端、统一插件入口与审阅账本",
    crates: [
      { name: "githunk-local-backend", kind: "headless" },
      { name: "githunk-demo-backend", kind: "headless" },
      { name: "githunk-remote-client", kind: "headless" },
      { name: "githunk-plugin-forge-vfs", kind: "headless" },
      { name: "githunk-plugin-review-ledger", kind: "headless" },
      { name: "githunk-plugin-remote-api", kind: "headless" },
      { name: "githunk-plugin-api", kind: "ui" },
    ],
  },
  {
    level: "Layer 4",
    titleEn: "Shared UI, Built-in Host Contracts, Plugin UIs & Native PTY",
    titleZh: "共享 UI、内置宿主契约、插件 UI 与原生 PTY",
    crates: [
      { name: "githunk-shell-services", kind: "ui" },
      { name: "githunk-ui", kind: "ui" },
      { name: "githunk-plugin-activity", kind: "ui" },
      { name: "githunk-plugin-git-cli", kind: "ui" },
      { name: "githunk-plugin-terminal", kind: "ui" },
      { name: "githunk-plugin-pet", kind: "ui" },
      { name: "githunk-plugin-log-panel", kind: "ui" },
      { name: "githunk-plugin-remote-ui", kind: "ui" },
      { name: "githunk-plugin-forge-ui", kind: "ui" },
      { name: "githunk-plugin-terminal-pty", kind: "headless" },
      { name: "githunk-plugin-review-api", kind: "headless" },
      { name: "githunk-plugin-review-remote", kind: "headless" },
    ],
  },
  {
    level: "Layer 5",
    titleEn: "Workbench, Headless Server & Review UI",
    titleZh: "工作台、无头服务端与审阅 UI",
    crates: [
      { name: "githunk-workbench", kind: "ui" },
      { name: "githunk-plugin-review-ui", kind: "ui" },
      { name: "githunk-server", note: "apps/server", kind: "app" },
    ],
  },
  {
    level: "Layer 6",
    titleEn: "Composition Roots",
    titleZh: "应用组合根",
    crates: [
      { name: "githunk", note: "apps/desktop", kind: "app" },
      { name: "githunk-web", note: "apps/web", kind: "app" },
    ],
  },
];
</script>

<template>
  <figure
    class="gh-topo"
    :aria-label="
      isZh ? 'GitHunk 46 个 Crate 分层架构拓扑图' : 'GitHunk 46-Crate Layered Architecture Topology'
    "
  >
    <div class="gh-topo-header">
      <div class="gh-topo-caption">
        {{
          isZh
            ? "依赖方向：自顶向下严格分层（Layer 0 → Layer 6），由 dep-audit 自动校验"
            : "Strict top-down dependency flow (Layer 0 → Layer 6), enforced by dep-audit"
        }}
      </div>
      <div class="gh-topo-legend">
        <span class="gh-legend-item">
          <i class="gh-dot gh-dot-headless" />
          {{ isZh ? "无 GPUI / 无头" : "GPUI-free / Headless" }}
        </span>
        <span class="gh-legend-item">
          <i class="gh-dot gh-dot-ui" />
          {{ isZh ? "GPUI Kit UI" : "GPUI Kit UI" }}
        </span>
        <span class="gh-legend-item">
          <i class="gh-dot gh-dot-app" />
          {{ isZh ? "应用入口 (apps/)" : "App Entry (apps/)" }}
        </span>
      </div>
    </div>

    <div class="gh-topo-stack">
      <template v-for="(layer, idx) in layers" :key="layer.level">
        <div class="gh-layer-card">
          <div class="gh-layer-meta">
            <span class="gh-layer-badge">{{ layer.level }}</span>
            <span class="gh-layer-title">
              {{ isZh ? layer.titleZh : layer.titleEn }}
            </span>
            <span class="gh-layer-count">{{ layer.crates.length }}</span>
          </div>
          <div class="gh-crate-grid">
            <span
              v-for="crate in layer.crates"
              :key="crate.name"
              class="gh-crate-pill"
              :class="`gh-kind-${crate.kind}`"
            >
              <code>{{ crate.name }}</code>
              <small v-if="crate.note" class="gh-crate-note">{{ crate.note }}</small>
            </span>
          </div>
        </div>

        <div v-if="idx < layers.length - 1" class="gh-layer-arrow" aria-hidden="true">
          <svg width="20" height="18" viewBox="0 0 20 18" fill="none">
            <path
              d="M10 1V14M10 14L5 9.5M10 14L15 9.5"
              stroke="currentColor"
              stroke-width="1.6"
              stroke-linecap="round"
              stroke-linejoin="round"
            />
          </svg>
        </div>
      </template>
    </div>
  </figure>
</template>

<style scoped>
.gh-topo {
  margin: 20px 0 28px;
  padding: 20px;
  border-radius: 14px;
  background: var(--vp-c-bg-soft);
  border: 1px solid var(--vp-c-border);
}

.gh-topo-header {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  margin-bottom: 16px;
  padding-bottom: 12px;
  border-bottom: 1px solid var(--vp-c-divider);
}

.gh-topo-caption {
  font-size: 0.84rem;
  font-weight: 500;
  color: var(--vp-c-text-2);
}

.gh-topo-legend {
  display: flex;
  flex-wrap: wrap;
  gap: 14px;
  font-size: 0.78rem;
  color: var(--vp-c-text-2);
}

.gh-legend-item {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.gh-dot {
  width: 9px;
  height: 9px;
  border-radius: 999px;
  display: inline-block;
}

.gh-dot-headless {
  background: #2dd4bf;
}

.gh-dot-ui {
  background: #c084fc;
}

.gh-dot-app {
  background: linear-gradient(135deg, #a855f7 0%, #0ea5e9 100%);
}

.gh-topo-stack {
  display: flex;
  flex-direction: column;
  align-items: stretch;
}

.gh-layer-card {
  padding: 13px 16px;
  border-radius: 11px;
  background: var(--vp-c-bg-elv);
  border: 1px solid var(--vp-c-border);
}

.gh-layer-meta {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 10px;
}

.gh-layer-badge {
  font-family: var(--vp-font-family-mono);
  font-size: 0.74rem;
  font-weight: 700;
  letter-spacing: 0.03em;
  padding: 2px 8px;
  border-radius: 6px;
  color: var(--vp-c-brand-1);
  background: var(--vp-c-brand-soft);
}

.gh-layer-title {
  font-size: 0.88rem;
  font-weight: 600;
  color: var(--vp-c-text-1);
}

.gh-layer-count {
  margin-left: auto;
  font-family: var(--vp-font-family-mono);
  font-size: 0.74rem;
  color: var(--vp-c-text-3);
}

.gh-crate-grid {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
}

.gh-crate-pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 3px 9px;
  border-radius: 7px;
  font-size: 0.79rem;
  line-height: 1.45;
  border: 1px solid transparent;
}

.gh-crate-pill code {
  background: transparent;
  padding: 0;
  font-size: inherit;
  color: inherit;
}

.gh-kind-headless {
  color: #0f766e;
  background: rgba(45, 212, 191, 0.12);
  border-color: rgba(45, 212, 191, 0.32);
}

.dark .gh-kind-headless {
  color: #5eead4;
  background: rgba(45, 212, 191, 0.1);
  border-color: rgba(45, 212, 191, 0.26);
}

.gh-kind-ui {
  color: #7e22ce;
  background: rgba(168, 85, 247, 0.11);
  border-color: rgba(168, 85, 247, 0.3);
}

.dark .gh-kind-ui {
  color: #d8b4fe;
  background: rgba(168, 85, 247, 0.12);
  border-color: rgba(192, 132, 252, 0.28);
}

.gh-kind-app {
  color: #0369a1;
  background: linear-gradient(
    135deg,
    rgba(168, 85, 247, 0.16) 0%,
    rgba(14, 165, 233, 0.16) 100%
  );
  border-color: rgba(56, 189, 248, 0.42);
  font-weight: 600;
}

.dark .gh-kind-app {
  color: #7dd3fc;
  background: linear-gradient(
    135deg,
    rgba(168, 85, 247, 0.22) 0%,
    rgba(14, 165, 233, 0.2) 100%
  );
  border-color: rgba(56, 189, 248, 0.38);
}

.gh-crate-note {
  font-family: var(--vp-font-family-mono);
  font-size: 0.7rem;
  opacity: 0.78;
}

.gh-layer-arrow {
  display: flex;
  justify-content: center;
  padding: 2px 0;
  color: var(--vp-c-text-3);
}

@media (max-width: 640px) {
  .gh-topo {
    padding: 14px;
  }

  .gh-layer-card {
    padding: 11px 12px;
  }
}
</style>
