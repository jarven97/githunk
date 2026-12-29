use super::super::*;
use super::*;

#[test]
fn author_filter_escalates_truncated_history_to_full() {
    with_test_context("author_filter_escalates_truncated_history_to_full", |cx| {
        let (repo, older_oid) = paginated_history_repo();
        let total_commits = repo.history.commits.len();
        let (app, cx, tab) = mount_truncated_repo(cx, &repo, 5);
        let (tab_id, worktree) = with_app(cx, |cx| {
            let tab_ref = tab.read(cx);
            (tab_ref.id, tab_ref.active_worktree.clone())
        });

        app.update(cx, |app, cx| {
            app.set_commit_author_filter_for_scope(
                &(tab_id, worktree),
                &["email:older@example.invalid".to_owned()],
                cx,
            );
        });
        cx.run_until_parked();

        with_app(cx, |cx| {
            let tab_ref = tab.read(cx);
            let history = tab_ref.history().expect("full history loaded");
            assert_eq!(history.commits.len(), total_commits);
            assert!(history.is_complete());
            assert!(tab_ref.commit_author_match_oids().contains(&older_oid));
        });
    });
}

#[test]
fn short_hash_search_matching_in_window_does_not_escalate_history() {
    with_test_context(
        "short_hash_search_matching_in_window_does_not_escalate_history",
        |cx| {
            let (repo, _older_oid) = paginated_history_repo();
            let (app, cx, tab) = mount_truncated_repo(cx, &repo, 5);
            let head_short_oid = with_app(cx, |cx| {
                tab.read(cx).history().expect("history").commits[0].short_oid()
            });

            app.update(cx, |app, cx| {
                app.set_commit_search_query(head_short_oid, cx);
            });
            cx.run_until_parked();

            with_app(cx, |cx| {
                let tab_ref = tab.read(cx);
                let history = tab_ref.history().expect("windowed history preserved");
                assert_eq!(history.commits.len(), 5);
                assert!(history.truncated);
                assert_eq!(tab_ref.history_target_limit(), Some(5));
            });
        },
    );
}

#[test]
fn clearing_commit_search_shrinks_expanded_history_back_to_initial_window() {
    with_test_context(
        "clearing_commit_search_shrinks_expanded_history_back_to_initial_window",
        |cx| {
            let (repo, _older_oid) = paginated_history_repo();
            let total_commits = repo.history.commits.len();
            let (app, cx, tab) = mount_truncated_repo(cx, &repo, 5);

            app.update(cx, |app, cx| {
                app.set_commit_search_query("older-target-commit".to_owned(), cx);
            });
            cx.run_until_parked();
            with_app(cx, |cx| {
                assert_eq!(tab.read(cx).history().unwrap().commits.len(), total_commits);
            });

            // Re-select a recent commit inside the initial window so selection
            // no longer pins the older commit row before clearing search.
            let head_oid = with_app(cx, |cx| tab.read(cx).history().unwrap().commits[0].oid);
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.select_commit(head_oid, cx);
                    app.graph_ui.commit_graph_offset_y = 0.0;
                    app.clear_commit_search(window, cx);
                });
            });
            cx.run_until_parked();

            with_app(cx, |cx| {
                let tab_ref = tab.read(cx);
                let history = tab_ref.history().expect("shrunk history loaded");
                assert_eq!(history.commits.len(), 5);
                assert!(history.truncated);
                assert_eq!(tab_ref.history_target_limit(), Some(5));
            });
        },
    );
}

#[test]
fn clearing_author_filter_shrinks_expanded_history_back_to_initial_window() {
    with_test_context(
        "clearing_author_filter_shrinks_expanded_history_back_to_initial_window",
        |cx| {
            let (repo, _older_oid) = paginated_history_repo();
            let total_commits = repo.history.commits.len();
            let (app, cx, tab) = mount_truncated_repo(cx, &repo, 5);
            let (tab_id, worktree) = with_app(cx, |cx| {
                let tab_ref = tab.read(cx);
                (tab_ref.id, tab_ref.active_worktree.clone())
            });

            app.update(cx, |app, cx| {
                app.set_commit_author_filter_for_scope(
                    &(tab_id, worktree.clone()),
                    &["email:older@example.invalid".to_owned()],
                    cx,
                );
            });
            cx.run_until_parked();
            with_app(cx, |cx| {
                assert_eq!(tab.read(cx).history().unwrap().commits.len(), total_commits);
            });

            app.update(cx, |app, cx| {
                app.graph_ui.commit_graph_offset_y = 0.0;
                app.set_commit_author_filter_for_scope(&(tab_id, worktree), &[], cx);
            });
            cx.run_until_parked();

            with_app(cx, |cx| {
                let tab_ref = tab.read(cx);
                let history = tab_ref.history().expect("shrunk history loaded");
                assert_eq!(history.commits.len(), 5);
                assert!(history.truncated);
                assert_eq!(tab_ref.history_target_limit(), Some(5));
            });
        },
    );
}

#[test]
fn selecting_working_tree_shrinks_expanded_history_after_older_ref_jump() {
    with_test_context(
        "selecting_working_tree_shrinks_expanded_history_after_older_ref_jump",
        |cx| {
            let (repo, older_oid) = paginated_history_repo();
            let total_commits = repo.history.commits.len();
            let (app, cx, tab) = mount_truncated_repo(cx, &repo, 5);
            let tab_id = with_app(cx, |cx| tab.read(cx).id);

            app.update(cx, |app, cx| {
                app.reveal_sidebar_commit(tab_id, older_oid, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            with_app(cx, |cx| {
                assert_eq!(tab.read(cx).history().unwrap().commits.len(), total_commits);
                assert_eq!(tab.read(cx).selected_commit(), Some(older_oid));
            });

            app.update(cx, |app, cx| {
                app.graph_ui.commit_graph_offset_y = 0.0;
                app.select_working_tree(cx);
            });
            cx.run_until_parked();

            with_app(cx, |cx| {
                let tab_ref = tab.read(cx);
                let history = tab_ref.history().expect("shrunk history loaded");
                assert_eq!(history.commits.len(), 5);
                assert!(history.truncated);
                assert_eq!(tab_ref.history_target_limit(), Some(5));
            });
        },
    );
}

#[test]
fn commit_search_refresh_after_merge_preserves_scroll_at_top() {
    with_test_context(
        "commit_search_refresh_after_merge_preserves_scroll_at_top",
        |cx| {
            let (mut repo, older_oid) = paginated_history_repo();
            let cli = GitCli::default();
            // Create a side branch off the latest commit so merging it creates a new
            // merge commit at the top of the graph while the search match sits below.
            cli.run(&repo.path, &["switch", "-c", "feature/merge-check"])
                .expect("create feature branch");
            fs::write(repo.path.join("feature.txt"), "feature work\n").expect("write feature");
            cli.run(&repo.path, &["add", "feature.txt"])
                .expect("stage feature");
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
                    "feature branch commit",
                ],
                None,
            )
            .expect("commit on feature branch");
            cli.run(&repo.path, &["switch", "main"])
                .expect("switch back to main");
            reload_test_repo(&mut repo);

            let (app, cx) = mount_repo(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(260.)));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));

            // Open search and jump down to an older commit below the first viewport.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.focus_commit_search(window, cx);
                    app.set_commit_search_query("older-target-commit".to_owned(), cx);
                });
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            with_app(cx, |cx| {
                let app_ref = app.read(cx);
                let tab_ref = tab.read(cx);
                assert!(app_ref.search_inputs.commit_search_open);
                assert_eq!(tab_ref.commit_search_match_oid(), Some(older_oid));
                assert!(
                    app_ref.graph_ui.commit_graph_offset_y > 0.0,
                    "initial search must scroll down to off-screen match"
                );
            });

            // Without closing search, scroll back to the top and select the tip commit.
            let tip_oid = with_app(cx, |cx| tab.read(cx).history().unwrap().commits[0].oid);
            app.update(cx, |app, cx| {
                app.scroll_commit_graph_to_top(&tab);
                app.select_commit(tip_oid, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            with_app(cx, |cx| {
                assert_eq!(app.read(cx).graph_ui.commit_graph_offset_y, 0.0);
                assert_eq!(tab.read(cx).selected_commit(), Some(tip_oid));
            });

            // Merge the feature branch and refresh the tab (just like MergeBranch does).
            cli.output(
                &repo.path,
                &[
                    "-c",
                    "user.name=GitHunk Tests",
                    "-c",
                    "user.email=githunk@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "merge",
                    "--no-ff",
                    "-m",
                    "Merge branch 'feature/merge-check'",
                    "feature/merge-check",
                ],
                None,
            )
            .expect("merge feature branch");
            app.update(cx, |app, cx| {
                app.refresh_tab(tab.clone(), cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));

            with_app(cx, |cx| {
                let app_ref = app.read(cx);
                let tab_ref = tab.read(cx);
                assert_eq!(
                    app_ref.graph_ui.commit_graph_offset_y, 0.0,
                    "history refresh after merge must not jump back down to search result"
                );
                assert_eq!(tab_ref.selected_commit(), Some(tip_oid));
                assert_eq!(tab_ref.commit_search_match_oid(), Some(older_oid));
                assert_eq!(tab_ref.commit_search_match_count(), 1);
            });

            // Also verify the async >5,000-commit history search refresh path stays at top
            // and keeps both the user's selection and the matched commit intact.
            app.update(cx, |app, cx| {
                app.refresh_commit_search_after_history_load(
                    tab.clone(),
                    "older-target-commit".to_owned(),
                    Some(older_oid),
                    false,
                    cx,
                );
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));

            with_app(cx, |cx| {
                let app_ref = app.read(cx);
                let tab_ref = tab.read(cx);
                assert_eq!(
                    app_ref.graph_ui.commit_graph_offset_y, 0.0,
                    "async commit search refresh after history reload must not scroll back down"
                );
                assert_eq!(tab_ref.selected_commit(), Some(tip_oid));
                assert_eq!(tab_ref.commit_search_match_oid(), Some(older_oid));
                assert_eq!(tab_ref.commit_search_match_count(), 1);
            });
        },
    );
}

#[test]
fn escalated_commit_search_still_reveals_match_when_full_history_arrives() {
    with_test_context(
        "escalated_commit_search_still_reveals_match_when_full_history_arrives",
        |cx| {
            let (repo, older_oid) = paginated_history_repo();
            let total_commits = repo.history.commits.len();
            let (app, cx, tab) = mount_truncated_repo(cx, &repo, 5);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(260.)));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            app.update(cx, |app, cx| {
                app.set_commit_search_query("older-target-commit".to_owned(), cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));

            with_app(cx, |cx| {
                let app_ref = app.read(cx);
                let tab_ref = tab.read(cx);
                assert_eq!(tab_ref.history().unwrap().commits.len(), total_commits);
                assert_eq!(tab_ref.commit_search_match_oid(), Some(older_oid));
                assert_eq!(tab_ref.selected_commit(), Some(older_oid));
                assert!(
                    app_ref.graph_ui.commit_graph_offset_y > 0.0,
                    "escalated commit search must reveal newly found match when full history loads"
                );
                assert!(app_ref.search_inputs.pending_commit_search_reveal.is_none());
            });
        },
    );
}

#[test]
fn branch_and_commit_right_click_menus_match() {
    with_test_context("branch_and_commit_right_click_menus_match", |cx| {
        rust_i18n::set_locale("en");
        let mut repo = test_repo_with_three_commits();
        let cli = GitCli::default();
        fs::write(repo.path.join("fourth.txt"), "fourth\n").expect("write fourth commit content");
        cli.run(&repo.path, &["add", "fourth.txt"])
            .expect("stage fourth commit");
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
                "Fourth commit",
            ],
            None,
        )
        .expect("create fourth commit");
        reload_test_repo(&mut repo);

        let row1_oid = githunk_git_core::oid_hex(&repo.history.commits[1].oid);
        let row2_oid = githunk_git_core::oid_hex(&repo.history.commits[2].oid);
        cli.run(&repo.path, &["switch", "-c", "dev"])
            .expect("create and switch to dev");
        cli.run(&repo.path, &["branch", "-D", "main"])
            .expect("remove main so dev is sole branch on tip commit");
        cli.run(&repo.path, &["branch", "feature/side", &row1_oid])
            .expect("create feature/side on commit 1");
        cli.run(&repo.path, &["tag", "v1.0.0", &row2_oid])
            .expect("create tag on commit 2");
        reload_test_repo(&mut repo);

        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(800.)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);

        let dev_expected = [
            crate::t!("commit_menu.pull").to_string(),
            crate::t!("commit_menu.push").to_string(),
            crate::t!("commit_menu.set_upstream").to_string(),
            crate::t!("commit_menu.checkout_detached").to_string(),
            crate::t!("commit_menu.worktree").to_string(),
            crate::t!("commit_menu.create_branch").to_string(),
            crate::t!("commit_menu.reset_named", name = "dev").to_string(),
            crate::t!("commit_menu.submenu_rewrite").to_string(),
            crate::t!("commit_menu.submenu_compare_review").to_string(),
            crate::t!("commit_menu.submenu_copy_patch").to_string(),
            crate::t!("commit_menu.submenu_tag").to_string(),
            crate::t!("commit_menu.rename_named", name = "dev").to_string(),
            crate::t!("commit_menu.delete_branch_is_current").to_string(),
        ];

        right_click_graph_ref_column(cx, 0);
        for label in &dev_expected {
            assert!(
                popup_has_label(cx, label),
                "dev ref pill menu missing `{label}`"
            );
        }
        hover_label(cx, crate::t!("commit_menu.submenu_rewrite").as_ref());
        for label in [
            crate::t!("commit_menu.cherry_pick").to_string(),
            crate::t!("commit_menu.edit_message").to_string(),
            crate::t!("commit_menu.revert").to_string(),
            crate::t!("commit_menu.drop_commit").to_string(),
            crate::t!("commit_menu.move_down").to_string(),
        ] {
            assert!(
                menu_has_label(cx, &label),
                "dev rewrite submenu missing `{label}`"
            );
        }
        assert!(
            !menu_has_label(cx, &crate::t!("commit_menu.move_up")),
            "HEAD ref pill omits Move commit up"
        );
        hover_label(cx, crate::t!("commit_menu.submenu_copy_patch").as_ref());
        for label in [
            crate::t!("commit_menu.copy_branch").to_string(),
            crate::t!("commit_menu.copy_sha").to_string(),
        ] {
            assert!(
                menu_has_label(cx, &label),
                "dev copy/patch submenu missing `{label}`"
            );
        }
        hover_label(cx, crate::t!("commit_menu.submenu_tag").as_ref());
        assert!(menu_has_label(cx, &crate::t!("commit_menu.create_tag")));
        dismiss_menu(cx);

        right_click_graph_row(cx, 0);
        for label in &dev_expected {
            assert!(
                popup_has_label(cx, label),
                "dev commit row menu missing `{label}`"
            );
        }
        hover_label(cx, crate::t!("commit_menu.submenu_rewrite").as_ref());
        assert!(
            !menu_has_label(cx, &crate::t!("commit_menu.move_up")),
            "HEAD commit row omits Move commit up"
        );
        dismiss_menu(cx);

        right_click_element(cx, sidebar_entry(tab_id, "Local", "dev"));
        for label in &dev_expected {
            assert!(
                popup_has_label(cx, label),
                "dev sidebar menu missing `{label}`"
            );
        }
        dismiss_menu(cx);

        let side_expected = [
            crate::t!("commit_menu.checkout").to_string(),
            crate::t!(
                "commit_menu.merge_into",
                source = "feature/side",
                target = "dev"
            )
            .to_string(),
            crate::t!("commit_menu.submenu_rewrite").to_string(),
            crate::t!("commit_menu.submenu_compare_review").to_string(),
            crate::t!("commit_menu.submenu_copy_patch").to_string(),
            crate::t!("commit_menu.submenu_tag").to_string(),
            crate::t!("commit_menu.rename_named", name = "feature/side").to_string(),
            crate::t!("commit_menu.delete_branch").to_string(),
        ];

        right_click_graph_ref_column(cx, 1);
        for label in &side_expected {
            assert!(
                popup_has_label(cx, label),
                "feature/side ref pill menu missing `{label}`"
            );
        }
        hover_label(cx, crate::t!("commit_menu.submenu_rewrite").as_ref());
        assert!(menu_has_label(cx, &crate::t!("commit_menu.move_up")));
        assert!(menu_has_label(cx, &crate::t!("commit_menu.cherry_pick")));
        hover_label(cx, crate::t!("commit_menu.delete_branch").as_ref());
        assert!(menu_has_label(
            cx,
            &crate::t!("commit_menu.delete_branch_named", name = "feature/side")
        ));
        dismiss_menu(cx);

        right_click_graph_row(cx, 1);
        for label in &side_expected {
            assert!(
                popup_has_label(cx, label),
                "feature/side commit row menu missing `{label}`"
            );
        }
        dismiss_menu(cx);

        right_click_element(cx, sidebar_entry(tab_id, "Local", "feature/side"));
        for label in &side_expected {
            assert!(
                popup_has_label(cx, label),
                "feature/side sidebar menu missing `{label}`"
            );
        }
        dismiss_menu(cx);

        right_click_graph_ref_column(cx, 2);
        for label in [
            crate::t!("commit_menu.merge_into", source = "v1.0.0", target = "dev").to_string(),
            crate::t!(
                "commit_menu.rebase_onto",
                current = "dev",
                target = "v1.0.0"
            )
            .to_string(),
            crate::t!(
                "commit_menu.interactive_rebase_onto",
                current = "dev",
                target = "v1.0.0"
            )
            .to_string(),
            crate::t!("commit_menu.checkout_detached").to_string(),
            crate::t!("commit_menu.worktree_from_commit").to_string(),
            crate::t!("commit_menu.create_branch").to_string(),
            crate::t!("commit_menu.cherry_pick").to_string(),
            crate::t!("commit_menu.reset_named", name = "dev").to_string(),
            crate::t!("commit_menu.revert").to_string(),
            crate::t!("commit_menu.delete_tag").to_string(),
            crate::t!("commit_menu.copy_tag_name").to_string(),
            crate::t!("commit_menu.annotate_tag", name = "v1.0.0").to_string(),
        ] {
            assert!(
                popup_has_label(cx, &label),
                "tag pill menu missing `{label}`"
            );
        }
        hover_label(cx, crate::t!("commit_menu.delete_tag").as_ref());
        assert!(menu_has_label(
            cx,
            &crate::t!("commit_menu.delete_tag_locally", name = "v1.0.0")
        ));
        assert!(
            !menu_has_label(cx, &crate::t!("commit_menu.create_tag")),
            "tag menu remains separate from commit menu"
        );
        dismiss_menu(cx);

        right_click_graph_row(cx, 2);
        for label in [
            crate::t!("commit_menu.checkout_detached").to_string(),
            crate::t!("commit_menu.worktree_from_commit").to_string(),
            crate::t!("commit_menu.create_branch").to_string(),
            crate::t!("commit_menu.submenu_rewrite").to_string(),
            crate::t!("commit_menu.submenu_copy_patch").to_string(),
            crate::t!("commit_menu.submenu_tag").to_string(),
        ] {
            assert!(
                popup_has_label(cx, &label),
                "tag commit row menu missing `{label}`"
            );
        }
        hover_label(cx, crate::t!("commit_menu.submenu_rewrite").as_ref());
        for label in [
            crate::t!("commit_menu.cherry_pick").to_string(),
            crate::t!("commit_menu.move_up").to_string(),
            crate::t!("commit_menu.move_down").to_string(),
        ] {
            assert!(
                menu_has_label(cx, &label),
                "tag commit row rewrite submenu missing `{label}`"
            );
        }
        hover_label(cx, crate::t!("commit_menu.submenu_copy_patch").as_ref());
        assert!(menu_has_label(cx, &crate::t!("commit_menu.copy_sha")));
        hover_label(cx, crate::t!("commit_menu.submenu_tag").as_ref());
        assert!(menu_has_label(cx, &crate::t!("commit_menu.create_tag")));
        assert!(menu_has_label(
            cx,
            &crate::t!("commit_menu.create_annotated_tag")
        ));
        for label in [
            crate::t!("commit_menu.copy_branch").to_string(),
            crate::t!("commit_menu.copy_branch_unavailable").to_string(),
            crate::t!("commit_menu.delete_tag_locally", name = "v1.0.0").to_string(),
            crate::t!("commit_menu.delete_tag_named", name = "v1.0.0").to_string(),
            crate::t!("commit_menu.annotate_tag", name = "v1.0.0").to_string(),
        ] {
            assert!(
                !menu_has_label(cx, &label),
                "tag commit row menu unexpectedly includes `{label}`"
            );
        }
    });
}

#[test]
fn commit_card_message_copy_includes_subject_and_body() {
    with_test_context("commit_card_message_copy_includes_subject_and_body", |cx| {
        let mut repo = test_repo_with_three_commits();
        let cli = GitCli::default();
        fs::write(repo.path.join("body-commit.txt"), "hello\n").expect("write body commit file");
        cli.run(&repo.path, &["add", "body-commit.txt"])
            .expect("stage body commit file");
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
                "feat: add commit body copy",
                "-m",
                "Detailed line 1\nDetailed line 2",
            ],
            None,
        )
        .expect("create commit with multi-line body");
        reload_test_repo(&mut repo);

        let body_oid = repo.history.commits[0].oid;
        let body_full_oid = githunk_git_core::oid_hex(&body_oid);
        let body_short_oid = repo.history.commits[0].short_oid();
        let subject_only_oid = repo.history.commits[1].oid;
        let subject_only_expected = repo.history.commits[1].subject.to_string();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
        };

        app.update(cx, |app, cx| app.select_commit(body_oid, cx));
        draw_frames(cx);

        // One-click SHA copy button copies full 40-char SHA.
        let copy_sha_btn = cx
            .debug_bounds("commit-card-copy-sha")
            .expect("commit-card-copy-sha button should be visible");
        cx.simulate_click(copy_sha_btn.center(), gpui_kit::Modifiers::default());
        cx.run_until_parked();
        assert_eq!(
            cx.read_from_clipboard().and_then(|item| item.text()),
            Some(body_full_oid)
        );

        // Drag-selecting the commit SHA text and pressing Cmd/Ctrl+C copies the displayed SHA.
        let sha_bounds = cx
            .debug_bounds("commit-card-sha")
            .expect("commit-card-sha should be visible");
        cx.update(|_, cx| {
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("stale".to_owned()));
        });
        let sha_start =
            gpui_kit::point(sha_bounds.left() + gpui_kit::px(1.0), sha_bounds.center().y);
        let sha_end = gpui_kit::point(
            sha_bounds.right() - gpui_kit::px(1.0),
            sha_bounds.center().y,
        );
        cx.simulate_mouse_down(
            sha_start,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        cx.simulate_mouse_move(
            sha_end,
            Some(gpui_kit::MouseButton::Left),
            gpui_kit::Modifiers::default(),
        );
        cx.simulate_mouse_up(
            sha_end,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        draw_frames(cx);
        #[cfg(target_os = "macos")]
        cx.simulate_keystrokes("cmd-c");
        #[cfg(not(target_os = "macos"))]
        cx.simulate_keystrokes("ctrl-c");
        cx.run_until_parked();
        let copied_sha = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .expect("selected SHA should copy");
        assert!(
            !copied_sha.is_empty() && body_short_oid.contains(&copied_sha),
            "expected copied SHA substring of `{body_short_oid}`, got `{copied_sha}`"
        );

        let copy_btn = cx
            .debug_bounds("commit-card-copy-message")
            .expect("commit-card-copy-message button should be visible");
        cx.simulate_click(copy_btn.center(), gpui_kit::Modifiers::default());
        cx.run_until_parked();
        assert_eq!(
            cx.read_from_clipboard().and_then(|item| item.text()),
            Some("feat: add commit body copy\n\nDetailed line 1\nDetailed line 2".to_owned())
        );

        // Drag-selecting the commit subject and pressing Cmd/Ctrl+C copies the selected text.
        cx.update(|_, cx| {
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string("stale".to_owned()));
        });
        let msg_bounds = cx
            .debug_bounds("commit-card-message")
            .expect("commit-card-message should be visible");
        let msg_start =
            gpui_kit::point(msg_bounds.left() + gpui_kit::px(1.0), msg_bounds.center().y);
        let msg_end = gpui_kit::point(
            msg_bounds.right() - gpui_kit::px(1.0),
            msg_bounds.center().y,
        );
        cx.simulate_mouse_down(
            msg_start,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        cx.simulate_mouse_move(
            msg_end,
            Some(gpui_kit::MouseButton::Left),
            gpui_kit::Modifiers::default(),
        );
        cx.simulate_mouse_up(
            msg_end,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        draw_frames(cx);
        #[cfg(target_os = "macos")]
        cx.simulate_keystrokes("cmd-c");
        #[cfg(not(target_os = "macos"))]
        cx.simulate_keystrokes("ctrl-c");
        cx.run_until_parked();
        let copied_msg = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .expect("selected commit message should copy");
        assert!(
            !copied_msg.is_empty() && "feat: add commit body copy".contains(&copied_msg),
            "expected selected commit subject substring, got `{copied_msg}`"
        );
        assert!(
            cx.debug_bounds("commit-card-body").is_none(),
            "commit card should only render single-line subject without inline body block"
        );

        app.update(cx, |app, cx| app.select_commit(subject_only_oid, cx));
        draw_frames(cx);
        assert!(
            cx.debug_bounds("commit-card-body").is_none(),
            "subject-only commit should not render commit-card-body"
        );
        let copy_btn = cx
            .debug_bounds("commit-card-copy-message")
            .expect("commit-card-copy-message button should be visible");
        cx.simulate_click(copy_btn.center(), gpui_kit::Modifiers::default());
        cx.run_until_parked();
        assert_eq!(
            cx.read_from_clipboard().and_then(|item| item.text()),
            Some(subject_only_expected)
        );
    });
}

#[test]
fn commit_graph_scrolls_while_holding_control_key() {
    with_test_context("commit_graph_scrolls_while_holding_control_key", |cx| {
        let (repo, _older_oid) = paginated_history_repo();
        let (app, cx, _tab) = mount_truncated_repo(cx, &repo, repo.history.commits.len());
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(360.)));
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let scroll_bounds = cx
            .debug_bounds("commit-history-scroll")
            .expect("commit-history-scroll should be visible");
        let before_y = app.read_with(cx, |app, _| app.graph_ui.commit_graph_scroll.offset().y);

        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::ScrollEvent {
                    position: scroll_bounds.center(),
                    delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0.0, -4.0)),
                    modifiers: gpui_kit::Modifiers::control(),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        let after_y = app.read_with(cx, |app, _| app.graph_ui.commit_graph_scroll.offset().y);
        assert!(
            after_y < before_y,
            "expected commit graph to scroll down while holding Ctrl, before={before_y:?}, after={after_y:?}"
        );
    });
}
