use super::super::*;
use super::*;

#[gpui_kit::test]
fn open_workspace_repositories_opens_all_repos_on_async_remote_backend(
    cx: &mut gpui_kit::TestAppContext,
) {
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

    let one = PathBuf::from("/srv/ws/one");
    let two = PathBuf::from("/srv/ws/two");
    let three = PathBuf::from("/srv/ws/three");

    let ws_id = app.update(cx, |app, cx| {
        for path in [&one, &two, &three] {
            app.tab_state.workspaces.record_repository_with_origin(
                web_origin.clone(),
                path,
                None,
                githunk_platform::normalize_lexical_path,
            );
        }
        let ws_id = app.tab_state.workspaces.create_workspace_with(
            "All Remote".to_owned(),
            crate::workspaces::WorkspaceColor::Blue,
            None,
            vec![one.clone(), two.clone(), three.clone()],
            githunk_platform::normalize_lexical_path,
        );
        app.open_workspace_repositories(&ws_id, cx);
        ws_id
    });
    assert!(!ws_id.is_empty());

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
            3,
            "open_workspace_repositories must open all repositories on async-only remote backends: {tabs:?}"
        );
        assert_eq!(tabs[0].1, one);
        assert_eq!(tabs[1].1, two);
        assert_eq!(tabs[2].1, three);
        assert!(tabs.iter().all(|(_, _, origin)| origin == &web_origin));
        assert_eq!(
            app_ref
                .active_tab()
                .expect("first workspace repo active")
                .read(cx)
                .root_repo_path,
            one
        );
        assert!(app_ref.tab_state.restored_tabs.contains(&tabs[1].0));
        assert!(app_ref.tab_state.restored_tabs.contains(&tabs[2].0));
    });
}

#[gpui_kit::test]
fn open_folder_for_origin_handles_single_repo_multi_repo_and_empty_dir(
    cx: &mut gpui_kit::TestAppContext,
) {
    let unique = format!(
        "githunk-open-folder-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    );
    let root = std::env::temp_dir().join(&unique);
    let empty_dir = root.join("empty");
    let multi_dir = root.join("workspace_root");
    let repo_a = multi_dir.join("repo-a");
    let repo_b = multi_dir.join("repo-b");
    let single_repo = root.join("standalone");
    fs::create_dir_all(&empty_dir).expect("create empty dir");
    fs::create_dir_all(&repo_a).expect("create repo-a dir");
    fs::create_dir_all(&repo_b).expect("create repo-b dir");
    fs::create_dir_all(&single_repo).expect("create standalone dir");

    for dir in [&repo_a, &repo_b, &single_repo] {
        let status = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(dir)
            .status()
            .expect("run git init");
        assert!(
            status.success(),
            "git init should succeed in {}",
            dir.display()
        );
    }

    let (app, cx) = mount_empty(cx);

    // 1. Empty non-git folder -> sets open_error and opens no repository tabs.
    app.update(cx, |app, cx| {
        app.open_folder_for_origin(githunk_core::RepoOrigin::Local, empty_dir.clone(), cx);
    });
    cx.run_until_parked();
    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(
            app_ref.repository_tabs().next().is_none(),
            "empty folder must not open any repository tab"
        );
        assert!(
            app_ref.tab_state.open_error.is_some(),
            "empty folder should surface open_error"
        );
    });

    // 2. Single git repository -> opens directly without creating a workspace.
    app.update(cx, |app, cx| {
        app.open_folder_for_origin(githunk_core::RepoOrigin::Local, single_repo.clone(), cx);
    });
    cx.run_until_parked();
    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert_eq!(app_ref.repository_tabs().count(), 1);
        assert!(
            app_ref.tab_state.workspaces.workspaces().is_empty(),
            "opening a single repo directly must not create a workspace"
        );
        assert!(app_ref.tab_state.open_error.is_none());
    });

    // 3. Multi-repo folder -> creates a workspace and opens first repo active + second lazy.
    app.update(cx, |app, cx| {
        app.open_folder_for_origin(githunk_core::RepoOrigin::Local, multi_dir.clone(), cx);
    });
    cx.run_until_parked();
    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert_eq!(
            app_ref.tab_state.workspaces.workspaces().len(),
            1,
            "multi-repo folder should create a workspace"
        );
        assert_eq!(
            app_ref.repository_tabs().count(),
            3,
            "standalone + two workspace repos should all have tabs"
        );
        let ws_tabs: Vec<_> = app_ref
            .repository_tabs()
            .filter(|tab| {
                tab.read(cx).root_repo_path.starts_with(
                    githunk_platform::canonicalize_path(&multi_dir)
                        .unwrap_or_else(|_| multi_dir.clone()),
                )
            })
            .map(|tab| tab.read(cx).id)
            .collect();
        assert_eq!(ws_tabs.len(), 2);
        assert!(
            app_ref.tab_state.restored_tabs.contains(&ws_tabs[1]),
            "second workspace repo should be opened lazily"
        );
    });

    let _ = fs::remove_dir_all(&root);
}

#[gpui_kit::test]
fn switch_view_on_cache_miss_uses_fast_load_and_cleans_deferred_state(
    cx: &mut gpui_kit::TestAppContext,
) {
    let parent = test_repo();
    let sub_a = test_repo();
    let sub_b = test_repo();
    let parent_path = githunk_platform::canonicalize_path(&parent.path).expect("canonical parent");
    let sub_a_path = githunk_platform::canonicalize_path(&sub_a.path).expect("canonical sub_a");
    let sub_b_path = githunk_platform::canonicalize_path(&sub_b.path).expect("canonical sub_b");

    let (app, cx) = mount_repo(cx, &parent);
    cx.run_until_parked();

    let (tab_id, local_key, stale_snapshot) = with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("active parent tab");
        let tab_ref = tab.read(cx);
        let snap = tab_ref.snapshot.clone().expect("parent snapshot");
        (tab_ref.id, tab_ref.origin.connection_key(), snap)
    });

    // Seed a stale `deferred_working_tree` entry for the parent worktree to verify
    // `switch_view` clears it and removes it from `pending_repositories`.
    app.update(cx, |app, cx| {
        app.tab_state
            .pending_repositories
            .insert((local_key.clone(), stale_snapshot.context.work_dir.clone()));
        app.tab_state
            .deferred_working_tree
            .insert(tab_id, stale_snapshot.clone());

        app.switch_view(tab_id, sub_a_path.clone(), vec![parent_path.clone()], cx);
    });

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert!(
            !app_ref
                .tab_state
                .deferred_working_tree
                .contains_key(&tab_id),
            "switch_view must clear stale deferred_working_tree entry"
        );
        assert!(
            !app_ref
                .tab_state
                .pending_repositories
                .contains(&(local_key.clone(), stale_snapshot.context.work_dir.clone())),
            "switch_view must remove stale pending_repositories entry"
        );
        assert!(
            app_ref
                .tab_state
                .pending_repositories
                .contains(&(local_key.clone(), sub_a_path.clone())),
            "cache-miss switch_view must route through start_repository_load"
        );
    });

    // Rapidly switch from sub_a to sub_b before sub_a completes.
    app.update(cx, |app, cx| {
        app.switch_view(tab_id, sub_b_path.clone(), vec![parent_path.clone()], cx);
    });
    cx.run_until_parked();
    cx.run_until_parked();

    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        let tab = app_ref
            .repository_tab(tab_id, cx)
            .expect("repository tab")
            .read(cx);
        assert_eq!(tab.active_worktree, sub_b_path);
        assert_eq!(tab.parent_stack, vec![parent_path.clone()]);
        assert_eq!(tab.root_repo_path, parent_path);
        assert!(!tab.loading);
        assert!(tab.snapshot.is_some());
        assert!(
            tab.history()
                .is_some_and(|history| !history.commits.is_empty()),
            "fast-loaded submodule view must populate commit history"
        );
    });
}
