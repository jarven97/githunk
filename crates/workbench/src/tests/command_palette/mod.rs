mod dialog_focus;
mod filtering_and_shortcuts;
mod focus_and_callbacks;
mod plugins_and_submodules;
mod remote_recent_repos;

use super::*;

use crate::settings::{PullAction, ThemePreference};

use crate::ui::{
    CommandPaletteAction, CommandPaletteCatalog, CommandPaletteExternalApp,
    CommandPaletteRecentRepository, CommandPaletteRepoSnapshot, CommandPaletteSnapshot,
    CommandPaletteSubmodule, CommandPaletteWorktree, PaletteQueryMode,
};

use gpui_kit::component::IndexPath;

use gpui_kit::component::WindowExt as _;

fn sample_snapshot() -> CommandPaletteSnapshot {
    CommandPaletteSnapshot {
        repo: Some(CommandPaletteRepoSnapshot {
            tab_id: 1,
            origin: githunk_core::RepoOrigin::Local,
            busy: false,
            current_branch: "main".into(),
            branches: vec!["main".into(), "feat/palette".into()],
            worktrees: vec![
                CommandPaletteWorktree {
                    label: "githunk".into(),
                    branch: Some("main".into()),
                    path: PathBuf::from("/tmp/repo"),
                    is_current: true,
                    is_main: true,
                },
                CommandPaletteWorktree {
                    label: "palette".into(),
                    branch: Some("feat/palette".into()),
                    path: PathBuf::from("/tmp/repo/.worktrees/palette"),
                    is_current: false,
                    is_main: false,
                },
            ],
            submodules: vec![CommandPaletteSubmodule {
                name: "libs/core".into(),
                path: PathBuf::from("/tmp/repo/libs/core"),
            }],
            parent_repo_name: None,
            parent_repo_path: None,
            unstaged_count: 2,
            staged_count: 0,
            stash_count: 1,
            can_commit: false,
            can_undo: true,
            can_redo: false,
            has_head: true,
            has_visibility_filter: false,
            sidebar_collapsed: false,
            center_view: CenterView::Graph,
            diff_search_open: false,
            active_worktree: PathBuf::from("/tmp/repo"),
            workspace_files: Arc::from([
                PathBuf::from("README.md"),
                PathBuf::from("crates/app/src/main.rs"),
                PathBuf::from("crates/app/src/ui/command_palette.rs"),
                PathBuf::from("crates/pet/src/runtime.rs"),
            ]),
        }),
        tab_count: 2,
        active_tab_index: Some(0),
        plugin_commands: vec![githunk_ui::ui::PluginCommandItem {
            id: "terminal.toggle".into(),
            category: "Terminal".into(),
            label: "Open Terminal".into(),
            detail: None,
            icon: gpui_kit::assets::IconName::SquareTerminal,
            icon_path: None,
            keywords: vec![
                "open".into(),
                "terminal".into(),
                "shell".into(),
                "打开".into(),
                "终端".into(),
            ],
            disabled: false,
            shortcut: None,
            mru_key: Some("terminal.open".into()),
            async_keep_open: false,
        }],
        default_pull: PullAction::FastForwardIfPossible,
        external_apps: vec![
            CommandPaletteExternalApp {
                id: "vscode".into(),
                label: "Visual Studio Code".into(),
                is_default: true,
            },
            CommandPaletteExternalApp {
                id: "finder".into(),
                label: "Finder".into(),
                is_default: false,
            },
        ],
        inspector_collapsed: false,
        tab_bar_placement: githunk_ui::TabBarPlacement::Top,
        standalone_tab_bar_side: githunk_ui::StandaloneTabBarSide::Left,
        sidebar_placement: githunk_ui::SidebarPlacement::NavLeft,
        nav_sidebar_hover_open: false,
        diff_mode: DiffMode::Split,
        detached_diff_open: false,
        recent_repositories: vec![CommandPaletteRecentRepository {
            origin: githunk_core::RepoOrigin::Local,
            path: PathBuf::from("/tmp/repo"),
            display_name: None,
            display_path: None,
            icon_path: None,
        }],
        recent_workspace_groups: Vec::new(),
        current_theme: ThemePreference::Dark,
        mru_keys: vec!["git.push".into(), "terminal.open".into()],
        shortcuts: std::collections::HashMap::new(),
    }
}
