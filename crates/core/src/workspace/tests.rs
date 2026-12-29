use super::*;
use std::path::Path;

#[test]
fn visible_hub_repository_paths_skips_collapsed_workspaces_when_grouped() {
    let mut store = WorkspaceStore::default();
    let repo_a = PathBuf::from("/tmp/githunk-vis-a");
    let repo_b = PathBuf::from("/tmp/githunk-vis-b");
    let repo_u = PathBuf::from("/tmp/githunk-vis-u");
    let ws_a = store.create_workspace(
        "Alpha".into(),
        WorkspaceColor::Blue,
        None,
        vec![repo_a.clone()],
    );
    let _ws_b = store.create_workspace(
        "Beta".into(),
        WorkspaceColor::Green,
        None,
        vec![repo_b.clone()],
    );
    store.ensure_repository(&repo_u);

    assert!(store.should_group());
    assert_eq!(store.visible_hub_repository_paths().len(), 3);

    assert!(store.toggle_home_collapsed(&ws_a));
    let visible = store.visible_hub_repository_paths();
    assert!(!visible.contains(&repo_a));
    assert!(visible.contains(&repo_b));
    assert!(visible.contains(&repo_u));

    assert!(store.toggle_home_collapsed(&ws_a));
    assert!(store.visible_hub_repository_paths().contains(&repo_a));
}

#[test]
fn hub_display_order_matches_exact_hub_section_order() {
    let mut store = WorkspaceStore::default();
    let repo_u = PathBuf::from("/tmp/githunk-order-u");
    let repo_b1 = PathBuf::from("/tmp/githunk-order-b1");
    let repo_a1 = PathBuf::from("/tmp/githunk-order-a1");
    let repo_a2 = PathBuf::from("/tmp/githunk-order-a2");
    let repo_b2 = PathBuf::from("/tmp/githunk-order-b2");

    store.ensure_repository(&repo_u);
    store.ensure_repository(&repo_b1);
    store.ensure_repository(&repo_a1);
    store.ensure_repository(&repo_b2);
    store.ensure_repository(&repo_a2);

    let ws_a = store.create_workspace(
        "Alpha".into(),
        WorkspaceColor::Blue,
        None,
        vec![repo_a1.clone(), repo_a2.clone()],
    );
    let _ws_b = store.create_workspace(
        "Beta".into(),
        WorkspaceColor::Green,
        None,
        vec![repo_b1.clone(), repo_b2.clone()],
    );

    let expected = vec![repo_a1, repo_a2, repo_b1, repo_b2, repo_u];
    assert!(store.should_group());
    assert_eq!(store.hub_display_order_repository_paths(), expected);

    assert!(store.toggle_home_collapsed(&ws_a));
    assert_eq!(store.hub_display_order_repository_paths(), expected);
}

#[test]
fn should_group_only_with_two_or_more_workspaces() {
    let mut store = WorkspaceStore::default();
    assert!(!store.should_group());

    store.create_workspace("Work".into(), WorkspaceColor::Blue, None, vec![]);
    assert!(!store.should_group());

    store.create_workspace("Personal".into(), WorkspaceColor::Green, None, vec![]);
    assert!(store.should_group());
}

#[test]
fn open_or_create_for_folder_reuses_existing_workspace_and_merges_repos() {
    let mut store = WorkspaceStore::default();
    let root = PathBuf::from("/tmp/ws-alpha");
    let repo_a = PathBuf::from("/tmp/ws-alpha/repo-a");
    let repo_b = PathBuf::from("/tmp/ws-alpha/repo-b");

    let (id1, created1) = store.open_or_create_for_folder(&root, std::slice::from_ref(&repo_a));
    assert!(created1);
    assert_eq!(store.workspaces().len(), 1);
    assert_eq!(store.get(&id1).unwrap().name, "ws-alpha");

    let (id2, created2) = store.open_or_create_for_folder(&root, &[repo_a.clone(), repo_b.clone()]);
    assert!(!created2);
    assert_eq!(id1, id2);
    assert_eq!(store.workspaces().len(), 1);
    assert_eq!(
        store.workspace_repo_paths(store.get(&id1).unwrap()),
        vec![repo_a, repo_b]
    );
}

#[test]
fn assign_repo_moves_membership_exclusively_and_groups_correctly() {
    let mut store = WorkspaceStore::default();
    let repo1 = PathBuf::from("/repos/one");
    let repo2 = PathBuf::from("/repos/two");
    let repo3 = PathBuf::from("/repos/three");

    let ws_a = store.create_workspace(
        "Alpha".into(),
        WorkspaceColor::Blue,
        None,
        vec![repo1.clone()],
    );
    let ws_b = store.create_workspace(
        "Beta".into(),
        WorkspaceColor::Red,
        None,
        vec![repo2.clone()],
    );

    assert!(store.assign_repo(&repo1, Some(&ws_b)));
    assert!(store.get(&ws_a).unwrap().repositories.is_empty());
    assert_eq!(
        store.workspace_repo_paths(store.get(&ws_b).unwrap()),
        vec![repo2.clone(), repo1.clone()]
    );

    let grouped = store.group_repositories(&[repo1.clone(), repo2.clone(), repo3.clone()]);
    assert_eq!(grouped.groups.len(), 2);
    assert_eq!(grouped.groups[1].repositories, vec![repo2, repo1]);
    assert_eq!(grouped.ungrouped, vec![repo3]);
}

#[test]
fn short_ids_have_compact_hex_format_and_are_unique() {
    let mut store = WorkspaceStore::default();
    let mut repo_ids = std::collections::HashSet::new();
    for i in 0..32 {
        let id = store.ensure_repository(&PathBuf::from(format!("/tmp/short-repo-{i}")));
        assert!(
            id.starts_with("r_") && id.len() == 10,
            "unexpected repo id: {id}"
        );
        assert!(
            id[2..]
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert!(repo_ids.insert(id));
    }
    let ws_id = store.create_workspace("Short".into(), WorkspaceColor::Blue, None, vec![]);
    assert!(
        ws_id.starts_with("ws_") && ws_id.len() == 11,
        "unexpected ws id: {ws_id}"
    );
    assert!(
        ws_id[3..]
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
}

#[test]
fn open_or_create_for_folder_preserves_existing_workspace_assignments() {
    let mut store = WorkspaceStore::default();
    let shared = PathBuf::from("/tmp/ws-shared/repo-shared");
    let fresh = PathBuf::from("/tmp/ws-shared/repo-fresh");
    let existing_ws = store.create_workspace(
        "Existing".into(),
        WorkspaceColor::Green,
        None,
        vec![shared.clone()],
    );

    let (new_ws, created) = store.open_or_create_for_folder(
        Path::new("/tmp/ws-shared"),
        &[shared.clone(), fresh.clone()],
    );
    assert!(created);
    assert_eq!(
        store.workspace_repo_paths(store.get(&existing_ws).unwrap()),
        vec![shared]
    );
    assert_eq!(
        store.workspace_repo_paths(store.get(&new_ws).unwrap()),
        vec![fresh]
    );
}

#[test]
fn last_fetched_at_round_trips_and_guards_against_clock_rollback() {
    let mut store = WorkspaceStore::default();
    let repo = PathBuf::from("/tmp/fetch-ts-repo");
    let id = store.record_repository(&repo, None);

    assert_eq!(store.repo_id_for_path(&repo), Some(id.as_str()));
    assert_eq!(store.last_fetched_at(&id), None);
    assert!(store.is_fetch_due(&id, 1_000, 300));

    assert!(store.record_fetch_timestamp(&id, 1_000));
    assert!(!store.record_fetch_timestamp(&id, 1_000));
    assert_eq!(store.last_fetched_at(&id), Some(1_000));
    assert!(!store.is_fetch_due(&id, 1_200, 300));
    assert!(store.is_fetch_due(&id, 1_300, 300));
    assert!(store.is_fetch_due(&id, 900, 300));

    let json = serde_json::to_string(&store).expect("serialize store");
    let decoded: WorkspaceStore = serde_json::from_str(&json).expect("deserialize store");
    assert_eq!(decoded.last_fetched_at(&id), Some(1_000));
}

fn abs_test_path(unix_path: &str) -> PathBuf {
    #[cfg(windows)]
    {
        let trimmed = unix_path.trim_start_matches('/');
        PathBuf::from(format!("C:\\{}", trimmed.replace('/', "\\")))
    }
    #[cfg(not(windows))]
    {
        PathBuf::from(unix_path)
    }
}

#[test]
fn mixed_local_and_ssh_origins_do_not_collide_on_identical_paths() {
    let mut store = WorkspaceStore::default();
    let shared_path = abs_test_path("/srv/code/githunk");
    let ssh_origin = RepoOrigin::Plugin {
        kind: "remote_ssh".to_owned(),
        connection_key: "ssh://devbox:2222".to_owned(),
        display_name: Some("SSH · devbox".to_owned()),
        payload: r#"{"destination":"devbox","port":2222}"#.to_owned(),
    };

    let local_id = store.ensure_repository(&shared_path);
    let ssh_id =
        store.ensure_repository_with_origin(ssh_origin.clone(), &shared_path, Path::to_path_buf);
    assert_ne!(local_id, ssh_id);
    assert_eq!(
        store.repo_id_for_path(&shared_path),
        Some(local_id.as_str())
    );
    assert_eq!(
        store.repo_id_for_origin_and_path_with(&ssh_origin, &shared_path, Path::to_path_buf),
        Some(ssh_id.as_str())
    );

    let json = serde_json::to_string(&store).expect("serialize mixed store");
    assert!(!json.contains("Local"));
    assert!(json.contains("devbox"));

    let mut decoded: WorkspaceStore = serde_json::from_str(&json).expect("deserialize");
    decoded.normalize_identity();
    assert_eq!(decoded.repositories().len(), 2);
    assert_eq!(
        decoded.repo_entry(&local_id).unwrap().origin,
        RepoOrigin::Local
    );
    assert_eq!(decoded.repo_entry(&ssh_id).unwrap().origin, ssh_origin);
}

#[test]
fn legacy_workspaces_json_without_origin_defaults_to_local() {
    let legacy_path = abs_test_path("/tmp/legacy");
    let legacy = serde_json::json!({
        "version": 1,
        "repositories": [{"id": "r_12345678", "path": legacy_path}],
        "workspaces": [],
        "tabs": ["r_12345678"],
        "active_tab_id": "r_12345678",
    })
    .to_string();
    let mut store: WorkspaceStore = serde_json::from_str(&legacy).expect("parse legacy json");
    store.normalize_identity();
    let entry = store.repo_entry("r_12345678").expect("entry exists");
    assert_eq!(entry.origin, RepoOrigin::Local);
    assert!(entry.origin.is_local());
    assert_eq!(entry.origin.connection_key(), "local");
    assert_eq!(entry.origin.short_badge_label(), None);
}

#[test]
fn pure_git_types_helpers_classify_urls_scopes_and_stderr() {
    use crate::ops::*;

    assert_eq!(
        infer_repo_name_from_url("git@github.com:org/githunk.git"),
        Some("githunk".to_owned())
    );
    assert_eq!(
        infer_repo_name_from_url("https://host/a/b/"),
        Some("b".to_owned())
    );
    assert_eq!(infer_repo_name_from_url(".."), None);

    let scope = WatchScope::WORKTREE_FILES.union(WatchScope::REFS_OR_HEAD);
    assert!(scope.contains(WatchScope::WORKTREE_FILES));
    assert!(!scope.is_worktree_files_only());
    assert!(WatchScope::ALL.contains(scope));

    assert!(is_push_rejected_non_fast_forward_stderr(
        "error: failed to push (fetch first)"
    ));
    assert!(is_pull_no_tracking_information_stderr(
        "There is no tracking information for the current branch."
    ));
    assert!(error_mentions_git_lfs_stderr("git-lfs: command not found"));
    assert!(is_push_no_upstream_branch_stderr(
        "fatal: The current branch feat has no upstream branch."
    ));
    assert!(is_push_upstream_branch_mismatch_stderr(
        "fatal: The upstream branch of your current branch does not match"
    ));
    assert_eq!(
        classify_worktree_removal_blocker_stderr(
            "fatal: '/tmp/wt' contains modified or untracked files, use --force to delete it"
        ),
        Some(WorktreeRemovalBlocker::Changes)
    );
}

#[test]
fn remove_repository_with_origin_preserves_other_origins_at_same_path() {
    let shared_path = Path::new("/shared/repo");
    let ssh_origin = RepoOrigin::Plugin {
        kind: "remote_ssh".to_owned(),
        connection_key: "ssh://dev@buildbox".to_owned(),
        display_name: Some("SSH · dev@buildbox".to_owned()),
        payload: r#"{"destination":"dev@buildbox"}"#.to_owned(),
    };
    let mut store = WorkspaceStore::default();
    let local_id = store
        .record_repository_with_origin(RepoOrigin::Local, shared_path, None, |p| p.to_path_buf());
    let ssh_id = store
        .record_repository_with_origin(ssh_origin.clone(), shared_path, None, |p| p.to_path_buf());
    let ws_id = store.create_workspace(
        "Mixed".into(),
        WorkspaceColor::Blue,
        None,
        vec![shared_path.to_path_buf()],
    );
    store
        .workspaces
        .iter_mut()
        .find(|ws| ws.id == ws_id)
        .unwrap()
        .repositories
        .push(ssh_id.clone());
    store.set_session_tabs(vec![local_id.clone(), ssh_id.clone()], Some(ssh_id.clone()));

    store.remove_repository_with_origin(&RepoOrigin::Local, shared_path, |p| p.to_path_buf());
    assert!(store.repo_entry(&local_id).is_none());
    let ssh_entry = store.repo_entry(&ssh_id).expect("ssh entry must remain");
    assert_eq!(ssh_entry.origin, ssh_origin);
    assert_eq!(store.tabs(), std::slice::from_ref(&ssh_id));
    assert_eq!(store.active_tab_id(), Some(ssh_id.as_str()));
    assert_eq!(
        store.get(&ws_id).unwrap().repositories,
        std::slice::from_ref(&ssh_id)
    );

    store.remove_repository_with_origin(&ssh_origin, shared_path, |p| p.to_path_buf());
    assert!(store.repo_entry(&ssh_id).is_none());
    assert!(store.tabs().is_empty());
    assert_eq!(store.active_tab_id(), None);
    assert!(store.get(&ws_id).unwrap().repositories.is_empty());
    assert_eq!(WorkspaceColor::from_hex("#中中"), None);
    assert_eq!(
        WorkspaceColor::from_hex("#112233"),
        Some(WorkspaceColor::Custom(0x11, 0x22, 0x33))
    );
}

#[test]
fn open_or_create_for_folder_with_origin_isolates_local_and_remote_same_path() {
    let mut store = WorkspaceStore::default();
    let root = abs_test_path("/srv/projects");
    let repo_a = abs_test_path("/srv/projects/repo-a");
    let repo_b = abs_test_path("/srv/projects/repo-b");
    let ssh_origin = RepoOrigin::Plugin {
        kind: "remote_ssh".to_owned(),
        connection_key: "ssh://dev@buildbox:2222".to_owned(),
        display_name: Some("SSH · dev@buildbox".to_owned()),
        payload: r#"{"destination":"dev@buildbox","port":2222}"#.to_owned(),
    };

    let (local_ws_id, local_created) = store.open_or_create_for_folder_with_origin(
        RepoOrigin::Local,
        &root,
        std::slice::from_ref(&repo_a),
        Path::to_path_buf,
    );
    assert!(local_created);

    let (remote_ws_id, remote_created) = store.open_or_create_for_folder_with_origin(
        ssh_origin.clone(),
        &root,
        &[repo_a.clone(), repo_b.clone()],
        |p| PathBuf::from(format!("/should-not-canonicalize{}", p.display())),
    );
    assert!(remote_created);
    assert_ne!(local_ws_id, remote_ws_id);
    assert_eq!(store.workspaces().len(), 2);

    let remote_ws = store.get(&remote_ws_id).expect("remote workspace");
    assert_eq!(remote_ws.origin, ssh_origin);
    assert_eq!(remote_ws.root_path.as_deref(), Some(root.as_path()));
    assert_eq!(remote_ws.repositories.len(), 2);
    for repo_id in &remote_ws.repositories {
        let entry = store.repo_entry(repo_id).expect("remote repo entry");
        assert_eq!(entry.origin, ssh_origin);
        assert_eq!(
            store
                .workspace_for_repo_id(repo_id)
                .map(|ws| ws.id.as_str()),
            Some(remote_ws_id.as_str())
        );
    }

    // Re-opening same remote folder merges into existing remote workspace.
    let repo_c = abs_test_path("/srv/projects/repo-c");
    let (remote_ws_id_2, remote_created_2) = store.open_or_create_for_folder_with_origin(
        ssh_origin.clone(),
        &root,
        &[repo_a.clone(), repo_c.clone()],
        Path::to_path_buf,
    );
    assert!(!remote_created_2);
    assert_eq!(remote_ws_id_2, remote_ws_id);
    assert_eq!(store.get(&remote_ws_id).unwrap().repositories.len(), 3);

    // Round-trip serialization preserves remote origin and does not canonicalize remote root_path.
    let json = serde_json::to_string(&store).expect("serialize store");
    let mut decoded: WorkspaceStore = serde_json::from_str(&json).expect("deserialize store");
    let canonical_root = abs_test_path("/canonical/srv/projects");
    decoded.normalize_with(|p| {
        if p == root.as_path() {
            canonical_root.clone()
        } else {
            p.to_path_buf()
        }
    });
    let decoded_local = decoded.get(&local_ws_id).unwrap();
    let decoded_remote = decoded.get(&remote_ws_id).unwrap();
    assert_eq!(
        decoded_local.root_path.as_deref(),
        Some(canonical_root.as_path())
    );
    assert_eq!(decoded_remote.root_path.as_deref(), Some(root.as_path()));
    assert_eq!(decoded_remote.origin, ssh_origin);
}

#[test]
fn assign_repo_id_to_named_workspace_creates_and_reuses_group_without_overwriting() {
    let mut store = WorkspaceStore::default();
    let gh_origin_a = RepoOrigin::Virtual {
        provider_id: "forge-vfs".to_owned(),
        locator: "github/github.com/org/a".to_owned(),
        display_name: None,
    };
    let gh_origin_b = RepoOrigin::Virtual {
        provider_id: "forge-vfs".to_owned(),
        locator: "github/github.com/org/b".to_owned(),
        display_name: None,
    };
    let id_a = store.record_repository_with_origin(
        gh_origin_a,
        Path::new("/forge/github/org/a"),
        None,
        Path::to_path_buf,
    );
    let id_b = store.record_repository_with_origin(
        gh_origin_b,
        Path::new("/forge/github/org/b"),
        None,
        Path::to_path_buf,
    );

    assert!(store.assign_repo_id_to_named_workspace(&id_a, "GitHub", WorkspaceColor::Purple));
    assert_eq!(store.workspaces().len(), 1);
    assert_eq!(store.workspaces()[0].name, "GitHub");
    assert_eq!(
        store
            .workspace_for_repo_id(&id_a)
            .map(|ws| ws.name.as_str()),
        Some("GitHub")
    );

    // Second repo reuses existing GitHub group (case-insensitive).
    assert!(store.assign_repo_id_to_named_workspace(&id_b, "github", WorkspaceColor::Purple));
    assert_eq!(store.workspaces().len(), 1);
    assert_eq!(store.workspaces()[0].repositories.len(), 2);

    // Already assigned repo is not overwritten.
    assert!(!store.assign_repo_id_to_named_workspace(&id_a, "GitLab", WorkspaceColor::Orange));
    assert_eq!(
        store
            .workspace_for_repo_id(&id_a)
            .map(|ws| ws.name.as_str()),
        Some("GitHub")
    );
}
