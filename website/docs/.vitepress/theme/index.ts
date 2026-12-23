import DefaultTheme from "vitepress/theme";
import type { Theme } from "vitepress";
import DownloadSection from "./components/DownloadSection.vue";
import PlaygroundBanner from "./components/PlaygroundBanner.vue";
import "./style.css";

export default {
  extends: DefaultTheme,
  enhanceApp({ app }) {
    app.component("DownloadSection", DownloadSection);
    app.component("PlaygroundBanner", PlaygroundBanner);
  },
} satisfies Theme;
