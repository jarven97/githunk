use super::super::*;
use super::*;

#[gpui_kit::test]
fn multi_worktree_load_on_local_panel_populates_other_worktree_graph_badges(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut repo = test_repo();
    let cli = GitCli::default();
    let worktree_dir = std::env::temp_dir().join(format!(
        "githunk-badge-wt-{}-{}",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    cli.run(
        &repo.path,
        &[
            "worktree",
            "add",
            worktree_dir.to_str().expect("utf8 worktree path"),
            "-b",
            "feat/other-wt",
        ],
    )
    .expect("create linked worktree");
    repo.extra_paths.push(worktree_dir.clone());

    // Dirty both the current (main) worktree and the linked worktree.
    // Other worktrees report tracked/staged changes (matching the sidebar count).
    fs::write(repo.path.join("main_dirty.txt"), "main change\n").expect("dirty main worktree");
    fs::write(worktree_dir.join("notes.txt"), "modified tracked file\n")
        .expect("modify tracked file in linked wt");
    fs::write(worktree_dir.join("wt_staged.txt"), "staged change\n")
        .expect("write staged file in linked wt");
    cli.run(&worktree_dir, &["add", "wt_staged.txt"])
        .expect("stage file in linked wt");

    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);
    app.update(cx, |app, cx| {
        assert_eq!(
            app.active_sidebar_panel,
            crate::settings::SidebarPanel::Local,
            "default sidebar panel should be Local"
        );
        app.open_repository(repo.path.clone(), cx);
    });
    // Wait for both the initial refs load and the background working-tree scan.
    cx.run_until_parked();
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert_eq!(
            app_ref.active_sidebar_panel,
            crate::settings::SidebarPanel::Local
        );
        let tab = app_ref.active_tab().expect("active tab").read(cx);
        let snapshot = tab.snapshot.as_ref().expect("loaded snapshot");
        let main_wt = snapshot
            .worktrees
            .iter()
            .find(|wt| wt.is_current)
            .expect("current main worktree");
        let linked_wt = snapshot
            .worktrees
            .iter()
            .find(|wt| wt.branch.as_deref() == Some("feat/other-wt"))
            .expect("linked worktree");
        assert!(
            main_wt.uncommitted_changes >= 1,
            "current worktree has uncommitted changes"
        );
        assert_eq!(
            linked_wt.uncommitted_changes, 2,
            "other worktree uncommitted count must be scanned even on the Local sidebar panel"
        );

        let meta = crate::ui::commit_graph::RefSlotMetadata::from_snapshot(Some(snapshot));
        let head_badges =
            crate::ui::commit_graph::build_ref_slot_badges(&["HEAD -> main".into()], &meta);
        assert_eq!(head_badges.len(), 1);
        assert_eq!(
            head_badges[0].leading_icon,
            Some(gpui_kit::assets::IconName::Check)
        );
        assert_eq!(
            head_badges[0].uncommitted_changes, 0,
            "current worktree branch badge must not duplicate WIP uncommitted count"
        );

        let other_badges =
            crate::ui::commit_graph::build_ref_slot_badges(&["feat/other-wt".into()], &meta);
        assert_eq!(other_badges.len(), 1);
        assert_eq!(
            other_badges[0].leading_icon,
            Some(gpui_kit::assets::IconName::FolderGit2)
        );
        assert_eq!(
            other_badges[0].uncommitted_changes, 2,
            "other worktree branch badge must show uncommitted count matching sidebar"
        );
    });
}

#[gpui_kit::test]
fn removing_dirty_worktree_prompts_for_force_without_error_and_force_removes(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::component::WindowExt as _;

    let mut repo = test_repo();
    let cli = GitCli::default();
    let worktree_dir = std::env::temp_dir().join(format!(
        "githunk-force-rm-wt-{}-{}",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    cli.run(
        &repo.path,
        &[
            "worktree",
            "add",
            worktree_dir.to_str().expect("utf8 worktree path"),
            "-b",
            "feat/dirty-rm",
        ],
    )
    .expect("create linked worktree");
    repo.extra_paths.push(worktree_dir.clone());
    fs::write(worktree_dir.join("untracked.txt"), "dirty\n").expect("write dirty file in worktree");
    reload_test_repo(&mut repo);

    let (app, cx) = mount_repo_with_root(cx, &repo);
    let tab_entity = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));

    // Step 1: normal remove on a dirty worktree should NOT set tab.error or open Console,
    // and should open the force-remove confirmation dialog while keeping the worktree on disk.
    app.update(cx, |app, cx| {
        app.run_remove_worktree(tab_entity.clone(), worktree_dir.clone(), false, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        let tab = tab_entity.read(cx);
        assert!(
            tab.error.is_none(),
            "dirty worktree blocker must not populate tab.error: {:?}",
            tab.error
        );
        assert!(
            !app_ref.bottom_panel.log_panel_open,
            "dirty worktree blocker must not auto-open the bottom console"
        );
        assert!(
            worktree_dir.exists(),
            "worktree must remain on disk until user confirms force removal"
        );
    });
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "force-remove confirmation dialog must be opened for dirty worktree"
    );

    // Step 2: close dialog and confirm force remove -> succeeds and removes the worktree.
    cx.update(|window, cx| window.close_dialog(cx));
    app.update(cx, |app, cx| {
        app.run_remove_worktree(tab_entity.clone(), worktree_dir.clone(), true, cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    with_app(cx, |cx| {
        let tab = tab_entity.read(cx);
        assert!(
            tab.error.is_none(),
            "force removal must succeed without error: {:?}",
            tab.error
        );
        assert!(!worktree_dir.exists(), "worktree directory must be removed");
        let snapshot = tab.snapshot.as_ref().expect("refreshed snapshot");
        assert!(
            !snapshot
                .worktrees
                .iter()
                .any(|wt| wt.branch.as_deref() == Some("feat/dirty-rm")),
            "removed worktree must disappear from refreshed snapshot"
        );
    });
}

#[gpui_kit::test]
fn switching_to_linked_worktree_keeps_titlebar_tab_label_and_identity_unchanged(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut repo = test_repo();
    let cli = GitCli::default();
    let worktree_dir = std::env::temp_dir().join(format!(
        "githunk-linked-tab-stable-{}-{}",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    cli.run(
        &repo.path,
        &[
            "worktree",
            "add",
            worktree_dir.to_str().expect("utf8 worktree path"),
            "-b",
            "feat/stable-tab",
        ],
    )
    .expect("create linked worktree");
    repo.extra_paths.push(worktree_dir.clone());
    reload_test_repo(&mut repo);

    let canonical_main =
        githunk_platform::canonicalize_path(&repo.path).expect("canonical main worktree");
    let canonical_wt =
        githunk_platform::canonicalize_path(&worktree_dir).expect("canonical linked worktree");
    let expected_repo_name = canonical_main
        .file_name()
        .expect("main repo name")
        .to_string_lossy()
        .into_owned();
    let expected_parent = canonical_main
        .parent()
        .and_then(Path::file_name)
        .expect("main repo parent")
        .to_string_lossy()
        .into_owned();

    let (app, cx) = mount_repo(cx, &repo);
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    let tab_id = with_app(cx, |cx| app.read(cx).active_tab().unwrap().read(cx).id);
    let label_before =
        cx.update(|window, _| window.find(("repo-tab", tab_id)).label().map(str::to_owned));
    let duplicates = HashSet::from([expected_repo_name.clone()]);

    // Enter the linked worktree (whose directory name differs from the main repository).
    app.update(cx, |app, cx| {
        app.switch_worktree(tab_id, worktree_dir.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert_eq!(app_ref.repository_tabs().count(), 1);
        let tab = app_ref.active_tab().expect("active tab").read(cx);
        assert_eq!(tab.active_worktree, canonical_wt);
        assert_eq!(
            tab.repo_name(),
            expected_repo_name,
            "repo_name must stay anchored to the root repository when inside a linked worktree"
        );
        assert_eq!(
            repository_tab_label(tab, &duplicates),
            format!("{expected_repo_name} ({expected_parent})"),
            "duplicate-name parent disambiguation must stay anchored to root_repo_path"
        );
    });

    let label_in_worktree =
        cx.update(|window, _| window.find(("repo-tab", tab_id)).label().map(str::to_owned));
    assert_eq!(
        label_in_worktree, label_before,
        "titlebar tab label must not change when entering a linked worktree"
    );

    // Renaming the repository updates the cached titlebar immediately and
    // stays stable across further worktree switches via session_id lookup.
    app.update(cx, |app, cx| {
        app.sync_recent_repositories(cx);
        app.set_repository_display_name(&canonical_main, Some("Custom Repo Name".to_owned()), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    let renamed_label =
        cx.update(|window, _| window.find(("repo-tab", tab_id)).label().map(str::to_owned));
    assert_eq!(
        renamed_label.as_deref(),
        Some(format!("Custom Repo Name: {}", canonical_main.display()).as_str()),
        "renaming repository must immediately update titlebar tab label"
    );

    // Switching back to the main worktree preserves the custom display name.
    app.update(cx, |app, cx| {
        app.switch_worktree(tab_id, canonical_main.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    let label_back_in_main =
        cx.update(|window, _| window.find(("repo-tab", tab_id)).label().map(str::to_owned));
    assert_eq!(
        label_back_in_main, renamed_label,
        "custom display name must persist when switching back to the main worktree"
    );
}

#[gpui_kit::test]
fn auto_refresh_background_fetches_parked_tabs_and_avoids_double_interval_skip(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo_a = test_repo();
    let repo_b = test_repo();
    let cli = GitCli::default();

    let suffix = format!(
        "{}-{}",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    );
    let remote_a = std::env::temp_dir().join(format!("githunk-auto-fetch-remote-{suffix}.git"));
    let pusher_a = std::env::temp_dir().join(format!("githunk-auto-fetch-pusher-{suffix}"));
    fs::create_dir_all(&remote_a).expect("create bare remote dir");

    cli.run(&remote_a, &["init", "--bare", "-b", "main"])
        .expect("init bare remote");
    cli.run(
        &repo_a.path,
        &[
            "remote",
            "add",
            "origin",
            remote_a.to_str().expect("utf8 remote path"),
        ],
    )
    .expect("add origin remote");
    cli.run(&repo_a.path, &["push", "-u", "origin", "main"])
        .expect("push initial main to bare remote");
    cli.run(
        std::env::temp_dir().as_path(),
        &[
            "clone",
            remote_a.to_str().expect("utf8 remote path"),
            pusher_a.to_str().expect("utf8 pusher path"),
        ],
    )
    .expect("clone pusher repo");

    let push_new_commit = |filename: &str, content: &str, message: &str| -> String {
        fs::write(pusher_a.join(filename), content).expect("write commit file");
        cli.run(&pusher_a, &["add", filename]).expect("stage file");
        cli.output(
            &pusher_a,
            &[
                "-c",
                "user.name=GitHunk Tests",
                "-c",
                "user.email=githunk@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-m",
                message,
            ],
            None,
        )
        .expect("commit in pusher");
        cli.run(&pusher_a, &["push", "origin", "main"])
            .expect("push to remote");
        let out = cli
            .output(&pusher_a, &["rev-parse", "HEAD"], None)
            .expect("rev-parse pusher HEAD");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };

    let origin_main_oid = || -> String {
        let out = cli
            .output(&repo_a.path, &["rev-parse", "origin/main"], None)
            .expect("rev-parse repo_a origin/main");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };

    let (app, cx) = mount_empty(cx);
    app.update(cx, |app, cx| {
        app.open_repository(repo_a.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    // Opening repo_b parks repo_a under default WARM_INACTIVE_REPO_BUDGET = 0.
    app.update(cx, |app, cx| {
        app.open_repository(repo_b.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    let (repo_a_tab_id, repo_a_id) = with_app(cx, |cx| {
        let app_ref = app.read(cx);
        let tab1 = app_ref.repository_tab(1, cx).expect("repo_a tab");
        let tab1_ref = tab1.read(cx);
        assert!(
            tab1_ref.is_parked(),
            "repo_a should be parked after switching to repo_b"
        );
        assert!(
            app_ref.tab_state.restored_tabs.contains(&1),
            "parked repo_a tab should be tracked in restored_tabs"
        );
        let repo_id = app_ref
            .tab_state
            .workspaces
            .repo_id_for_path(&tab1_ref.root_repo_path)
            .expect("repo_a registered in WorkspaceStore")
            .to_owned();
        (tab1_ref.id, repo_id)
    });

    // 1. First auto-refresh tick must fetch parked repo_a without waking it up.
    let commit1 = push_new_commit("remote1.txt", "one\n", "Remote commit 1");
    app.update(cx, |app, cx| {
        app.settings_form.settings.auto_refresh_interval_secs = Some(60);
        assert!(app.trigger_auto_refresh_tick(cx));
    });
    cx.run_until_parked();
    cx.run_until_parked();

    assert_eq!(
        origin_main_oid(),
        commit1,
        "auto-refresh tick must background-fetch parked open repository tabs"
    );
    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        let tab1 = app_ref.repository_tab(repo_a_tab_id, cx).unwrap().read(cx);
        assert!(
            tab1.is_parked(),
            "background auto-fetch must keep parked tabs parked in memory"
        );
        assert!(
            app_ref
                .tab_state
                .workspaces
                .last_fetched_at(&repo_a_id)
                .is_some(),
            "successful auto-fetch must record last_fetched_at"
        );
    });

    // 2. Simulate 1s timer jitter (elapsed = 59s on a 60s interval): must NOT skip this tick.
    let commit2 = push_new_commit("remote2.txt", "two\n", "Remote commit 2");
    app.update(cx, |app, cx| {
        let now = crate::app::sync_registry::now_unix_secs();
        app.tab_state
            .workspaces
            .record_fetch_timestamp(&repo_a_id, now - 59);
        assert!(app.trigger_auto_refresh_tick(cx));
    });
    cx.run_until_parked();
    cx.run_until_parked();

    assert_eq!(
        origin_main_oid(),
        commit2,
        "1s timer jitter must not cause a double-interval skip on the next 60s tick"
    );

    // 3. Recently fetched repo (elapsed = 30s on a 60s interval) must NOT be fetched early.
    let commit3 = push_new_commit("remote3.txt", "three\n", "Remote commit 3");
    app.update(cx, |app, cx| {
        let now = crate::app::sync_registry::now_unix_secs();
        app.tab_state
            .workspaces
            .record_fetch_timestamp(&repo_a_id, now - 30);
        app.trigger_auto_refresh_tick(cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    assert_eq!(
        origin_main_oid(),
        commit2,
        "repository fetched 30s ago on a 60s interval must not be fetched redundantly"
    );
    assert_ne!(commit3, commit2);

    let _ = fs::remove_dir_all(&pusher_a);
    let _ = fs::remove_dir_all(&remote_a);
}

#[gpui_kit::test]
fn open_repository_and_lazy_validate_before_opening_tab_or_recording_workspace(
    cx: &mut gpui_kit::TestAppContext,
) {
    let unique = format!(
        "githunk-invalid-repo-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let non_git_dir = std::env::temp_dir().join(&unique);
    let missing_path = std::env::temp_dir().join(format!("{unique}-missing"));
    fs::create_dir_all(&non_git_dir).expect("create non-git temp dir");

    let (app, cx) = mount_empty(cx);

    // Interactive open on a non-git directory must fail validation before opening a tab or saving workspace state.
    app.update(cx, |app, cx| {
        app.open_repository(non_git_dir.clone(), cx);
    });
    cx.run_until_parked();

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(
            app_ref.repository_tabs().next().is_none(),
            "non-git directory must not create a repository tab"
        );
        assert!(
            app_ref
                .tab_state
                .workspaces
                .repo_id_for_path(&non_git_dir)
                .is_none(),
            "non-git directory must not be recorded in WorkspaceStore"
        );
        assert!(
            app_ref.tab_state.open_error.is_some(),
            "non-git directory should set open_error"
        );
    });

    // Interactive open on a missing path must also fail validation cleanly.
    app.update(cx, |app, cx| {
        app.tab_state.open_error = None;
        app.open_repository(missing_path.clone(), cx);
    });
    cx.run_until_parked();

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(
            app_ref.repository_tabs().next().is_none(),
            "missing path must not create a repository tab"
        );
        assert!(
            app_ref
                .tab_state
                .workspaces
                .repo_id_for_path(&missing_path)
                .is_none(),
            "missing path must not be recorded in WorkspaceStore"
        );
        assert!(
            app_ref.tab_state.open_error.is_some(),
            "missing path should set open_error"
        );
    });

    // Lazy session restore on invalid paths must silently skip them without creating tabs or WorkspaceStore entries.
    app.update(cx, |app, cx| {
        app.tab_state.open_error = None;
        app.open_repository_lazy(non_git_dir.clone(), cx);
        app.open_repository_lazy(missing_path.clone(), cx);
    });
    cx.run_until_parked();

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(
            app_ref.repository_tabs().next().is_none(),
            "open_repository_lazy must skip invalid paths without creating tabs"
        );
        assert!(
            app_ref
                .tab_state
                .workspaces
                .repo_id_for_path(&non_git_dir)
                .is_none()
                && app_ref
                    .tab_state
                    .workspaces
                    .repo_id_for_path(&missing_path)
                    .is_none(),
            "open_repository_lazy must not record invalid paths in WorkspaceStore"
        );
        assert!(
            app_ref.tab_state.open_error.is_none(),
            "open_repository_lazy should not surface interactive open_error"
        );
    });

    let _ = fs::remove_dir_all(&non_git_dir);
}

#[gpui_kit::test]
fn remove_repository_from_hub_closes_active_and_parked_tabs(cx: &mut gpui_kit::TestAppContext) {
    let repo_a = test_repo();
    let repo_b = test_repo();

    let (app, cx) = mount_empty(cx);
    app.update(cx, |app, cx| {
        app.open_repository(repo_a.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    // Opening repo_b parks repo_a while keeping repo_b active.
    app.update(cx, |app, cx| {
        app.open_repository(repo_b.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    let (repo_a_root, repo_b_root) = with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert_eq!(app_ref.tab_state.tabs.len(), 2);
        let tab1 = app_ref.repository_tab(1, cx).expect("repo_a tab");
        let tab2 = app_ref.repository_tab(2, cx).expect("repo_b tab");
        assert!(tab1.read(cx).is_parked(), "repo_a should be parked");
        assert!(!tab2.read(cx).is_parked(), "repo_b should be active");
        assert!(app_ref.tab_state.restored_tabs.contains(&1));
        (
            tab1.read(cx).root_repo_path.clone(),
            tab2.read(cx).root_repo_path.clone(),
        )
    });

    // Removing parked repo_a from Hub must close its tab and remove it from WorkspaceStore.
    app.update(cx, |app, cx| {
        app.remove_repository_from_hub(&repo_a_root, cx);
    });
    cx.run_until_parked();

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert_eq!(
            app_ref.tab_state.tabs.len(),
            1,
            "removing parked repo_a from Hub should close its tab"
        );
        assert!(app_ref.repository_tab(1, cx).is_none());
        assert!(!app_ref.tab_state.restored_tabs.contains(&1));
        assert!(
            app_ref
                .tab_state
                .workspaces
                .repo_id_for_path(&repo_a_root)
                .is_none(),
            "repo_a should be removed from WorkspaceStore"
        );
        assert!(app_ref.repository_tab(2, cx).is_some());
        assert_eq!(app_ref.tab_state.active_tab, Some(0));
    });

    // Removing active repo_b from Hub must also close its tab and remove it from WorkspaceStore.
    app.update(cx, |app, cx| {
        app.remove_repository_from_hub(&repo_b_root, cx);
    });
    cx.run_until_parked();

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(
            app_ref.repository_tabs().next().is_none(),
            "removing active repo_b from Hub should close its tab"
        );
        assert!(app_ref.repository_tab(2, cx).is_none());
        assert!(
            app_ref
                .tab_state
                .workspaces
                .repo_id_for_path(&repo_b_root)
                .is_none(),
            "repo_b should be removed from WorkspaceStore"
        );
    });
}

#[gpui_kit::test]
fn remote_web_bootstrap_restores_desktop_tabs_skips_ssh_and_normalizes_save(
    cx: &mut gpui_kit::TestAppContext,
) {
    use githunk_backend::AsyncPersistenceStore as _;

    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let persistence = std::rc::Rc::new(githunk_backend::MemoryAsyncPersistenceStore::default());
    let web_origin_slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let persistence_for_init = std::rc::Rc::clone(&persistence);
    let origin_for_init = std::rc::Rc::clone(&web_origin_slot);
    let (app, cx) = cx.add_window_view(move |window, cx| {
        let (app, origin) = new_test_web_app(
            "web-test-endpoint",
            std::rc::Rc::clone(&persistence_for_init),
            window,
            cx,
        );
        *origin_for_init.borrow_mut() = Some(origin);
        app
    });
    let web_origin = web_origin_slot
        .borrow()
        .clone()
        .expect("web origin initialized");

    let alpha = PathBuf::from("/srv/repos/alpha");
    let beta = PathBuf::from("/srv/repos/beta");
    let ssh_repo = PathBuf::from("/remote/gamma");
    let ssh_origin = githunk_core::RepoOrigin::Plugin {
        kind: "remote_ssh".to_owned(),
        connection_key: "ssh://dev@example.invalid:22".to_owned(),
        display_name: Some("SSH · dev@example.invalid".to_owned()),
        payload: r#"{"destination":"dev@example.invalid","port":22}"#.to_owned(),
    };

    let mut desktop_store = crate::workspaces::WorkspaceStore::default();
    let id_alpha = desktop_store.record_repository_with_origin(
        githunk_core::RepoOrigin::Local,
        &alpha,
        Some("alpha"),
        githunk_platform::normalize_lexical_path,
    );
    let id_beta = desktop_store.record_repository_with_origin(
        githunk_core::RepoOrigin::Local,
        &beta,
        Some("beta"),
        githunk_platform::normalize_lexical_path,
    );
    let id_ssh = desktop_store.record_repository_with_origin(
        ssh_origin.clone(),
        &ssh_repo,
        Some("gamma"),
        githunk_platform::normalize_lexical_path,
    );
    desktop_store.set_session_tabs(
        vec![id_alpha.clone(), id_beta.clone(), id_ssh.clone()],
        Some(id_beta.clone()),
    );
    let bootstrap_json =
        serde_json::to_string_pretty(&desktop_store).expect("serialize desktop workspaces");

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.apply_remote_bootstrap_state(
                web_origin.clone(),
                None,
                None,
                Some(&bootstrap_json),
                &[],
                window,
                cx,
            );
            app.restore_repositories(cx);
        });
    });

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        let tabs: Vec<_> = app_ref
            .repository_tabs()
            .map(|tab| {
                let t = tab.read(cx);
                (t.id, t.root_repo_path.clone(), t.origin.clone())
            })
            .collect();
        assert_eq!(
            tabs.len(),
            2,
            "Web bootstrap must restore both Desktop local tabs and skip SSH tabs: {tabs:?}"
        );
        assert_eq!(tabs[0].1, alpha);
        assert_eq!(tabs[0].2, web_origin);
        assert_eq!(tabs[1].1, beta);
        assert_eq!(tabs[1].2, web_origin);

        let active = app_ref.active_tab().expect("active restored tab").read(cx);
        assert_eq!(
            active.root_repo_path, beta,
            "active tab from Desktop session must be activated on Web"
        );
        assert!(
            app_ref.tab_state.restored_tabs.contains(&tabs[0].0),
            "inactive restored tab on Web must remain lazy"
        );
    });

    // Saving from Web must normalize `RemoteWeb` entries matching default_origin back to `Local`
    // so the shared server-side `workspaces.json` stays compatible with Desktop.
    app.update(cx, |app, cx| {
        app.tab_state.last_saved_workspaces = None;
        assert!(app.save_workspaces(cx));
    });
    cx.run_until_parked();
    let persisted_json = futures::executor::block_on(persistence.load_workspaces_json())
        .expect("load persisted workspaces JSON")
        .expect("Web save_workspaces must persist JSON to AsyncPersistenceStore");
    let persisted: crate::workspaces::WorkspaceStore =
        serde_json::from_str(&persisted_json).expect("parse persisted workspaces JSON");
    let alpha_entry = persisted
        .repositories()
        .iter()
        .find(|entry| entry.path == alpha)
        .expect("alpha entry preserved");
    let beta_entry = persisted
        .repositories()
        .iter()
        .find(|entry| entry.path == beta)
        .expect("beta entry preserved");
    let ssh_entry = persisted
        .repositories()
        .iter()
        .find(|entry| entry.path == ssh_repo)
        .expect("ssh entry preserved");
    assert_eq!(alpha_entry.origin, githunk_core::RepoOrigin::Local);
    assert_eq!(beta_entry.origin, githunk_core::RepoOrigin::Local);
    assert_eq!(ssh_entry.origin, ssh_origin);
}
