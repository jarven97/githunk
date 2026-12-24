mod palette;
pub use palette::{
    BUILTIN_THEMES, workspace_color_accent, workspace_color_pill_fg, workspace_color_soft_bg,
};

use std::rc::Rc;

use gpui_kit::component::ThemeConfig;

use crate::settings::ThemePreference;

#[derive(Clone, Copy)]
pub struct BuiltinThemeSpec {
    pub preference: ThemePreference,
    pub name: &'static str,
    pub is_dark: bool,
    pub background: &'static str,
    pub sidebar: &'static str,
    pub foreground: &'static str,
    pub muted: &'static str,
    pub muted_foreground: &'static str,
    pub border: &'static str,
    pub primary: &'static str,
    pub primary_foreground: &'static str,
    pub accent: &'static str,
    pub accent_foreground: &'static str,
    pub secondary: &'static str,
    pub ring: &'static str,
    pub list_active: &'static str,
    pub list_hover: &'static str,
    pub danger: &'static str,
    pub warning: &'static str,
    pub success: &'static str,
    pub info: &'static str,
}

impl BuiltinThemeSpec {
    pub fn to_theme_config(self) -> Rc<ThemeConfig> {
        let mode = if self.is_dark { "dark" } else { "light" };
        let mut colors = serde_json::Map::new();
        for (key, value) in [
            ("background", self.background),
            ("foreground", self.foreground),
            ("sidebar.background", self.sidebar),
            ("sidebar.foreground", self.foreground),
            ("sidebar.border", self.border),
            ("sidebar.accent.background", self.accent),
            ("sidebar.accent.foreground", self.accent_foreground),
            ("sidebar.primary.background", self.primary),
            ("sidebar.primary.foreground", self.primary_foreground),
            ("title_bar.background", self.sidebar),
            ("title_bar.border", self.border),
            ("tab_bar.background", self.sidebar),
            ("tab.active.background", self.background),
            ("tab.active.foreground", self.foreground),
            ("tab.foreground", self.muted_foreground),
            ("border", self.border),
            ("input.border", self.border),
            ("ring", self.ring),
            ("caret", self.primary),
            ("primary.background", self.primary),
            ("primary.hover.background", self.primary),
            ("primary.active.background", self.primary),
            ("primary.foreground", self.primary_foreground),
            ("secondary.background", self.secondary),
            ("secondary.hover.background", self.accent),
            ("secondary.active.background", self.accent),
            ("secondary.foreground", self.foreground),
            ("accent.background", self.accent),
            ("accent.foreground", self.accent_foreground),
            ("muted.background", self.muted),
            ("muted.foreground", self.muted_foreground),
            ("popover.background", self.background),
            ("popover.foreground", self.foreground),
            ("group_box.background", self.sidebar),
            ("group_box.foreground", self.foreground),
            ("list.background", self.background),
            ("list.even.background", self.background),
            ("list.head.background", self.sidebar),
            ("list.hover.background", self.list_hover),
            ("list.active.background", self.list_active),
            ("list.active.border", self.primary),
            ("list.highlight.foreground", self.primary),
            ("link", self.primary),
            ("link.hover", self.primary),
            ("link.active", self.primary),
            ("selection.background", self.list_active),
            ("drag_border", self.primary),
            ("danger.background", self.danger),
            ("danger.foreground", "#ffffff"),
            ("warning.background", self.warning),
            ("warning.foreground", "#111111"),
            ("success.background", self.success),
            ("success.foreground", "#ffffff"),
            ("info.background", self.info),
            ("info.foreground", "#ffffff"),
            ("progress_bar.background", self.primary),
        ] {
            colors.insert(key.to_owned(), serde_json::Value::String(value.to_owned()));
        }
        let mut syntax = serde_json::Map::new();
        let color_style = |color: &str| serde_json::json!({ "color": color });
        let italic_color_style =
            |color: &str| serde_json::json!({ "color": color, "font_style": "italic" });
        for (key, style) in [
            ("comment", italic_color_style(self.muted_foreground)),
            ("comment.doc", italic_color_style(self.muted_foreground)),
            ("keyword", color_style(self.primary)),
            ("preproc", color_style(self.primary)),
            ("tag", color_style(self.primary)),
            ("tag.doctype", color_style(self.primary)),
            ("label", color_style(self.primary)),
            ("function", color_style(self.info)),
            ("link_text", color_style(self.info)),
            (
                "title",
                serde_json::json!({ "color": self.info, "font_weight": 600 }),
            ),
            ("string", color_style(self.success)),
            ("string.escape", color_style(self.warning)),
            ("string.regex", color_style(self.warning)),
            ("string.special", color_style(self.success)),
            ("string.special.symbol", color_style(self.danger)),
            ("text.literal", color_style(self.success)),
            ("text.code.span", color_style(self.success)),
            ("type", color_style(self.warning)),
            ("constructor", color_style(self.warning)),
            ("enum", color_style(self.warning)),
            ("variant", color_style(self.warning)),
            ("attribute", color_style(self.warning)),
            ("number", color_style(self.danger)),
            ("boolean", color_style(self.danger)),
            ("constant", color_style(self.danger)),
            ("variable.special", color_style(self.danger)),
            ("property", color_style(self.foreground)),
            ("variable", color_style(self.foreground)),
            ("embedded", color_style(self.foreground)),
            ("primary", color_style(self.foreground)),
            ("operator", color_style(self.muted_foreground)),
            ("punctuation", color_style(self.muted_foreground)),
            ("punctuation.bracket", color_style(self.muted_foreground)),
            ("punctuation.delimiter", color_style(self.muted_foreground)),
            ("punctuation.list_marker", color_style(self.primary)),
            ("punctuation.special", color_style(self.primary)),
            ("link_uri", italic_color_style(self.muted_foreground)),
            ("emphasis", serde_json::json!({ "font_style": "italic" })),
            ("emphasis.strong", serde_json::json!({ "font_weight": 700 })),
        ] {
            syntax.insert(key.to_owned(), style);
        }

        let highlight = serde_json::json!({
            "editor.foreground": self.foreground,
            "editor.background": self.background,
            "editor.active_line.background": self.list_hover,
            "editor.line_number": self.muted_foreground,
            "editor.active_line_number": self.foreground,
            "editor.gutter.background": self.background,
            "created": self.success,
            "deleted": self.danger,
            "modified": self.warning,
            "error": self.danger,
            "warning": self.warning,
            "info": self.info,
            "hint": self.primary,
            "success": self.success,
            "syntax": syntax,
        });

        let mut root = serde_json::Map::new();
        root.insert(
            "name".to_owned(),
            serde_json::Value::String(self.name.to_owned()),
        );
        root.insert(
            "mode".to_owned(),
            serde_json::Value::String(mode.to_owned()),
        );
        root.insert("colors".to_owned(), serde_json::Value::Object(colors));
        root.insert("highlight".to_owned(), highlight);
        let config: ThemeConfig = serde_json::from_value(serde_json::Value::Object(root))
            .expect("builtin gpui-kit theme config must be valid");
        Rc::new(config)
    }
}

pub fn builtin_theme_spec(preference: ThemePreference) -> Option<&'static BuiltinThemeSpec> {
    BUILTIN_THEMES
        .iter()
        .find(|spec| spec.preference == preference)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_builtin_themes_include_theme_matched_highlight_palettes() {
        for spec in BUILTIN_THEMES {
            let config = spec.to_theme_config();
            let highlight = config
                .highlight
                .as_ref()
                .expect("builtin theme must populate highlight palette");
            assert!(highlight.syntax.keyword.is_some());
            assert!(highlight.syntax.string.is_some());
            assert!(highlight.syntax.function.is_some());
            assert!(highlight.syntax.comment.is_some());
        }

        let dracula = builtin_theme_spec(ThemePreference::Dracula)
            .unwrap()
            .to_theme_config();
        let tokyo = builtin_theme_spec(ThemePreference::TokyoNight)
            .unwrap()
            .to_theme_config();
        assert_ne!(
            dracula.highlight.as_ref().unwrap().syntax.keyword,
            tokyo.highlight.as_ref().unwrap().syntax.keyword
        );
    }
}
