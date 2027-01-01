use super::*;

#[test]
fn focus_branch_and_commit_search_select_all_existing_text_for_immediate_replace() {
    with_test_context("focus_search_selects_all_existing_text", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|_, cx| cx.set_reduce_motion(true));

        // Pre-populate both sidebar branch search and commit history search.
        cx.update(|window, cx| {
            let (sidebar_input, commit_input) = {
                let app_ref = app.read(cx);
                (
                    app_ref.search_inputs.sidebar_search_input.clone(),
                    app_ref.search_inputs.commit_search_input.clone(),
                )
            };
            sidebar_input.update(cx, |input, cx| {
                input.set_value("old-branch", window, cx);
            });
            commit_input.update(cx, |input, cx| {
                input.set_value("old-commit", window, cx);
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        // 1. Trigger focus_branch_search and immediately type/paste replacement text.
        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.focus_branch_search(window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        cx.simulate_input("new-branch");
        cx.run_until_parked();

        let branch_value = with_app(cx, |cx| {
            app.read(cx)
                .search_inputs
                .sidebar_search_input
                .read(cx)
                .value()
                .to_string()
        });
        assert_eq!(
            branch_value, "new-branch",
            "focus_branch_search must select all existing text so typing/pasting replaces it"
        );

        // 2. Trigger focus_commit_search (Ctrl+Shift+F) and immediately type/paste replacement text.
        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.focus_commit_search(window, cx));
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        cx.simulate_input("new-commit");
        cx.run_until_parked();

        let commit_value = with_app(cx, |cx| {
            app.read(cx)
                .search_inputs
                .commit_search_input
                .read(cx)
                .value()
                .to_string()
        });
        assert_eq!(
            commit_value, "new-commit",
            "focus_commit_search (Ctrl+Shift+F) must select all existing text so typing/pasting replaces it"
        );
    });
}

#[test]
fn command_palette_async_keep_open_flag_propagates_to_filtered_rows() {
    rust_i18n::set_locale("en");
    let snapshot = sample_snapshot();
    let catalog = CommandPaletteCatalog::build(&snapshot);
    let dynamic = [
        githunk_ui::ui::PluginCommandItem {
            id: "forge.open_remote_url:demo".into(),
            category: "Forge".into(),
            label: "Open Remote Demo".into(),
            detail: None,
            icon: gpui_kit::assets::IconName::Globe,
            icon_path: None,
            keywords: vec!["remote".into()],
            disabled: false,
            shortcut: None,
            mru_key: None,
            async_keep_open: true,
        },
        githunk_ui::ui::PluginCommandItem {
            id: "forge.instant".into(),
            category: "Forge".into(),
            label: "Instant Action".into(),
            detail: None,
            icon: gpui_kit::assets::IconName::Globe,
            icon_path: None,
            keywords: vec!["instant".into()],
            disabled: false,
            shortcut: None,
            mru_key: None,
            async_keep_open: false,
        },
    ];

    let keep_open_filtered = catalog.filter_with_dynamic("> Open Remote Demo", &dynamic[..1]);
    let first_row = keep_open_filtered
        .first_enabled_row()
        .expect("expected async_keep_open row");
    assert!(keep_open_filtered.row_keeps_palette_open(first_row));

    let instant_filtered = catalog.filter_with_dynamic("> Instant Action", &dynamic[1..]);
    let instant_row = instant_filtered
        .first_enabled_row()
        .expect("expected instant row");
    assert!(!instant_filtered.row_keeps_palette_open(instant_row));
}

#[test]
fn command_palette_close_restores_app_focus_for_subsequent_shortcuts() {
    with_test_context("command_palette_close_restores_app_focus", |cx| {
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

        // Close palette via Escape; window focus must return to AppShell's focus_handle
        // instead of becoming None so global shortcuts like Ctrl+Shift+F work immediately.
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let (has_dialog, app_focused) = cx.update(|window, cx| {
            (
                window.has_active_dialog(cx),
                app.read(cx).focus_handle.is_focused(window),
            )
        });
        assert!(!has_dialog);
        assert!(
            app_focused,
            "closing desktop command palette must restore focus to AppShell"
        );
    });
}

#[test]
fn plugin_command_context_callbacks_do_not_reentrantly_panic_app_shell() {
    use crate::plugin::{
        CommandProvider, PluginContext, PluginError, PluginRegistrar, ViewContribution, ViewSlot,
        WorkbenchPlugin,
    };
    use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _, div};
    use std::rc::Rc;

    struct ReentrantCallbackPlugin;

    impl WorkbenchPlugin for ReentrantCallbackPlugin {
        fn id(&self) -> &'static str {
            "test.reentrant.plugin"
        }

        fn display_name(&self) -> String {
            "Reentrant Test Plugin".into()
        }

        fn on_mount(
            &self,
            registrar: &mut PluginRegistrar<'_>,
            _cx: &mut gpui_kit::App,
        ) -> Result<(), PluginError> {
            registrar.register_view(ViewContribution {
                id: "test.reentrant.view",
                plugin_id: self.id(),
                slot: ViewSlot::SidebarSection,
                title: "Reentrant View".into(),
                localized_title: None,
                icon: gpui_kit::assets::IconName::Globe,
                order: 120,
                is_visible: None,
                debug_selector: None,
                pane_render: None,
                header_render: None,
                on_activate: None,
                render: Rc::new(|_ctx, _window, _cx| {
                    gpui_kit::IntoElement::into_any_element(
                        div().id("reentrant-view").size_full().child("OK"),
                    )
                }),
            });
            struct ReentrantProvider;
            impl CommandProvider for ReentrantProvider {
                fn execute(
                    &self,
                    command_id: &str,
                    ctx: PluginContext,
                    window: &mut gpui_kit::Window,
                    cx: &mut gpui_kit::App,
                ) -> bool {
                    if command_id == "test.reentrant.trigger" {
                        (ctx.open_sidebar_view)("test.reentrant.view", window, cx);
                        (ctx.notify)(cx);
                        return true;
                    }
                    false
                }
            }
            registrar.register_command_provider(Rc::new(ReentrantProvider));
            Ok(())
        }
    }

    with_test_context("plugin_command_context_no_reentrant_panic", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|_, cx| {
            cx.set_reduce_motion(true);
            app.update(cx, |app, cx| {
                app.plugins.register(Rc::new(ReentrantCallbackPlugin));
                app.mount_plugins(cx);
                cx.notify();
            });
        });
        cx.run_until_parked();

        // Execute plugin command from inside `app.update(...)` — previously panicked with
        // `cannot update githunk_workbench::shell::AppShell while it is already being updated`.
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.execute_plugin_command("test.reentrant.trigger", window, cx);
            });
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        assert_eq!(
            with_app(cx, |cx| app.read(cx).active_plugin_sidebar_view.clone()),
            Some("test.reentrant.view".to_owned())
        );
    });
}

#[test]
fn open_center_view_with_inspector_mounts_and_restores_default() {
    use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _, div};
    use std::rc::Rc;

    use gpui_kit::IntoElement as _;

    with_test_context(
        "open_center_view_with_inspector_mounts_and_restores_default",
        |cx| {
            rust_i18n::set_locale("en");
            let repo = test_repo();
            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.run_until_parked();

            let nav = app
                .read_with(cx, |app, _| {
                    app.plugins
                        .services()
                        .get::<githunk_plugin_api::ShellNavigatorKey>()
                        .map(|s| Rc::clone(&s.0))
                })
                .expect("shell navigator service");

            cx.update(|_, cx| {
                nav.open_center_view_with_inspector(
                    "test.center.with_inspector".to_owned(),
                    Rc::new(|_, _| {
                        div()
                            .debug_selector(|| "test-plugin-center".into())
                            .size_full()
                            .child("center")
                            .into_any_element()
                    }),
                    Some(Rc::new(|_, _| {
                        div()
                            .debug_selector(|| "test-plugin-inspector".into())
                            .size_full()
                            .child("inspector")
                            .into_any_element()
                    })),
                    cx,
                );
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));

            assert!(cx.debug_bounds("test-plugin-center").is_some());
            assert!(cx.debug_bounds("test-plugin-inspector").is_some());

            cx.update(|_, cx| {
                nav.close_center_view(Some("test.center.with_inspector"), cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));

            assert!(cx.debug_bounds("test-plugin-center").is_none());
            assert!(cx.debug_bounds("test-plugin-inspector").is_none());
        },
    );
}
