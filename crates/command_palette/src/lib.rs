//! Generic, reusable command and quick-open file palette built on `gpui-kit`.
//!
//! Callers supply domain actions `A: Clone + 'static`, static [`PaletteGroup`]s,
//! optional [`PaletteLazySource`] implementations (for large dynamically filtered
//! collections such as branches or workspace files), and an optional dynamic
//! provider for query-time entries.

mod filter;
mod model;
mod view;
#[cfg(all(test, not(target_family = "wasm")))]
mod view_tests;

rust_i18n::i18n!("locales", fallback = "en");

pub fn set_locale(locale: &str) {
    rust_i18n::set_locale(locale);
}

pub use filter::{
    find_case_insensitive_substring, fuzzy_match_score, fuzzy_match_with_ranges,
    highlights_for_label, is_word_separator, merge_ranges, parse_query, score_entry,
};
pub use model::{
    FilteredCommandPalette, PALETTE_MRU_LIMIT, PaletteCatalog, PaletteEntry, PaletteEntryScope,
    PaletteEntrySearchIndex, PaletteGroup, PaletteLazySource, PalettePresentation,
    PaletteQueryMode, PaletteUnfilteredGroup,
};
pub use view::{
    CommandPaletteView, PaletteCloseCallback, PaletteDynamicProvider, PaletteExecuteCallback,
    PaletteRootDecorator, PaletteSwitchModeCallback, create_inline_command_palette,
    open_command_palette,
};

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    #[test]
    fn command_palette_locales_have_identical_keys() {
        let keys = |source: &str| {
            source
                .lines()
                .filter_map(|line| {
                    let line = line.trim();
                    if line.is_empty() || line.starts_with('#') || line.starts_with("_version:") {
                        return None;
                    }
                    line.split_once(':').map(|(key, _)| key.to_string())
                })
                .collect::<BTreeSet<_>>()
        };
        assert_eq!(
            keys(include_str!("../locales/en.yml")),
            keys(include_str!("../locales/zh-CN.yml"))
        );
    }

    #[test]
    fn generic_palette_filters_commands_and_files_with_mru_and_dynamic_items() {
        use super::*;

        #[derive(Clone, Debug, PartialEq, Eq)]
        enum DemoAction {
            OpenFile(String),
            Refresh,
            Commit,
            Dynamic(String),
        }

        let cmd_group = PaletteGroup {
            id: "actions".into(),
            label: "Actions".into(),
            items: vec![
                PaletteEntry::new(
                    "cmd.refresh",
                    PaletteEntryScope::Command,
                    "Git",
                    "Refresh Repository",
                    gpui_kit::assets::IconName::RefreshCw,
                    DemoAction::Refresh,
                )
                .with_keywords(&["reload", "fetch"]),
                PaletteEntry::new(
                    "cmd.commit",
                    PaletteEntryScope::Command,
                    "Git",
                    "Commit Staged",
                    gpui_kit::assets::IconName::Check,
                    DemoAction::Commit,
                )
                .disabled(true),
            ],
        };
        let file_group = PaletteGroup {
            id: "files".into(),
            label: "Files".into(),
            items: vec![
                PaletteEntry::new(
                    "file:src/main.rs",
                    PaletteEntryScope::File,
                    "File",
                    "main.rs",
                    gpui_kit::assets::IconName::FileCode,
                    DemoAction::OpenFile("src/main.rs".into()),
                )
                .with_detail("src"),
            ],
        };

        let catalog =
            PaletteCatalog::new(vec![cmd_group, file_group], vec!["cmd.refresh".to_owned()]);

        let unfiltered_cmds = catalog.filter(">");
        assert_eq!(unfiltered_cmds.mode(), PaletteQueryMode::CommandsOnly);
        assert_eq!(unfiltered_cmds.matched_count(), 2);
        assert_eq!(
            unfiltered_cmds.action_at_row(unfiltered_cmds.first_enabled_row().unwrap()),
            Some(DemoAction::Refresh)
        );

        let files = catalog.filter("main");
        assert_eq!(files.mode(), PaletteQueryMode::FilesOnly);
        assert_eq!(files.matched_count(), 1);
        assert_eq!(
            files.action_at_row(files.first_enabled_row().unwrap()),
            Some(DemoAction::OpenFile("src/main.rs".into()))
        );

        let dyn_entry = PaletteEntry::new(
            "dyn:1",
            PaletteEntryScope::Command,
            "Plugin",
            "Dynamic Item",
            gpui_kit::assets::IconName::Search,
            DemoAction::Dynamic("1".into()),
        )
        .async_keep_open(true);
        let with_dyn = catalog.filter_with_dynamic(">reload", &[dyn_entry]);
        assert_eq!(with_dyn.matched_count(), 2);
        let first = with_dyn.first_enabled_row().unwrap();
        assert_eq!(
            with_dyn.action_at_row(first),
            Some(DemoAction::Dynamic("1".into()))
        );
        assert!(with_dyn.row_keeps_palette_open(first));
    }
}
