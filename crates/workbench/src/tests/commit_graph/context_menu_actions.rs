use super::super::*;
use super::*;

#[test]
fn commit_graph_header_and_rows_are_contiguous() {
    with_test_context(
        "commit_graph_header_and_rows_are_contiguous",
        run_commit_graph_header_and_rows_are_contiguous,
    );
}

#[test]
fn right_click_menu_checks_out_the_bound_commit_without_selecting_it() {
    with_test_context("commit_context_checkout", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo_with_parent();
        let selected_oid = repo.history.head.expect("test repository has HEAD");
        let target_oid = repo.history.commits[1].oid;
        let (app, cx) = mount_repo(cx, &repo);
        click_graph_row(cx, 0, gpui_kit::Modifiers::default());
        right_click_graph_row(cx, 1);

        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert_eq!(tab.selected_commit(), Some(selected_oid));
        });
        let checkout_label = crate::t!("commit_menu.checkout_detached").to_string();
        assert!(cx.update(|window, _| window.try_find_by_label(&checkout_label).is_some()));
        click_checkout_detached(cx);
        cx.run_until_parked();

        let cli = GitCli::default();
        let head = cli
            .output(&repo.path, &["rev-parse", "HEAD"], None)
            .expect("read checked out HEAD");
        assert_eq!(
            String::from_utf8(head.stdout).unwrap().trim(),
            githunk_git_core::oid_hex(&target_oid)
        );
        let snapshot = load_snapshot(&repo.path, &cli).expect("reload detached snapshot");
        assert_eq!(snapshot.branch, "HEAD");
        assert!(
            !cli.output_unchecked(&repo.path, &["symbolic-ref", "HEAD"], None)
                .unwrap()
                .status
                .success()
        );
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert!(tab.busy.is_none());
            assert_eq!(tab.selected_commit(), Some(selected_oid));
            assert_eq!(
                tab.notice.as_deref(),
                Some(crate::t!("commit_menu.checked_out").as_ref())
            );
        });
    });
}

#[test]
fn commit_menu_disables_git_actions_while_the_tab_is_busy() {
    with_test_context("commit_context_disabled", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo_with_parent();
        let (app, cx) = mount_repo(cx, &repo);
        let initial_oid = repo.history.head.expect("test repository has HEAD");
        let target_oid = repo.history.commits[1].oid;
        app.update(cx, |app, cx| {
            app.active_tab().unwrap().update(cx, |tab, cx| {
                tab.busy = Some("Working…".into());
                cx.notify();
            });
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        right_click_graph_row(cx, 1);
        click_checkout_detached(cx);
        cx.run_until_parked();

        let cli = GitCli::default();
        let head = cli
            .output(&repo.path, &["rev-parse", "HEAD"], None)
            .expect("read HEAD after disabled checkout");
        assert_eq!(
            String::from_utf8(head.stdout).unwrap().trim(),
            githunk_git_core::oid_hex(&initial_oid)
        );
        assert_ne!(initial_oid, target_oid);
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert_eq!(tab.busy.as_deref(), Some("Working…"));
            assert!(tab.notice.is_none());
        });
    });
}

#[test]
fn commit_menu_deletes_the_branch_that_points_at_the_commit() {
    with_test_context("commit_menu_delete_branch", |cx| {
        rust_i18n::set_locale("en");
        let mut repo = test_repo_with_parent();
        let cli = GitCli::default();
        let branch = "feature/to-delete".to_string();
        cli.run(&repo.path, &["branch", branch.as_str()])
            .expect("create branch at the head commit");
        repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");

        let (app, cx) = mount_repo_with_root(cx, &repo);
        // The consolidated submenus keep the branch context menu compact enough
        // to fit on a standard 800px window without scrolling.
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(800.)));
        cx.run_until_parked();
        right_click_graph_row(cx, 0);

        hover_label(cx, crate::t!("commit_menu.delete_branch").as_ref());
        let item = crate::t!("commit_menu.delete_branch_named", name = &branch).to_string();
        let checked_out = crate::t!("commit_menu.delete_branch_named", name = "main").to_string();
        assert!(
            cx.update(|window, _| window.try_find_by_label(&item).is_some()),
            "the branch at the commit is offered for deletion"
        );
        assert!(
            cx.update(|window, _| window.try_find_by_label(&checked_out).is_none()),
            "the checked out branch is never offered"
        );

        eprintln!("DEBUG menu bounds {:?}", cx.debug_bounds("popup-menu"));
        let bounds = cx.update(|window, _| window.find_by_label(&item).bounds());
        cx.simulate_mouse_move(bounds.center(), None, gpui_kit::Modifiers::default());
        cx.run_until_parked();
        cx.simulate_click(bounds.center(), gpui_kit::Modifiers::default());
        cx.run_until_parked();
        assert!(
            branch_exists(&repo.path, &branch),
            "the branch survives until the confirmation"
        );

        click_label(cx, crate::t!("commit_menu.delete_branch").as_ref());
        cx.run_until_parked();
        assert!(
            !branch_exists(&repo.path, &branch),
            "confirming deletes the branch"
        );
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert!(tab.busy.is_none());
            assert_eq!(
                tab.notice.as_deref(),
                Some(
                    crate::t!("commit_menu.branch_deleted", name = &branch)
                        .to_string()
                        .as_str()
                )
            );
        });
    });
}

#[test]
fn commit_menu_says_why_delete_branch_is_disabled() {
    with_test_context("commit_menu_delete_branch_reasons", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo_with_parent();
        let (_app, cx) = mount_repo_with_root(cx, &repo);

        // The head commit is only the tip of the checked out branch.
        right_click_graph_row(cx, 0);
        assert!(
            menu_has_label(
                cx,
                crate::t!("commit_menu.delete_branch_is_current").as_ref()
            ),
            "the checked out branch names the reason it cannot be deleted"
        );

        // Dismiss the open menu and its submenu before opening the next one.
        cx.simulate_keystrokes("escape");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        // The parent commit has no local branch pointing at it, so branch deletion is omitted.
        right_click_graph_row(cx, 1);
        assert!(
            !menu_has_label(cx, crate::t!("commit_menu.delete_branch_no_local").as_ref()),
            "a commit no local branch points at omits branch deletion"
        );
    });
}

#[test]
fn commit_menu_renames_the_branch_at_the_commit() {
    with_test_context("commit_menu_rename_branch", |cx| {
        rust_i18n::set_locale("en");
        let mut repo = test_repo_with_parent();
        let cli = GitCli::default();
        cli.run(&repo.path, &["branch", "feature/to-rename"])
            .expect("create branch at the head commit");
        repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");

        let (_app, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
        cx.run_until_parked();
        right_click_graph_row(cx, 0);
        hover_label(cx, crate::t!("commit_menu.rename_branch").as_ref());
        click_label(
            cx,
            crate::t!("commit_menu.rename_named", name = "feature/to-rename").as_ref(),
        );
        cx.run_until_parked();

        cx.simulate_input("feature/renamed");
        cx.run_until_parked();
        click_label(cx, crate::t!("commit_menu.rename_branch").as_ref());
        cx.run_until_parked();

        assert!(
            branch_exists(&repo.path, "feature/renamed"),
            "the dialog renames the branch it was opened on"
        );
        assert!(!branch_exists(&repo.path, "feature/to-rename"));
    });
}

#[test]
fn commit_menu_edits_the_message_of_the_commit() {
    with_test_context("commit_menu_edit_message", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo_with_parent();
        let (_app, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
        cx.run_until_parked();
        right_click_graph_row(cx, 0);
        hover_label(cx, crate::t!("commit_menu.submenu_rewrite").as_ref());
        click_label(cx, crate::t!("commit_menu.edit_message").as_ref());
        cx.run_until_parked();

        cx.simulate_input("rewritten subject");
        cx.run_until_parked();
        click_label(cx, crate::t!("commit_menu.edit_message").as_ref());
        cx.run_until_parked();

        let subject = GitCli::default()
            .output(&repo.path, &["log", "-1", "--format=%s"], None)
            .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
            .expect("read the rewritten subject");
        assert_eq!(subject, "rewritten subject");
    });
}

#[test]
fn commit_menu_drops_a_commit_and_replays_its_descendants() {
    with_test_context("commit_menu_drop", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo_with_three_commits();
        let (_, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
        cx.run_until_parked();

        // Row 1 is the middle commit: dropping it must keep the child.
        right_click_graph_row(cx, 1);
        hover_label(cx, crate::t!("commit_menu.submenu_rewrite").as_ref());
        click_label(cx, crate::t!("commit_menu.drop_commit").as_ref());
        cx.run_until_parked();

        assert_eq!(
            commit_subjects(&repo.path),
            vec!["Third commit".to_owned(), "Initial commit".to_owned()],
            "only the dropped commit disappears"
        );
    });
}

#[test]
fn commit_menu_moves_a_commit_one_step_down() {
    with_test_context("commit_menu_move_down", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo_with_three_commits();
        let (_, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
        cx.run_until_parked();

        right_click_graph_row(cx, 0);
        hover_label(cx, crate::t!("commit_menu.submenu_rewrite").as_ref());
        click_label(cx, crate::t!("commit_menu.move_down").as_ref());
        cx.run_until_parked();

        assert_eq!(
            commit_subjects(&repo.path),
            vec![
                "Second commit".to_owned(),
                "Third commit".to_owned(),
                "Initial commit".to_owned()
            ],
            "the commit trades places with its parent"
        );
    });
}

#[test]
fn commit_menu_moves_a_commit_one_step_up() {
    with_test_context("commit_menu_move_up", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo_with_three_commits();
        let (_, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
        cx.run_until_parked();

        right_click_graph_row(cx, 0);
        hover_label(cx, crate::t!("commit_menu.submenu_rewrite").as_ref());
        assert!(
            !menu_has_label(cx, crate::t!("commit_menu.move_up").as_ref()),
            "the HEAD commit omits Move commit up"
        );
        dismiss_menu(cx);

        right_click_graph_row(cx, 1);
        hover_label(cx, crate::t!("commit_menu.submenu_rewrite").as_ref());
        click_label(cx, crate::t!("commit_menu.move_up").as_ref());
        cx.run_until_parked();

        assert_eq!(
            commit_subjects(&repo.path),
            vec![
                "Second commit".to_owned(),
                "Third commit".to_owned(),
                "Initial commit".to_owned()
            ],
            "the commit trades places with its child"
        );
    });
}

#[test]
fn commit_menu_offers_to_abort_a_rebase_that_stopped_on_a_conflict() {
    with_test_context("commit_menu_conflicting_drop", |cx| {
        rust_i18n::set_locale("en");
        let repo = test_repo_with_conflicting_commits();
        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(800.)));
        cx.run_until_parked();

        right_click_graph_row(cx, 1);
        hover_label(cx, crate::t!("commit_menu.submenu_rewrite").as_ref());
        click_label(cx, crate::t!("commit_menu.drop_commit").as_ref());
        cx.run_until_parked();
        assert!(
            repo.path.join(".git/rebase-merge").exists(),
            "dropping a commit its child depends on stops the rebase"
        );

        // Stopping on a conflict opens the conflicted diff automatically; return
        // to the graph to abort the rebase from the commit menu.
        app.update(cx, |app, cx| app.show_graph(cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        // The graph reloads around the stopped rebase, so the menu has to
        // offer the way out from the snapshot that is now on screen.
        right_click_graph_row(cx, 0);
        let abort_label = crate::t!("commit_menu.abort_rebase").to_string();
        let bounds = cx.update(|window, _| {
            window
                .within("popup-menu")
                .find_by_label(&abort_label)
                .bounds()
        });
        cx.simulate_mouse_move(bounds.center(), None, gpui_kit::Modifiers::default());
        cx.simulate_click(bounds.center(), gpui_kit::Modifiers::default());
        cx.run_until_parked();

        assert!(
            !repo.path.join(".git/rebase-merge").exists(),
            "aborting leaves no rebase behind"
        );
        assert_eq!(
            commit_subjects(&repo.path),
            vec![
                "Third commit".to_owned(),
                "Second commit".to_owned(),
                "Initial commit".to_owned()
            ],
            "aborting restores the branch"
        );
    });
}

#[test]
fn commit_menu_deletes_a_remote_branch() {
    with_test_context("commit_menu_delete_remote", |cx| {
        rust_i18n::set_locale("en");
        let mut repo = test_repo_with_remote();
        let cli = GitCli::default();
        let parent_oid = repo.history.commits[1].oid;
        let parent = githunk_git_core::oid_hex(&parent_oid);
        cli.run(&repo.path, &["branch", "feature/pushed", &parent])
            .expect("create the branch");
        cli.run(&repo.path, &["push", "origin", "feature/pushed"])
            .expect("publish the branch");
        reload_test_repo(&mut repo);

        let (_, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
        cx.run_until_parked();

        right_click_graph_row(cx, 1);
        hover_label(cx, crate::t!("commit_menu.delete_branch").as_ref());
        click_label(
            cx,
            crate::t!(
                "commit_menu.delete_branch_named",
                name = "origin/feature/pushed"
            )
            .as_ref(),
        );
        cx.run_until_parked();
        click_label(cx, crate::t!("commit_menu.delete_branch").as_ref());
        cx.run_until_parked();

        let output = cli
            .output(
                remote_of(&repo),
                &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
                None,
            )
            .expect("list the remote branches");
        let branches = String::from_utf8_lossy(&output.stdout);
        assert!(
            !branches.contains("feature/pushed"),
            "the remote branch is gone: {branches}"
        );
    });
}

#[test]
fn commit_menu_sets_the_tracking_branch() {
    with_test_context("commit_menu_set_upstream", |cx| {
        rust_i18n::set_locale("en");
        let mut repo = test_repo_with_remote();
        let cli = GitCli::default();
        let parent_oid = repo.history.commits[1].oid;
        let parent = githunk_git_core::oid_hex(&parent_oid);
        cli.run(&repo.path, &["branch", "feature/track", &parent])
            .expect("create the branch");
        cli.run(&repo.path, &["push", "origin", "feature/track"])
            .expect("publish the branch");
        cli.run(&repo.path, &["switch", "feature/track"])
            .expect("check the branch out");
        reload_test_repo(&mut repo);
        assert!(
            !upstream_of(&repo.path, "feature/track").contains("origin"),
            "the branch starts without a tracking branch"
        );

        let (_app, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(1400.)));
        cx.run_until_parked();

        // Row 0 is main's tip; the checked out branch is one commit older.
        right_click_graph_row(cx, 1);
        click_label(cx, crate::t!("commit_menu.set_upstream").as_ref());
        cx.run_until_parked();

        assert_eq!(
            upstream_of(&repo.path, "feature/track"),
            "origin/feature/track"
        );
    });
}

#[test]
fn stash_lines_are_painted_with_dashes() {
    with_test_context("graph_stash_dashed", |cx| {
        let mut repo = test_repo_with_parent();
        let cli = GitCli::default();
        fs::write(repo.path.join("notes.txt"), "stashed work\n").expect("write stashed content");
        cli.run(
            &repo.path,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "stash",
                "push",
                "-qm",
                "wip",
            ],
        )
        .expect("stash the work in progress");
        reload_test_repo(&mut repo);

        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(800.)));
        cx.run_until_parked();

        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            let layout = tab.graph_layout().expect("graph is laid out");
            assert!(
                layout.rows.iter().any(|row| !row.dashed_lanes().is_empty()),
                "the stash line is marked as a dashed lane"
            );
        });

        // A dashed vertical line paints one two-pixel wide quad per dash
        // instead of a single tall one, which is what the count looks for.
        let dashes = cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    (quad.bounds.size.width.as_f32() - 2.0 * scale).abs() < 0.75
                        && (quad.bounds.size.height.as_f32() - 4.0 * scale).abs() < 0.75
                })
                .count()
        });
        assert!(
            dashes >= 2,
            "the stash line is drawn as dashes, found {dashes} dash quads"
        );
    });
}

#[test]
fn solo_narrows_the_history_to_one_branch() {
    with_test_context("commit_menu_solo", |cx| {
        rust_i18n::set_locale("en");
        let mut repo = test_repo_with_parent();
        let cli = GitCli::default();
        let parent_oid = repo.history.commits[1].oid;
        cli.run(
            &repo.path,
            &[
                "branch",
                "feature/solo",
                &githunk_git_core::oid_hex(&parent_oid),
            ],
        )
        .expect("create branch at the parent commit");
        repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");

        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(800.)));
        cx.run_until_parked();

        // Solo only lists branches associated with the right-clicked commit,
        // and when only one branch can be soloed it is placed directly at the
        // top level instead of inside a submenu.
        right_click_graph_row(cx, 0);
        let solo_main = crate::t!("commit_menu.solo_named", name = "main").to_string();
        let solo_side = crate::t!("commit_menu.solo_named", name = "feature/solo").to_string();
        assert!(
            cx.update(|window, _| window.try_find_by_label(&solo_main).is_some()),
            "single soloable branch should appear directly at the top level"
        );
        assert!(
            cx.update(|window, _| window.try_find_by_label(&solo_side).is_none()),
            "unrelated feature/solo branch must not clutter main's Solo menu"
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();

        // Simulate being scrolled down before entering Solo, then verify Solo
        // scrolls the commit graph back to the top.
        app.update(cx, |app, cx| {
            app.graph_ui.commit_graph_offset_y = 120.0;
            app.graph_ui
                .commit_graph_scroll
                .set_offset(gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(-120.0)));
            cx.notify();
        });

        right_click_graph_row(cx, 1);
        enter_solo(cx, "feature/solo");

        with_app(cx, |cx| {
            assert_eq!(
                app.read(cx).graph_ui.commit_graph_offset_y,
                0.0,
                "entering solo should scroll the commit graph to the top"
            );
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert_eq!(tab.solo(), Some("feature/solo"));
            let history = tab.history().expect("history loaded");
            assert_eq!(
                history.commits.len(),
                1,
                "solo shows only the commits of that branch"
            );
        });

        // Solo state in the context menu is per-branch: right-clicking the
        // already-soloed branch offers stopping solo for that branch.
        right_click_graph_row(cx, 0);
        let stop_side = crate::t!("commit_menu.solo_stop_named", name = "feature/solo").to_string();
        click_label(cx, &stop_side);
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert_eq!(tab.solo(), None, "clicking active Solo exits Solo directly");
            let history = tab.history().expect("history loaded");
            assert_eq!(history.commits.len(), 2);
        });
    });
}

#[test]
fn solo_menu_scopes_to_associated_branches_and_preserves_graph_colors() {
    with_test_context("commit_menu_solo_scoped_and_colors", |cx| {
        rust_i18n::set_locale("en");
        let mut repo = test_repo();
        let cli = GitCli::default();
        let remote_dir = repo.path.with_extension("remote.git");
        let _ = std::fs::remove_dir_all(&remote_dir);
        cli.run(
            &repo.path,
            &["init", "--bare", remote_dir.to_str().unwrap()],
        )
        .unwrap();
        cli.run(
            &repo.path,
            &["remote", "add", "origin", remote_dir.to_str().unwrap()],
        )
        .unwrap();
        cli.run(&repo.path, &["checkout", "-b", "feature/side"])
            .unwrap();
        std::fs::write(repo.path.join("side.txt"), "side\n").unwrap();
        cli.run(&repo.path, &["add", "side.txt"]).unwrap();
        cli.run(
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
                "Side commit",
            ],
        )
        .unwrap();
        let side_oid = githunk_git_core::head_oid(&repo.snapshot.context, &cli)
            .unwrap()
            .unwrap();
        cli.run(&repo.path, &["push", "-u", "origin", "feature/side"])
            .unwrap();
        cli.run(&repo.path, &["checkout", "-b", "unrelated", "main"])
            .unwrap();
        std::fs::write(repo.path.join("unrelated.txt"), "unrelated\n").unwrap();
        cli.run(&repo.path, &["add", "unrelated.txt"]).unwrap();
        cli.run(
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
                "Unrelated commit",
            ],
        )
        .unwrap();
        cli.run(&repo.path, &["push", "-u", "origin", "unrelated"])
            .unwrap();
        cli.run(&repo.path, &["checkout", "main"]).unwrap();
        std::fs::write(repo.path.join("main.txt"), "main\n").unwrap();
        cli.run(&repo.path, &["add", "main.txt"]).unwrap();
        cli.run(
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
                "Main tip",
            ],
        )
        .unwrap();
        reload_test_repo(&mut repo);

        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(800.)));
        cx.run_until_parked();
        let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());

        let (side_row, expected_color) = with_app(cx, |cx| {
            let tab_ref = tab.read(cx);
            let history = tab_ref.history().unwrap();
            let layout = tab_ref.graph_layout().unwrap();
            let row = history
                .commits
                .iter()
                .position(|commit| commit.oid == side_oid)
                .unwrap();
            (row, layout.rows[row].color)
        });

        right_click_graph_row(cx, side_row);
        hover_label(cx, crate::t!("commit_menu.solo").as_ref());

        let solo_side = crate::t!("commit_menu.solo_named", name = "feature/side").to_string();
        let solo_remote_side =
            crate::t!("commit_menu.solo_named", name = "origin/feature/side").to_string();
        let solo_pair = crate::t!(
            "commit_menu.solo_with_remote",
            branch = "feature/side",
            remote = "origin/feature/side"
        )
        .to_string();
        let solo_main = crate::t!("commit_menu.solo_named", name = "main").to_string();
        let solo_unrelated_remote =
            crate::t!("commit_menu.solo_named", name = "origin/unrelated").to_string();

        cx.update(|window, _| {
            assert!(window.try_find_by_label(&solo_side).is_some());
            assert!(window.try_find_by_label(&solo_remote_side).is_some());
            assert!(window.try_find_by_label(&solo_pair).is_some());
            assert!(
                window.try_find_by_label(&solo_main).is_none(),
                "Solo menu must not list unrelated local branch main"
            );
            assert!(
                window.try_find_by_label(&solo_unrelated_remote).is_none(),
                "Solo menu must not list unrelated remote branch"
            );
        });

        click_label(cx, &solo_side);
        cx.run_until_parked();

        with_app(cx, |cx| {
            let tab_ref = tab.read(cx);
            let history = tab_ref.history().unwrap();
            let layout = tab_ref.graph_layout().unwrap();
            let row = history
                .commits
                .iter()
                .position(|commit| commit.oid == side_oid)
                .unwrap();
            assert_eq!(layout.rows[row].lane, 0);
            assert_eq!(
                layout.rows[row].color, expected_color,
                "entering Solo must keep the commit's baseline graph line color"
            );
        });
        let _ = std::fs::remove_dir_all(&remote_dir);
    });
}

#[test]
fn solo_banner_exits_solo_in_one_click() {
    with_test_context("graph_solo_banner", |cx| {
        rust_i18n::set_locale("en");
        let mut repo = test_repo_with_parent();
        let cli = GitCli::default();
        let parent_oid = repo.history.commits[1].oid;
        cli.run(
            &repo.path,
            &[
                "branch",
                "feature/solo",
                &githunk_git_core::oid_hex(&parent_oid),
            ],
        )
        .expect("create branch at the parent commit");
        repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");

        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1000.), gpui_kit::px(800.)));
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("graph-solo-banner").is_none(),
            "the banner only shows while solo is active"
        );
        let header_before = cx
            .debug_bounds("commit-graph-column-header")
            .expect("graph column header laid out before solo");

        right_click_graph_row(cx, 1);
        enter_solo(cx, "feature/solo");
        let banner_bounds = cx
            .debug_bounds("graph-solo-banner")
            .expect("entering solo shows the floating pill");
        let header_after = cx
            .debug_bounds("commit-graph-column-header")
            .expect("graph column header laid out after solo");
        assert_eq!(
            header_after.top(),
            header_before.top(),
            "floating solo pill must not shift the commit graph header downward"
        );
        assert!(
            banner_bounds.top() > header_after.bottom(),
            "floating solo pill should sit below the graph header near the bottom"
        );

        cx.update(|window, cx| window.click("graph-solo-exit", cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });

        with_app(cx, |cx| {
            let tab = app.read(cx).active_tab().unwrap().read(cx);
            assert_eq!(tab.solo(), None, "the banner exits solo");
            let history = tab.history().expect("history loaded");
            assert_eq!(
                history.commits.len(),
                2,
                "exiting solo restores the whole repository"
            );
        });
        assert!(
            cx.debug_bounds("graph-solo-banner").is_none(),
            "the banner disappears with solo"
        );
    });
}
