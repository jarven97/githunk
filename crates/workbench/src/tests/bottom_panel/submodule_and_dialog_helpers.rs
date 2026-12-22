use super::super::*;

pub(super) fn run_conflicted_submodule_loads_submodule_diff_without_error_or_opening_log_panel(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut repo = submodule_repo();
    let cli = GitCli::default();
    let sub_work = repo.path.join("vendor/lib");
    let commit_in_sub = |content: &str, msg: &str| -> String {
        fs::write(sub_work.join("module.txt"), content).expect("write submodule file");
        cli.run(&sub_work, &["add", "module.txt"])
            .expect("stage submodule file");
        cli.output(
            &sub_work,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                msg,
            ],
            None,
        )
        .expect("commit in submodule");
        let out = cli
            .output(&sub_work, &["rev-parse", "HEAD"], None)
            .expect("read submodule HEAD");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };

    cli.run(&repo.path, &["checkout", "-b", "side"])
        .expect("create side branch");
    let theirs_oid = commit_in_sub("theirs\n", "Theirs submodule commit");
    cli.run(&repo.path, &["add", "vendor/lib"])
        .expect("stage side submodule");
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
            "Advance submodule on side",
        ],
        None,
    )
    .expect("commit side submodule");

    cli.run(&repo.path, &["checkout", "main"])
        .expect("checkout main");
    cli.run(&repo.path, &["submodule", "update", "--force"])
        .expect("reset submodule to main");
    let ours_oid = commit_in_sub("ours\n", "Ours submodule commit");
    cli.run(&repo.path, &["add", "vendor/lib"])
        .expect("stage main submodule");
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
            "Advance submodule on main",
        ],
        None,
    )
    .expect("commit main submodule");

    let merge_res = cli.run(&repo.path, &["merge", "side"]);
    assert!(
        merge_res.is_err(),
        "merging diverging submodule pointers should conflict"
    );

    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload conflicted repo snapshot");
    let (app, cx) = mount_repo(cx, &repo);
    let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    };

    app.update(cx, |app, cx| {
        app.select_path(PathBuf::from("vendor/lib"), false, cx);
    });
    draw_frames(cx);

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(
            !app_ref.bottom_panel.log_panel_open,
            "submodule conflict must not open the log panel"
        );
        let tab = app_ref.active_tab().expect("active tab").read(cx);
        assert_eq!(
            tab.error, None,
            "selecting conflicted submodule must not fail to load diff"
        );
        let diff = tab
            .diff()
            .expect("submodule conflict diff should be loaded");
        let sub = diff
            .submodule
            .as_ref()
            .expect("submodule metadata should be populated");
        assert_eq!(sub.before_oid.as_deref(), Some(ours_oid.as_str()));
        assert_eq!(sub.after_oid.as_deref(), Some(theirs_oid.as_str()));
    });

    assert!(
        cx.debug_bounds("diff-submodule-view").is_some(),
        "conflicted submodule should render diff-submodule-view"
    );
    assert!(
        cx.debug_bounds("diff-submodule-conflict-bar").is_some(),
        "conflicted submodule should render resolution bar"
    );
    assert!(
        cx.debug_bounds("submodule-conflict-accept-current")
            .is_some()
    );
    let incoming_btn = cx
        .debug_bounds("submodule-conflict-accept-incoming")
        .expect("incoming resolution button should be visible");
    assert!(cx.debug_bounds("submodule-conflict-use-worktree").is_some());
    assert_eq!(
        cx.debug_bounds("diff-error"),
        None,
        "conflicted submodule must not render diff-error"
    );
    assert_eq!(
        cx.debug_bounds("conflict-workspace-2plus1"),
        None,
        "conflicted submodule must not render 3-way text conflict workspace"
    );
    assert_eq!(cx.debug_bounds("log-panel"), None);

    // Clicking "Accept Incoming" stages the incoming submodule OID, updates the
    // submodule checkout to `theirs_oid`, and leaves no conflict or log panel open.
    cx.simulate_click(incoming_btn.center(), gpui_kit::Modifiers::default());
    draw_frames(cx);

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(
            !app_ref.bottom_panel.log_panel_open,
            "resolving submodule conflict must not open the log panel"
        );
        let tab = app_ref.active_tab().expect("active tab").read(cx);
        assert_eq!(tab.error, None);
        assert!(
            !tab.changes()
                .iter()
                .any(|c| c.path == *"vendor/lib" && c.is_conflict()),
            "submodule conflict should be resolved after accepting incoming"
        );
    });
    assert_eq!(cx.debug_bounds("diff-submodule-conflict-bar"), None);
    let sub_head_out = cli
        .output(&sub_work, &["rev-parse", "HEAD"], None)
        .expect("read submodule HEAD after resolve");
    assert_eq!(
        String::from_utf8_lossy(&sub_head_out.stdout).trim(),
        theirs_oid
    );
}

pub(super) fn run_conflicted_submodule_sidebar_menu_resolves_conflict(
    cx: &mut gpui_kit::TestAppContext,
) {
    let _locale_guard = crate::lock_locale_for_test();
    rust_i18n::set_locale("en");
    let mut repo = submodule_repo();
    let cli = GitCli::default();
    let sub_work = repo.path.join("vendor/lib");
    let commit_in_sub = |content: &str, msg: &str| {
        fs::write(sub_work.join("module.txt"), content).expect("write submodule file");
        cli.run(&sub_work, &["add", "module.txt"])
            .expect("stage submodule file");
        cli.output(
            &sub_work,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                msg,
            ],
            None,
        )
        .expect("commit in submodule");
    };

    cli.run(&repo.path, &["checkout", "-b", "side"])
        .expect("create side branch");
    commit_in_sub("theirs\n", "Theirs submodule commit");
    cli.run(&repo.path, &["add", "vendor/lib"])
        .expect("stage side submodule");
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
            "Advance submodule on side",
        ],
        None,
    )
    .expect("commit side submodule");

    cli.run(&repo.path, &["checkout", "main"])
        .expect("checkout main");
    cli.run(&repo.path, &["submodule", "update", "--force"])
        .expect("reset submodule to main");
    commit_in_sub("ours\n", "Ours submodule commit");
    cli.run(&repo.path, &["add", "vendor/lib"])
        .expect("stage main submodule");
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
            "Advance submodule on main",
        ],
        None,
    )
    .expect("commit main submodule");

    let merge_res = cli.run(&repo.path, &["merge", "side"]);
    assert!(
        merge_res.is_err(),
        "merging diverging submodule pointers should conflict"
    );

    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload conflicted repo snapshot");
    let (app, cx) = mount_repo(cx, &repo);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
    let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    };
    draw_frames(cx);

    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
    cx.update(|window, cx| window.click("activity-bar-submodules", cx));
    draw_frames(cx);

    right_click_element(cx, sidebar_entry(tab_id, "Submodules", "vendor/lib"));
    let accept_incoming = crate::t!("conflict.accept_incoming").to_string();
    assert!(
        menu_has_label(cx, &accept_incoming),
        "conflicted submodule sidebar context menu should include Accept Incoming"
    );
    click_label(cx, &accept_incoming);
    draw_frames(cx);

    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().unwrap().read(cx);
        assert_eq!(tab.error, None);
        assert!(
            !tab.changes()
                .iter()
                .any(|c| c.path == *"vendor/lib" && c.is_conflict()),
            "submodule conflict should be resolved from sidebar context menu"
        );
    });
}

pub(super) fn run_non_conflict_submodule_diff_hides_conflict_resolution_bar(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut repo = submodule_repo();
    let cli = GitCli::default();
    let sub_work = repo.path.join("vendor/lib");
    fs::write(sub_work.join("dirty.txt"), "dirty\n").expect("write dirty submodule file");
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload repo snapshot");

    let (app, cx) = mount_repo(cx, &repo);
    let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    };

    app.update(cx, |app, cx| {
        app.select_path(PathBuf::from("vendor/lib"), false, cx);
    });
    draw_frames(cx);

    assert!(cx.debug_bounds("diff-submodule-view").is_some());
    assert_eq!(
        cx.debug_bounds("diff-submodule-conflict-bar"),
        None,
        "non-conflict dirty submodule must not show conflict resolution bar"
    );
}

pub(super) fn run_push_rejected_dialog_suppresses_log_panel_and_pull_button_triggers_pull(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::component::WindowExt as _;

    let _locale_guard = crate::lock_locale_for_test();
    rust_i18n::set_locale("en");
    let mut repo = test_repo();
    let cli = GitCli::default();
    let base_dir = repo.path.parent().expect("repo parent dir").to_path_buf();
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let remote_dir = base_dir.join(format!("githunk-push-rej-remote-{nonce}.git"));
    let peer_dir = base_dir.join(format!("githunk-push-rej-peer-{nonce}"));

    cli.run(&base_dir, &["init", "--bare", remote_dir.to_str().unwrap()])
        .expect("init bare remote");
    cli.run(
        &repo.path,
        &["remote", "add", "origin", remote_dir.to_str().unwrap()],
    )
    .expect("add origin");
    cli.run(&repo.path, &["push", "-u", "origin", "main"])
        .expect("initial push");

    // Advance origin/main from a peer clone so local push is rejected (fetch first).
    cli.run(
        &base_dir,
        &[
            "clone",
            "-b",
            "main",
            remote_dir.to_str().unwrap(),
            peer_dir.to_str().unwrap(),
        ],
    )
    .expect("clone peer");
    fs::write(peer_dir.join("remote-only.txt"), "from remote\n").expect("write peer file");
    cli.run(&peer_dir, &["add", "remote-only.txt"])
        .expect("stage peer file");
    cli.output(
        &peer_dir,
        &[
            "-c",
            "user.name=Peer",
            "-c",
            "user.email=peer@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Remote commit",
        ],
        None,
    )
    .expect("commit peer");
    cli.run(&peer_dir, &["push", "origin", "main"])
        .expect("push peer");

    // Create a diverging local commit.
    fs::write(repo.path.join("local-only.txt"), "from local\n").expect("write local file");
    cli.run(&repo.path, &["add", "local-only.txt"])
        .expect("stage local file");
    cli.output(
        &repo.path,
        &[
            "-c",
            "user.name=Local",
            "-c",
            "user.email=local@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Local commit",
        ],
        None,
    )
    .expect("commit local");
    cli.run(&repo.path, &["config", "pull.rebase", "false"])
        .expect("configure merge pull");

    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");
    let (app, cx) = mount_repo_with_root(cx, &repo);
    let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    };
    draw_frames(cx);

    app.update(cx, |app, cx| app.run_push_action(cx));
    for _ in 0..8 {
        draw_frames(cx);
        if cx.debug_bounds("push-rejected-dialog").is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    assert!(
        cx.debug_bounds("push-rejected-dialog").is_some(),
        "non-fast-forward push should open the push-rejected dialog"
    );
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "push-rejected dialog should be active"
    );
    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(
            !app_ref.bottom_panel.log_panel_open,
            "push-rejected dialog must NOT auto-open the bottom log panel"
        );
        let tab = app_ref.active_tab().expect("active tab").read(cx);
        assert_eq!(tab.error, None);
    });
    assert_eq!(cx.debug_bounds("log-panel"), None);

    // Click the Pull button in the dialog: it must be enabled/clickable, close the dialog,
    // and pull the remote commit into the local worktree.
    let pull_btn = cx
        .debug_bounds("push-rejected-pull")
        .expect("push-rejected pull button");
    cx.simulate_click(pull_btn.center(), gpui_kit::Modifiers::default());
    for _ in 0..10 {
        draw_frames(cx);
        if repo.path.join("remote-only.txt").exists()
            && !cx.update(|window, cx| window.has_active_dialog(cx))
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "clicking Pull should close the push-rejected dialog"
    );
    assert!(
        repo.path.join("remote-only.txt").exists(),
        "clicking Pull in push-rejected dialog should actually run git pull"
    );

    let _ = fs::remove_dir_all(&remote_dir);
    let _ = fs::remove_dir_all(&peer_dir);
}

pub(super) fn run_sync_repo_error_to_console_ignores_error_when_dialog_is_active(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::ParentElement as _;
    use gpui_kit::component::WindowExt as _;

    let repo = test_repo();
    let (app, cx) = mount_repo_with_root(cx, &repo);
    let draw_frames = |cx: &mut gpui_kit::VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
        });
    };
    draw_frames(cx);

    cx.update(|window, cx| {
        window.open_dialog(cx, |dialog, _, _| {
            dialog.title("Test Modal").child("Modal body")
        });
    });
    draw_frames(cx);
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));

    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.error = Some("validation failed inside dialog".to_owned());
            cx.notify();
        });
    });
    draw_frames(cx);

    with_app(cx, |cx| {
        assert!(
            !app.read(cx).bottom_panel.log_panel_open,
            "errors raised while a modal dialog is active must not auto-open the log panel"
        );
    });
    assert_eq!(cx.debug_bounds("log-panel"), None);
}

pub(super) fn prepare_updated_submodule_repo() -> (TestRepo, String, String) {
    let mut repo = submodule_repo();
    let cli = GitCli::default();
    let sub_work = repo.path.join("vendor/lib");
    let before_out = cli
        .output(&sub_work, &["rev-parse", "HEAD"], None)
        .expect("read initial submodule HEAD");
    let before_oid = String::from_utf8_lossy(&before_out.stdout)
        .trim()
        .to_owned();

    fs::write(sub_work.join("next.txt"), "updated\n").expect("write updated submodule file");
    cli.run(&sub_work, &["add", "next.txt"])
        .expect("stage updated submodule file");
    cli.output(
        &sub_work,
        &[
            "-c",
            "user.name=GitHunk Tests",
            "-c",
            "user.email=githunk@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-m",
            "Advance submodule HEAD",
        ],
        None,
    )
    .expect("commit submodule update");
    let after_out = cli
        .output(&sub_work, &["rev-parse", "HEAD"], None)
        .expect("read updated submodule HEAD");
    let after_oid = String::from_utf8_lossy(&after_out.stdout).trim().to_owned();
    assert_ne!(before_oid, after_oid);
    repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload repo snapshot");
    (repo, before_oid, after_oid)
}
