use super::*;

fn run_commit_graph_header_and_rows_are_contiguous(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (_, cx) = mount_repo(cx, &repo);
    let header = cx
        .debug_bounds("commit-graph-column-header")
        .expect("graph header is laid out");
    let body = cx
        .debug_bounds("commit-graph-body")
        .expect("graph body is laid out");
    let viewport = cx
        .debug_bounds("commit-history-scroll")
        .expect("graph viewport is laid out");
    let indicator = cx
        .debug_bounds("commit-graph-horizontal-scroll")
        .expect("horizontal scroll indicator is laid out");

    assert_eq!(body.top(), header.bottom());
    assert_eq!(viewport.top(), body.top());
    assert_eq!(indicator.bottom(), body.bottom());
}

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

fn run_graph_column_resize_and_reset_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let viewport = cx
        .debug_bounds("commit-history-scroll")
        .expect("graph viewport is laid out");
    let handle = gpui_kit::point(
        viewport.origin.x + gpui_kit::px(160.0),
        viewport.origin.y + gpui_kit::px(18.0),
    );

    drag(cx, handle, gpui_kit::px(40.0));
    with_app(cx, |cx| {
        let widths = app.read(cx).graph_ui.commit_graph_column_widths;
        assert_eq!(widths[0], 200.0);
        assert_eq!(widths[1], 200.0);
        assert_eq!(widths[2], 0.0);
        assert_eq!(widths[3], 164.0);
        assert_eq!(widths[4], 120.0);
        assert_eq!(widths[5], 76.0);
    });

    cx.update(|window, cx| window.double_click("commit-ref-resize-body", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let widths = app.read(cx).graph_ui.commit_graph_column_widths;
        assert_eq!(widths[0], 160.0);
        assert_eq!(widths[2], 0.0);
    });
}

#[test]
fn graph_column_resizes_and_double_click_resets_through_the_ui() {
    with_test_context(
        "graph_column_resizes_and_double_click_resets_through_the_ui",
        run_graph_column_resize_and_reset_through_the_ui,
    );
}

fn run_commit_comparison_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
    let repo = author_filter_repo();
    let (app, cx) = mount_repo(cx, &repo);
    #[cfg(target_os = "macos")]
    let modifiers = gpui_kit::Modifiers::command();
    #[cfg(not(target_os = "macos"))]
    let modifiers = gpui_kit::Modifiers::control();
    let commits = repo.history.commits.clone();
    let newer = commits[0].oid;
    let older = commits[1].oid;
    let rem = f32::from(cx.update(|window, _| window.rem_size()));

    click_graph_row(cx, 0, gpui_kit::Modifiers::default());
    cx.update(|window, cx| window.render_frame(cx));
    let single_card = cx
        .debug_bounds("commit-card")
        .expect("single commit renders the shared card");
    assert!(f32::from(single_card.size.height) <= 10.5 * rem);
    assert!(cx.debug_bounds("commit-card-a").is_none());
    assert!(cx.debug_bounds("commit-card-b").is_none());

    click_graph_row(cx, 0, modifiers);
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(tab.comparison_pair(), None);
        assert_eq!(tab.selected_commits(), &[newer]);
    });
    assert!(cx.debug_bounds("commit-detail-title").is_some());
    assert!(cx.debug_bounds("comparison-diff").is_none());

    click_graph_row(cx, 1, modifiers);
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(
            tab.comparison_pair(),
            Some(githunk_git_core::CommitPair::new(older, newer))
        );
        assert!(
            !tab.comparison_files(tab.comparison_pair().unwrap())
                .unwrap()
                .is_empty()
        );
        assert!(
            tab.comparison_diff()
                .is_some_and(|diff| !diff.patch.is_empty())
        );
        assert_eq!(tab.center_view(), CenterView::Graph);
    });
    assert!(cx.debug_bounds("commit-history-view").is_some());
    assert!(cx.debug_bounds("comparison-diff").is_none());
    assert!(cx.debug_bounds("diff-view").is_none());
    cx.update(|window, cx| window.render_frame(cx));
    for selector in ["commit-card-a", "commit-card-b"] {
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is laid out"));
        assert!(f32::from(bounds.size.height) <= 10.5 * rem);
    }

    fn settle(cx: &mut gpui_kit::VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    }

    settle(cx);
    assert!(
        cx.update(|window, _| window.try_find("file:src/lib.rs").is_none()),
        "nested files stay hidden while their directory is collapsed"
    );

    cx.update(|window, cx| window.click("dir:src", cx));
    settle(cx);
    assert!(cx.update(|window, _| window.try_find("file:src/lib.rs").is_some()));
    cx.update(|window, cx| window.click("dir:src", cx));
    settle(cx);
    assert!(cx.update(|window, _| window.try_find("file:src/lib.rs").is_none()));

    cx.update(|window, cx| window.click("toggle-all-commit-file-items", cx));
    settle(cx);
    assert!(cx.update(|window, _| window.try_find("file:src/lib.rs").is_some()));
    with_app(cx, |cx| {
        assert!(
            app.read(cx)
                .file_tree_diff
                .expanded_tree_items
                .contains(&gpui_kit::SharedString::from("dir:src"))
        );
    });
    cx.update(|window, cx| window.click("toggle-all-commit-file-items", cx));
    settle(cx);
    assert!(cx.update(|window, _| window.try_find("file:src/lib.rs").is_none()));

    cx.update(|window, cx| window.click("toggle-commit-files-view", cx));
    settle(cx);
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx).file_tree_diff.commit_file_tree_view,
            crate::ui::FileTreeView::List
        );
    });
    assert!(cx.update(|window, _| window.try_find("file:src/lib.rs").is_some()));
    assert!(cx.update(|window, _| window.try_find("dir:src").is_none()));
    cx.update(|window, cx| window.click("toggle-commit-files-view", cx));
    settle(cx);
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx).file_tree_diff.commit_file_tree_view,
            crate::ui::FileTreeView::Tree
        );
    });
    assert!(cx.update(|window, _| window.try_find("file:src/lib.rs").is_none()));

    cx.update(|window, cx| window.click("file:notes.txt", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(
            tab.comparison_pair(),
            Some(githunk_git_core::CommitPair::new(older, newer))
        );
        assert_eq!(tab.center_view(), CenterView::Diff);
    });
    assert!(cx.debug_bounds("comparison-diff").is_none());
    assert!(cx.debug_bounds("diff-view").is_some());

    let original_patch = with_app(cx, |cx| {
        app.read(cx)
            .active_tab()
            .unwrap()
            .read(cx)
            .comparison_diff()
            .unwrap()
            .patch
            .clone()
    });
    cx.update(|window, cx| window.click("swap-comparison", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(
            tab.comparison_pair(),
            Some(githunk_git_core::CommitPair::new(newer, older))
        );
        assert!(
            tab.comparison_diff()
                .is_some_and(|diff| diff.patch.contains("-Bob review"))
        );
        assert_eq!(tab.center_view(), CenterView::Graph);
    });
    assert!(cx.debug_bounds("comparison-diff").is_none());
    assert!(cx.debug_bounds("diff-view").is_none());

    cx.update(|window, cx| window.click("swap-comparison", cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(
            tab.comparison_pair(),
            Some(githunk_git_core::CommitPair::new(older, newer))
        );
        assert_eq!(tab.comparison_diff().unwrap().patch, original_patch);
    });
    assert!(cx.debug_bounds("comparison-diff").is_none());

    click_graph_row(cx, 2, gpui_kit::Modifiers::default());
    click_graph_row(cx, 1, modifiers);
    click_graph_row(cx, 0, modifiers);
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(
            tab.comparison_pair(),
            Some(githunk_git_core::CommitPair::new(older, newer))
        );
        assert_eq!(tab.comparison_diff().unwrap().patch, original_patch);
        assert_eq!(tab.center_view(), CenterView::Graph);
    });
    assert!(cx.debug_bounds("comparison-diff").is_none());

    click_graph_row(cx, 2, gpui_kit::Modifiers::default());
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(tab.comparison_pair(), None);
        assert!(tab.selected_commits().is_empty());
        assert_eq!(tab.selected_commit(), Some(commits[2].oid));
    });
    assert!(cx.debug_bounds("comparison-diff").is_none());
    assert!(cx.debug_bounds("commit-history-view").is_some());
}

#[test]
fn commit_comparison_selects_swaps_and_clears_through_the_graph() {
    with_test_context(
        "commit_comparison_selects_swaps_and_clears_through_the_graph",
        run_commit_comparison_through_the_ui,
    );
}

fn run_ctrl_click_adds_to_single_selection(cx: &mut gpui_kit::TestAppContext) {
    let repo = author_filter_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let commits = repo.history.commits.clone();
    let first = commits[0].oid;
    let second = commits[1].oid;

    click_graph_row(cx, 0, gpui_kit::Modifiers::default());
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(tab.selected_commit(), Some(first));
        assert!(tab.selected_commits().is_empty());
    });

    click_graph_row(cx, 1, gpui_kit::Modifiers::control());
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(tab.selected_commits(), &[first, second]);
        assert_eq!(
            tab.comparison_pair(),
            Some(githunk_git_core::CommitPair::new(second, first))
        );
        assert_eq!(tab.selected_commit(), Some(second));
    });
}

#[test]
fn ctrl_click_adds_to_single_selection() {
    with_test_context(
        "ctrl_click_adds_to_single_selection",
        run_ctrl_click_adds_to_single_selection,
    );
}

fn run_commit_search_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
    let repo = search_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("commit-search-overlay").is_none());

    focus_commit_search_shortcut(cx);
    assert!(cx.debug_bounds("commit-search-overlay").is_some());
    assert!(cx.debug_bounds("commit-search-control").is_some());
    assert!(cx.debug_bounds("commit-search-previous").is_some());
    assert!(cx.debug_bounds("commit-search-next").is_some());
    cx.update(|window, cx| {
        assert!(
            app.read(cx)
                .search_inputs
                .commit_search_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        );
        window.draw(cx).clear(cx);
    });
    cx.simulate_input("graph");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    let layout = with_app(cx, |cx| tab.read(cx).graph_layout().unwrap().clone());
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(tab.commit_search_query(), "graph");
        assert_eq!(tab.commit_search_match_count(), 3);
        assert_eq!(tab.commit_search_match_position(), Some(1));
        let first_match_oid = tab.commit_search_match_oid().unwrap();
        assert_eq!(tab.selected_commit(), Some(first_match_oid));
    });

    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let matching_oid = with_app(cx, |cx| {
        let tab = tab.read(cx);
        let history = tab.history().unwrap();
        let graph_rows = githunk_git_core::matching_commit_indexes(history, "graph");
        let expected_oid = history.commits[graph_rows[1]].oid;
        assert_eq!(tab.commit_search_match_position(), Some(2));
        assert_eq!(tab.selected_commit(), Some(expected_oid));
        expected_oid
    });
    cx.simulate_keystrokes("shift-enter");
    cx.run_until_parked();
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(tab.commit_search_match_position(), Some(1));
        assert_eq!(tab.selected_commit(), tab.commit_search_match_oid());
    });
    cx.update(|window, cx| window.click("commit-search-next", cx));
    cx.run_until_parked();
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(tab.commit_search_match_position(), Some(2));
        assert_eq!(tab.selected_commit(), Some(matching_oid));
    });

    let short_oid = githunk_git_core::oid_hex(&matching_oid)[..7].to_owned();
    replace_search_input(cx, &short_oid);
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(tab.commit_search_match_count(), 1);
        assert_eq!(tab.commit_search_match_oid(), Some(matching_oid));
        assert_eq!(tab.selected_commit(), Some(matching_oid));
        assert!(std::sync::Arc::ptr_eq(tab.graph_layout().unwrap(), &layout));
        assert_eq!(tab.history().unwrap().commits.len(), 16);
    });

    replace_search_input(cx, "commit");
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(tab.commit_search_match_count(), 13);
        assert_eq!(tab.commit_search_match_position(), Some(1));
    });
    for _ in 0..10 {
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
    }
    cx.update(|window, cx| window.draw(cx).clear(cx));
    with_app(cx, |cx| {
        let app = app.read(cx);
        let tab = tab.read(cx);
        assert_eq!(tab.commit_search_match_position(), Some(11));
        assert!(app.graph_ui.commit_graph_offset_y > 0.0);
    });

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    with_app(cx, |cx| {
        assert_eq!(tab.read(cx).commit_search_query(), "");
        assert_eq!(tab.read(cx).commit_search_match_count(), 0);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("commit-search-overlay").is_none());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(
            !app.read(cx)
                .search_inputs
                .commit_search_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        );
    });

    focus_commit_search_shortcut(cx);
    cx.simulate_input("graph");
    cx.run_until_parked();
    let second = cx.new(|_| RepoTab::new(2, repo.path.clone()));
    second.update(cx, |tab, cx| {
        tab.apply_snapshot(repo.snapshot.clone());
        tab.apply_history(repo.history.clone(), repo.graph.clone());
        cx.notify();
    });
    app.update(cx, |app, cx| {
        app.tab_state
            .tabs
            .push(AppTab::repository(2, second.clone()));
        app.tab_state.active_tab = Some(1);
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    with_app(cx, |cx| {
        let active = app.read(cx).active_tab().unwrap();
        assert_eq!(active.read(cx).commit_search_query(), "");
        assert_eq!(
            app.read(cx)
                .search_inputs
                .commit_search_input
                .read(cx)
                .value()
                .as_ref(),
            ""
        );
    });
    cx.update(|window, cx| window.click(("repo-tab", 1_u64), cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    with_app(cx, |cx| {
        let active = app.read(cx).active_tab().unwrap();
        assert_eq!(active.read(cx).commit_search_query(), "graph");
        assert_eq!(
            app.read(cx)
                .search_inputs
                .commit_search_input
                .read(cx)
                .value()
                .as_ref(),
            "graph"
        );
    });
}

#[test]
fn commit_search_matches_navigates_reveals_and_restores_per_tab() {
    with_test_context(
        "commit_search_matches_navigates_reveals_and_restores_per_tab",
        run_commit_search_through_the_ui,
    );
}

fn run_commit_search_overlay_toggles_with_the_keyboard(cx: &mut gpui_kit::TestAppContext) {
    let repo = search_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(960.), gpui_kit::px(640.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("commit-search-overlay").is_none());

    focus_commit_search_shortcut(cx);
    assert!(cx.debug_bounds("commit-search-overlay").is_some());
    cx.update(|window, cx| {
        assert!(app.read(cx).search_inputs.commit_search_open);
        assert!(
            app.read(cx)
                .search_inputs
                .commit_search_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        );
    });

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("commit-search-overlay").is_none());
    let root_focus = with_app(cx, |cx| app.read(cx).focus_handle.clone());
    with_app(cx, |cx| {
        assert!(!app.read(cx).search_inputs.commit_search_open);
        assert_eq!(
            app.read(cx)
                .active_tab()
                .unwrap()
                .read(cx)
                .commit_search_query(),
            ""
        );
    });
    cx.update(|window, cx| {
        assert!(
            !app.read(cx)
                .search_inputs
                .commit_search_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        );
        assert!(root_focus.is_focused(window));
    });
}

#[test]
fn commit_search_overlay_opens_and_closes_with_the_keyboard() {
    with_test_context(
        "commit_search_overlay_opens_and_closes_with_the_keyboard",
        run_commit_search_overlay_toggles_with_the_keyboard,
    );
}

fn run_commit_author_filter_through_the_ui(cx: &mut gpui_kit::TestAppContext) {
    let repo = author_filter_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
    tab.update(cx, |tab, cx| {
        tab.show_graph();
        cx.notify();
    });
    app.update(cx, |_, cx| cx.notify());
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1600.), gpui_kit::px(900.)));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    with_app(cx, |cx| {
        assert_eq!(tab.read(cx).center_view(), CenterView::Graph)
    });
    assert!(cx.debug_bounds("commit-history-view").is_some());

    let layout = with_app(cx, |cx| tab.read(cx).graph_layout().unwrap().clone());
    let selected = with_app(cx, |cx| tab.read(cx).selected_commit());
    let commit_count = with_app(cx, |cx| tab.read(cx).history().unwrap().commits.len());
    let combo_state = with_app(cx, |cx| {
        app.read(cx)
            .search_inputs
            .commit_author_filter_comboboxes
            .values()
            .next()
            .expect("author combobox created")
            .clone()
    });
    cx.focus(&combo_state);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|window, cx| {
        for _ in 0..6 {
            window.draw(cx).clear(cx);
        }
        assert!(window.try_find_by_label("Clear author filter").is_some());
    });
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert!(tab.commit_author_filter_active());
        assert_eq!(tab.commit_author_match_oids().len(), 1);
    });

    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    cx.simulate_keystrokes("down enter");
    cx.run_until_parked();
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert_eq!(tab.commit_author_match_oids().len(), 2);
    });

    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        let clear = window
            .find_by_label("Clear author filter")
            .bounds()
            .center();
        window.pointer_down(clear, gpui_kit::MouseButton::Left, cx);
        window.pointer_up(clear, gpui_kit::MouseButton::Left, cx);
    });
    cx.run_until_parked();
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert!(!tab.commit_author_filter_active());
        assert!(tab.commit_author_match_oids().is_empty());
        assert_eq!(tab.selected_commit(), selected);
        assert_eq!(tab.history().unwrap().commits.len(), commit_count);
        assert!(std::sync::Arc::ptr_eq(tab.graph_layout().unwrap(), &layout));
    });
}

#[test]
fn commit_author_filter_multiselects_and_clears_without_changing_graph() {
    with_test_context(
        "commit_author_filter_multiselects_and_clears_without_changing_graph",
        run_commit_author_filter_through_the_ui,
    );
}

#[test]
fn custom_command_results_are_rejected_after_tab_or_generation_changes() {
    with_test_context(
        "custom_command_results_are_rejected_after_tab_or_generation_changes",
        |cx| {
            let repo = test_repo();
            let (app, cx) = mount_repo(cx, &repo);
            let tab = with_app(cx, |cx| app.read(cx).active_tab().unwrap());
            let worktree = with_app(cx, |cx| tab.read(cx).active_worktree.clone());
            let generation = with_app(cx, |cx| tab.read(cx).generation);
            let operation = tab.update(cx, |tab, _| tab.begin_operation());

            with_app(cx, |cx| {
                assert!(!custom_command_result_is_stale(
                    tab.read(cx),
                    &worktree,
                    generation,
                    operation
                ));
            });
            tab.update(cx, |tab, _| tab.active_worktree = repo.path.join("other"));
            with_app(cx, |cx| {
                assert!(custom_command_result_is_stale(
                    tab.read(cx),
                    &worktree,
                    generation,
                    operation
                ));
            });
            tab.update(cx, |tab, _| tab.active_worktree = worktree.clone());
            tab.update(cx, |tab, _| tab.generation += 1);
            with_app(cx, |cx| {
                assert!(custom_command_result_is_stale(
                    tab.read(cx),
                    &worktree,
                    generation,
                    operation
                ));
            });
            tab.update(cx, |tab, _| tab.generation -= 1);
            tab.update(cx, |tab, _| {
                tab.begin_operation();
            });
            with_app(cx, |cx| {
                assert!(custom_command_result_is_stale(
                    tab.read(cx),
                    &worktree,
                    generation,
                    operation
                ));
            });
        },
    );
}

#[test]
fn commit_menu_lists_only_configured_custom_commands() {
    with_test_context("commit_menu_lists_only_configured_custom_commands", |cx| {
        let repo = test_repo();
        let (app, cx) = mount_repo(cx, &repo);
        assert!(with_app(cx, |cx| app
            .read(cx)
            .custom_menu_commands()
            .is_empty()));

        let commands = vec![
            CustomCommand {
                id: "first".into(),
                name: "Open file".into(),
                program: "/usr/bin/true".into(),
                args: "\"{file}\"".into(),
                confirm_before_run: false,
            },
            CustomCommand {
                id: "second".into(),
                name: "Log commit".into(),
                program: "/usr/bin/echo".into(),
                args: "{short_commit}".into(),
                confirm_before_run: true,
            },
            CustomCommand::empty(),
        ];
        let visible = commands[..2].to_vec();
        app.update(cx, |app, cx| {
            app.settings_form.settings.custom_commands = commands;
            cx.notify();
        });
        assert_eq!(
            with_app(cx, |cx| app.read(cx).custom_menu_commands()),
            visible
        );
    });
}

#[test]
fn custom_command_reports_unavailable_file_placeholder() {
    with_test_context(
        "custom_command_reports_unavailable_file_placeholder",
        |cx| {
            let repo = test_repo();
            let (app, cx) = mount_repo(cx, &repo);
            let oid = repo.history.head.expect("test repository has a commit");
            let command = CustomCommand {
                id: "file-command".into(),
                name: "Open file".into(),
                program: "/usr/bin/true".into(),
                args: "{file}".into(),
                confirm_before_run: false,
            };
            let started = app.update(cx, |app, cx| {
                let tab = app.active_tab().expect("active repository tab");
                app.run_custom_command(tab, command, oid, cx)
            });
            assert!(!started);
            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().expect("active repository tab");
                let tab = tab.read(cx);
                assert!(tab.busy.is_none());
                assert!(
                    tab.error
                        .as_ref()
                        .is_some_and(|error| error.contains("{file}"))
                );
            });
        },
    );
}

#[test]
fn configured_custom_command_is_reachable_from_the_context_menu() {
    with_test_context(
        "configured_custom_command_is_reachable_from_the_context_menu",
        |cx| {
            let repo = test_repo();
            let (app, cx) = mount_repo(cx, &repo);
            app.update(cx, |app, cx| {
                app.settings_form.settings.custom_commands = vec![CustomCommand {
                    id: "menu-command".into(),
                    name: "UI Command".into(),
                    program: "git".into(),
                    args: "--version".into(),
                    confirm_before_run: false,
                }];
                cx.notify();
            });
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));

            right_click_graph_row(cx, 0);
            assert!(cx.update(|window, _| {
                window
                    .try_find_by_label(crate::t!("commit_menu.submenu_copy_patch").as_ref())
                    .is_some()
            }));
            assert!(cx.update(|window, _| {
                window
                    .try_find_by_label(crate::t!("commit_menu.submenu_compare_review").as_ref())
                    .is_some()
            }));
            assert!(cx.update(|window, _| window.try_find_by_label("UI Command").is_some()));
            hover_label(cx, "UI Command");
            click_label(cx, "UI Command");
            cx.run_until_parked();
            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().expect("active repository tab");
                let tab = tab.read(cx);
                assert!(tab.busy.is_none());
                assert!(tab.error.is_none());
            });
        },
    );
}

#[cfg(unix)]
#[test]
fn custom_command_runs_in_background_and_reports_success() {
    with_test_context(
        "custom_command_runs_in_background_and_reports_success",
        |cx| {
            let repo = test_repo();
            let (app, cx) = mount_repo(cx, &repo);
            let oid = repo.history.head.expect("test repository has a commit");
            let command = CustomCommand {
                id: "success-command".into(),
                name: "Check commit".into(),
                program: "/usr/bin/true".into(),
                args: "{commit} {short_commit}".into(),
                confirm_before_run: false,
            };
            let started = app.update(cx, |app, cx| {
                let tab = app.active_tab().expect("active repository tab");
                app.run_custom_command(tab, command, oid, cx)
            });
            assert!(started);
            assert!(with_app(cx, |cx| {
                app.read(cx)
                    .active_tab()
                    .expect("active repository tab")
                    .read(cx)
                    .busy
                    .is_some()
            }));
            cx.run_until_parked();
            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().expect("active repository tab");
                let tab = tab.read(cx);
                assert!(tab.busy.is_none());
                assert!(tab.error.is_none());
                assert!(
                    tab.notice
                        .as_ref()
                        .is_some_and(|notice| notice.contains("Check commit"))
                );
            });
        },
    );
}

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

fn run_wip_row_appears_only_with_changes_and_selects_working_tree(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    assert!(
        !repo.snapshot.changes.is_empty(),
        "fixture test_repo starts with uncommitted changes"
    );

    let (app, cx) = mount_repo(cx, &repo);
    assert!(
        cx.debug_bounds("commit-history-wip-row").is_some(),
        "dirty repo should render a WIP row at row 0"
    );

    click_graph_row(cx, 0, gpui_kit::Modifiers::default());
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap();
        assert!(tab.read(cx).selected_commit().is_some());
    });

    click_graph_visual_row(cx, 0, gpui_kit::Modifiers::default());
    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap();
        assert_eq!(tab.read(cx).selected_commit(), None);
    });

    let cli = GitCli::default();
    cli.run(&repo.path, &["reset", "--hard", "HEAD"])
        .expect("reset fixture working tree");
    cli.run(&repo.path, &["clean", "-fd"])
        .expect("clean fixture untracked files");
    let snapshot = load_snapshot(&repo.path, &cli).expect("reload clean snapshot");
    assert!(snapshot.changes.is_empty());
    let clean_app = app.clone();
    clean_app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.apply_snapshot(snapshot);
            cx.notify();
        });
        app.sync_file_tree(cx);
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert_eq!(
        cx.debug_bounds("commit-history-wip-row"),
        None,
        "clean repo should not render a WIP row"
    );
}

#[test]
fn wip_row_appears_only_with_changes_and_selects_working_tree() {
    with_test_context(
        "wip_row_appears_only_with_changes_and_selects_working_tree",
        run_wip_row_appears_only_with_changes_and_selects_working_tree,
    );
}

fn run_stash_changes_uses_commit_draft_message_and_clears_it(cx: &mut gpui_kit::TestAppContext) {
    let mut repo = test_repo();
    let cli = GitCli::default();
    fs::write(repo.path.join("notes.txt"), "one\nstash-me\n").expect("dirty working tree");
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload dirty snapshot");
    let (app, cx) = mount_repo(cx, &repo);

    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.set_commit_message("wip feature draft".into());
            cx.notify();
        });
    });
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx)
                .search_inputs
                .commit_summary_input
                .read(cx)
                .value()
                .as_ref(),
            "wip feature draft"
        );
    });

    app.update(cx, |app, cx| {
        app.stash_changes(false, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("active tab");
        let tab = tab.read(cx);
        assert!(tab.commit_message().is_empty());
        assert!(
            app.read(cx)
                .search_inputs
                .commit_input
                .read(cx)
                .value()
                .is_empty()
        );
        assert!(tab.changes().is_empty());
        let stashes = &tab.snapshot.as_ref().expect("snapshot").stashes;
        assert!(
            stashes
                .iter()
                .any(|stash| stash.subject.contains("wip feature draft")),
            "expected stash message containing draft, got {stashes:?}"
        );
    });
}

#[test]
fn stash_changes_uses_commit_draft_message_and_clears_it() {
    with_test_context(
        "stash_changes_uses_commit_draft_message_and_clears_it",
        run_stash_changes_uses_commit_draft_message_and_clears_it,
    );
}

fn run_stash_apply_pop_and_push_update_graph_and_differentiate_apply_from_pop(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::ui::sidebar::{SidebarGitAction, SidebarStashAction};

    rust_i18n::set_locale("en");
    let repo = test_repo();
    let cli = GitCli::default();
    for (key, value) in [
        ("user.name", "GitHunk Tests"),
        ("user.email", "githunk@example.invalid"),
        ("commit.gpgsign", "false"),
    ] {
        cli.run(&repo.path, &["config", key, value])
            .expect("configure test repo");
    }
    let worktree = repo.snapshot.context.work_dir.clone();
    let (app, cx) = mount_repo_with_root(cx, &repo);
    let pump_and_draw = |cx: &mut gpui_kit::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    };
    pump_and_draw(cx);

    let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));
    assert!(cx.debug_bounds("commit-history-wip-row").is_some());
    with_app(cx, |cx| {
        assert!(tab.read(cx).snapshot.as_ref().unwrap().stashes.is_empty());
    });

    // 1. Stash changes: WIP row disappears and new stash commit appears in graph history.
    app.update(cx, |app, cx| app.stash_changes(false, cx));
    pump_and_draw(cx);

    let stash_oid = with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert!(tab.changes().is_empty(), "worktree clean after stash");
        let snapshot = tab.snapshot.as_ref().expect("refreshed snapshot");
        assert_eq!(snapshot.stashes.len(), 1);
        let stash_oid = snapshot.stashes[0].oid;
        let history = tab.history().expect("history reloaded after stash push");
        assert!(
            history.commits.iter().any(|commit| commit.oid == stash_oid),
            "graph history should contain newly stashed commit"
        );
        stash_oid
    });
    assert_eq!(
        cx.debug_bounds("commit-history-wip-row"),
        None,
        "WIP row should disappear from graph after stash push"
    );

    // 2. Apply stash: WIP row returns, stash commit stays in snapshot & graph history.
    cx.update(|window, cx| {
        let ran = app.update(cx, |app, cx| {
            app.execute_sidebar_git_action(
                tab.clone(),
                SidebarGitAction::Stash {
                    reference: "stash@{0}".into(),
                    action: SidebarStashAction::Apply,
                },
                worktree.clone(),
                window,
                cx,
            )
        });
        assert!(ran, "stash apply started");
    });
    pump_and_draw(cx);

    assert!(
        cx.debug_bounds("commit-history-wip-row").is_some(),
        "WIP row should reappear on graph after stash apply"
    );
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert!(!tab.changes().is_empty(), "changes restored after apply");
        let snapshot = tab.snapshot.as_ref().expect("refreshed snapshot");
        assert_eq!(snapshot.stashes.len(), 1, "apply must keep stash@{{0}}");
        let history = tab.history().expect("graph history available after apply");
        assert!(
            history.commits.iter().any(|commit| commit.oid == stash_oid),
            "apply must keep stash commit in graph"
        );
    });

    // Clean working tree before popping so pop succeeds without conflict.
    cli.run(&repo.path, &["checkout", "--", "notes.txt", "README.md"])
        .expect("reset applied tracked files");
    app.update(cx, |app, cx| app.refresh_tab(tab.clone(), cx));
    pump_and_draw(cx);
    assert_eq!(cx.debug_bounds("commit-history-wip-row"), None);

    // 3. Pop stash: WIP row returns AND stash@{0} disappears from snapshot & graph history.
    cx.update(|window, cx| {
        let ran = app.update(cx, |app, cx| {
            app.execute_sidebar_git_action(
                tab.clone(),
                SidebarGitAction::Stash {
                    reference: "stash@{0}".into(),
                    action: SidebarStashAction::Pop,
                },
                worktree.clone(),
                window,
                cx,
            )
        });
        assert!(ran, "stash pop started");
    });
    pump_and_draw(cx);

    assert!(
        cx.debug_bounds("commit-history-wip-row").is_some(),
        "WIP row should reappear on graph after stash pop"
    );
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        assert!(!tab.changes().is_empty(), "changes restored after pop");
        let snapshot = tab.snapshot.as_ref().expect("refreshed snapshot");
        assert!(snapshot.stashes.is_empty(), "pop must remove stash@{{0}}");
        let history = tab.history().expect("history reloaded after stash pop");
        assert!(
            !history.commits.iter().any(|commit| commit.oid == stash_oid),
            "pop must remove popped stash commit from graph history"
        );
    });

    // 4. Older stashes (stash@{1}) appear in graph history and snapshot reload keeps existing graph visible without blanking.
    std::fs::write(repo.path.join("notes.txt"), "older stash content\n")
        .expect("write older stash change");
    cli.run(&repo.path, &["stash", "push", "-u", "-qm", "older stash"])
        .expect("push older stash");
    std::fs::write(repo.path.join("notes.txt"), "newer stash content\n")
        .expect("write newer stash change");
    cli.run(&repo.path, &["stash", "push", "-u", "-qm", "newer stash"])
        .expect("push newer stash");
    let multi_stash_snapshot =
        githunk_git_core::load_snapshot(&repo.path, &cli).expect("load multi-stash snapshot");
    assert_eq!(multi_stash_snapshot.stashes.len(), 2);
    let newer_oid = multi_stash_snapshot.stashes[0].oid;
    let older_oid = multi_stash_snapshot.stashes[1].oid;

    let kept_visible = tab.update(cx, |tab, cx| {
        tab.apply_snapshot(multi_stash_snapshot);
        cx.notify();
        tab.history().is_some() && tab.graph_layout().is_some() && tab.history_needs_load()
    });
    assert!(
        kept_visible,
        "applying a new snapshot must keep previous history & graph visible until reload finishes"
    );
    app.update(cx, |app, cx| {
        assert!(app.load_history(tab.clone(), cx));
    });
    pump_and_draw(cx);
    with_app(cx, |cx| {
        let tab = tab.read(cx);
        let history = tab.history().expect("multi-stash history reloaded");
        assert!(history.commits.iter().any(|commit| commit.oid == newer_oid));
        assert!(
            history.commits.iter().any(|commit| commit.oid == older_oid
                && commit.refs.iter().any(|r| r == "refs/stash@{1}")),
            "graph history must include older stash@{{1}} with its reflog tag"
        );
    });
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

fn paginated_history_repo() -> (TestRepo, [u8; 20]) {
    let mut repo = test_repo();
    let cli = GitCli::default();
    // Use strictly increasing commit timestamps so `rev_walk` by commit time
    // never ties between `v0-older` and newer `main` tips on fast CI runners.
    let dated_cli = |when: &str| {
        let env = std::collections::HashMap::from([
            ("GIT_AUTHOR_DATE".to_string(), when.to_string()),
            ("GIT_COMMITTER_DATE".to_string(), when.to_string()),
        ]);
        GitCli::with_environment(ShellEnvironment(Arc::new(env)))
    };
    fs::write(repo.path.join("notes.txt"), "older target\n").expect("write older target");
    cli.run(&repo.path, &["add", "."])
        .expect("stage older target");
    dated_cli("2030-01-01T00:00:01Z")
        .output(
            &repo.path,
            &[
                "-c",
                "user.name=Older Author",
                "-c",
                "user.email=older@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                "older-target-commit",
            ],
            None,
        )
        .expect("commit older target");
    cli.run(&repo.path, &["tag", "v0-older"])
        .expect("tag older target");

    for index in 1..=14 {
        fs::write(
            repo.path.join("notes.txt"),
            format!("recent step {index:02}\n"),
        )
        .expect("write recent commit");
        cli.run(&repo.path, &["add", "."])
            .expect("stage recent commit");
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
                    "-m",
                    &format!("recent step {index:02}"),
                ],
                None,
            )
            .expect("commit recent step");
    }

    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload paginated snapshot");
    let context = repo.snapshot.context.clone();
    repo.history = load_history(&context, &cli).expect("reload full paginated history");
    repo.graph = layout_graph(repo.history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    }));
    let older_oid = repo
        .history
        .commits
        .iter()
        .find(|commit| &*commit.subject == "older-target-commit")
        .expect("older commit exists")
        .oid;
    (repo, older_oid)
}

fn mount_truncated_repo<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    repo: &TestRepo,
    limit: usize,
) -> (
    Entity<GitHunk>,
    &'a mut gpui_kit::VisualTestContext,
    Entity<RepoTab>,
) {
    let (app, cx) = mount_repo(cx, repo);
    let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));
    app.update(cx, |app, cx| {
        tab.update(cx, |tab, _| {
            tab.set_initial_history_window(limit);
            tab.set_history_target_limit(Some(limit));
            tab.invalidate_history_for_refresh();
        });
        assert!(app.load_history(tab.clone(), cx));
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    with_app(cx, |cx| {
        let history = tab.read(cx).history().expect("truncated history loaded");
        assert_eq!(history.commits.len(), limit);
        assert!(history.truncated);
    });
    (app, cx, tab)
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

fn right_click_graph_ref_column(cx: &mut gpui_kit::VisualTestContext, row: usize) {
    let visual_row = row + active_graph_wip_offset(cx);
    let bounds = cx
        .debug_bounds("commit-history-scroll")
        .expect("graph viewport is laid out");
    let row_height =
        f32::from(gpui_kit::rems(2.25).to_pixels(cx.update(|window, _| window.rem_size())));
    let position = bounds.origin
        + gpui_kit::point(
            gpui_kit::px(24.0),
            gpui_kit::px(row_height * (visual_row as f32 + 0.5)),
        );
    cx.update(|window, cx| {
        window.pointer_down(position, gpui_kit::MouseButton::Right, cx);
        window.pointer_up(position, gpui_kit::MouseButton::Right, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

fn dismiss_menu(cx: &mut gpui_kit::VisualTestContext) {
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

fn popup_has_label(cx: &mut gpui_kit::VisualTestContext, label: &str) -> bool {
    cx.update(|window, _| {
        window
            .within("popup-menu")
            .try_find_by_label(label)
            .is_some()
    })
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
        hover_label(cx, crate::t!("commit_menu.submenu_compare_review").as_ref());
        for label in [
            crate::t!("review.menu.incremental").to_string(),
            crate::t!("review.menu.compare_base").to_string(),
            crate::t!("review.menu.clear_bookmark").to_string(),
        ] {
            assert!(
                menu_has_label(cx, &label),
                "dev compare/review submenu missing `{label}`"
            );
        }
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
            cx.debug_bounds("commit-card-body").is_some(),
            "commit with body should render selectable commit-card-body"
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
