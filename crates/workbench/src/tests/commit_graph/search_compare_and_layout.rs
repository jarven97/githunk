use super::super::*;
use super::*;

#[test]
fn hard_reset_requires_danger_confirmation_before_changing_the_repository() {
    with_test_context("commit_context_hard_reset", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo_with_parent();
        let initial_oid = repo.history.head.expect("test repository has HEAD");
        let target_oid = repo.history.commits[1].oid;
        let (app, cx) = mount_repo_with_root(cx, &repo);
        right_click_graph_row(cx, 1);
        hover_label(
            cx,
            crate::t!("commit_menu.reset_named", name = "main").as_ref(),
        );
        click_label(cx, crate::t!("commit_menu.reset_hard").as_ref());

        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert!(tab.busy.is_none());
        });
        let cli = GitCli::default();
        let head = cli
            .output(&repo.path, &["rev-parse", "HEAD"], None)
            .expect("read HEAD before confirmation");
        assert_eq!(
            String::from_utf8(head.stdout).unwrap().trim(),
            githunk_git_core::oid_hex(&initial_oid)
        );
        let confirm_label = crate::t!("commit_menu.hard_reset_confirm").to_string();
        assert!(cx.update(|window, _| window.try_find_by_label(&confirm_label).is_some()));
        click_label(cx, &confirm_label);
        cx.run_until_parked();

        let head = cli
            .output(&repo.path, &["rev-parse", "HEAD"], None)
            .expect("read reset HEAD");
        assert_eq!(
            String::from_utf8(head.stdout).unwrap().trim(),
            githunk_git_core::oid_hex(&target_oid)
        );
        assert_eq!(
            fs::read_to_string(repo.path.join("notes.txt")).unwrap(),
            "one\n"
        );
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert!(tab.busy.is_none());
            assert!(tab.error.is_none());
            assert_eq!(
                tab.notice.as_deref(),
                Some(crate::t!("commit_menu.reset_complete").as_ref())
            );
        });
    });
}

#[test]
fn graph_column_resizes_and_double_click_resets_through_the_ui() {
    with_test_context(
        "graph_column_resizes_and_double_click_resets_through_the_ui",
        run_graph_column_resize_and_reset_through_the_ui,
    );
}

#[test]
fn commit_comparison_selects_swaps_and_clears_through_the_graph() {
    with_test_context(
        "commit_comparison_selects_swaps_and_clears_through_the_graph",
        run_commit_comparison_through_the_ui,
    );
}

#[test]
fn ctrl_click_adds_to_single_selection() {
    with_test_context(
        "ctrl_click_adds_to_single_selection",
        run_ctrl_click_adds_to_single_selection,
    );
}

#[test]
fn commit_search_matches_navigates_reveals_and_restores_per_tab() {
    with_test_context(
        "commit_search_matches_navigates_reveals_and_restores_per_tab",
        run_commit_search_through_the_ui,
    );
}

#[test]
fn commit_search_overlay_opens_and_closes_with_the_keyboard() {
    with_test_context(
        "commit_search_overlay_opens_and_closes_with_the_keyboard",
        run_commit_search_overlay_toggles_with_the_keyboard,
    );
}

#[test]
fn commit_author_filter_multiselects_and_clears_without_changing_graph() {
    with_test_context(
        "commit_author_filter_multiselects_and_clears_without_changing_graph",
        run_commit_author_filter_through_the_ui,
    );
}

#[cfg(unix)]
#[test]
fn first_page_graph_layout_matches_full_history_prefix() {
    let repo = test_repo();
    let cli = GitCli::default();
    let dated_cli = |when: &str| {
        let env = std::collections::HashMap::from([
            ("GIT_AUTHOR_DATE".to_string(), when.to_string()),
            ("GIT_COMMITTER_DATE".to_string(), when.to_string()),
        ]);
        GitCli::with_environment(ShellEnvironment(Arc::new(env)))
    };
    let commit_at = |when: &str, message: &str| {
        dated_cli(when)
            .run(
                &repo.path,
                &[
                    "-c",
                    "user.name=GitHunk Tests",
                    "-c",
                    "user.email=githunk@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "--allow-empty",
                    "-qm",
                    message,
                ],
            )
            .expect("create dated commit");
    };

    cli.run(&repo.path, &["checkout", "-qb", "feature"])
        .expect("create feature branch");
    commit_at("2030-01-01T00:00:01Z", "feature 1");
    commit_at("2030-01-01T00:00:02Z", "feature 2");
    cli.run(&repo.path, &["checkout", "-q", "main"])
        .expect("switch to main");
    commit_at("2030-01-01T00:00:03Z", "main 1");
    dated_cli("2030-01-01T00:00:04Z")
        .run(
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
                "-qm",
                "merge feature",
                "feature",
            ],
        )
        .expect("merge feature branch");
    cli.run(&repo.path, &["checkout", "-qb", "side", "HEAD~2"])
        .expect("create side branch from initial commit");
    commit_at("2030-01-01T00:00:05Z", "side tip");

    let context = repo.snapshot.context.clone();
    let limit = 3;
    let page = load_history_page(&context, &cli, limit).expect("load first page");
    assert_eq!(page.commits.len(), limit);
    let full = load_history(&context, &cli).expect("load full history");
    assert!(full.commits.len() > limit);

    let page_layout = layout_history_graph(&page, page.is_complete(), false);
    let full_layout = layout_history_graph(&full, true, false);

    assert_eq!(page_layout.rows, full_layout.rows[..limit]);
    assert_eq!(
        page_layout.lane_colors,
        full_layout.lane_colors[..page_layout.lane_count]
    );
    for (commit, row) in page.commits.iter().zip(&page_layout.rows) {
        if !commit.parents.is_empty() {
            assert!(
                !row.outgoing_lanes.is_empty(),
                "non-root commit {} must keep outgoing lanes on truncated first page",
                commit.subject
            );
        }
    }
}

#[test]
fn first_page_with_stash_keeps_truncated_flag_and_outgoing_lanes() {
    let mut repo = test_repo();
    let cli = GitCli::default();
    let dated_cli = |when: &str| {
        let env = std::collections::HashMap::from([
            ("GIT_AUTHOR_DATE".to_string(), when.to_string()),
            ("GIT_COMMITTER_DATE".to_string(), when.to_string()),
        ]);
        GitCli::with_environment(ShellEnvironment(Arc::new(env)))
    };
    for index in 0..4 {
        fs::write(repo.path.join("notes.txt"), format!("step {index}\n")).expect("write file");
        cli.run(&repo.path, &["add", "."]).expect("stage file");
        dated_cli(&format!("2030-01-01T00:00:{:02}Z", index + 1))
            .output(
                &repo.path,
                &[
                    "-c",
                    "user.name=GitHunk Tests",
                    "-c",
                    "user.email=githunk@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-qm",
                    &format!("commit {index}"),
                ],
                None,
            )
            .expect("commit step");
    }
    fs::write(repo.path.join("notes.txt"), "dirty tracked\n").expect("dirty tracked");
    fs::write(repo.path.join("untracked.txt"), "untracked\n").expect("untracked");
    dated_cli("2030-01-01T00:00:10Z")
        .run(&repo.path, &["stash", "push", "-u", "-qm", "stash page"])
        .expect("create stash with untracked files");
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");

    let limit = 4;
    let page = load_history_page(&repo.snapshot.context, &cli, limit).expect("load first page");
    assert!(page.commits.len() < limit);
    assert!(!page.is_complete());

    let page_layout = layout_history_graph(&page, page.is_complete(), false);
    for (commit, row) in page.commits.iter().zip(&page_layout.rows) {
        if !commit.parents.is_empty() {
            assert!(
                !row.outgoing_lanes.is_empty(),
                "commit {} must keep its outgoing lane even when stash stripping shrank page below limit",
                commit.subject
            );
        }
    }
}

#[test]
fn commit_menu_solo_branch_with_associated_remote_and_hide() {
    with_test_context("commit_menu_solo_associated_remote", |cx| {
        rust_i18n::set_locale("en");
        let mut repo = test_repo_with_remote();
        let cli = GitCli::default();
        let base_oid = repo.history.commits[1].oid;
        let base_hex = githunk_git_core::oid_hex(&base_oid);

        // Local branch `feature/pair` with a diverged commit.
        cli.run(&repo.path, &["switch", "-c", "feature/pair", &base_hex])
            .unwrap();
        fs::write(repo.path.join("local-pair.txt"), "local\n").unwrap();
        cli.run(&repo.path, &["add", "local-pair.txt"]).unwrap();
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
                "Local feature commit",
            ],
            None,
        )
        .unwrap();
        let local_hex = String::from_utf8_lossy(
            &cli.output(&repo.path, &["rev-parse", "HEAD"], None)
                .unwrap()
                .stdout,
        )
        .trim()
        .to_owned();

        // Diverged remote commit pointed to by `origin/feature/pair`.
        cli.run(&repo.path, &["switch", "--detach", &base_hex])
            .unwrap();
        fs::write(repo.path.join("remote-pair.txt"), "remote\n").unwrap();
        cli.run(&repo.path, &["add", "remote-pair.txt"]).unwrap();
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
                "Remote feature commit",
            ],
            None,
        )
        .unwrap();
        let remote_hex = String::from_utf8_lossy(
            &cli.output(&repo.path, &["rev-parse", "HEAD"], None)
                .unwrap()
                .stdout,
        )
        .trim()
        .to_owned();
        cli.run(
            &repo.path,
            &[
                "update-ref",
                "refs/remotes/origin/feature/pair",
                &remote_hex,
            ],
        )
        .unwrap();
        cli.run(&repo.path, &["switch", "main"]).unwrap();
        fs::write(repo.path.join("main-local.txt"), "unpushed\n").unwrap();
        cli.run(&repo.path, &["add", "main-local.txt"]).unwrap();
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
                "Unpushed main commit",
            ],
            None,
        )
        .unwrap();
        let main_unpushed_oid = githunk_git_core::oid_hex(
            &githunk_git_core::head_oid(&repo.snapshot.context, &cli)
                .unwrap()
                .unwrap(),
        );
        let main_oid = cli
            .output(&repo.path, &["rev-parse", "main"], None)
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
            .unwrap();
        assert_eq!(main_oid, main_unpushed_oid);
        cli.run(
            &repo.path,
            &[
                "branch",
                "--set-upstream-to=origin/feature/pair",
                "feature/pair",
            ],
        )
        .unwrap();
        reload_test_repo(&mut repo);
        let main_head_oid = repo.history.head.unwrap();

        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(800.)));
        cx.run_until_parked();
        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());

        let local_row = with_app(cx, |cx| {
            tab.read(cx)
                .history()
                .unwrap()
                .commits
                .iter()
                .position(|commit| githunk_git_core::oid_hex(&commit.oid) == local_hex)
                .unwrap()
        });
        right_click_graph_row(cx, local_row);
        hover_label(cx, crate::t!("commit_menu.solo").as_ref());
        click_label(
            cx,
            crate::t!(
                "commit_menu.solo_with_remote",
                branch = "feature/pair",
                remote = "origin/feature/pair"
            )
            .as_ref(),
        );
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        with_app(cx, |cx| {
            let history = tab.read(cx).history().unwrap();
            let oids: Vec<String> = history
                .commits
                .iter()
                .map(|commit| githunk_git_core::oid_hex(&commit.oid))
                .collect();
            assert!(oids.contains(&local_hex));
            assert!(oids.contains(&remote_hex));
            assert!(!oids.contains(&main_unpushed_oid));
        });

        cx.update(|window, cx| window.click("graph-solo-exit", cx));
        cx.run_until_parked();

        // Hide `main` via commit menu and verify its unpushed commit disappears.
        let main_row = with_app(cx, |cx| {
            tab.read(cx)
                .history()
                .unwrap()
                .commits
                .iter()
                .position(|commit| commit.oid == main_head_oid)
                .unwrap()
        });
        right_click_graph_row(cx, main_row);
        click_label(
            cx,
            crate::t!("commit_menu.hide_named", name = "main").as_ref(),
        );
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        with_app(cx, |cx| {
            let history = tab.read(cx).history().unwrap();
            assert!(
                history
                    .commits
                    .iter()
                    .all(|commit| commit.oid != main_head_oid)
            );
        });
    });
}

#[test]
fn wip_row_appears_only_with_changes_and_selects_working_tree() {
    with_test_context(
        "wip_row_appears_only_with_changes_and_selects_working_tree",
        run_wip_row_appears_only_with_changes_and_selects_working_tree,
    );
}

#[test]
fn stash_changes_uses_commit_draft_message_and_clears_it() {
    with_test_context(
        "stash_changes_uses_commit_draft_message_and_clears_it",
        run_stash_changes_uses_commit_draft_message_and_clears_it,
    );
}

#[test]
fn stash_apply_pop_and_push_update_graph_and_differentiate_apply_from_pop() {
    with_test_context(
        "stash_apply_pop_and_push_update_graph_and_differentiate_apply_from_pop",
        run_stash_apply_pop_and_push_update_graph_and_differentiate_apply_from_pop,
    );
}

#[test]
fn commit_menu_quick_compares_against_default_branch_and_merge_base() {
    with_test_context("commit_menu_quick_compare", |cx| {
        rust_i18n::set_locale("en");
        let mut repo = test_repo_with_parent();
        let cli = GitCli::default();
        let merge_base_oid = repo.history.commits[1].oid;
        let merge_base_hex = githunk_git_core::oid_hex(&merge_base_oid);
        let main_tip_oid = repo.history.commits[0].oid;

        cli.run(
            &repo.path,
            &["switch", "-c", "feature/quick-compare", &merge_base_hex],
        )
        .expect("create feature branch from parent");
        fs::write(repo.path.join("feature.txt"), "feature change\n").expect("write feature file");
        cli.run(&repo.path, &["add", "feature.txt"])
            .expect("stage feature file");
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
                "Feature commit",
            ],
            None,
        )
        .expect("create feature commit");
        let feature_oid = githunk_git_core::head_oid(&repo.snapshot.context, &cli)
            .expect("read feature HEAD")
            .expect("feature HEAD oid");
        reload_test_repo(&mut repo);

        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(800.)));
        cx.run_until_parked();
        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());

        let feature_row = with_app(cx, |cx| {
            tab.read(cx)
                .history()
                .unwrap()
                .commits
                .iter()
                .position(|commit| commit.oid == feature_oid)
                .unwrap()
        });

        right_click_graph_row(cx, feature_row);
        hover_label(cx, crate::t!("commit_menu.submenu_compare_review").as_ref());
        click_label(
            cx,
            crate::t!("commit_menu.compare_default_branch", branch = "main").as_ref(),
        );
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            let pair = githunk_git_core::CommitPair::new(main_tip_oid, feature_oid);
            assert_eq!(tab.comparison_pair(), Some(pair));
            assert!(
                tab.comparison_files(pair)
                    .is_some_and(|files| files.iter().any(|f| f.path == Path::new("feature.txt")))
            );
        });

        right_click_graph_row(cx, feature_row);
        hover_label(cx, crate::t!("commit_menu.submenu_compare_review").as_ref());
        click_label(
            cx,
            crate::t!("commit_menu.compare_merge_base", branch = "main").as_ref(),
        );
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            let tab = tab.read(cx);
            let pair = githunk_git_core::CommitPair::new(merge_base_oid, feature_oid);
            assert_eq!(tab.comparison_pair(), Some(pair));
            assert!(
                tab.comparison_files(pair)
                    .is_some_and(|files| files.iter().any(|f| f.path == Path::new("feature.txt")))
            );
        });
    });
}

#[test]
fn solo_resets_commit_graph_horizontal_scroll_to_left() {
    with_test_context("solo_resets_commit_graph_horizontal_scroll_to_left", |cx| {
        let mut repo = test_repo_with_parent();
        let cli = GitCli::default();
        let parent_hex = githunk_git_core::oid_hex(&repo.history.commits[1].oid);
        cli.run(&repo.path, &["branch", "feature/solo-scroll", &parent_hex])
            .expect("create feature branch");
        reload_test_repo(&mut repo);

        let (app, cx) = mount_repo(cx, &repo);
        let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));

        app.update(cx, |app, cx| {
            app.graph_ui
                .commit_graph_scroll
                .set_offset(gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(-120.0)));
            app.graph_ui
                .commit_graph_horizontal_scroll
                .set_offset(gpui_kit::point(gpui_kit::px(-96.0), gpui_kit::px(0.0)));
            app.graph_ui.commit_graph_offset_y = 120.0;
            app.toggle_solo(
                &tab,
                githunk_git_core::VisibilityTarget::LocalBranch("feature/solo-scroll".into()),
                cx,
            );
        });

        with_app(cx, |cx| {
            let app_ref = app.read(cx);
            assert_eq!(
                app_ref.graph_ui.commit_graph_scroll.offset().y,
                gpui_kit::px(0.0)
            );
            assert_eq!(
                app_ref.graph_ui.commit_graph_horizontal_scroll.offset().x,
                gpui_kit::px(0.0)
            );
            assert_eq!(app_ref.graph_ui.commit_graph_offset_y, 0.0);
        });

        app.update(cx, |app, cx| {
            app.graph_ui
                .commit_graph_horizontal_scroll
                .set_offset(gpui_kit::point(gpui_kit::px(-84.0), gpui_kit::px(0.0)));
            app.add_solo_targets(
                &tab,
                vec![githunk_git_core::VisibilityTarget::LocalBranch(
                    "main".into(),
                )],
                cx,
            );
        });

        with_app(cx, |cx| {
            let app_ref = app.read(cx);
            assert_eq!(
                app_ref.graph_ui.commit_graph_horizontal_scroll.offset().x,
                gpui_kit::px(0.0)
            );
        });
    });
}

#[test]
fn sidebar_branch_search_select_auto_exits_solo_and_reveals_target() {
    with_test_context(
        "sidebar_branch_search_select_auto_exits_solo_and_reveals_target",
        |cx| {
            rust_i18n::set_locale("en");
            let mut repo = test_repo_with_parent();
            let cli = GitCli::default();
            let main_oid = repo.history.commits[0].oid;
            let parent_oid = repo.history.commits[1].oid;
            cli.run(
                &repo.path,
                &[
                    "branch",
                    "feature/solo-target",
                    &githunk_git_core::oid_hex(&parent_oid),
                ],
            )
            .expect("create feature/solo-target branch");
            cli.run(
                &repo.path,
                &[
                    "branch",
                    "feature/hidden-branch",
                    &githunk_git_core::oid_hex(&parent_oid),
                ],
            )
            .expect("create feature/hidden-branch");
            reload_test_repo(&mut repo);

            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(800.)));
            cx.run_until_parked();
            let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));
            let tab_id = with_app(cx, |cx| tab.read(cx).id);

            // Enter Solo on `feature/solo-target` and also hide `feature/hidden-branch`
            // so we verify only Solo is cleared while hidden filters remain intact.
            app.update(cx, |app, cx| {
                app.toggle_solo(
                    &tab,
                    githunk_git_core::VisibilityTarget::LocalBranch("feature/solo-target".into()),
                    cx,
                );
                app.toggle_hide(
                    &tab,
                    githunk_git_core::VisibilityTarget::LocalBranch("feature/hidden-branch".into()),
                    cx,
                );
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            with_app(cx, |cx| {
                let tab_ref = tab.read(cx);
                assert_eq!(tab_ref.history_visibility().solo.len(), 1);
                assert_eq!(tab_ref.history_visibility().hidden.len(), 1);
                assert!(
                    tab_ref
                        .history()
                        .unwrap()
                        .commits
                        .iter()
                        .all(|c| c.oid != main_oid),
                    "main tip commit is filtered out while soloing feature/solo-target"
                );
            });

            // Search for `main` in the left sidebar and click the matched `main` branch entry.
            app.update(cx, |app, cx| {
                app.set_sidebar_search_query("main".to_owned(), cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });
            cx.update(|window, cx| {
                window.click(sidebar_entry(tab_id, "Local", "main"), cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            with_app(cx, |cx| {
                let tab_ref = tab.read(cx);
                assert!(
                    tab_ref.history_visibility().solo.is_empty(),
                    "selecting a searched branch must exit Solo mode"
                );
                assert_eq!(
                    tab_ref.history_visibility().hidden,
                    vec![githunk_git_core::VisibilityTarget::LocalBranch(
                        "feature/hidden-branch".into()
                    )],
                    "auto-exiting Solo must preserve existing hidden branch filters"
                );
                assert_eq!(
                    tab_ref.notice.as_deref(),
                    Some(
                        crate::t!("graph.solo_auto_exited", branch = "main")
                            .to_string()
                            .as_str()
                    )
                );
                assert!(
                    tab_ref
                        .history()
                        .unwrap()
                        .commits
                        .iter()
                        .any(|c| c.oid == main_oid),
                    "full history including main tip must be restored"
                );
                assert_eq!(
                    tab_ref.selected_commit(),
                    Some(main_oid),
                    "target branch tip commit must be selected"
                );
            });

            // Parking and unparking preserves the cleared Solo state.
            tab.update(cx, |tab, _| tab.park());
            with_app(cx, |cx| {
                assert!(tab.read(cx).history_visibility().solo.is_empty());
            });
        },
    );
}

#[test]
fn ctrl_click_commit_expands_collapsed_inspector() {
    with_test_context("ctrl_click_commit_expands_collapsed_inspector", |cx| {
        let repo = author_filter_repo();
        let (app, cx) = mount_repo(cx, &repo);
        cx.run_until_parked();
        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.set_inspector_collapsed(true, window, cx));
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| assert!(app.read(cx).inspector_collapsed));
        assert!(cx.debug_bounds("workspace-inspector").is_none());

        click_graph_row(cx, 1, gpui_kit::Modifiers::control());
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        with_app(cx, |cx| {
            assert!(!app.read(cx).inspector_collapsed);
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert_eq!(tab.selected_commits(), &[repo.history.commits[1].oid]);
        });
        assert!(cx.debug_bounds("workspace-inspector").is_some());
    });
}

#[test]
fn paginated_history_caps_initial_window_and_expands_on_scroll_near_bottom() {
    with_test_context(
        "paginated_history_caps_initial_window_and_expands_on_scroll_near_bottom",
        |cx| {
            let (repo, _older_oid) = paginated_history_repo();
            let total_commits = repo.history.commits.len();
            assert!(total_commits >= 15);
            let (app, cx, tab) = mount_truncated_repo(cx, &repo, 5);

            app.update(cx, |app, cx| {
                let row_height = app.graph_ui.commit_graph_row_height.max(1.0);
                app.on_commit_graph_scrolled(5.0 * row_height, cx);
            });
            cx.run_until_parked();

            with_app(cx, |cx| {
                let history = tab.read(cx).history().expect("expanded history loaded");
                assert_eq!(history.commits.len(), total_commits);
                assert!(history.is_complete());
            });
        },
    );
}

#[test]
fn commit_search_escalates_truncated_history_to_full_and_finds_older_commit() {
    with_test_context(
        "commit_search_escalates_truncated_history_to_full_and_finds_older_commit",
        |cx| {
            let (repo, older_oid) = paginated_history_repo();
            let total_commits = repo.history.commits.len();
            let (app, cx, tab) = mount_truncated_repo(cx, &repo, 5);

            app.update(cx, |app, cx| {
                app.set_commit_search_query("older-target-commit".to_owned(), cx);
            });
            cx.run_until_parked();

            with_app(cx, |cx| {
                let tab_ref = tab.read(cx);
                let history = tab_ref.history().expect("full history loaded");
                assert_eq!(history.commits.len(), total_commits);
                assert!(history.is_complete());
                assert_eq!(tab_ref.commit_search_match_oid(), Some(older_oid));
                assert_eq!(tab_ref.selected_commit(), Some(older_oid));
            });
        },
    );
}

#[test]
fn sidebar_reveal_escalates_truncated_history_to_full_for_older_tag() {
    with_test_context(
        "sidebar_reveal_escalates_truncated_history_to_full_for_older_tag",
        |cx| {
            let (repo, older_oid) = paginated_history_repo();
            let total_commits = repo.history.commits.len();
            let (app, cx, tab) = mount_truncated_repo(cx, &repo, 5);
            let tab_id = with_app(cx, |cx| tab.read(cx).id);
            assert!(with_app(cx, |cx| tab.read(cx).commit_index_by_oid(older_oid)).is_none());

            app.update(cx, |app, cx| {
                app.reveal_sidebar_commit(tab_id, older_oid, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));

            with_app(cx, |cx| {
                let app_ref = app.read(cx);
                let tab_ref = tab.read(cx);
                let history = tab_ref.history().expect("full history loaded");
                assert_eq!(history.commits.len(), total_commits);
                assert!(history.is_complete());
                assert!(tab_ref.commit_index_by_oid(older_oid).is_some());
                assert_eq!(tab_ref.selected_commit(), Some(older_oid));
                assert!(app_ref.graph_ui.pending_reveal.is_none());
            });
        },
    );
}

#[test]
fn switching_branch_auto_exits_solo_and_clears_child_submodule_solo() {
    with_test_context(
        "switching_branch_auto_exits_solo_and_clears_child_submodule_solo",
        |cx| {
            let mut repo = test_repo_with_parent();
            let cli = GitCli::default();
            let parent_hex = githunk_git_core::oid_hex(&repo.history.commits[1].oid);
            cli.run(&repo.path, &["branch", "feature/other", &parent_hex])
                .expect("create feature/other branch");
            cli.run(&repo.path, &["branch", "feature/hidden", &parent_hex])
                .expect("create feature/hidden branch");
            reload_test_repo(&mut repo);

            let (app, cx) = mount_repo(cx, &repo);
            let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));
            let parent_worktree = repo.path.clone();
            let submodule_worktree = repo.path.join("vendor/sub");

            // Enter submodule and enable Solo there.
            assert!(tab.update(cx, |tab, _| {
                tab.begin_context_switch(submodule_worktree.clone(), vec![parent_worktree.clone()])
            }));
            let mut sub_snapshot = repo.snapshot.clone();
            sub_snapshot.context.work_dir = submodule_worktree.clone();
            sub_snapshot.context.git_dir = submodule_worktree.join(".git");
            sub_snapshot.context.parent_stack = vec![parent_worktree.clone()];
            tab.update(cx, |tab, _| tab.apply_snapshot(sub_snapshot));
            app.update(cx, |app, cx| {
                app.toggle_solo(
                    &tab,
                    githunk_git_core::VisibilityTarget::LocalBranch("main".into()),
                    cx,
                );
            });
            with_app(cx, |cx| {
                assert_eq!(tab.read(cx).history_visibility().solo.len(), 1);
            });

            // Return to parent repo, enable Solo + Hide, then switch branch to `feature/other`.
            assert!(tab.update(cx, |tab, _| {
                tab.begin_context_switch(parent_worktree.clone(), Vec::new())
            }));
            tab.update(cx, |tab, _| tab.apply_snapshot(repo.snapshot.clone()));
            app.update(cx, |app, cx| {
                app.toggle_solo(
                    &tab,
                    githunk_git_core::VisibilityTarget::LocalBranch("main".into()),
                    cx,
                );
                app.toggle_hide(
                    &tab,
                    githunk_git_core::VisibilityTarget::LocalBranch("feature/hidden".into()),
                    cx,
                );
            });
            cx.run_until_parked();
            with_app(cx, |cx| {
                let vis = tab.read(cx).history_visibility();
                assert_eq!(vis.solo.len(), 1);
                assert_eq!(vis.hidden.len(), 1);
            });

            app.update(cx, |app, cx| {
                app.switch_branch("feature/other".to_owned(), cx);
            });
            cx.run_until_parked();

            with_app(cx, |cx| {
                let tab_ref = tab.read(cx);
                assert_eq!(
                    tab_ref.snapshot.as_ref().map(|s| s.branch.as_str()),
                    Some("feature/other")
                );
                assert!(
                    tab_ref.history_visibility().solo.is_empty(),
                    "switching branch must auto-exit Solo on parent repo"
                );
                assert_eq!(
                    tab_ref.history_visibility().hidden,
                    vec![githunk_git_core::VisibilityTarget::LocalBranch(
                        "feature/hidden".into()
                    )],
                    "hidden branches should stay preserved when Solo auto-exits"
                );
            });

            // Re-enter the submodule and verify its cached Solo was also cleared.
            assert!(tab.update(cx, |tab, _| {
                tab.begin_context_switch(submodule_worktree, vec![parent_worktree])
            }));
            with_app(cx, |cx| {
                assert!(
                    tab.read(cx).history_visibility().solo.is_empty(),
                    "parent branch switch must clear child submodule Solo state"
                );
            });
        },
    );
}
