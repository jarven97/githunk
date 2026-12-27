use githunk_plugin_api::DiffLineRange;

use super::*;

#[test]
fn diff_context_menu_preserves_multiline_code_selection_and_creates_comment() {
    with_test_context(
        "diff_context_menu_preserves_multiline_code_selection_and_creates_comment",
        |cx| {
            rust_i18n::set_locale("en");
            let repo = review_commit_repo();
            let oid = repo.history.head.expect("head oid");
            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            app.update(cx, |app, cx| {
                app.select_commit(oid, cx);
                app.select_commit_path(PathBuf::from("src/app.rs"), cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let l2_bounds =
                cx.update(|window, _| window.within(("new", 1usize)).find("source").bounds());
            let l4_bounds =
                cx.update(|window, _| window.within(("new", 3usize)).find("source").bounds());
            let start_pt =
                gpui_kit::point(l2_bounds.left() + gpui_kit::px(4.0), l2_bounds.center().y);
            let end_pt =
                gpui_kit::point(l4_bounds.left() + gpui_kit::px(32.0), l4_bounds.center().y);
            cx.update(|window, cx| window.drag(start_pt, end_pt, cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            // Right-click inside L2..=L4 preserves the multi-line text selection.
            right_click_point(cx, l4_bounds.center());
            let add_label = "Add comment (L2–L4)";
            assert!(cx.update(|window, _| window.try_find_by_label(add_label).is_some()));

            click_label(cx, add_label);
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            assert!(cx.debug_bounds("review-popover-content").is_some());
            cx.update(|window, cx| window.input("Context menu range", cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            let save_bounds = cx.debug_bounds("review-popover-save").expect("save button");
            cx.simulate_click(save_bounds.center(), gpui_kit::Modifiers::default());
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            with_app(cx, |cx| {
                let svc = review_runtime(&app, cx);
                let comments = svc.active_draft_comments(cx);
                let saved = &comments[0];
                assert_eq!(saved.start_line, Some(2));
                assert_eq!(saved.end_line, Some(4));
            });
        },
    );
}

#[test]
fn blame_view_context_menu_opens_review_composer_and_exits_blame() {
    with_test_context(
        "blame_view_context_menu_opens_review_composer_and_exits_blame",
        |cx| {
            rust_i18n::set_locale("en");
            let repo = review_commit_repo();
            let oid = repo.history.head.expect("head oid");
            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            app.update(cx, |app, cx| {
                app.select_commit(oid, cx);
                app.select_commit_path(PathBuf::from("src/app.rs"), cx);
                app.toggle_diff_blame(cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(cx.debug_bounds("idea-blame-view").is_some());

            let row2_pt = cx
                .update(|window, _| window.find(("idea-blame-code", 2usize)).bounds())
                .center();
            right_click_point(cx, row2_pt);

            assert_eq!(
                with_app(cx, |cx| app.read(cx).active_code_cursor(cx)),
                Some(DiffLinePosition::new("src/app.rs", DiffSide::Modified, 2))
            );
            let add_label = "Add comment (L2)";
            let exit_blame_label = "Close Blame";
            assert!(cx.update(|window, _| window.try_find_by_label(add_label).is_some()));
            assert!(cx.update(|window, _| window.try_find_by_label(exit_blame_label).is_some()));

            click_label(cx, add_label);
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(cx.debug_bounds("review-popover-content").is_some());

            // Close composer, reopen menu, exit blame.
            cx.update(|_, cx| {
                let svc = review_runtime(&app, cx);
                svc.close_popover(cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            right_click_point(cx, row2_pt);
            click_label(cx, exit_blame_label);
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            assert!(!with_app(cx, |cx| app
                .read(cx)
                .file_tree_diff
                .diff_blame_enabled));
        },
    );
}

#[test]
fn close_tab_and_window_guard_blocks_on_running_terminal_or_unsaved_review() {
    with_test_context(
        "close_tab_and_window_guard_blocks_on_running_terminal_or_unsaved_review",
        |cx| {
            let repo = review_commit_repo();
            let oid = repo.history.head.expect("head oid");
            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            // 1. Clean state: no running terminal, no unsaved review -> window should close immediately.
            let clean_should_close = cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    let findings = app.inspect_close_guard_for_app(cx);
                    assert!(!findings.has_blockers());
                    app.handle_window_should_close(window, cx)
                })
            });
            assert!(
                clean_should_close,
                "clean window with no running terminal or unsaved review must close without prompt"
            );

            // 2. Running terminal on the active tab blocks both tab close and window close.
            let term_view = cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    let (scope, dir) = app.active_terminal_scope(cx);
                    let view = app
                        .plugins
                        .services()
                        .get::<githunk_plugin_terminal::TerminalTestServiceKey>()
                        .expect("terminal test service")
                        .active_view(scope, dir, cx);
                    view.update(cx, |v, _| {
                        v.set_test_running_commands(Some(vec!["cargo test".to_owned()]));
                    });
                    let tab_index = app.tab_state.active_tab.expect("active repo tab");
                    let findings = app.inspect_close_guard_for_tabs(&[tab_index], false, cx);
                    assert_eq!(findings.blockers.len(), 1);
                    assert_eq!(
                        findings.blockers[0].source_id,
                        githunk_plugin_terminal::TerminalPlugin::ID
                    );
                    assert!(findings.blockers[0].message.contains("cargo test"));

                    app.request_close_tab(tab_index, window, cx);
                    assert_eq!(
                        app.tab_state.tabs.len(),
                        1,
                        "tab with running terminal must stay open pending confirmation"
                    );
                    assert!(app.tab_state.close_guard_in_flight);
                    // Reset guard in-flight flag to test window close interception.
                    app.tab_state.close_guard_in_flight = false;
                    let should_close = app.handle_window_should_close(window, cx);
                    assert!(
                        !should_close,
                        "window close must be intercepted when a terminal task is running"
                    );
                    app.tab_state.close_guard_in_flight = false;
                    view
                })
            });

            // 3. Clear running terminal, then add an unsaved review comment -> blocks tab & window close.
            cx.update(|_window, cx| {
                term_view.update(cx, |v, _| v.set_test_running_commands(None));
            });
            app.update(cx, |app, cx| {
                app.select_commit(oid, cx);
                app.select_commit_path(PathBuf::from("src/app.rs"), cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            let _range = DiffLineRange::new("src/app.rs", DiffSide::Modified, 1, 2);
            cx.update(|window, cx| {
                let svc = review_runtime(&app, cx);
                svc.begin_comment(
                    "src/app.rs".to_owned(),
                    Some("modified".to_owned()),
                    Some(1),
                    Some(2),
                    window,
                    cx,
                );
                svc.comment_input_entity(cx)
                    .expect("comment input")
                    .update(cx, |input, cx| {
                        input.set_value("Unsaved review note", window, cx);
                    });
                // Even before saving the comment into the draft, the pending input must trigger the guard.
                let pending_findings = app.update(cx, |app, cx| {
                    let tab_index = app.tab_state.active_tab.expect("active repo tab");
                    app.inspect_close_guard_for_tabs(&[tab_index], false, cx)
                });
                assert_eq!(pending_findings.blockers.len(), 1);
                assert_eq!(
                    pending_findings.blockers[0].source_id,
                    githunk_plugin_review_api::REVIEW_PLUGIN_ID
                );

                // Save into draft (still not submitted to ledger) and also set a running terminal to test combined detection.
                svc.save_active_comment(window, cx);
            });
            cx.run_until_parked();

            cx.update(|window, cx| {
                term_view.update(cx, |v, _| {
                    v.set_test_running_commands(Some(vec!["npm run dev".to_owned()]));
                });
                app.update(cx, |app, cx| {
                    let tab_index = app.tab_state.active_tab.expect("active repo tab");
                    let both = app.inspect_close_guard_for_tabs(&[tab_index], false, cx);
                    assert_eq!(both.blockers.len(), 2);
                    assert!(both.blockers.iter().any(|b| {
                        b.source_id == githunk_plugin_terminal::TerminalPlugin::ID
                            && b.message.contains("npm run dev")
                    }));
                    assert!(both
                        .blockers
                        .iter()
                        .any(|b| b.source_id == githunk_plugin_review_api::REVIEW_PLUGIN_ID));

                    app.request_close_tab(tab_index, window, cx);
                    assert_eq!(
                        app.tab_state.tabs.len(),
                        1,
                        "tab with unsaved review & running terminal must stay open pending confirmation"
                    );
                    assert!(app.tab_state.close_guard_in_flight);

                    // Once confirmed, handle_window_should_close allows closing.
                    app.tab_state.close_window_confirmed = true;
                    assert!(app.handle_window_should_close(window, cx));
                });
            });
        },
    );
}
