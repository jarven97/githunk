use std::path::PathBuf;

use gpui_kit::component::diff::{DiffLineRange, DiffSide};

use super::super::review_annotations::review_commit_repo;
use super::super::*;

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
                    let view = app.active_terminal_view(cx);
                    view.update(cx, |v, _| {
                        v.set_test_running_commands(Some(vec!["cargo test".to_owned()]));
                    });
                    let tab_index = app.tab_state.active_tab.expect("active repo tab");
                    let findings = app.inspect_close_guard_for_tabs(&[tab_index], false, cx);
                    assert_eq!(findings.running_commands, vec!["cargo test".to_owned()]);
                    assert_eq!(findings.unsaved_review_comments, 0);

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
                let svc = app
                    .read(cx)
                    .plugins
                    .services()
                    .get::<githunk_plugin_review_api::ReviewRuntimeServiceKey>()
                    .expect("review runtime");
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
                assert_eq!(pending_findings.unsaved_review_comments, 1);
                assert_eq!(pending_findings.unsaved_review_drafts, 1);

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
                    assert_eq!(both.running_commands, vec!["npm run dev".to_owned()]);
                    assert_eq!(both.unsaved_review_comments, 1);
                    assert_eq!(both.unsaved_review_drafts, 1);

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

#[test]
fn close_clean_tab_succeeds_immediately_without_prompt() {
    with_test_context(
        "close_clean_tab_succeeds_immediately_without_prompt",
        |cx| {
            let repo = review_commit_repo();
            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    let tab_index = app.tab_state.active_tab.expect("active repo tab");
                    app.request_close_tab(tab_index, window, cx);
                    assert_eq!(
                        app.repository_tabs().count(),
                        0,
                        "clean repo tab must close immediately without blocking"
                    );
                    assert!(!app.tab_state.close_guard_in_flight);
                });
            });
        },
    );
}
