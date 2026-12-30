use gpui_kit::component::{ThemeColor, ThemeConfig, ThemeConfigColors};
use gpui_kit::{Hsla, Rgba, SharedString};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeEditorMode {
    #[default]
    Visual,
    Json,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThemeFieldGroup {
    BaseUi,
    SidebarChrome,
    InteractiveAccent,
    StatusGit,
    ListsSurfaces,
}

impl ThemeFieldGroup {
    pub const ALL: &'static [Self] = &[
        Self::BaseUi,
        Self::SidebarChrome,
        Self::InteractiveAccent,
        Self::StatusGit,
        Self::ListsSurfaces,
    ];

    pub fn title_key(self) -> &'static str {
        match self {
            Self::BaseUi => "settings.theme_editor.group.base_ui",
            Self::SidebarChrome => "settings.theme_editor.group.sidebar_chrome",
            Self::InteractiveAccent => "settings.theme_editor.group.interactive_accent",
            Self::StatusGit => "settings.theme_editor.group.status_git",
            Self::ListsSurfaces => "settings.theme_editor.group.lists_surfaces",
        }
    }
}

pub struct ThemeColorFieldSpec {
    pub key: &'static str,
    pub group: ThemeFieldGroup,
    pub label_key: &'static str,
    pub desc_key: &'static str,
    pub get: fn(&ThemeConfigColors) -> Option<&SharedString>,
    pub set: fn(&mut ThemeConfigColors, Option<SharedString>),
    pub fallback: fn(&ThemeColor) -> Hsla,
}

macro_rules! color_field {
    ($key:expr, $group:expr, $label:expr, $desc:expr, $field:ident) => {
        ThemeColorFieldSpec {
            key: $key,
            group: $group,
            label_key: $label,
            desc_key: $desc,
            get: |c| c.$field.as_ref(),
            set: |c, v| c.$field = v,
            fallback: |tc| tc.$field,
        }
    };
}

pub const THEME_COLOR_FIELDS: &[ThemeColorFieldSpec] = &[
    // Base UI
    color_field!(
        "background",
        ThemeFieldGroup::BaseUi,
        "settings.theme_editor.field.background",
        "settings.theme_editor.field.background_desc",
        background
    ),
    color_field!(
        "foreground",
        ThemeFieldGroup::BaseUi,
        "settings.theme_editor.field.foreground",
        "settings.theme_editor.field.foreground_desc",
        foreground
    ),
    color_field!(
        "border",
        ThemeFieldGroup::BaseUi,
        "settings.theme_editor.field.border",
        "settings.theme_editor.field.border_desc",
        border
    ),
    color_field!(
        "muted.background",
        ThemeFieldGroup::BaseUi,
        "settings.theme_editor.field.muted",
        "settings.theme_editor.field.muted_desc",
        muted
    ),
    color_field!(
        "muted.foreground",
        ThemeFieldGroup::BaseUi,
        "settings.theme_editor.field.muted_foreground",
        "settings.theme_editor.field.muted_foreground_desc",
        muted_foreground
    ),
    color_field!(
        "popover.background",
        ThemeFieldGroup::BaseUi,
        "settings.theme_editor.field.popover",
        "settings.theme_editor.field.popover_desc",
        popover
    ),
    // Sidebar & Chrome
    color_field!(
        "sidebar.background",
        ThemeFieldGroup::SidebarChrome,
        "settings.theme_editor.field.sidebar",
        "settings.theme_editor.field.sidebar_desc",
        sidebar
    ),
    color_field!(
        "sidebar.foreground",
        ThemeFieldGroup::SidebarChrome,
        "settings.theme_editor.field.sidebar_foreground",
        "settings.theme_editor.field.sidebar_foreground_desc",
        sidebar_foreground
    ),
    color_field!(
        "sidebar.border",
        ThemeFieldGroup::SidebarChrome,
        "settings.theme_editor.field.sidebar_border",
        "settings.theme_editor.field.sidebar_border_desc",
        sidebar_border
    ),
    color_field!(
        "title_bar.background",
        ThemeFieldGroup::SidebarChrome,
        "settings.theme_editor.field.title_bar",
        "settings.theme_editor.field.title_bar_desc",
        title_bar
    ),
    color_field!(
        "tab_bar.background",
        ThemeFieldGroup::SidebarChrome,
        "settings.theme_editor.field.tab_bar",
        "settings.theme_editor.field.tab_bar_desc",
        tab_bar
    ),
    color_field!(
        "tab.active.background",
        ThemeFieldGroup::SidebarChrome,
        "settings.theme_editor.field.tab_active",
        "settings.theme_editor.field.tab_active_desc",
        tab_active
    ),
    // Interactive & Accent
    color_field!(
        "primary.background",
        ThemeFieldGroup::InteractiveAccent,
        "settings.theme_editor.field.primary",
        "settings.theme_editor.field.primary_desc",
        primary
    ),
    color_field!(
        "primary.foreground",
        ThemeFieldGroup::InteractiveAccent,
        "settings.theme_editor.field.primary_foreground",
        "settings.theme_editor.field.primary_foreground_desc",
        primary_foreground
    ),
    color_field!(
        "secondary.background",
        ThemeFieldGroup::InteractiveAccent,
        "settings.theme_editor.field.secondary",
        "settings.theme_editor.field.secondary_desc",
        secondary
    ),
    color_field!(
        "accent.background",
        ThemeFieldGroup::InteractiveAccent,
        "settings.theme_editor.field.accent",
        "settings.theme_editor.field.accent_desc",
        accent
    ),
    color_field!(
        "link",
        ThemeFieldGroup::InteractiveAccent,
        "settings.theme_editor.field.link",
        "settings.theme_editor.field.link_desc",
        link
    ),
    color_field!(
        "selection.background",
        ThemeFieldGroup::InteractiveAccent,
        "settings.theme_editor.field.selection",
        "settings.theme_editor.field.selection_desc",
        selection
    ),
    // Status & Git Semantics
    color_field!(
        "success.background",
        ThemeFieldGroup::StatusGit,
        "settings.theme_editor.field.success",
        "settings.theme_editor.field.success_desc",
        success
    ),
    color_field!(
        "warning.background",
        ThemeFieldGroup::StatusGit,
        "settings.theme_editor.field.warning",
        "settings.theme_editor.field.warning_desc",
        warning
    ),
    color_field!(
        "danger.background",
        ThemeFieldGroup::StatusGit,
        "settings.theme_editor.field.danger",
        "settings.theme_editor.field.danger_desc",
        danger
    ),
    color_field!(
        "info.background",
        ThemeFieldGroup::StatusGit,
        "settings.theme_editor.field.info",
        "settings.theme_editor.field.info_desc",
        info
    ),
    // Lists & Surfaces
    color_field!(
        "list.background",
        ThemeFieldGroup::ListsSurfaces,
        "settings.theme_editor.field.list",
        "settings.theme_editor.field.list_desc",
        list
    ),
    color_field!(
        "list.active.background",
        ThemeFieldGroup::ListsSurfaces,
        "settings.theme_editor.field.list_active",
        "settings.theme_editor.field.list_active_desc",
        list_active
    ),
    color_field!(
        "list.hover.background",
        ThemeFieldGroup::ListsSurfaces,
        "settings.theme_editor.field.list_hover",
        "settings.theme_editor.field.list_hover_desc",
        list_hover
    ),
];

pub fn find_color_field(key: &str) -> Option<&'static ThemeColorFieldSpec> {
    THEME_COLOR_FIELDS.iter().find(|spec| spec.key == key)
}

pub fn count_explicit_colors_in_group(
    colors: &ThemeConfigColors,
    group: ThemeFieldGroup,
) -> (usize, usize) {
    let mut explicit = 0usize;
    let mut total = 0usize;
    for spec in THEME_COLOR_FIELDS.iter().filter(|s| s.group == group) {
        total += 1;
        if (spec.get)(colors).is_some_and(|s| !s.trim().is_empty()) {
            explicit += 1;
        }
    }
    (explicit, total)
}

pub fn parse_hex_to_hsla(raw: &str) -> Option<Hsla> {
    let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    let (r, g, b, a) = match hex.len() {
        3 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            (r, g, b, 255)
        }
        4 => {
            let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
            let a = u8::from_str_radix(&hex[3..4], 16).ok()? * 17;
            (r, g, b, a)
        }
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            (r, g, b, 255)
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
            (r, g, b, a)
        }
        _ => return None,
    };
    let rgba = Rgba {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: f32::from(a) / 255.0,
    };
    Some(Hsla::from(rgba))
}

pub fn hsla_to_hex(color: Hsla) -> String {
    let rgba = color.to_rgb();
    let r = (rgba.r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (rgba.g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (rgba.b.clamp(0.0, 1.0) * 255.0).round() as u8;
    let a = (rgba.a.clamp(0.0, 1.0) * 255.0).round() as u8;
    if a == 255 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    }
}

pub fn theme_config_to_pretty_json(cfg: &ThemeConfig) -> Result<String, String> {
    serde_json::to_string_pretty(cfg)
        .map_err(|err| format!("Failed to serialize theme JSON: {err}"))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn all_field_specs_have_unique_keys_and_round_trip() {
        let mut keys = HashSet::new();
        let mut colors = ThemeConfigColors::default();
        for (ix, spec) in THEME_COLOR_FIELDS.iter().enumerate() {
            assert!(
                keys.insert(spec.key),
                "duplicate theme color field key: {}",
                spec.key
            );
            let value = SharedString::from(format!("#{:02x}88cc", (ix as u8).wrapping_mul(9)));
            (spec.set)(&mut colors, Some(value.clone()));
            assert_eq!((spec.get)(&colors), Some(&value));
            (spec.set)(&mut colors, None);
            assert_eq!((spec.get)(&colors), None);
        }
        assert_eq!(THEME_COLOR_FIELDS.len(), 25);
    }

    #[test]
    fn hex_and_hsla_round_trip_opaque_and_alpha() {
        for sample in ["#1e1e2e", "#ffffff", "#000000", "#3b82f6", "#10b98180"] {
            let hsla = parse_hex_to_hsla(sample).expect("valid hex");
            let formatted = hsla_to_hex(hsla);
            assert_eq!(formatted, sample);
        }
        assert_eq!(
            parse_hex_to_hsla("#abc").map(hsla_to_hex).as_deref(),
            Some("#aabbcc")
        );
        assert!(parse_hex_to_hsla("not-a-color").is_none());
        assert!(parse_hex_to_hsla("#12345").is_none());
    }

    #[test]
    fn group_explicit_count_tracks_overrides() {
        let mut colors = ThemeConfigColors::default();
        assert_eq!(
            count_explicit_colors_in_group(&colors, ThemeFieldGroup::StatusGit),
            (0, 4)
        );
        colors.success = Some("#22c55e".into());
        colors.danger = Some("#ef4444".into());
        assert_eq!(
            count_explicit_colors_in_group(&colors, ThemeFieldGroup::StatusGit),
            (2, 4)
        );
    }
}
