use std::borrow::Cow;
use std::collections::HashSet;

use gpui_kit::component::combobox::ComboboxState;
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Global, SharedString, Window, div, px};

pub const DEFAULT_CODE_FONT_FAMILY: &str = "JetBrains Mono";

#[cfg(not(target_family = "wasm"))]
pub const BUILTIN_CODE_FONTS: &[&str] = &["JetBrains Mono", "Cascadia Mono"];
#[cfg(target_family = "wasm")]
pub const BUILTIN_CODE_FONTS: &[&str] = &["JetBrains Mono"];

const JETBRAINS_MONO_REGULAR: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf");
const JETBRAINS_MONO_BOLD: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf");
#[cfg(not(target_family = "wasm"))]
const CASCADIA_MONO_REGULAR: &[u8] = include_bytes!("../assets/fonts/CascadiaMono-Regular.ttf");
#[cfg(not(target_family = "wasm"))]
const CASCADIA_MONO_BOLD: &[u8] = include_bytes!("../assets/fonts/CascadiaMono-Bold.ttf");

struct BuiltinFontsRegistered;

impl Global for BuiltinFontsRegistered {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeFontOption {
    pub name: String,
    pub is_builtin: bool,
}

impl SearchableListItem for CodeFontOption {
    type Value = String;

    fn title(&self) -> SharedString {
        self.name.clone().into()
    }

    fn value(&self) -> &String {
        &self.name
    }

    fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return true;
        }
        self.name.to_ascii_lowercase().contains(&q)
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;
        let name = self.name.clone();
        h_flex()
            .w_full()
            .min_w_0()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(name.clone())
                    .child(name),
            )
            .when(self.is_builtin, |row| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .px_1p5()
                        .py_0p5()
                        .rounded(px(4.0))
                        .bg(colors.secondary)
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(crate::t!("settings.code_font_family.builtin_badge").to_string()),
                )
            })
    }
}

pub type CodeFontComboboxState = ComboboxState<SearchableVec<CodeFontOption>>;

/// Registers GitHunk's bundled coding fonts (`JetBrains Mono` and `Cascadia Mono`,
/// static Regular + Bold faces) once per GPUI `App`.
pub fn register_builtin_fonts(cx: &mut App) {
    if cx.has_global::<BuiltinFontsRegistered>() {
        return;
    }
    cx.set_global(BuiltinFontsRegistered);
    #[cfg(not(target_family = "wasm"))]
    let fonts = vec![
        Cow::Borrowed(JETBRAINS_MONO_REGULAR),
        Cow::Borrowed(JETBRAINS_MONO_BOLD),
        Cow::Borrowed(CASCADIA_MONO_REGULAR),
        Cow::Borrowed(CASCADIA_MONO_BOLD),
    ];
    #[cfg(target_family = "wasm")]
    let fonts = vec![
        Cow::Borrowed(JETBRAINS_MONO_REGULAR),
        Cow::Borrowed(JETBRAINS_MONO_BOLD),
    ];
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        log::warn!("failed to register bundled coding fonts: {err}");
    }
}

/// Builds the ordered list of selectable code font families: bundled coding fonts
/// first, followed by installed desktop system fonts (excluding private `.` faces).
pub fn available_code_font_families(cx: &App) -> Vec<String> {
    #[cfg(target_family = "wasm")]
    {
        let _ = cx;
        merge_font_families(&[])
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let installed = cx.text_system().all_font_names();
        merge_font_families(&installed)
    }
}

/// Builds [`CodeFontOption`] entries for the Settings code font combobox.
pub fn code_font_options(cx: &App) -> Vec<CodeFontOption> {
    available_code_font_families(cx)
        .into_iter()
        .map(|name| {
            let is_builtin = BUILTIN_CODE_FONTS
                .iter()
                .any(|b| b.eq_ignore_ascii_case(&name));
            CodeFontOption { name, is_builtin }
        })
        .collect()
}

fn merge_font_families(installed: &[String]) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut result: Vec<String> = Vec::new();
    for builtin in BUILTIN_CODE_FONTS {
        let name = (*builtin).to_owned();
        if seen.insert(name.to_ascii_lowercase()) {
            result.push(name);
        }
    }
    let mut extras: Vec<String> = installed
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && !s.starts_with('.'))
        .filter(|s| seen.insert(s.to_ascii_lowercase()))
        .map(str::to_owned)
        .collect();
    extras.sort_by_key(|name| name.to_ascii_lowercase());
    result.extend(extras);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_font_bytes_are_valid_truetype() {
        for bytes in [
            JETBRAINS_MONO_REGULAR,
            JETBRAINS_MONO_BOLD,
            CASCADIA_MONO_REGULAR,
            CASCADIA_MONO_BOLD,
        ] {
            assert!(bytes.len() > 10_000);
            assert_eq!(&bytes[..4], &[0x00, 0x01, 0x00, 0x00]);
        }
    }

    #[test]
    fn merge_font_families_puts_builtins_first_and_filters_hidden() {
        let installed = vec![
            ".AppleSystemUIFont".to_owned(),
            "Menlo".to_owned(),
            "JetBrains Mono".to_owned(),
            "Fira Code".to_owned(),
            "menlo".to_owned(),
        ];
        let merged = merge_font_families(&installed);
        assert_eq!(
            merged,
            vec!["JetBrains Mono", "Cascadia Mono", "Fira Code", "Menlo"]
        );
    }

    #[test]
    fn code_font_option_matches_case_insensitively() {
        let opt = CodeFontOption {
            name: "JetBrains Mono".to_owned(),
            is_builtin: true,
        };
        assert!(opt.matches(""));
        assert!(opt.matches("jetbrains"));
        assert!(opt.matches("MONO"));
        assert!(!opt.matches("Cascadia"));
    }
}
