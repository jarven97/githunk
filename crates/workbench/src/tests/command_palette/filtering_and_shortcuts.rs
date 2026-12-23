use super::super::*;
use super::*;

#[test]
fn command_palette_supports_mru_prefixes_multitoken_and_disabled_at_bottom() {
    let _locale_guard = crate::lock_locale_for_test();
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
        Some(CommandPaletteAction::PluginCommand {
            id: "terminal.toggle".into(),
            mru_key: Some("terminal.open".into()),
        })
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
    let _locale_guard = crate::lock_locale_for_test();
    rust_i18n::set_locale("zh-CN");
    let catalog = CommandPaletteCatalog::build(&sample_snapshot());

    let open_terminal = catalog.filter("> open terminal");
    assert!(open_terminal.all_actions().iter().any(|(a, disabled)| {
        *a == CommandPaletteAction::PluginCommand {
            id: "terminal.toggle".into(),
            mru_key: Some("terminal.open".into()),
        } && !disabled
    }));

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
        let _locale_guard = crate::lock_locale_for_test();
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
        let _locale_guard = crate::lock_locale_for_test();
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
        let _locale_guard = crate::lock_locale_for_test();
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
        let _locale_guard = crate::lock_locale_for_test();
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
        let _locale_guard = crate::lock_locale_for_test();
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
fn pet_workflow_signals_throttle_and_preserve_focus() {
    with_test_context("pet_workflow_signals_throttle_focus", |cx| {
        let _locale_guard = crate::lock_locale_for_test();
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|_, cx| cx.set_reduce_motion(true));

        let focus_handle = cx.update(|window, cx| {
            let handle = app
                .read(cx)
                .search_inputs
                .commit_summary_input
                .read(cx)
                .focus_handle(cx);
            window.focus(&handle, cx);
            handle
        });
        assert!(cx.update(|window, _| focus_handle.is_focused(window)));

        // Typing pulse, commit success, and review signals emit plugin events without stealing focus.
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.notify_typing_pulse(cx);
                app.notify_commit_success("fix(pet): preserve editor focus", cx);
                app.emit_plugin_event(
                    githunk_plugin_api::WorkbenchEvent::ActionNotified {
                        notification: githunk_plugin_api::ActionNotification {
                            level: githunk_plugin_api::NotificationLevel::Success,
                            message: "Reviewed".into(),
                            category: Some("review".into()),
                            silent: true,
                        },
                    },
                    cx,
                );
                app.emit_git_operation_event(githunk_plugin_api::GitOperationKind::StashSaved, cx);
            });
        });
        assert!(
            cx.update(|window, _| focus_handle.is_focused(window)),
            "git/review/typing pet signals must not steal focus"
        );

        // Terminal alert fires when terminal is closed, then throttles for 15s.
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.bottom_panel.log_panel_open = false;
                app.bottom_panel.last_terminal_command_alert = None;
                app.trigger_terminal_command_alert(cx);
            });
        });
        let first_alert_at = with_app(cx, |cx| {
            app.read(cx).bottom_panel.last_terminal_command_alert
        });
        assert!(first_alert_at.is_some());
        assert!(cx.update(|window, _| focus_handle.is_focused(window)));

        // Immediate repeat inside 15s cooldown is throttled.
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.trigger_terminal_command_alert(cx);
            });
        });
        let second_alert_at = with_app(cx, |cx| {
            app.read(cx).bottom_panel.last_terminal_command_alert
        });
        assert_eq!(second_alert_at, first_alert_at);

        // Suppressed when terminal panel is visible and focused.
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.bottom_panel.last_terminal_command_alert = None;
                app.bottom_panel.log_panel_open = true;
                app.bottom_panel.log_panel_minimized = false;
                app.bottom_panel.bottom_panel_tab = BottomPanelTab::plugin("terminal");
                app.bottom_panel.terminal_focused = true;
                app.trigger_terminal_command_alert(cx);
            });
        });
        assert!(
            with_app(cx, |cx| app
                .read(cx)
                .bottom_panel
                .last_terminal_command_alert)
            .is_none(),
            "terminal alert must be suppressed while terminal is visible and focused"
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
    let _locale_guard = crate::lock_locale_for_test();
    rust_i18n::set_locale("en");
    let catalog = CommandPaletteCatalog::build(&sample_snapshot());

    let repo_results = catalog.filter("> repo");
    assert!(repo_results.all_actions().iter().any(|(action, disabled)| {
        *action
            == CommandPaletteAction::OpenRecentRepository {
                origin: githunk_core::RepoOrigin::Local,
                path: PathBuf::from("/tmp/repo"),
            }
            && !disabled
    }));

    let switch_tab_results = catalog.filter("> switch to tab");
    assert!(switch_tab_results.all_actions().is_empty());
}

#[test]
fn command_palette_filters_large_workspace_files_accurately() {
    let _locale_guard = crate::lock_locale_for_test();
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
    let _locale_guard = crate::lock_locale_for_test();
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
        let _locale_guard = crate::lock_locale_for_test();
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
