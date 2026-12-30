use super::*;

#[cfg(test)]
mod warm_budget_tests {
    use super::select_tabs_to_park;

    #[test]
    fn remote_tabs_use_independent_warm_budget_while_local_budget_remains_zero() {
        let inactive = vec![
            (1, 10, false), // local
            (2, 20, true),  // remote
            (3, 30, true),  // remote
            (4, 15, true),  // remote (oldest)
        ];
        // Local budget 0 parks local tab 1; remote budget 2 keeps tabs 3 & 2 and parks tab 4.
        let parked = select_tabs_to_park(&inactive, 0, 2);
        assert_eq!(parked, vec![1, 4]);
    }

    #[test]
    fn keeps_all_remote_tabs_within_budget() {
        let inactive = vec![(10, 1, true), (11, 2, true), (12, 3, true)];
        assert!(select_tabs_to_park(&inactive, 0, 6).is_empty());
    }
}

#[cfg(test)]
mod drag_scroll_tests {
    use super::horizontal_drag_scroll_delta;

    #[test]
    fn no_scroll_when_tabs_fit_or_cursor_in_middle() {
        assert_eq!(horizontal_drag_scroll_delta(10.0, 0.0, 400.0, 300.0), 0.0);
        assert_eq!(horizontal_drag_scroll_delta(200.0, 0.0, 400.0, 900.0), 0.0);
    }

    #[test]
    fn scrolls_left_and_right_near_or_past_edges() {
        let left_delta = horizontal_drag_scroll_delta(10.0, 0.0, 400.0, 900.0);
        assert!(left_delta > 0.0, "expected positive left scroll delta");
        let past_left = horizontal_drag_scroll_delta(-20.0, 0.0, 400.0, 900.0);
        assert!(
            past_left > left_delta,
            "further past left edge scrolls faster"
        );

        let right_delta = horizontal_drag_scroll_delta(390.0, 0.0, 400.0, 900.0);
        assert!(right_delta < 0.0, "expected negative right scroll delta");
        let past_right = horizontal_drag_scroll_delta(430.0, 0.0, 400.0, 900.0);
        assert!(
            past_right < right_delta,
            "further past right edge scrolls faster"
        );
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod submodule_path_tests {
    use super::AppShell;
    use githunk_core::RepoOrigin;
    use githunk_platform::{AppHost, HostCapabilities};
    use std::path::{Path, PathBuf};

    struct TestLocalSubmoduleHost;

    impl AppHost for TestLocalSubmoduleHost {
        fn capabilities(&self) -> HostCapabilities {
            HostCapabilities::desktop()
        }

        fn normalize_path(&self, path: &Path) -> PathBuf {
            githunk_platform::canonicalize_path(path).unwrap_or_else(|_| path.to_path_buf())
        }

        fn path_exists(&self, path: &Path) -> bool {
            path.exists()
        }

        fn is_dir(&self, path: &Path) -> bool {
            path.is_dir()
        }
    }

    #[test]
    fn resolves_relative_initialized_submodule_and_rejects_invalid_targets() {
        let host = TestLocalSubmoduleHost;
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system time")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "githunk-submodule-path-test-{}-{unique}",
            std::process::id()
        ));
        let worktree = root.join("repo");
        let sub_dir = worktree.join("vendor").join("lib");
        let uninitialized = worktree.join("vendor").join("empty");
        let outside = root.join("outside");
        std::fs::create_dir_all(&sub_dir).expect("create initialized submodule");
        std::fs::write(
            sub_dir.join(".git"),
            "gitdir: ../../.git/modules/vendor/lib\n",
        )
        .expect("write submodule .git");
        std::fs::create_dir_all(&uninitialized).expect("create uninitialized dir");
        std::fs::create_dir_all(&outside).expect("create outside dir");

        let expected = githunk_platform::canonicalize_path(&sub_dir).expect("canonical sub_dir");
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &RepoOrigin::Local,
                &worktree,
                Path::new("vendor/lib"),
            ),
            Some(expected.clone())
        );
        assert_eq!(
            AppShell::resolve_submodule_entry_path(&host, &RepoOrigin::Local, &worktree, &sub_dir,),
            Some(expected)
        );
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &RepoOrigin::Local,
                &worktree,
                Path::new(""),
            ),
            None
        );
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &RepoOrigin::Local,
                &worktree,
                Path::new("vendor/empty"),
            ),
            None
        );
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &RepoOrigin::Local,
                &worktree,
                Path::new("vendor/missing"),
            ),
            None
        );
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &RepoOrigin::Local,
                &worktree,
                Path::new("../outside"),
            ),
            None
        );
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &RepoOrigin::Local,
                &worktree,
                &outside.join("nonexistent"),
            ),
            None
        );

        let remote = RepoOrigin::Plugin {
            kind: "remote_ssh".to_owned(),
            connection_key: "ssh://dev@remote".to_owned(),
            display_name: Some("SSH · dev@remote".to_owned()),
            payload: r#"{"destination":"dev@remote"}"#.to_owned(),
        };
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &remote,
                Path::new("/srv/repo"),
                Path::new("vendor/lib"),
            ),
            Some(PathBuf::from("/srv/repo/vendor/lib"))
        );
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &remote,
                Path::new("/srv/repo"),
                Path::new("/srv/repo/vendor/lib"),
            ),
            Some(PathBuf::from("/srv/repo/vendor/lib"))
        );
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &remote,
                Path::new("/srv/repo"),
                Path::new("/srv/repo"),
            ),
            None
        );
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &remote,
                Path::new("/srv/repo"),
                Path::new("/srv/other/vendor/lib"),
            ),
            None
        );
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &remote,
                Path::new("/srv/repo"),
                Path::new("/srv/repo/../../outside"),
            ),
            None
        );
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &remote,
                Path::new("/srv/repo"),
                Path::new("../outside"),
            ),
            None
        );

        let demo = RepoOrigin::Virtual {
            provider_id: "demo".to_owned(),
            locator: "playground".to_owned(),
            display_name: Some("Demo".to_owned()),
        };
        assert_eq!(
            AppShell::resolve_submodule_entry_path(
                &host,
                &demo,
                Path::new("/demo/githunk-playground"),
                Path::new("/demo/githunk-playground/third_party/gpui-kit"),
            ),
            Some(PathBuf::from(
                "/demo/githunk-playground/third_party/gpui-kit"
            ))
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}
