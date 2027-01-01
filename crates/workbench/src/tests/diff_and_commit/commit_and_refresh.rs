use super::*;

#[test]
fn commit_message_textarea_grows_when_inspector_splitter_resizes() {
    with_test_context(
        "commit_message_textarea_grows_when_inspector_splitter_resizes",
        |cx| {
            let repo = test_repo();
            let (app, cx) = mount_repo(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(820.)));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            let header_before = cx
                .debug_bounds("commit-box-header")
                .expect("commit box header is laid out");
            let wrapper_before = cx
                .debug_bounds("commit-message")
                .expect("commit message wrapper is laid out");
            let input_before = with_app(cx, |cx| {
                app.read(cx)
                    .search_inputs
                    .commit_input
                    .read(cx)
                    .input_bounds()
                    .size
                    .height
            });

            let from = gpui_kit::point(header_before.center().x, header_before.top());
            let to = gpui_kit::point(from.x, from.y - gpui_kit::px(140.));
            cx.update(|window, cx| window.drag(from, to, cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            let wrapper_after = cx
                .debug_bounds("commit-message")
                .expect("commit message wrapper stays laid out");
            let input_after = with_app(cx, |cx| {
                app.read(cx)
                    .search_inputs
                    .commit_input
                    .read(cx)
                    .input_bounds()
                    .size
                    .height
            });

            assert!(
                wrapper_after.size.height > wrapper_before.size.height + gpui_kit::px(60.),
                "expected commit message wrapper height {:?} to grow well beyond {:?}",
                wrapper_after.size.height,
                wrapper_before.size.height,
            );
            assert!(
                input_after > input_before + gpui_kit::px(60.),
                "expected inner Textarea height {:?} to grow well beyond {:?}",
                input_after,
                input_before,
            );

            let focus = with_app(cx, |cx| {
                app.read(cx)
                    .search_inputs
                    .commit_input
                    .read(cx)
                    .focus_handle(cx)
            });
            cx.update(|window, cx| focus.focus(window, cx));
            cx.simulate_input("Subject line\nBody details");
            cx.run_until_parked();
            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().expect("active tab").read(cx);
                assert_eq!(tab.commit_message(), "Subject line\nBody details");
            });
        },
    );
}

#[test]
fn commit_summary_and_description_join_and_esc_closes_commit_detail() {
    with_test_context(
        "commit_summary_and_description_join_and_esc_closes_commit_detail",
        |cx| {
            let repo = test_repo();
            let (app, cx) = mount_repo(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(760.)));
            cx.run_until_parked();

            let summary_focus = with_app(cx, |cx| {
                app.read(cx)
                    .search_inputs
                    .commit_summary_input
                    .read(cx)
                    .focus_handle(cx)
            });
            cx.update(|window, cx| summary_focus.focus(window, cx));
            cx.simulate_input("feat: add summary");
            cx.run_until_parked();

            let body_focus = with_app(cx, |cx| {
                app.read(cx)
                    .search_inputs
                    .commit_input
                    .read(cx)
                    .focus_handle(cx)
            });
            cx.update(|window, cx| body_focus.focus(window, cx));
            cx.simulate_input("Detailed explanation");
            cx.run_until_parked();

            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().expect("active tab").read(cx);
                assert_eq!(
                    tab.commit_message(),
                    "feat: add summary\n\nDetailed explanation"
                );
            });

            let head_oid = with_app(cx, |cx| {
                app.read(cx)
                    .active_tab()
                    .expect("active tab")
                    .read(cx)
                    .history()
                    .and_then(|h| h.commits.first())
                    .expect("head commit")
                    .oid
            });
            cx.update(|_, cx| {
                app.update(cx, |app, cx| app.select_commit(head_oid, cx));
            });
            cx.run_until_parked();
            with_app(cx, |cx| {
                assert_eq!(
                    app.read(cx)
                        .active_tab()
                        .expect("active tab")
                        .read(cx)
                        .selected_commit(),
                    Some(head_oid)
                );
            });

            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.dispatch_action(Box::new(crate::actions::CloseDiff), cx);
            });
            cx.run_until_parked();
            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().expect("active tab").read(cx);
                assert_eq!(tab.selected_commit(), None);
                assert_eq!(tab.comparison_target(), None);
            });
        },
    );
}

#[test]
fn abort_merge_clears_commit_summary_and_description() {
    with_test_context("abort_merge_clears_commit_summary_and_description", |cx| {
        let mut repo = test_repo_with_parent();
        let cli = GitCli::default();
        let parent_hex = githunk_git_core::oid_hex(&repo.history.commits[1].oid);

        cli.run(
            &repo.path,
            &["switch", "-c", "feature/conflict", &parent_hex],
        )
        .expect("create feature branch from parent");
        fs::write(repo.path.join("notes.txt"), "feature conflict line\n")
            .expect("write feature conflict");
        cli.run(&repo.path, &["add", "notes.txt"])
            .expect("stage feature conflict");
        cli.output(
            &repo.path,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                "feature conflict",
            ],
            None,
        )
        .expect("commit feature conflict");
        cli.run(&repo.path, &["switch", "main"])
            .expect("switch back to main");
        let merge_output = cli
            .output_unchecked(&repo.path, &["merge", "feature/conflict"], None)
            .expect("run conflicting merge");
        assert!(
            !merge_output.status.success(),
            "expected merge conflict before abort"
        );
        reload_test_repo(&mut repo);

        let (app, cx) = mount_repo(cx, &repo);
        let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));
        app.update(cx, |app, cx| {
            app.prefill_merge_commit_message_if_needed(&tab, false, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        with_app(cx, |cx| {
            let app_ref = app.read(cx);
            let tab_ref = tab.read(cx);
            assert!(tab_ref.merge_head().is_some());
            assert!(
                !app_ref
                    .search_inputs
                    .commit_summary_input
                    .read(cx)
                    .value()
                    .trim()
                    .is_empty(),
                "merge should prefill commit summary"
            );
            assert!(
                app_ref
                    .search_inputs
                    .commit_input
                    .read(cx)
                    .value()
                    .contains("notes.txt"),
                "merge should prefill commit description with conflict list"
            );
        });

        app.update(cx, |app, cx| app.abort_merge(cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        with_app(cx, |cx| {
            let app_ref = app.read(cx);
            let tab_ref = tab.read(cx);
            assert!(tab_ref.busy.is_none());
            assert!(tab_ref.merge_head().is_none());
            assert!(
                tab_ref.commit_message().is_empty(),
                "commit draft should be empty after abort_merge, got: {:?}",
                tab_ref.commit_message()
            );
            assert!(
                app_ref
                    .search_inputs
                    .commit_summary_input
                    .read(cx)
                    .value()
                    .is_empty(),
                "commit summary input should be cleared after abort_merge"
            );
            assert!(
                app_ref
                    .search_inputs
                    .commit_input
                    .read(cx)
                    .value()
                    .is_empty(),
                "commit description input should be cleared after abort_merge"
            );
        });
    });
}

#[test]
fn background_auto_fetch_ref_update_preserves_active_diff_and_file_tree() {
    with_test_context(
        "background_auto_fetch_ref_update_preserves_active_diff_and_file_tree",
        |cx| {
            let repo = test_repo();
            let (app, cx) = mount_repo(cx, &repo);
            let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));

            app.update(cx, |app, cx| {
                app.select_path("notes.txt".into(), false, cx);
            });
            cx.run_until_parked();

            let (patch_ptr_before, tree_rev_before, diff_state_id_before, head_hex) =
                app.update(cx, |app, cx| {
                    let diff_state_id = app.diff_state(&tab, cx).entity_id();
                    let tab_ref = tab.read(cx);
                    assert_eq!(tab_ref.center_view(), CenterView::Diff);
                    assert_eq!(tab_ref.selected_path(), Some(Path::new("notes.txt")));
                    let patch_ptr =
                        std::sync::Arc::as_ptr(&tab_ref.diff().expect("active diff").patch);
                    let head = tab_ref.snapshot.as_ref().and_then(|s| s.head).unwrap();
                    (
                        patch_ptr,
                        app.file_tree_diff.file_tree_revision.clone(),
                        diff_state_id,
                        githunk_git_core::oid_hex(&head),
                    )
                });

            // Simulate a background `git fetch --all` advancing a remote tracking
            // branch without touching HEAD or working-tree files.
            GitCli::default()
                .run(
                    &repo.path,
                    &[
                        "update-ref",
                        "refs/remotes/origin/feature-fetched",
                        &head_hex,
                    ],
                )
                .expect("advance remote tracking branch");

            app.update(cx, |app, cx| {
                app.refresh_tab_after_auto_fetch(tab.clone(), cx);
            });
            cx.run_until_parked();

            app.update(cx, |app, cx| {
                let diff_state_id_after = app.diff_state(&tab, cx).entity_id();
                let tab_ref = tab.read(cx);
                assert!(
                    tab_ref
                        .snapshot
                        .as_ref()
                        .expect("snapshot")
                        .remote_branches
                        .iter()
                        .any(|b| b.as_ref() == "origin/feature-fetched"),
                    "auto-fetch refresh should pick up updated remote tracking branches"
                );
                assert_eq!(tab_ref.center_view(), CenterView::Diff);
                assert_eq!(tab_ref.selected_path(), Some(Path::new("notes.txt")));
                let patch_ptr_after =
                    std::sync::Arc::as_ptr(&tab_ref.diff().expect("active diff").patch);
                assert_eq!(
                    patch_ptr_after, patch_ptr_before,
                    "refs-only auto-fetch must not clear or reload the active diff"
                );
                assert_eq!(
                    app.file_tree_diff.file_tree_revision, tree_rev_before,
                    "refs-only auto-fetch must not invalidate the active file tree"
                );
                assert_eq!(diff_state_id_after, diff_state_id_before);
            });
        },
    );
}

#[test]
fn background_auto_fetch_ref_update_preserves_active_commit_diff() {
    with_test_context(
        "background_auto_fetch_ref_update_preserves_active_commit_diff",
        |cx| {
            let repo = test_repo();
            let (app, cx) = mount_repo(cx, &repo);
            let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));

            let head = with_app(cx, |cx| {
                tab.read(cx)
                    .snapshot
                    .as_ref()
                    .and_then(|s| s.head)
                    .expect("head oid")
            });
            app.update(cx, |app, cx| {
                app.select_commit(head, cx);
            });
            cx.run_until_parked();
            let commit_file = with_app(cx, |cx| {
                tab.read(cx)
                    .commit_files(head)
                    .and_then(|files| files.first())
                    .map(|f| f.path.clone())
                    .expect("commit file")
            });
            app.update(cx, |app, cx| {
                app.select_commit_path(commit_file.clone(), cx);
            });
            cx.run_until_parked();

            let (patch_ptr_before, diff_state_id_before, head_hex) = app.update(cx, |app, cx| {
                let diff_state_id = app.diff_state(&tab, cx).entity_id();
                let tab_ref = tab.read(cx);
                assert_eq!(tab_ref.center_view(), CenterView::Diff);
                let patch_ptr =
                    std::sync::Arc::as_ptr(&tab_ref.diff().expect("active commit diff").patch);
                (patch_ptr, diff_state_id, githunk_git_core::oid_hex(&head))
            });

            // Advance a remote tracking ref so post-auto-fetch reloads history.
            GitCli::default()
                .run(
                    &repo.path,
                    &[
                        "update-ref",
                        "refs/remotes/origin/commit-diff-fetch",
                        &head_hex,
                    ],
                )
                .expect("advance remote tracking ref");

            app.update(cx, |app, cx| {
                app.refresh_tab_after_auto_fetch(tab.clone(), cx);
            });
            cx.run_until_parked();

            app.update(cx, |app, cx| {
                let diff_state_id_after = app.diff_state(&tab, cx).entity_id();
                let tab_ref = tab.read(cx);
                assert_eq!(tab_ref.center_view(), CenterView::Diff);
                let patch_ptr_after = std::sync::Arc::as_ptr(
                    &tab_ref
                        .diff()
                        .expect("commit diff preserved after history reload")
                        .patch,
                );
                assert_eq!(
                    patch_ptr_after, patch_ptr_before,
                    "history reload after auto-fetch must not clear or flash an immutable commit diff"
                );
                assert_eq!(diff_state_id_after, diff_state_id_before);
            });
        },
    );
}

#[test]
fn watcher_worktree_refresh_preserves_generation_and_active_diff() {
    with_test_context(
        "watcher_worktree_refresh_preserves_generation_and_active_diff",
        |cx| {
            let repo = test_repo();
            let (app, cx) = mount_repo(cx, &repo);
            let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));

            app.update(cx, |app, cx| {
                app.select_path("notes.txt".into(), false, cx);
            });
            cx.run_until_parked();

            let (gen_before, patch_ptr_before) = with_app(cx, |cx| {
                let tab_ref = tab.read(cx);
                (
                    tab_ref.generation,
                    std::sync::Arc::as_ptr(&tab_ref.diff().expect("active diff").patch),
                )
            });

            // A WORKTREE_FILES watcher event with no actual edit to `notes.txt`
            // must not bump tab.generation or replace the active diff.
            app.update(cx, |app, cx| {
                app.refresh_tab_scoped(
                    tab.clone(),
                    githunk_core::WatchScope::WORKTREE_FILES,
                    false,
                    cx,
                );
            });
            cx.run_until_parked();

            with_app(cx, |cx| {
                let tab_ref = tab.read(cx);
                assert_eq!(
                    tab_ref.generation, gen_before,
                    "WORKTREE_FILES watcher refresh must not invalidate tab.generation"
                );
                assert_eq!(
                    std::sync::Arc::as_ptr(&tab_ref.diff().expect("active diff").patch),
                    patch_ptr_before,
                    "unchanged worktree watcher refresh must keep active diff untouched"
                );
            });
        },
    );
}
