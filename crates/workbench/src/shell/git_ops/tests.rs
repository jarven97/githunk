use super::*;

#[cfg(test)]
mod pull_no_tracking_tests {
    use super::default_pull_remote_name;
    use githunk_core::RemoteInfo;

    fn remote(name: &str) -> RemoteInfo {
        RemoteInfo {
            name: name.to_owned(),
            fetch_url: format!("https://example.com/{name}.git"),
            push_url: None,
        }
    }

    #[test]
    fn default_pull_remote_prefers_origin_then_first() {
        assert_eq!(default_pull_remote_name(&[]), None);
        assert_eq!(
            default_pull_remote_name(&[remote("upstream"), remote("fork")]),
            Some("upstream".to_owned())
        );
        assert_eq!(
            default_pull_remote_name(&[remote("upstream"), remote("origin")]),
            Some("origin".to_owned())
        );
    }

    #[test]
    fn format_git_remote_error_appends_localized_hint_only_on_auth_errors() {
        use super::format_git_remote_error;
        use githunk_core::RepoOrigin;

        let non_auth = "fatal: Could not resolve host: github.com";
        assert_eq!(
            format_git_remote_error(non_auth, &RepoOrigin::Local),
            non_auth
        );

        let auth_err = "git@github.com: Permission denied (publickey).";
        let local_msg = format_git_remote_error(auth_err, &RepoOrigin::Local);
        assert!(local_msg.starts_with(auth_err));
        assert!(local_msg.len() > auth_err.len());

        let remote_msg = format_git_remote_error(
            auth_err,
            &RepoOrigin::RemoteWeb {
                endpoint: "https://git.example.com".into(),
            },
        );
        assert!(remote_msg.starts_with(auth_err));
        assert!(remote_msg.len() > auth_err.len());
        assert_ne!(local_msg, remote_msg);
    }

    #[gpui_kit::test]
    fn push_toolbar_operation_preserves_tab_generation_so_active_diff_does_not_stall(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use std::path::PathBuf;

        use githunk_core::{RepoContext, RepoSnapshot};
        use githunk_ui::state::repo_tab::RepoTab;
        use gpui_kit::AppContext as _;

        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });
        let (shell, vcx) = cx.add_window_view(crate::tests::platform_host::new_test_desktop_app);

        let repo_dir = PathBuf::from("/tmp/githunk-push-generation-test");
        let snapshot = RepoSnapshot {
            context: RepoContext {
                work_dir: repo_dir.clone(),
                git_dir: repo_dir.join(".git"),
                common_dir: repo_dir.join(".git"),
                parent_stack: Vec::new(),
            },
            branch: "main".to_owned(),
            head: Some([0x11; 20]),
            branches: vec!["main".into()],
            remote_branches: Vec::new(),
            tags: Vec::new(),
            remotes: Vec::new(),
            remote_url: None,
            branch_tips: vec![("main".into(), [0x11; 20])],
            branch_tip_times: Vec::new(),
            branch_upstreams: Vec::new(),
            tag_tips: Vec::new(),
            merge_head: None,
            cherry_pick_head: None,
            revert_head: None,
            rebase_in_progress: false,
            bisect_in_progress: false,
            changes: Vec::new(),
            stashes: Vec::new(),
            worktrees: Vec::new(),
            submodules: Vec::new(),
            initialized_submodules: Vec::new(),
            refs_fingerprint: 1,
            sidebar_fingerprint: 1,
            remote_and_tag_refs_stamp: None,
        };

        let tab = vcx.update(|_window, cx| {
            let tab = cx.new(|_| {
                let mut tab = RepoTab::new(101, repo_dir.clone());
                tab.apply_snapshot(snapshot);
                tab.session_confirmed = false;
                tab
            });
            shell.update(cx, |app, _| {
                app.tab_state
                    .tabs
                    .push(crate::shell::AppTab::repository(101, tab.clone()));
                app.tab_state.active_tab = Some(app.tab_state.tabs.len() - 1);
            });
            tab
        });

        let gen_before_push = vcx.update(|_, cx| tab.read(cx).generation);
        vcx.update(|_, cx| {
            shell.update(cx, |app, cx| {
                app.run_toolbar_git_operation_with_kind(
                    tab.clone(),
                    Some(githunk_ui::state::ActiveToolbarOperation::Push),
                    "Pushing...".into(),
                    "push".into(),
                    |_, _| Box::pin(async { Ok(()) }),
                    Some("Pushed".into()),
                    cx,
                );
            });
        });

        let gen_during_push = vcx.update(|_, cx| tab.read(cx).generation);
        assert_eq!(
            gen_during_push, gen_before_push,
            "starting Push must not bump tab.generation or drop in-flight diff loads"
        );

        vcx.run_until_parked();
        let gen_after_push = vcx.update(|_, cx| tab.read(cx).generation);
        assert_eq!(
            gen_after_push, gen_before_push,
            "completing Push must keep tab.generation intact during refs-only refresh"
        );
    }

    #[gpui_kit::test]
    fn commit_push_allows_distinct_branch_while_another_push_is_in_flight(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use std::path::PathBuf;

        use githunk_core::{RepoContext, RepoSnapshot};
        use githunk_ui::CommitHistoryAction;
        use githunk_ui::state::repo_tab::RepoTab;
        use gpui_kit::AppContext as _;

        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        });
        let (shell, vcx) = cx.add_window_view(crate::tests::platform_host::new_test_desktop_app);

        let repo_dir = PathBuf::from("/tmp/githunk-multi-branch-push-test");
        let oid = [0x22; 20];
        let snapshot = RepoSnapshot {
            context: RepoContext {
                work_dir: repo_dir.clone(),
                git_dir: repo_dir.join(".git"),
                common_dir: repo_dir.join(".git"),
                parent_stack: Vec::new(),
            },
            branch: "main".to_owned(),
            head: Some(oid),
            branches: vec!["main".into(), "feature".into()],
            remote_branches: Vec::new(),
            tags: Vec::new(),
            remotes: Vec::new(),
            remote_url: None,
            branch_tips: vec![("main".into(), oid), ("feature".into(), oid)],
            branch_tip_times: Vec::new(),
            branch_upstreams: Vec::new(),
            tag_tips: Vec::new(),
            merge_head: None,
            cherry_pick_head: None,
            revert_head: None,
            rebase_in_progress: false,
            bisect_in_progress: false,
            changes: Vec::new(),
            stashes: Vec::new(),
            worktrees: Vec::new(),
            submodules: Vec::new(),
            initialized_submodules: Vec::new(),
            refs_fingerprint: 1,
            sidebar_fingerprint: 1,
            remote_and_tag_refs_stamp: None,
        };

        let tab = vcx.update(|_window, cx| {
            let tab = cx.new(|_| {
                let mut tab = RepoTab::new(102, repo_dir.clone());
                tab.apply_snapshot(snapshot);
                tab.session_confirmed = false;
                tab
            });
            shell.update(cx, |app, _| {
                app.tab_state
                    .tabs
                    .push(crate::shell::AppTab::repository(102, tab.clone()));
                app.tab_state.active_tab = Some(app.tab_state.tabs.len() - 1);
            });
            tab
        });

        // Simulate an already in-flight push on `main`.
        let main_push_id = vcx.update(|_, cx| {
            tab.update(cx, |tab, _| {
                tab.begin_push(RepoTab::push_branch_key("main"), "Pushing...".into())
                    .expect("main push started")
            })
        });

        // Duplicate push of `main` and non-push operations must be rejected.
        let duplicate_started = vcx.update(|_, cx| {
            shell.update(cx, |app, cx| {
                app.run_commit_operation(
                    tab.clone(),
                    oid,
                    CommitHistoryAction::PushBranch {
                        remote: "origin".into(),
                        local_branch: "main".into(),
                        remote_branch: "main".into(),
                    },
                    cx,
                )
            })
        });
        assert!(!duplicate_started);

        let pull_started = vcx.update(|_, cx| {
            shell.update(cx, |app, cx| {
                app.run_commit_operation(tab.clone(), oid, CommitHistoryAction::Pull, cx)
            })
        });
        assert!(!pull_started);

        // Pushing a different branch (`feature`) must be accepted immediately.
        let feature_started = vcx.update(|_, cx| {
            shell.update(cx, |app, cx| {
                app.run_commit_operation(
                    tab.clone(),
                    oid,
                    CommitHistoryAction::PushBranch {
                        remote: "origin".into(),
                        local_branch: "feature".into(),
                        remote_branch: "feature".into(),
                    },
                    cx,
                )
            })
        });
        assert!(feature_started);
        let count_during = vcx.update(|_, cx| tab.read(cx).in_flight_push_count());
        assert_eq!(count_during, 2);

        // Once the `feature` push finishes, `main` remains tracked in flight.
        vcx.run_until_parked();
        vcx.update(|_, cx| {
            let tab = tab.read(cx);
            assert!(tab.has_in_flight_push(main_push_id));
            assert_eq!(tab.in_flight_push_count(), 1);
            assert!(tab.is_pushing());
        });
    }
}
