use std::time::Duration;

use gpui_kit::ParentElement as _;

use super::super::*;
use super::*;

fn open_command_palette_shortcut(cx: &mut gpui_kit::VisualTestContext) {
    #[cfg(target_os = "macos")]
    cx.simulate_keystrokes("cmd-shift-p");
    #[cfg(not(target_os = "macos"))]
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

fn focus_branch_search_shortcut(cx: &mut gpui_kit::VisualTestContext) {
    #[cfg(target_os = "macos")]
    cx.simulate_keystrokes("cmd-shift-f");
    #[cfg(not(target_os = "macos"))]
    cx.simulate_keystrokes("ctrl-shift-f");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn sidebar_search_focused(app: &Entity<GitHunk>, cx: &mut gpui_kit::VisualTestContext) -> bool {
    cx.update(|window, cx| {
        app.read(cx)
            .search_inputs
            .sidebar_search_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
    })
}

fn settle_frames(cx: &mut gpui_kit::VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

fn mount_hub_with_root<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    recent_repo: &Path,
) -> (Entity<GitHunk>, &'a mut gpui_kit::VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let repo_path = recent_repo.to_path_buf();
    let mut built = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let app = cx.new(|cx| crate::platform_host::new_test_desktop_app(window, cx));
        app.update(cx, |app, cx| {
            let host = Arc::clone(&app.host);
            app.tab_state.workspaces.record_repository_with_origin(
                githunk_core::RepoOrigin::Local,
                &repo_path,
                None,
                |p| host.normalize_path(p),
            );
            app.show_initial_hub(cx);
        });
        built = Some(app.clone());
        gpui_kit::base::Root::new(app, window, cx)
    });
    let app = built.expect("window builder creates the app entity");
    settle_frames(cx);
    (app, cx)
}

#[test]
fn command_palette_open_repo_restores_focus_for_branch_search_shortcut() {
    with_test_context("command_palette_open_repo_focus_restore", |cx| {
        let _locale_guard = crate::lock_locale_for_test();
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let repo_name = repo
            .path
            .file_name()
            .expect("test repo has directory name")
            .to_string_lossy()
            .into_owned();
        let (app, cx) = mount_hub_with_root(cx, &repo.path);
        cx.update(|_, cx| cx.set_reduce_motion(false));

        // Subcase 1: Hub with window blurred before opening command palette.
        cx.update(|window, cx| window.blur(cx));
        settle_frames(cx);

        open_command_palette_shortcut(cx);
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));

        cx.simulate_input(&repo_name);
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        cx.simulate_keystrokes("enter");
        settle_frames(cx);
        cx.background_executor
            .advance_clock(Duration::from_millis(300));
        settle_frames(cx);

        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        assert!(
            cx.update(|_, cx| app.read(cx).active_tab().is_some()),
            "selecting recent repository from palette must activate its tab"
        );

        focus_branch_search_shortcut(cx);
        assert!(
            sidebar_search_focused(&app, cx),
            "Ctrl/Cmd+Shift+F must focus branch search immediately after opening a repo via Command Palette from Hub"
        );

        // Subcase 2: Open Repo B from Repo A while a Repo A-only focus handle is focused.
        let repo_b = test_repo();
        let repo_b_name = repo_b
            .path
            .file_name()
            .expect("second test repo has directory name")
            .to_string_lossy()
            .into_owned();
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                let host = Arc::clone(&app.host);
                app.tab_state.workspaces.record_repository_with_origin(
                    githunk_core::RepoOrigin::Local,
                    &repo_b.path,
                    None,
                    |p| host.normalize_path(p),
                );
                app.select_path(PathBuf::from("notes.txt"), false, cx);
            });
        });
        settle_frames(cx);
        cx.update(|window, cx| {
            let tab_a = app.read(cx).active_tab().expect("repo A tab active");
            let diff_focus = app.update(cx, |app, cx| {
                app.diff_state(&tab_a, cx).read(cx).focus_handle().clone()
            });
            window.focus(&diff_focus, cx);
        });
        settle_frames(cx);

        open_command_palette_shortcut(cx);
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        cx.simulate_input(&repo_b_name);
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        cx.simulate_keystrokes("enter");
        settle_frames(cx);

        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        let active_worktree = cx.update(|_, cx| {
            app.read(cx)
                .active_tab()
                .map(|tab| tab.read(cx).active_worktree.clone())
        });
        let expected_b = cx.update(|_, cx| app.read(cx).host.normalize_path(&repo_b.path));
        assert_eq!(active_worktree, Some(expected_b));

        focus_branch_search_shortcut(cx);
        assert!(
            sidebar_search_focused(&app, cx),
            "Ctrl/Cmd+Shift+F must focus branch search immediately after switching to a repo opened via Command Palette"
        );
    });
}

#[test]
fn alert_dialog_confirm_and_cancel_restore_focus_for_shortcuts_with_motion() {
    with_test_context("alert_dialog_focus_restore_with_motion", |cx| {
        let _locale_guard = crate::lock_locale_for_test();
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|_, cx| cx.set_reduce_motion(false));

        // Open AlertDialog with no previously focused control (e.g., opened from a dismissed menu).
        cx.update(|window, cx| {
            window.blur(cx);
            window.open_alert_dialog(cx, |alert, _, _| {
                alert
                    .title("Confirm action")
                    .description("Proceed?")
                    .confirm()
                    .on_ok(|_, _, _| true)
            });
        });
        settle_frames(cx);
        cx.background_executor
            .advance_clock(Duration::from_millis(300));
        settle_frames(cx);
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));

        // Confirm triggers defer_close_dialog -> begin_dialog_exit -> window.blur(cx).
        cx.update(|window, cx| {
            window.dispatch_action(
                Box::new(gpui_kit::component::dialog::Confirm { secondary: false }),
                cx,
            );
        });
        settle_frames(cx);
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));

        // Shortcut must work immediately without waiting for the 250ms exit timer or clicking.
        focus_branch_search_shortcut(cx);
        assert!(
            sidebar_search_focused(&app, cx),
            "Ctrl/Cmd+Shift+F must work immediately after confirming an AlertDialog"
        );

        // Once the exit timer finishes, it must not clobber the newly focused input.
        cx.background_executor
            .advance_clock(Duration::from_millis(300));
        settle_frames(cx);
        assert!(
            sidebar_search_focused(&app, cx),
            "deferred AlertDialog focus restoration must not steal focus after exit animation"
        );

        // Also verify closing a regular Dialog via Escape with reduce_motion(false).
        cx.update(|window, cx| {
            window.blur(cx);
            window.open_dialog(cx, |dialog, _, _| dialog.title("Info").child("Body"));
        });
        settle_frames(cx);
        cx.background_executor
            .advance_clock(Duration::from_millis(300));
        settle_frames(cx);
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));

        cx.simulate_keystrokes("escape");
        settle_frames(cx);
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));

        focus_branch_search_shortcut(cx);
        assert!(
            sidebar_search_focused(&app, cx),
            "Ctrl/Cmd+Shift+F must work immediately after canceling a Dialog with Escape"
        );
    });
}

#[test]
fn rename_repo_dialog_focuses_input_and_restores_shell_focus_on_close() {
    with_test_context("rename_repo_dialog_focus_restore", |cx| {
        let _locale_guard = crate::lock_locale_for_test();
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|_, cx| cx.set_reduce_motion(false));

        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.open_rename_repository_dialog(repo.path.clone(), window, cx);
            });
        });
        settle_frames(cx);
        cx.background_executor
            .advance_clock(Duration::from_millis(300));
        settle_frames(cx);

        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        assert!(
            cx.update(|window, cx| window.has_focused_input(cx)),
            "rename repository dialog must focus its input after open_dialog"
        );

        cx.simulate_keystrokes("escape");
        settle_frames(cx);
        cx.background_executor
            .advance_clock(Duration::from_millis(300));
        settle_frames(cx);
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));

        focus_branch_search_shortcut(cx);
        assert!(
            sidebar_search_focused(&app, cx),
            "Ctrl/Cmd+Shift+F must work immediately after closing rename repository dialog"
        );
    });
}

#[test]
fn dialog_focus_restoration_preserves_live_inputs_and_stacked_dialogs() {
    with_test_context("dialog_focus_preserves_inputs_and_stacks", |cx| {
        let _locale_guard = crate::lock_locale_for_test();
        rust_i18n::set_locale("en");
        let repo = test_repo();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|_, cx| cx.set_reduce_motion(false));

        // Subcase A: live input retains focus after canceling a dialog.
        let summary_focus = cx.update(|window, cx| {
            let focus = app
                .read(cx)
                .search_inputs
                .commit_summary_input
                .read(cx)
                .focus_handle(cx);
            window.focus(&focus, cx);
            focus
        });
        settle_frames(cx);
        assert!(cx.update(|window, _| summary_focus.is_focused(window)));

        cx.update(|window, cx| {
            window.open_dialog(cx, |dialog, _, _| dialog.title("First").child("Body"));
        });
        settle_frames(cx);
        cx.background_executor
            .advance_clock(Duration::from_millis(300));
        settle_frames(cx);
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));

        cx.simulate_keystrokes("escape");
        settle_frames(cx);
        cx.background_executor
            .advance_clock(Duration::from_millis(300));
        settle_frames(cx);
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        assert!(
            cx.update(|window, _| summary_focus.is_focused(window)),
            "canceling a dialog must restore focus to the previously focused live input"
        );

        // Subcase B: closing the top of a stacked dialog keeps focus inside the lower dialog.
        cx.update(|window, cx| {
            window.open_dialog(cx, |dialog, _, _| dialog.title("Lower").child("Lower"));
        });
        settle_frames(cx);
        cx.update(|window, cx| {
            window.open_dialog(cx, |dialog, _, _| dialog.title("Upper").child("Upper"));
        });
        settle_frames(cx);
        cx.background_executor
            .advance_clock(Duration::from_millis(300));
        settle_frames(cx);

        cx.simulate_keystrokes("escape");
        settle_frames(cx);
        cx.background_executor
            .advance_clock(Duration::from_millis(300));
        settle_frames(cx);

        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        assert!(
            !cx.update(|window, cx| app.read(cx).focus_handle.is_focused(window)),
            "closing the upper stacked dialog must not steal focus back to AppShell"
        );
    });
}
