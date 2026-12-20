use super::*;
use crate::BottomPanelTab;
use crate::settings::{PullAction, ThemePreference};
use crate::ui::{
    CommandPaletteAction, CommandPaletteCatalog, CommandPaletteExternalApp,
    CommandPalettePetSnapshot, CommandPaletteRepoSnapshot, CommandPaletteSnapshot,
    CommandPaletteSubmodule, CommandPaletteWorktree, PaletteQueryMode,
};
use gpui_kit::component::IndexPath;
use gpui_kit::component::WindowExt as _;

fn sample_snapshot() -> CommandPaletteSnapshot {
    CommandPaletteSnapshot {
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
        plugin_commands: Vec::new(),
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
        log_panel_open: false,
        bottom_panel_tab: BottomPanelTab::RepoLog,
        terminal_session_count: 0,
        diff_mode: DiffMode::Split,
        recent_repositories: vec![PathBuf::from("/tmp/repo")],
        recent_workspace_groups: Vec::new(),
        current_theme: ThemePreference::Dark,
        pet: CommandPalettePetSnapshot {
            species: githunk_pet::PetSpecies::Cat,
            habitat: githunk_pet::PetHabitatMode::Docked,
            quiet_mode: false,
            cursor_chase: false,
            focus_running: false,
        },
        mru_keys: vec!["git.push".into(), "terminal.open".into()],
        shortcuts: std::collections::HashMap::new(),
    }
}

#[test]
fn command_palette_supports_mru_prefixes_multitoken_and_disabled_at_bottom() {
    rust_i18n::set_locale("en");
    let catalog = CommandPaletteCatalog::build(&sample_snapshot());

    // Empty `>` query places Recently Used first and Unavailable last.
    let empty = catalog.filter("> ");
    assert_eq!(empty.mode(), PaletteQueryMode::CommandsOnly);
    assert_eq!(
        empty.action_at(IndexPath::new(0).section(0)),
        Some(CommandPaletteAction::Push)
    );
    assert_eq!(
        empty.action_at(IndexPath::new(1).section(0)),
        Some(CommandPaletteAction::OpenTerminal)
    );
    let labels = empty.group_labels();
    assert_eq!(
        labels.first().and_then(|s| s.as_deref()),
        Some("Recently Used")
    );
    assert_eq!(
        labels.last().and_then(|s| s.as_deref()),
        Some("Unavailable")
    );
    assert_eq!(empty.action_at(IndexPath::new(99).section(99)), None);

    // Multi-token search matches "close tab" and puts enabled results before disabled ones.
    let close_tab = catalog.filter("> close tab");
    let actions = close_tab.all_actions();
    assert!(
        actions.iter().any(
            |(action, disabled)| *action == CommandPaletteAction::CloseCurrentTab && !disabled
        )
    );
    assert!(
        actions
            .iter()
            .any(|(action, disabled)| *action == CommandPaletteAction::CloseOtherTabs && !disabled)
    );

    // "close" includes disabled commands (like Close Diff / Close Terminal) strictly at the bottom.
    let close_all = catalog.filter("> close");
    let close_actions = close_all.all_actions();
    let first_disabled = close_actions.iter().position(|(_, disabled)| *disabled);
    let last_enabled = close_actions.iter().rposition(|(_, disabled)| !disabled);
    assert!(first_disabled.is_some());
    assert!(last_enabled.is_some());
    assert!(last_enabled.unwrap() < first_disabled.unwrap());

    // `>` merges commands, branches, and worktrees into one command mode.
    let merged = catalog.filter("> palette");
    assert_eq!(merged.mode(), PaletteQueryMode::CommandsOnly);
    let merged_actions = merged.all_actions();
    assert!(
        merged_actions
            .iter()
            .any(|(a, _)| *a == CommandPaletteAction::SwitchBranch("feat/palette".into()))
    );
    assert!(merged_actions.iter().any(|(a, _)| {
        *a == CommandPaletteAction::SwitchWorktree {
            tab_id: 1,
            path: PathBuf::from("/tmp/repo/.worktrees/palette"),
        }
    }));

    // External app search works by app name ("> open vscode").
    let open_vscode = catalog.filter("> open vscode");
    assert_eq!(
        open_vscode.action_at(IndexPath::new(0).section(0)),
        Some(CommandPaletteAction::OpenInExternalApp("vscode".into()))
    );

    // VS Code word-boundary abbreviations match, while scattered mid-word hex hashes do not.
    let cct = catalog.filter("> cct");
    assert!(
        cct.all_actions()
            .iter()
            .any(|(a, _)| *a == CommandPaletteAction::CloseCurrentTab)
    );
    let fp = catalog.filter("> fp");
    assert!(
        fp.all_actions()
            .iter()
            .any(|(a, _)| *a == CommandPaletteAction::SwitchBranch("feat/palette".into()))
    );
    assert!(catalog.filter("> deadbee").all_actions().is_empty());
    assert!(catalog.filter("> a3f9b2c").all_actions().is_empty());
}

#[test]
fn command_palette_matches_english_open_close_keywords_in_zh_cn_locale() {
    rust_i18n::set_locale("zh-CN");
    let catalog = CommandPaletteCatalog::build(&sample_snapshot());

    let open_terminal = catalog.filter("> open terminal");
    assert!(
        open_terminal
            .all_actions()
            .iter()
            .any(|(a, disabled)| *a == CommandPaletteAction::OpenTerminal && !disabled)
    );

    let close_sidebar = catalog.filter("> close sidebar");
    assert!(
        close_sidebar.all_actions().iter().any(|(a, disabled)| *a
            == CommandPaletteAction::SetSidebarCollapsed(true)
            && !disabled)
    );
}

#[test]
fn command_palette_opens_filters_and_executes_action_via_keyboard() {
    with_test_context("command_palette_keyboard_flow", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|_, cx| cx.set_reduce_motion(true));

        #[cfg(target_os = "macos")]
        cx.simulate_keystrokes("cmd-shift-p");
        #[cfg(not(target_os = "macos"))]
        cx.simulate_keystrokes("ctrl-shift-p");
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
        let mru = with_app(cx, |cx| {
            app.read(cx)
                .settings_form
                .settings
                .command_palette_mru
                .clone()
        });
        assert_eq!(mru.first().map(String::as_str), Some("settings.open"));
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
        cx.run_until_parked();
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        assert!(!with_app(cx, |cx| app.read(cx).command_palette_open));
    });
}

#[test]
fn embedded_command_palette_escape_clears_query_then_closes_inside_shell() {
    with_test_context("embedded_command_palette_escape_flow", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|_, cx| {
            cx.set_reduce_motion(true);
            app.update(cx, |app, _| {
                app.platform_callbacks.window_chrome = githunk_ui::WindowChromeOptions {
                    window_corner_radius: Some(gpui_kit::px(10.0)),
                    stop_titlebar_control_mouse_down: true,
                    collapse_fullscreen_titlebar_inset: false,
                };
                app.platform_callbacks.command_palette_presentation =
                    githunk_ui::CommandPalettePresentation::InlineOverlay;
            });
        });

        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.open_command_palette(window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert!(
            !cx.update(|window, cx| window.has_active_dialog(cx)),
            "inline overlay mode must mount command palette inside AppShell rather than global dialog"
        );
        assert!(with_app(cx, |cx| app.read(cx).command_palette_open));
        assert!(with_app(cx, |cx| app
            .read(cx)
            .command_palette_view
            .is_some()));

        cx.simulate_input("push");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        // First Escape clears the non-empty query; inline overlay palette stays open.
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            with_app(cx, |cx| app.read(cx).command_palette_open),
            "first escape clears the query without closing the inline overlay palette"
        );

        // Second Escape closes the inline overlay palette cleanly and restores AppShell focus.
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
        assert!(
            !with_app(cx, |cx| app.read(cx).command_palette_open),
            "second escape must close the inline overlay command palette"
        );
        assert!(with_app(cx, |cx| app
            .read(cx)
            .command_palette_view
            .is_none()));
        assert!(
            cx.update(|window, cx| app.read(cx).focus_handle.is_focused(window)),
            "closing the inline overlay command palette must restore AppShell focus"
        );

        // Re-open and toggle close via open_command_palette; focus must also be restored.
        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.open_command_palette(window, cx));
        });
        cx.run_until_parked();
        assert!(with_app(cx, |cx| app.read(cx).command_palette_open));
        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.open_command_palette(window, cx));
        });
        cx.run_until_parked();
        assert!(!with_app(cx, |cx| app.read(cx).command_palette_open));
        assert!(
            cx.update(|window, cx| app.read(cx).focus_handle.is_focused(window)),
            "toggling the inline overlay command palette closed must restore AppShell focus"
        );
    });
}

#[test]
fn injected_host_callbacks_isolate_theme_and_locale_from_native_globals() {
    use std::rc::Rc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    with_test_context("injected_host_callbacks_isolation", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);

        let theme_calls = Arc::new(AtomicUsize::new(0));
        let locale_calls = Arc::new(AtomicUsize::new(0));
        let native_menu_refreshes = Arc::new(AtomicUsize::new(0));

        let theme_calls_cb = Arc::clone(&theme_calls);
        let locale_calls_cb = Arc::clone(&locale_calls);
        let native_menu_refreshes_cb = Arc::clone(&native_menu_refreshes);

        cx.update(|_, cx| {
            cx.set_global(crate::shell::CurrentThemePreference(ThemePreference::Dark));
            app.update(cx, |app, _| {
                app.platform_callbacks.on_theme_change = Some(Rc::new(move |_pref, _cx| {
                    theme_calls_cb.fetch_add(1, Ordering::SeqCst);
                }));
                app.platform_callbacks.on_locale_change = Some(Rc::new(move |_locale, _cx| {
                    locale_calls_cb.fetch_add(1, Ordering::SeqCst);
                }));
                app.platform_callbacks.on_refresh_native_menus = Rc::new(move |_recent, _cx| {
                    native_menu_refreshes_cb.fetch_add(1, Ordering::SeqCst);
                });
            });
        });

        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.set_theme(ThemePreference::Light, cx);
                app.set_language(
                    crate::settings::LanguagePreference::SimplifiedChinese,
                    window,
                    cx,
                );
            });
        });
        cx.run_until_parked();

        assert_eq!(theme_calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            cx.update(|_, cx| cx.global::<crate::shell::CurrentThemePreference>().0),
            ThemePreference::Dark,
            "injected on_theme_change must not overwrite global CurrentThemePreference"
        );
        assert_eq!(locale_calls.load(Ordering::SeqCst), 1);
        assert_eq!(
            native_menu_refreshes.load(Ordering::SeqCst),
            0,
            "injected on_locale_change must not trigger native menu refresh"
        );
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
            "open inspector"
        } else {
            "close inspector"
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

#[test]
fn command_palette_exposes_pet_commands_for_visible_and_hidden_pet() {
    rust_i18n::set_locale("en");

    let mut visible_snapshot = sample_snapshot();
    visible_snapshot.pet.species = githunk_pet::PetSpecies::Cat;
    let visible_catalog = CommandPaletteCatalog::build(&visible_snapshot);
    let visible_pet_results = visible_catalog.filter("> pet");
    let visible_actions: Vec<CommandPaletteAction> = visible_pet_results
        .all_actions()
        .into_iter()
        .map(|(action, _)| action)
        .collect();
    assert!(visible_actions.contains(&CommandPaletteAction::PetFeedTreat));
    assert!(visible_actions.contains(&CommandPaletteAction::PetDoTrick));
    assert!(visible_actions.contains(&CommandPaletteAction::PetToggleFocus25));
    assert!(visible_actions.contains(&CommandPaletteAction::PetToggleQuietMode));
    assert!(!visible_actions.contains(&CommandPaletteAction::PetWake));

    let mut hidden_snapshot = sample_snapshot();
    hidden_snapshot.pet.species = githunk_pet::PetSpecies::None;
    let hidden_catalog = CommandPaletteCatalog::build(&hidden_snapshot);
    let hidden_actions: Vec<CommandPaletteAction> = hidden_catalog
        .filter("> pet")
        .all_actions()
        .into_iter()
        .map(|(action, _)| action)
        .collect();
    assert!(hidden_actions.contains(&CommandPaletteAction::PetWake));
    assert!(!hidden_actions.contains(&CommandPaletteAction::PetFeedTreat));
}

#[test]
fn command_palette_executes_pet_commands_without_stealing_focus() {
    with_test_context("command_palette_pet_execute_focus", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|_, cx| cx.set_reduce_motion(true));

        let focus_handle = cx.update(|window, cx| {
            let handle = cx.focus_handle();
            window.focus(&handle, cx);
            handle
        });
        assert!(cx.update(|window, _| focus_handle.is_focused(window)));

        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.execute_command_palette_action(
                    CommandPaletteAction::PetToggleQuietMode,
                    window,
                    cx,
                );
            });
        });
        assert!(with_app(cx, |cx| app
            .read(cx)
            .settings_form
            .settings
            .pet
            .quiet_mode));
        assert!(
            cx.update(|window, _| focus_handle.is_focused(window)),
            "toggling quiet mode must not steal focus"
        );

        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.execute_command_palette_action(
                    CommandPaletteAction::PetToggleFocus25,
                    window,
                    cx,
                );
            });
        });
        let focus_running = with_app(cx, |cx| {
            app.read(cx).pet_controller.read(cx).runtime.focus.status
                == githunk_pet::PetFocusStatus::Running
        });
        assert!(focus_running);
        assert!(
            cx.update(|window, _| focus_handle.is_focused(window)),
            "starting focus session must not steal focus"
        );

        // Calling PetToggleFocus25 a second time stops the active focus session.
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.execute_command_palette_action(
                    CommandPaletteAction::PetToggleFocus25,
                    window,
                    cx,
                );
            });
        });
        let focus_idle = with_app(cx, |cx| {
            app.read(cx).pet_controller.read(cx).runtime.focus.status
                == githunk_pet::PetFocusStatus::Idle
        });
        assert!(focus_idle);
        assert!(cx.update(|window, _| focus_handle.is_focused(window)));
    });
}

#[test]
fn pet_workflow_signals_throttle_and_preserve_focus() {
    with_test_context("pet_workflow_signals_throttle_focus", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|_, cx| cx.set_reduce_motion(true));

        let focus_handle = cx.update(|window, cx| {
            let handle = cx.focus_handle();
            window.focus(&handle, cx);
            handle
        });
        assert!(cx.update(|window, _| focus_handle.is_focused(window)));

        // Typing pulse, commit success, and review signals update state without stealing focus.
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.notify_pet_typing_pulse(cx);
                app.pet_commit_success("fix(pet): preserve editor focus", cx);
                app.pet_file_reviewed(cx);
                app.pet_git_event(githunk_pet::PetGitEvent::ReviewAllViewed, cx);
            });
        });
        let (commits, reviewed) = with_app(cx, |cx| {
            let j = &app.read(cx).settings_form.settings.pet.journal;
            (j.commits, j.files_reviewed)
        });
        assert_eq!(commits, 1);
        assert_eq!(reviewed, 1);
        assert!(
            cx.update(|window, _| focus_handle.is_focused(window)),
            "git/review/typing pet signals must not steal focus"
        );

        // Terminal alert fires when terminal is closed, then throttles for 15s.
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.bottom_panel.log_panel_open = false;
                app.bottom_panel.last_terminal_pet_alert = None;
                app.trigger_terminal_pet_alert(cx);
            });
        });
        let (motion_after_alert, first_alert_at) = with_app(cx, |cx| {
            let app_ref = app.read(cx);
            (
                app_ref.pet_controller.read(cx).runtime.motion,
                app_ref.bottom_panel.last_terminal_pet_alert,
            )
        });
        assert_eq!(motion_after_alert, githunk_pet::PetMotion::Alert);
        assert!(first_alert_at.is_some());
        assert!(cx.update(|window, _| focus_handle.is_focused(window)));

        // Immediate repeat inside 15s cooldown is throttled.
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.trigger_terminal_pet_alert(cx);
            });
        });
        let second_alert_at = with_app(cx, |cx| app.read(cx).bottom_panel.last_terminal_pet_alert);
        assert_eq!(second_alert_at, first_alert_at);

        // Suppressed when terminal panel is visible and focused.
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.bottom_panel.last_terminal_pet_alert = None;
                app.bottom_panel.log_panel_open = true;
                app.bottom_panel.log_panel_minimized = false;
                app.bottom_panel.bottom_panel_tab = BottomPanelTab::Terminal;
                app.bottom_panel.terminal_focused = true;
                app.trigger_terminal_pet_alert(cx);
            });
        });
        assert!(
            with_app(cx, |cx| app.read(cx).bottom_panel.last_terminal_pet_alert).is_none(),
            "terminal alert must be suppressed while terminal is visible and focused"
        );

        // Suppressed when quiet mode is enabled.
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.bottom_panel.log_panel_open = false;
                app.bottom_panel.terminal_focused = false;
                app.set_pet_quiet_mode(true, cx);
                app.trigger_terminal_pet_alert(cx);
            });
        });
        assert!(
            with_app(cx, |cx| app.read(cx).bottom_panel.last_terminal_pet_alert).is_none(),
            "terminal alert must be suppressed in quiet mode"
        );
        assert!(cx.update(|window, _| focus_handle.is_focused(window)));
    });
}

#[test]
fn command_palette_searches_workspace_files_without_prefix_and_commands_with_gt() {
    let catalog = CommandPaletteCatalog::build(&sample_snapshot());

    // Queries without `>` search workspace files only.
    let files = catalog.filter("app main");
    assert_eq!(files.mode(), PaletteQueryMode::FilesOnly);
    let actions = files.all_actions();
    assert!(
        actions.iter().any(|(a, _)| *a
            == CommandPaletteAction::OpenWorkspaceFile(PathBuf::from("crates/app/src/main.rs"))),
        "file search should match crates/app/src/main.rs"
    );
    assert!(
        actions
            .iter()
            .all(|(a, _)| matches!(a, CommandPaletteAction::OpenWorkspaceFile(_))),
        "file mode must only return workspace files"
    );

    let runtime_files = catalog.filter("runtime");
    assert_eq!(runtime_files.mode(), PaletteQueryMode::FilesOnly);
    let file_actions = runtime_files.all_actions();
    assert_eq!(file_actions.len(), 1);
    assert_eq!(
        file_actions[0].0,
        CommandPaletteAction::OpenWorkspaceFile(PathBuf::from("crates/pet/src/runtime.rs"))
    );

    // `>` prefix stays commands-only and excludes workspace files.
    let commands_only = catalog.filter("> main.rs");
    assert_eq!(commands_only.mode(), PaletteQueryMode::CommandsOnly);
    assert!(
        !commands_only
            .all_actions()
            .iter()
            .any(|(a, _)| matches!(a, CommandPaletteAction::OpenWorkspaceFile(_))),
        "> mode must exclude workspace files"
    );
}

#[gpui_kit::test]
fn command_palette_execute_open_workspace_file_opens_file_preview(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let (app, cx) = cx.add_window_view(|window, cx| {
        let mut app = crate::platform_host::new_test_desktop_app(window, cx);
        app.open_repository(repo.path.clone(), cx);
        app
    });
    cx.run_until_parked();
    cx.run_until_parked();

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.execute_command_palette_action(
                CommandPaletteAction::OpenWorkspaceFile(PathBuf::from("README.md")),
                window,
                cx,
            );
        });
    });
    cx.run_until_parked();

    app.read_with(cx, |app, cx| {
        let tab = app.active_tab().expect("active repo tab");
        let tab = tab.read(cx);
        assert_eq!(tab.center_view(), CenterView::FilePreview);
        assert_eq!(tab.file_preview_path(), Some(Path::new("README.md")));
    });
}

#[test]
fn command_palette_keeps_recent_repositories_without_switch_tab_entries() {
    rust_i18n::set_locale("en");
    let catalog = CommandPaletteCatalog::build(&sample_snapshot());

    let repo_results = catalog.filter("> repo");
    assert!(repo_results.all_actions().iter().any(|(action, disabled)| {
        *action == CommandPaletteAction::OpenRecentRepository(PathBuf::from("/tmp/repo"))
            && !disabled
    }));

    let switch_tab_results = catalog.filter("> switch to tab");
    assert!(switch_tab_results.all_actions().is_empty());
}

#[test]
fn command_palette_filters_large_workspace_files_accurately() {
    rust_i18n::set_locale("en");
    let mut snapshot = sample_snapshot();
    let mut files = Vec::with_capacity(20_001);
    for i in 0..20_000 {
        files.push(PathBuf::from(format!(
            "packages/module_{}/src/components/WidgetItem{i}.tsx",
            i % 50
        )));
    }
    files.push(PathBuf::from("crates/app/src/ui/command_palette.rs"));
    snapshot.repo.as_mut().unwrap().workspace_files = Arc::from(files);

    let catalog = CommandPaletteCatalog::build(&snapshot);
    let branch_filtered = catalog.filter("> 分支");
    assert!(
        branch_filtered
            .all_actions()
            .iter()
            .any(|(action, _)| matches!(action, CommandPaletteAction::SwitchBranch(_)))
    );
    let filtered = catalog.filter("command_palette");
    let actions = filtered.all_actions();
    assert!(actions.iter().any(|(action, _)| {
        *action
            == CommandPaletteAction::OpenWorkspaceFile(PathBuf::from(
                "crates/app/src/ui/command_palette.rs",
            ))
    }));
}

#[test]
fn command_palette_removes_branch_and_file_display_caps() {
    rust_i18n::set_locale("en");
    let mut snapshot = sample_snapshot();
    let repo = snapshot.repo.as_mut().unwrap();
    repo.branches = (0..250).map(|i| format!("feat/branch-{i:03}")).collect();
    repo.workspace_files = Arc::from(
        (0..150)
            .map(|i| PathBuf::from(format!("src/file_{i:03}.rs")))
            .collect::<Vec<_>>(),
    );

    let catalog = CommandPaletteCatalog::build(&snapshot);
    let all_commands = catalog.filter("> ");
    let branch_count = all_commands
        .all_actions()
        .iter()
        .filter(|(a, _)| matches!(a, CommandPaletteAction::SwitchBranch(_)))
        .count();
    assert_eq!(branch_count, 250);

    let all_files = catalog.filter("");
    assert_eq!(all_files.all_actions().len(), 150);
}

#[test]
fn command_palette_ctrl_p_opens_file_search_and_switches_modes() {
    with_test_context("command_palette_file_mode_switch", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|_, cx| cx.set_reduce_motion(true));

        #[cfg(target_os = "macos")]
        cx.simulate_keystrokes("cmd-p");
        #[cfg(not(target_os = "macos"))]
        cx.simulate_keystrokes("ctrl-p");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        assert!(!with_app(cx, |cx| app.read(cx).command_palette_is_commands));

        // Pressing the command palette shortcut while open switches to command mode.
        #[cfg(target_os = "macos")]
        cx.simulate_keystrokes("cmd-shift-p");
        #[cfg(not(target_os = "macos"))]
        cx.simulate_keystrokes("ctrl-shift-p");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        assert!(with_app(cx, |cx| app.read(cx).command_palette_is_commands));
    });
}

#[test]
fn command_palette_exposes_solo_and_utility_commands() {
    rust_i18n::set_locale("en");
    let mut snapshot = sample_snapshot();
    let catalog = CommandPaletteCatalog::build(&snapshot);

    let solo_results = catalog.filter("> solo");
    let solo_actions = solo_results.all_actions();
    assert!(
        solo_actions
            .iter()
            .any(|(a, disabled)| { *a == CommandPaletteAction::SoloCurrentBranch && !disabled })
    );
    assert!(solo_actions.iter().any(|(a, disabled)| {
        *a == CommandPaletteAction::SoloCurrentBranchWithRemote && !disabled
    }));
    assert!(solo_actions.iter().any(|(a, disabled)| {
        *a == CommandPaletteAction::SoloBranch("feat/palette".into()) && !disabled
    }));
    assert!(
        solo_actions.iter().any(|(a, disabled)| {
            *a == CommandPaletteAction::ClearHistoryVisibility && *disabled
        })
    );

    // When a visibility filter is active, ClearHistoryVisibility becomes enabled.
    snapshot.repo.as_mut().unwrap().has_visibility_filter = true;
    let filtered_catalog = CommandPaletteCatalog::build(&snapshot);
    assert!(
        filtered_catalog
            .filter("> clear solo")
            .all_actions()
            .iter()
            .any(|(a, disabled)| {
                *a == CommandPaletteAction::ClearHistoryVisibility && !disabled
            })
    );

    // Utility commands: Undo, Jump to HEAD, Create Workspace, Reset Graph Columns.
    assert!(
        catalog
            .filter("> undo")
            .all_actions()
            .iter()
            .any(|(a, disabled)| { *a == CommandPaletteAction::Undo && !disabled })
    );
    assert!(
        catalog
            .filter("> head")
            .all_actions()
            .iter()
            .any(|(a, disabled)| { *a == CommandPaletteAction::JumpToHead && !disabled })
    );
    assert!(
        catalog
            .filter("> create workspace")
            .all_actions()
            .iter()
            .any(|(a, disabled)| { *a == CommandPaletteAction::CreateWorkspace && !disabled })
    );
    assert!(
        catalog
            .filter("> reset columns")
            .all_actions()
            .iter()
            .any(|(a, disabled)| {
                *a == CommandPaletteAction::ResetCommitGraphColumns && !disabled
            })
    );
}

#[test]
fn command_palette_exposes_submodules_and_return_to_parent() {
    rust_i18n::set_locale("en");
    let mut snapshot = sample_snapshot();
    let catalog = CommandPaletteCatalog::build(&snapshot);

    let sub_results = catalog.filter("> libs/core");
    let sub_actions = sub_results.all_actions();
    assert!(sub_actions.iter().any(|(a, disabled)| {
        *a == CommandPaletteAction::EnterSubmodule {
            tab_id: 1,
            path: PathBuf::from("/tmp/repo/libs/core"),
        } && !disabled
    }));

    // When inside a submodule, ReturnToParentRepo is shown and searchable.
    let repo = snapshot.repo.as_mut().unwrap();
    repo.parent_repo_name = Some("repo".into());
    repo.parent_repo_path = Some(PathBuf::from("/tmp/repo"));
    let inside_catalog = CommandPaletteCatalog::build(&snapshot);
    let parent_results = inside_catalog.filter("> parent");
    assert!(parent_results.all_actions().iter().any(|(a, disabled)| {
        *a == CommandPaletteAction::ReturnToParentRepo {
            tab_id: 1,
            path: PathBuf::from("/tmp/repo"),
        } && !disabled
    }));
}

#[test]
fn command_palette_plugin_commands_filter_and_mru_key() {
    rust_i18n::set_locale("en");
    let mut snapshot = sample_snapshot();
    snapshot
        .plugin_commands
        .push(githunk_ui::ui::PluginCommandItem {
            id: "demo.action".into(),
            category: "Demo".into(),
            label: "Run Demo Plugin".into(),
            detail: Some("extra".into()),
            icon: gpui_kit::assets::IconName::Globe,
            icon_path: None,
            keywords: vec!["demo".into(), "custom".into()],
            disabled: false,
        });
    let catalog = CommandPaletteCatalog::build(&snapshot);
    let results = catalog.filter("> demo");
    let expected = CommandPaletteAction::PluginCommand("demo.action".into());
    assert_eq!(expected.mru_key(), "plugin:demo.action");
    assert!(
        results
            .all_actions()
            .iter()
            .any(|(a, disabled)| *a == expected && !disabled)
    );
}

#[test]
fn command_palette_open_terminal_executes_once_and_opens_single_tab() {
    with_test_context("command_palette_open_terminal_single_tab", |cx| {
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

        cx.simulate_input("open terminal");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let (open, tab, session_count) = with_app(cx, |cx| {
            let app_ref = app.read(cx);
            let total_sessions: usize = app_ref
                .bottom_panel
                .terminal_sessions
                .values()
                .map(|g| g.instances.len())
                .sum::<usize>()
                + app_ref
                    .bottom_panel
                    .fallback_terminal_sessions
                    .instances
                    .len();
            (
                app_ref.bottom_panel.log_panel_open,
                app_ref.bottom_panel.bottom_panel_tab,
                total_sessions,
            )
        });
        assert!(open, "Open Terminal must open the bottom panel");
        assert_eq!(tab, BottomPanelTab::Terminal);
        assert_eq!(
            session_count, 1,
            "Open Terminal from command palette must open strictly 1 terminal tab (not 2)"
        );
    });
}

#[test]
fn command_palette_executes_builtin_log_plugin_reflog_command() {
    with_test_context("command_palette_builtin_log_reflog", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|_, cx| {
            cx.set_reduce_motion(true);
            app.update(cx, |app, cx| {
                app.plugins
                    .register(std::rc::Rc::new(crate::builtin_plugins::LogPanelPlugin));
                app.mount_plugins(cx);
            });
        });

        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.open_command_palette(window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        cx.simulate_input("open git reflog");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let (open, tab) = with_app(cx, |cx| {
            let app_ref = app.read(cx);
            (
                app_ref.bottom_panel.log_panel_open,
                app_ref.bottom_panel.bottom_panel_tab,
            )
        });
        assert!(
            open,
            "Open Git Reflog plugin command must open bottom panel"
        );
        assert_eq!(tab, BottomPanelTab::Reflog);
    });
}

#[test]
fn sidebar_plugin_views_toolbar_and_activity_bar_drag_reorder_persist() {
    use crate::plugin::{
        PluginContext, PluginError, PluginReadContext, PluginRegistrar, UiItemContribution, UiSlot,
        ViewContribution, ViewSlot, WorkbenchPlugin,
    };
    use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _, div};
    use std::rc::Rc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TestSidebarPlugin {
        toolbar_clicks: Arc<AtomicUsize>,
    }

    impl WorkbenchPlugin for TestSidebarPlugin {
        fn id(&self) -> &'static str {
            "test.sidebar.plugin"
        }

        fn display_name(&self) -> String {
            "Test Sidebar Plugin".into()
        }

        fn on_mount(
            &self,
            registrar: &mut PluginRegistrar<'_>,
            _cx: &mut gpui_kit::App,
        ) -> Result<(), PluginError> {
            registrar.register_view(ViewContribution {
                id: "test.sidebar.prs",
                plugin_id: self.id(),
                slot: ViewSlot::SidebarSection,
                title: "Pull Requests".into(),
                icon: gpui_kit::assets::IconName::GitMerge,
                order: 100,
                render: Rc::new(|_ctx, _window, _cx| {
                    gpui_kit::IntoElement::into_any_element(
                        div()
                            .id("test-plugin-sidebar-prs")
                            .debug_selector(|| "test-plugin-sidebar-prs".into())
                            .size_full()
                            .child("Test PRs"),
                    )
                }),
            });
            registrar.register_view(ViewContribution {
                id: "test.sidebar.issues",
                plugin_id: self.id(),
                slot: ViewSlot::SidebarSection,
                title: "Issues".into(),
                icon: gpui_kit::assets::IconName::MessageSquare,
                order: 110,
                render: Rc::new(|_ctx, _window, _cx| {
                    gpui_kit::IntoElement::into_any_element(
                        div()
                            .id("test-plugin-sidebar-issues")
                            .debug_selector(|| "test-plugin-sidebar-issues".into())
                            .size_full()
                            .child("Test Issues"),
                    )
                }),
            });
            Ok(())
        }

        fn ui_items(&self, slot: UiSlot, _ctx: &PluginReadContext<'_>) -> Vec<UiItemContribution> {
            if slot == UiSlot::RepoToolbar {
                vec![UiItemContribution::new(
                    "test.toolbar.auth",
                    "Connect Forge",
                    gpui_kit::assets::IconName::Globe,
                )]
            } else {
                Vec::new()
            }
        }

        fn execute_command(
            &self,
            command_id: &str,
            _ctx: PluginContext,
            _window: &mut gpui_kit::Window,
            _cx: &mut gpui_kit::App,
        ) -> bool {
            if command_id == "test.toolbar.auth" {
                self.toolbar_clicks.fetch_add(1, Ordering::SeqCst);
                true
            } else {
                false
            }
        }
    }

    with_test_context("sidebar_plugin_views_and_activity_bar_drag", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        let toolbar_clicks = Arc::new(AtomicUsize::new(0));
        let plugin = Rc::new(TestSidebarPlugin {
            toolbar_clicks: Arc::clone(&toolbar_clicks),
        });
        cx.update(|_, cx| {
            cx.set_reduce_motion(true);
            app.update(cx, |app, cx| {
                app.plugins.register(plugin);
                app.mount_plugins(cx);
                cx.notify();
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        // 1. RepoToolbar plugin button renders and dispatches execute_command.
        let toolbar_btn_id =
            gpui_kit::ElementId::Name("toolbar-plugin-action:test.toolbar.auth".into());
        assert!(
            element_exists(cx, toolbar_btn_id.clone()),
            "RepoToolbar plugin button must render"
        );
        cx.update(|window, cx| window.click(toolbar_btn_id, cx));
        cx.run_until_parked();
        assert_eq!(toolbar_clicks.load(Ordering::SeqCst), 1);

        // 2. Clicking plugin activity bar item opens inline plugin sidebar view.
        let prs_btn_id = gpui_kit::ElementId::Name("plugin-sidebar:test.sidebar.prs".into());
        let issues_btn_id = gpui_kit::ElementId::Name("plugin-sidebar:test.sidebar.issues".into());
        let local_btn_id = gpui_kit::ElementId::Name(
            crate::settings::SidebarPanel::Local
                .activity_bar_id()
                .into(),
        );
        assert!(element_exists(cx, prs_btn_id.clone()));
        assert!(element_exists(cx, issues_btn_id.clone()));

        cx.update(|window, cx| window.click(prs_btn_id.clone(), cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(
            with_app(cx, |cx| app.read(cx).active_plugin_sidebar_view.clone()),
            Some("test.sidebar.prs".to_owned())
        );
        assert!(cx.debug_bounds("test-plugin-sidebar-prs").is_some());

        // Clicking the same active plugin item collapses the sidebar.
        cx.update(|window, cx| window.click(prs_btn_id.clone(), cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(with_app(cx, |cx| app
            .read(cx)
            .active_tab()
            .unwrap()
            .read(cx)
            .is_sidebar_collapsed()));

        // Clicking the second plugin item expands and switches to Issues view.
        cx.update(|window, cx| window.click(issues_btn_id, cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(
            with_app(cx, |cx| app.read(cx).active_plugin_sidebar_view.clone()),
            Some("test.sidebar.issues".to_owned())
        );
        assert!(cx.debug_bounds("test-plugin-sidebar-issues").is_some());

        // Clicking a built-in panel clears active_plugin_sidebar_view and keeps sidebar open.
        cx.update(|window, cx| window.click(local_btn_id.clone(), cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(
            with_app(cx, |cx| app.read(cx).active_plugin_sidebar_view.clone()),
            None
        );
        assert!(!with_app(cx, |cx| app
            .read(cx)
            .active_tab()
            .unwrap()
            .read(cx)
            .is_sidebar_collapsed()));

        // 3. Drag `plugin-sidebar:test.sidebar.prs` vertically above `activity-bar-local`
        //    and verify the reordered list persists to `settings.dock.activity_bar_order`.
        let prs_bounds = cx.update(|window, _| window.find(prs_btn_id).bounds());
        let local_bounds = cx.update(|window, _| window.find(local_btn_id).bounds());
        let drag_start = prs_bounds.center();
        let drag_target = gpui_kit::point(
            local_bounds.center().x,
            local_bounds.top() + gpui_kit::px(4.0),
        );
        let modifiers = gpui_kit::Modifiers::default();

        cx.simulate_mouse_down(drag_start, gpui_kit::MouseButton::Left, modifiers);
        cx.simulate_mouse_move(
            gpui_kit::point(drag_start.x, drag_start.y - gpui_kit::px(12.0)),
            Some(gpui_kit::MouseButton::Left),
            modifiers,
        );
        cx.simulate_mouse_move(drag_target, Some(gpui_kit::MouseButton::Left), modifiers);
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_mouse_up(drag_target, gpui_kit::MouseButton::Left, modifiers);
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let (item_ids, persisted_order) = with_app(cx, |cx| {
            let app_ref = app.read(cx);
            let ids: Vec<String> = app_ref
                .build_activity_bar_items()
                .into_iter()
                .map(|i| i.id)
                .collect();
            (
                ids,
                app_ref
                    .settings_form
                    .settings
                    .dock
                    .activity_bar_order
                    .clone(),
            )
        });
        assert_eq!(
            item_ids.first().map(String::as_str),
            Some("plugin-sidebar:test.sidebar.prs"),
            "dragging PRs icon to top of activity bar must reorder it first"
        );
        assert_eq!(
            persisted_order, item_ids,
            "reordered activity bar order must be saved to settings.dock.activity_bar_order"
        );
    });
}
