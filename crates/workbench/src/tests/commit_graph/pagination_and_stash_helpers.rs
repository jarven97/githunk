use super::super::*;

pub(super) fn run_stash_apply_pop_and_push_update_graph_and_differentiate_apply_from_pop(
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

pub(in crate::tests) fn paginated_history_repo() -> (TestRepo, [u8; 20]) {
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

pub(super) fn mount_truncated_repo<'a>(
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

pub(super) fn right_click_graph_ref_column(cx: &mut gpui_kit::VisualTestContext, row: usize) {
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

pub(super) fn dismiss_menu(cx: &mut gpui_kit::VisualTestContext) {
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

pub(super) fn popup_has_label(cx: &mut gpui_kit::VisualTestContext, label: &str) -> bool {
    cx.update(|window, _| {
        window
            .within("popup-menu")
            .try_find_by_label(label)
            .is_some()
    })
}
