use super::*;
use crate::settings::{PullAction, ThemePreference};
use crate::ui::{
    CommandPaletteAction, CommandPaletteCatalog, CommandPaletteRepoSnapshot,
    CommandPaletteSnapshot, CommandPaletteWorktree,
};
use gpui_kit::component::IndexPath;
use gpui_kit::component::WindowExt as _;

#[test]
fn command_palette_catalog_maps_index_paths_across_groups() {
    rust_i18n::set_locale("en");
    let snapshot = CommandPaletteSnapshot {
        repo: Some(CommandPaletteRepoSnapshot {
            tab_id: 1,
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
            unstaged_count: 2,
            staged_count: 0,
            stash_count: 1,
            can_commit: false,
            sidebar_collapsed: false,
            center_view: CenterView::Graph,
            active_worktree: PathBuf::from("/tmp/repo"),
        }),
        default_pull: PullAction::FastForwardIfPossible,
        external_app_label: "Finder".into(),
        inspector_collapsed: false,
        log_panel_open: false,
        diff_mode: DiffMode::Split,
        recent_repositories: vec![PathBuf::from("/tmp/repo")],
        current_theme: ThemePreference::Dark,
    };

    let catalog = CommandPaletteCatalog::build(&snapshot);
    assert_eq!(
        catalog.action_at(IndexPath::new(0).section(0)),
        Some(CommandPaletteAction::FetchAll)
    );
    assert_eq!(
        catalog.action_at(IndexPath::new(1).section(1)),
        Some(CommandPaletteAction::SwitchBranch("feat/palette".into()))
    );
    assert_eq!(
        catalog.action_at(IndexPath::new(1).section(2)),
        Some(CommandPaletteAction::SwitchWorktree {
            tab_id: 1,
            path: PathBuf::from("/tmp/repo/.worktrees/palette"),
        })
    );
    assert_eq!(catalog.action_at(IndexPath::new(99).section(99)), None);
}

#[test]
fn command_palette_opens_filters_and_executes_action_via_keyboard() {
    with_test_context("command_palette_keyboard_flow", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|_, cx| cx.set_reduce_motion(true));

        #[cfg(target_os = "macos")]
        cx.simulate_keystrokes("cmd-k");
        #[cfg(not(target_os = "macos"))]
        cx.simulate_keystrokes("ctrl-k");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert!(
            cx.update(|window, cx| window.has_active_dialog(cx)),
            "shortcut opens the command palette dialog"
        );
        assert!(element_exists(cx, "command-palette-dialog".into()));

        // Type to filter for Settings and press Enter to execute.
        cx.simulate_input("Settings");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert!(
            !cx.update(|window, cx| window.has_active_dialog(cx)),
            "confirming a command closes the palette dialog"
        );
        let active_tab_id = with_app(cx, |cx| app.read(cx).active_app_tab().map(|tab| tab.id));
        assert_eq!(active_tab_id, Some(AppTabId::Settings));
    });
}

#[test]
fn command_palette_escape_clears_query_then_closes_dialog() {
    with_test_context("command_palette_escape_flow", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|_, cx| cx.set_reduce_motion(true));

        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.open_command_palette(window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));

        cx.simulate_input("push");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        // First Escape clears the non-empty query; palette stays open.
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            cx.update(|window, cx| window.has_active_dialog(cx)),
            "first escape clears the query without closing the dialog"
        );

        // Second Escape closes the dialog and resets command_palette_open.
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        assert!(!with_app(cx, |cx| app.read(cx).command_palette_open));
    });
}

#[test]
fn command_palette_toggles_inspector_panel() {
    with_test_context("command_palette_toggle_inspector", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|_, cx| cx.set_reduce_motion(true));

        let initial_collapsed = with_app(cx, |cx| app.read(cx).inspector_collapsed);

        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.open_command_palette(window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let query = if initial_collapsed {
            "Expand inspector"
        } else {
            "Collapse inspector"
        };
        cx.simulate_input(query);
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert_eq!(
            with_app(cx, |cx| app.read(cx).inspector_collapsed),
            !initial_collapsed
        );
    });
}
