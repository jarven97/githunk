//! Declarative settings page and runtime configuration for the integrated terminal plugin.

use std::path::Path;

use githunk_plugin_api::{
    LocalizedText, PluginSettingsRead, SettingFieldKind, SettingFieldSpec, SettingOption,
    SettingsPlacement, SettingsSectionSpec,
};
use gpui_kit::assets::IconName;

use crate::backend::TerminalCursorShape;
use crate::plugin::TerminalPlugin;

pub const DEFAULT_SCROLLBACK_LINES: usize = 10_000;
pub const DEFAULT_LINE_HEIGHT: f32 = 1.35;
pub const DEFAULT_MIN_CONTRAST: f32 = 3.0;

#[derive(Clone, Debug, PartialEq)]
pub struct TerminalSettings {
    pub scrollback_lines: usize,
    pub font_size: f32,
    pub line_height: f32,
    pub cursor_shape: Option<TerminalCursorShape>,
    pub copy_on_select: bool,
    pub confirm_multiline_paste: bool,
    pub min_contrast: f32,
    pub passthrough_app_shortcuts: bool,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            scrollback_lines: DEFAULT_SCROLLBACK_LINES,
            font_size: 0.0,
            line_height: DEFAULT_LINE_HEIGHT,
            cursor_shape: None,
            copy_on_select: false,
            confirm_multiline_paste: true,
            min_contrast: DEFAULT_MIN_CONTRAST,
            passthrough_app_shortcuts: false,
        }
    }
}

pub fn load_terminal_settings<R: PluginSettingsRead>(read: &R) -> TerminalSettings {
    let mut cfg = TerminalSettings::default();
    if let Some(v) = read.get("scrollback_lines").and_then(|v| v.as_f64()) {
        cfg.scrollback_lines = (v.round() as usize).clamp(500, 100_000);
    }
    if let Some(v) = read.get("font_size").and_then(|v| v.as_f64()) {
        let f = v as f32;
        cfg.font_size = if f <= 0.0 { 0.0 } else { f.clamp(9.0, 28.0) };
    }
    if let Some(v) = read.get("line_height").and_then(|v| v.as_f64()) {
        cfg.line_height = (v as f32).clamp(1.0, 2.0);
    }
    if let Some(s) = read
        .get("cursor_shape")
        .and_then(|v| v.as_str().map(ToOwned::to_owned))
    {
        cfg.cursor_shape = match s.as_str() {
            "block" => Some(TerminalCursorShape::Block),
            "beam" => Some(TerminalCursorShape::Beam),
            "underline" => Some(TerminalCursorShape::Underline),
            _ => None,
        };
    }
    if let Some(b) = read.get("copy_on_select").and_then(|v| v.as_bool()) {
        cfg.copy_on_select = b;
    }
    if let Some(b) = read
        .get("confirm_multiline_paste")
        .and_then(|v| v.as_bool())
    {
        cfg.confirm_multiline_paste = b;
    }
    if let Some(v) = read.get("min_contrast").and_then(|v| v.as_f64()) {
        cfg.min_contrast = (v as f32).clamp(1.0, 7.0);
    }
    if let Some(b) = read
        .get("passthrough_app_shortcuts")
        .and_then(|v| v.as_bool())
    {
        cfg.passthrough_app_shortcuts = b;
    }
    cfg
}

pub fn terminal_settings_section() -> SettingsSectionSpec {
    SettingsSectionSpec {
        plugin_id: TerminalPlugin::ID,
        placement: SettingsPlacement::Page {
            id: TerminalPlugin::ID.to_owned(),
            title: LocalizedText::bilingual("Terminal", "终端"),
            description: Some(LocalizedText::bilingual(
                "Configure integrated terminal rendering, scrollback, and interaction behavior.",
                "配置集成终端的渲染、回滚缓冲区和交互行为。",
            )),
            icon: Some(IconName::Terminal),
        },
        order: 10,
        title: LocalizedText::bilingual("Terminal Behavior & Appearance", "终端外观与交互"),
        description: Some(LocalizedText::bilingual(
            "Customize font sizing, cursor style, contrast, and clipboard behavior.",
            "自定义字体大小、光标样式、对比度及剪贴板行为。",
        )),
        fields: vec![
            SettingFieldSpec {
                key: "scrollback_lines".to_owned(),
                label: LocalizedText::bilingual("Scrollback Lines", "回滚缓冲区行数"),
                description: Some(LocalizedText::bilingual(
                    "Maximum lines retained in terminal history for new sessions (500–100,000).",
                    "新建终端会话保留的最大历史行数（500–100,000）。",
                )),
                kind: SettingFieldKind::Number {
                    default: DEFAULT_SCROLLBACK_LINES as f64,
                    min: Some(500.0),
                    max: Some(100_000.0),
                },
            },
            SettingFieldSpec {
                key: "font_size".to_owned(),
                label: LocalizedText::bilingual("Font Size Override (px)", "终端字号覆盖 (px)"),
                description: Some(LocalizedText::bilingual(
                    "Set to 0 to follow the workbench monospace font size. You can also zoom with Cmd/Ctrl + / - / 0.",
                    "设为 0 表示跟随全局等宽字体大小；也可在终端内按 Cmd/Ctrl + / - / 0 快速缩放。",
                )),
                kind: SettingFieldKind::Number {
                    default: 0.0,
                    min: Some(0.0),
                    max: Some(28.0),
                },
            },
            SettingFieldSpec {
                key: "line_height".to_owned(),
                label: LocalizedText::bilingual("Line Height Ratio", "行高倍率"),
                description: Some(LocalizedText::bilingual(
                    "Line height multiplier for terminal rows (1.0–2.0).",
                    "终端行高倍率（1.0–2.0）。",
                )),
                kind: SettingFieldKind::Number {
                    default: DEFAULT_LINE_HEIGHT as f64,
                    min: Some(1.0),
                    max: Some(2.0),
                },
            },
            SettingFieldSpec {
                key: "cursor_shape".to_owned(),
                label: LocalizedText::bilingual("Cursor Shape", "光标形状"),
                description: Some(LocalizedText::bilingual(
                    "Override the terminal cursor shape or let the shell decide.",
                    "覆盖终端光标形状，或跟随 Shell 自身控制。",
                )),
                kind: SettingFieldKind::Select {
                    default: "auto".to_owned(),
                    options: vec![
                        SettingOption {
                            value: "auto".to_owned(),
                            label: LocalizedText::bilingual("Shell Default", "跟随 Shell"),
                        },
                        SettingOption {
                            value: "block".to_owned(),
                            label: LocalizedText::bilingual("Block", "方块"),
                        },
                        SettingOption {
                            value: "beam".to_owned(),
                            label: LocalizedText::bilingual("Beam", "竖线"),
                        },
                        SettingOption {
                            value: "underline".to_owned(),
                            label: LocalizedText::bilingual("Underline", "下划线"),
                        },
                    ],
                },
            },
            SettingFieldSpec {
                key: "min_contrast".to_owned(),
                label: LocalizedText::bilingual("Minimum Contrast Ratio", "最小文字对比度"),
                description: Some(LocalizedText::bilingual(
                    "Automatically lift low-contrast ANSI colors against the background (1.0 disables).",
                    "自动提升低对比度 ANSI 文本亮度（设为 1.0 关闭）。",
                )),
                kind: SettingFieldKind::Number {
                    default: DEFAULT_MIN_CONTRAST as f64,
                    min: Some(1.0),
                    max: Some(7.0),
                },
            },
            SettingFieldSpec {
                key: "copy_on_select".to_owned(),
                label: LocalizedText::bilingual("Copy on Select", "选中即复制"),
                description: Some(LocalizedText::bilingual(
                    "Automatically copy selected terminal text to the clipboard when releasing the mouse.",
                    "鼠标拖选文本松开后自动复制到剪贴板。",
                )),
                kind: SettingFieldKind::Bool { default: false },
            },
            SettingFieldSpec {
                key: "confirm_multiline_paste".to_owned(),
                label: LocalizedText::bilingual("Confirm Multiline Paste", "多行粘贴前确认"),
                description: Some(LocalizedText::bilingual(
                    "Prompt before pasting multi-line text to prevent accidental command execution.",
                    "粘贴包含换行符的文本前弹出确认框，防止误执行命令。",
                )),
                kind: SettingFieldKind::Bool { default: true },
            },
            SettingFieldSpec {
                key: "passthrough_app_shortcuts".to_owned(),
                label: LocalizedText::bilingual(
                    "Pass App Shortcuts to Shell",
                    "将应用快捷键透传给终端",
                ),
                description: Some(LocalizedText::bilingual(
                    "Forward shortcuts like Cmd+K / Cmd+F directly to the shell instead of handling them in GitHunk.",
                    "启用后将 Cmd+K、Cmd+F 等快捷键直接透传给终端内 TUI 应用（如 Vim / Tmux）。",
                )),
                kind: SettingFieldKind::Bool { default: false },
            },
        ],
    }
}

/// Escapes a filesystem path for safe insertion into a shell command line.
pub fn shell_escape_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if raw.is_empty() {
        return "''".to_owned();
    }
    let is_safe = raw.chars().all(|c| {
        c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '+' | '@' | ':' | '~')
    });
    if is_safe {
        return raw.into_owned();
    }
    #[cfg(windows)]
    {
        format!("\"{}\"", raw.replace('"', "\\\""))
    }
    #[cfg(not(windows))]
    {
        format!("'{}'", raw.replace('\'', "'\\''"))
    }
}

pub fn format_dropped_paths_for_shell(paths: &[std::path::PathBuf]) -> String {
    paths
        .iter()
        .map(|p| shell_escape_path(p))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use githunk_plugin_api::PluginSettingsStore;
    use serde_json::json;
    use std::path::PathBuf;
    use std::rc::Rc;

    #[test]
    fn loads_defaults_and_clamps_terminal_settings() {
        let store = Rc::new(PluginSettingsStore::default());
        let view = store.read_view(TerminalPlugin::ID);
        let defaults = load_terminal_settings(&view);
        assert_eq!(defaults.scrollback_lines, 10_000);
        assert_eq!(defaults.line_height, 1.35);
        assert!(defaults.confirm_multiline_paste);
        assert!(!defaults.copy_on_select);

        store.set(TerminalPlugin::ID, "scrollback_lines", json!(50));
        store.set(TerminalPlugin::ID, "line_height", json!(4.5));
        store.set(TerminalPlugin::ID, "cursor_shape", json!("beam"));
        store.set(TerminalPlugin::ID, "copy_on_select", json!(true));
        store.set(TerminalPlugin::ID, "passthrough_app_shortcuts", json!(true));

        let loaded = load_terminal_settings(&view);
        assert_eq!(loaded.scrollback_lines, 500);
        assert_eq!(loaded.line_height, 2.0);
        assert_eq!(loaded.cursor_shape, Some(TerminalCursorShape::Beam));
        assert!(loaded.copy_on_select);
        assert!(loaded.passthrough_app_shortcuts);
    }

    #[test]
    fn shell_escape_path_handles_spaces_and_quotes() {
        assert_eq!(
            shell_escape_path(Path::new("/tmp/src/main.rs")),
            "/tmp/src/main.rs"
        );
        let escaped = format_dropped_paths_for_shell(&[
            PathBuf::from("/tmp/my file.txt"),
            PathBuf::from("/tmp/it's.rs"),
        ]);
        #[cfg(not(windows))]
        assert_eq!(escaped, "'/tmp/my file.txt' '/tmp/it'\\''s.rs'");
        #[cfg(windows)]
        assert_eq!(escaped, "\"/tmp/my file.txt\" \"/tmp/it's.rs\"");
    }
}
