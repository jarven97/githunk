use super::super::*;

#[test]
fn apply_theme_sets_default_font_size_to_14() {
    use gpui_kit::component::ActiveTheme as _;
    with_test_context("apply_theme_sets_default_font_size_to_14", |cx| {
        cx.update(|cx| {
            gpui_kit::init(cx);
            for preference in [
                crate::settings::ThemePreference::System,
                crate::settings::ThemePreference::Light,
                crate::settings::ThemePreference::Dark,
                crate::settings::ThemePreference::Light,
                crate::settings::ThemePreference::named("Tokyo Night"),
                crate::settings::ThemePreference::Dark,
            ] {
                crate::apply_theme(preference.clone(), None, cx);
                let theme = cx.theme();
                assert_eq!(
                    theme.font_size,
                    gpui_kit::px(14.0),
                    "font_size for {preference:?}"
                );
                assert_eq!(
                    theme.mono_font_size,
                    gpui_kit::px(14.0),
                    "mono_font_size for {preference:?}"
                );
                assert!(
                    theme.colors.scrollbar_thumb.a > 0.25 && theme.colors.scrollbar_thumb.a < 0.6,
                    "scrollbar_thumb should be translucent for {preference:?}, got alpha={}",
                    theme.colors.scrollbar_thumb.a
                );
                assert!(
                    theme.colors.scrollbar_thumb_hover.a > theme.colors.scrollbar_thumb.a
                        && theme.colors.scrollbar_thumb_hover.a < 0.85,
                    "scrollbar_thumb_hover should be slightly deeper yet translucent for {preference:?}, got alpha={}",
                    theme.colors.scrollbar_thumb_hover.a
                );
            }
        });
    });
}

#[test]
fn changed_files_omits_section_dots_and_directory_counts() {
    with_test_context(
        "changed_files_omits_section_dots_and_directory_counts",
        |cx| {
            let mut repo = test_repo();
            let cli = GitCli::default();
            fs::create_dir(repo.path.join("src")).expect("create src directory");
            fs::write(repo.path.join("src/one.rs"), "one\n").expect("write one.rs");
            fs::write(repo.path.join("src/two.rs"), "two\n").expect("write two.rs");
            repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");

            let (_app, cx) = mount_repo(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            assert!(cx.debug_bounds("section-pane-header-unstaged").is_some());
            assert!(cx.debug_bounds("section-pane-header-staged").is_some());
            assert!(cx.update(|window, _| window.try_find("dir:unstaged:src").is_some()));

            let dir_bounds = cx.update(|window, _| window.find("dir:unstaged:src").bounds());
            let has_count_text = cx.update(|window, _| {
                window.try_find_by_label("2").is_some_and(|el| {
                    let b = el.bounds();
                    b.top() >= dir_bounds.top() && b.bottom() <= dir_bounds.bottom()
                })
            });
            assert!(
                !has_count_text,
                "directory row should not display file count inside changed files tree"
            );
        },
    );
}

#[test]
fn conflict_merge_view_fills_center_pane_width() {
    with_test_context("conflict_merge_view_fills_center_pane_width", |cx| {
        let mut repo = test_repo_with_parent();
        let cli = GitCli::default();
        let parent_hex = githunk_git_core::oid_hex(&repo.history.commits[1].oid);

        cli.run(
            &repo.path,
            &["switch", "-c", "feature/conflict-width", &parent_hex],
        )
        .expect("create feature branch");
        fs::write(repo.path.join("notes.txt"), "feature line\n").expect("write feature line");
        cli.run(&repo.path, &["add", "notes.txt"])
            .expect("stage feature line");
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
                "feature conflict",
            ],
            None,
        )
        .expect("commit feature conflict");
        cli.run(&repo.path, &["switch", "main"])
            .expect("switch back to main");
        let merge_output = cli
            .output_unchecked(&repo.path, &["merge", "feature/conflict-width"], None)
            .expect("run conflicting merge");
        assert!(!merge_output.status.success());
        reload_test_repo(&mut repo);

        let (app, cx) = mount_repo_with_root(cx, &repo);
        cx.update(|window, cx| window.render_frame(cx));
        app.update(cx, |app, cx| {
            app.set_conflict_view_mode(crate::settings::ConflictViewMode::TwoPlusOne, cx);
            app.select_path(PathBuf::from("notes.txt"), false, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.render_frame(cx));

        let diff_bounds = cx
            .debug_bounds("diff-view")
            .expect("diff-view should be rendered");
        let conflict_bounds = cx
            .debug_bounds("conflict-workspace-2plus1")
            .or_else(|| cx.debug_bounds("conflict-workspace-3col"))
            .expect("conflict workspace should be rendered");
        assert!(
            diff_bounds.size.width > gpui_kit::px(400.0),
            "diff-view should stretch to fill center pane, got {:?}",
            diff_bounds.size.width
        );
        assert!(
            conflict_bounds.size.width >= diff_bounds.size.width - gpui_kit::px(2.0),
            "conflict workspace width ({:?}) should fill diff-view width ({:?})",
            conflict_bounds.size.width,
            diff_bounds.size.width
        );
    });
}

#[test]
fn selecting_change_and_resolving_submodule_conflict_clears_commit_selection() {
    with_test_context(
        "selecting_change_and_resolving_submodule_conflict_clears_commit_selection",
        |cx| {
            let repo = test_repo_with_parent();
            let commit_oid = repo.history.commits[0].oid;
            let (app, cx) = mount_repo(cx, &repo);

            app.update(cx, |app, cx| {
                let tab = app.active_tab().expect("active tab");
                tab.update(cx, |tab, _| tab.select_commit(commit_oid));
                assert_eq!(tab.read(cx).selected_commit(), Some(commit_oid));

                app.select_path(PathBuf::from("notes.txt"), false, cx);
                assert_eq!(
                    tab.read(cx).selected_commit(),
                    None,
                    "selecting a working tree change should clear commit selection"
                );

                tab.update(cx, |tab, _| tab.select_commit(commit_oid));
                assert_eq!(tab.read(cx).selected_commit(), Some(commit_oid));

                app.resolve_submodule_conflict(
                    PathBuf::from("vendor/sub"),
                    githunk_git_core::SubmoduleConflictResolution::Current,
                    cx,
                );
                assert_eq!(
                    tab.read(cx).selected_commit(),
                    None,
                    "resolving a submodule conflict should clear commit selection"
                );
                assert!(
                    app.file_tree_diff.conflict_advance_after_resolve,
                    "resolving a submodule conflict should arm conflict auto-advance"
                );
            });
            cx.run_until_parked();
        },
    );
}

#[test]
fn discard_and_delete_actions_require_confirmation_dialog() {
    use gpui_kit::component::WindowExt as _;

    with_test_context(
        "discard_and_delete_actions_require_confirmation_dialog",
        |cx| {
            let mut repo = test_repo();
            let cli = GitCli::default();
            fs::write(repo.path.join("notes.txt"), "dirty content\n").expect("modify tracked file");
            fs::write(repo.path.join("extra.txt"), "untracked\n").expect("create untracked file");
            repo.snapshot = load_snapshot(&repo.path, &cli).expect("reload snapshot");

            let (app, cx) = mount_repo_with_root(cx, &repo);
            cx.update(|window, cx| window.render_frame(cx));

            // 1. Discard all opens confirmation dialog without discarding yet.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| app.confirm_discard_all(window, cx));
            });
            assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
            assert_eq!(
                fs::read_to_string(repo.path.join("notes.txt")).unwrap(),
                "dirty content\n"
            );
            cx.update(|window, cx| window.close_dialog(cx));

            // 2. Discard single file opens confirmation dialog without discarding yet.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.confirm_discard_path(PathBuf::from("notes.txt"), window, cx);
                });
            });
            assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
            assert_eq!(
                fs::read_to_string(repo.path.join("notes.txt")).unwrap(),
                "dirty content\n"
            );
            cx.update(|window, cx| window.close_dialog(cx));

            // 3. Delete file opens confirmation dialog without deleting yet.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.confirm_delete_path(PathBuf::from("extra.txt"), window, cx);
                });
            });
            assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
            assert!(repo.path.join("extra.txt").exists());
            cx.update(|window, cx| window.close_dialog(cx));

            // 4. Discard hunk/patch opens confirmation dialog without applying patch yet.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.confirm_discard_patch("dummy patch".to_owned(), window, cx);
                });
            });
            assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
            cx.update(|window, cx| window.close_dialog(cx));
        },
    );
}

#[test]
fn commit_summary_enter_moves_focus_and_multiline_paste_splits_and_amend_and_hook_failure_preserve_draft()
 {
    with_test_context(
        "commit_summary_enter_moves_focus_and_multiline_paste_splits_and_amend_and_hook_failure_preserve_draft",
        |cx| {
            let repo = test_repo();
            let cli = GitCli::default();
            // Create a commit with subject + body so we can verify Amend reverse-split.
            fs::write(repo.path.join("amend-target.txt"), "initial\n").expect("write amend target");
            cli.run(&repo.path, &["add", "amend-target.txt"])
                .expect("stage amend target");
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
                    "feat: previous subject\n\nPrevious body line 1\nPrevious body line 2",
                ],
                None,
            )
            .expect("commit amend target");
            let mut repo = repo;
            reload_test_repo(&mut repo);

            let (app, cx) = mount_repo(cx, &repo);
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(1200.), gpui_kit::px(760.)));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));

            // 1. Pressing Enter in Summary moves focus to Description.
            let summary_focus = with_app(cx, |cx| {
                app.read(cx)
                    .search_inputs
                    .commit_summary_input
                    .read(cx)
                    .focus_handle(cx)
            });
            cx.update(|window, cx| summary_focus.focus(window, cx));
            cx.simulate_input("feat: enter focus");
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            let body_focused = cx.update(|window, cx| {
                app.read(cx)
                    .search_inputs
                    .commit_input
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
            });
            assert!(
                body_focused,
                "pressing Enter in commit summary should move focus to description"
            );
            cx.simulate_input("typed after enter");
            cx.run_until_parked();
            with_app(cx, |cx| {
                let tab = app.read(cx).active_tab().expect("active tab").read(cx);
                assert_eq!(
                    tab.commit_message(),
                    "feat: enter focus\n\ntyped after enter"
                );
            });

            // 2. Multi-line paste into Summary auto-splits into Summary + Description.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.apply_commit_inputs(String::new(), String::new(), false, window, cx);
                });
                let summary_focus = app
                    .read(cx)
                    .search_inputs
                    .commit_summary_input
                    .read(cx)
                    .focus_handle(cx);
                summary_focus.focus(window, cx);
                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                    "fix: pasted title\n\npasted body 1\npasted body 2".to_owned(),
                ));
                window.dispatch_action(Box::new(gpui_kit::component::input::Paste), cx);
            });
            cx.run_until_parked();
            with_app(cx, |cx| {
                let app_ref = app.read(cx);
                assert_eq!(
                    app_ref
                        .search_inputs
                        .commit_summary_input
                        .read(cx)
                        .value()
                        .as_str(),
                    "fix: pasted title"
                );
                assert_eq!(
                    app_ref.search_inputs.commit_input.read(cx).value().as_str(),
                    "pasted body 1\npasted body 2"
                );
                let tab = app_ref.active_tab().expect("active tab").read(cx);
                assert_eq!(
                    tab.commit_message(),
                    "fix: pasted title\n\npasted body 1\npasted body 2"
                );
            });

            // 3. Amend reverse-splits HEAD commit subject and body into Summary + Description.
            let tab_id = with_app(cx, |cx| {
                app.read(cx).active_tab().expect("active tab").read(cx).id
            });
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.apply_commit_inputs(String::new(), String::new(), false, window, cx);
                });
            });
            cx.run_until_parked();
            app.update(cx, |app, cx| app.set_amend(tab_id, true, cx));
            cx.run_until_parked();
            cx.update(|window, cx| window.render_frame(cx));
            with_app(cx, |cx| {
                let app_ref = app.read(cx);
                assert_eq!(
                    app_ref
                        .search_inputs
                        .commit_summary_input
                        .read(cx)
                        .value()
                        .as_str(),
                    "feat: previous subject"
                );
                assert_eq!(
                    app_ref.search_inputs.commit_input.read(cx).value().as_str(),
                    "Previous body line 1\nPrevious body line 2"
                );
            });

            // 4. Hook failure preserves both Summary and Description drafts.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let hooks_dir = repo.path.join(".git").join("hooks");
                fs::create_dir_all(&hooks_dir).expect("create hooks dir");
                let hook_path = hooks_dir.join("pre-commit");
                fs::write(&hook_path, "#!/bin/sh\necho 'hook blocked' >&2\nexit 1\n")
                    .expect("write failing pre-commit hook");
                fs::set_permissions(&hook_path, fs::Permissions::from_mode(0o755))
                    .expect("chmod +x pre-commit hook");

                app.update(cx, |app, cx| app.set_amend(tab_id, false, cx));
                cx.update(|window, cx| {
                    app.update(cx, |app, cx| {
                        app.apply_commit_inputs(
                            "chore: keep draft on failure".to_owned(),
                            "Important body preserved".to_owned(),
                            false,
                            window,
                            cx,
                        );
                    });
                });
                cx.run_until_parked();
                app.update(cx, |app, cx| app.stage_all(cx));
                cx.run_until_parked();
                app.update(cx, |app, cx| app.commit_active(cx));
                cx.run_until_parked();
                cx.update(|window, cx| window.render_frame(cx));

                with_app(cx, |cx| {
                    let app_ref = app.read(cx);
                    let tab = app_ref.active_tab().expect("active tab").read(cx);
                    assert!(tab.error.is_some(), "expected pre-commit hook failure");
                    assert_eq!(
                        tab.commit_message(),
                        "chore: keep draft on failure\n\nImportant body preserved"
                    );
                    assert_eq!(
                        app_ref
                            .search_inputs
                            .commit_summary_input
                            .read(cx)
                            .value()
                            .as_str(),
                        "chore: keep draft on failure"
                    );
                    assert_eq!(
                        app_ref.search_inputs.commit_input.read(cx).value().as_str(),
                        "Important body preserved"
                    );
                });
            }
        },
    );
}

#[test]
fn returning_from_submodule_after_parent_merge_finishes_clears_stale_commit_summary_and_description()
 {
    with_test_context(
        "returning_from_submodule_after_parent_merge_finishes_clears_stale_commit_summary_and_description",
        |cx| {
            let mut repo = test_repo_with_parent();
            let cli = GitCli::default();
            let parent_hex = githunk_git_core::oid_hex(&repo.history.commits[1].oid);

            cli.run(
                &repo.path,
                &[
                    "switch",
                    "-c",
                    "feature/submodule-return-merge",
                    &parent_hex,
                ],
            )
            .expect("create feature branch from parent");
            fs::write(repo.path.join("notes.txt"), "feature conflict line\n")
                .expect("write feature conflict");
            cli.run(&repo.path, &["add", "notes.txt"])
                .expect("stage feature conflict");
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
                    "feature conflict",
                ],
                None,
            )
            .expect("commit feature conflict");
            cli.run(&repo.path, &["switch", "main"])
                .expect("switch back to main");
            let merge_output = cli
                .output_unchecked(
                    &repo.path,
                    &["merge", "feature/submodule-return-merge"],
                    None,
                )
                .expect("run conflicting merge");
            assert!(
                !merge_output.status.success(),
                "expected merge conflict before entering submodule"
            );
            reload_test_repo(&mut repo);

            let (app, cx) = mount_repo(cx, &repo);
            let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));
            app.update(cx, |app, cx| {
                app.prefill_merge_commit_message_if_needed(&tab, false, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            with_app(cx, |cx| {
                let app_ref = app.read(cx);
                let tab_ref = tab.read(cx);
                assert!(tab_ref.merge_head().is_some());
                assert!(
                    !app_ref
                        .search_inputs
                        .commit_summary_input
                        .read(cx)
                        .value()
                        .trim()
                        .is_empty(),
                    "parent merge should prefill commit summary"
                );
                assert!(
                    app_ref
                        .search_inputs
                        .commit_input
                        .read(cx)
                        .value()
                        .contains("notes.txt"),
                    "parent merge should prefill commit description"
                );
            });

            // Enter a submodule while the parent merge is still in progress.
            let parent_worktree = repo.path.clone();
            let submodule_worktree = repo.path.join("vendor/sub");
            assert!(tab.update(cx, |tab, _| {
                tab.begin_context_switch(submodule_worktree.clone(), vec![parent_worktree.clone()])
            }));
            let mut sub_snapshot = repo.snapshot.clone();
            sub_snapshot.context.work_dir = submodule_worktree.clone();
            sub_snapshot.context.git_dir = submodule_worktree.join(".git");
            sub_snapshot.context.parent_stack = vec![parent_worktree.clone()];
            sub_snapshot.merge_head = None;
            sub_snapshot.changes.clear();
            tab.update(cx, |tab, _| tab.apply_snapshot(sub_snapshot));
            cx.update(|window, cx| window.draw(cx).clear(cx));

            // Finish the parent merge before returning to the parent repository.
            fs::write(repo.path.join("notes.txt"), "resolved content\n")
                .expect("resolve parent conflict");
            cli.run(&repo.path, &["add", "notes.txt"])
                .expect("stage resolved conflict");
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
                    "--no-edit",
                ],
                None,
            )
            .expect("complete parent merge");
            reload_test_repo(&mut repo);
            assert!(repo.snapshot.merge_head.is_none());

            // Return to parent repo (first restoring cached snapshot, then applying fresh snapshot).
            assert!(tab.update(cx, |tab, _| {
                tab.begin_context_switch(parent_worktree.clone(), Vec::new())
            }));
            cx.update(|window, cx| window.draw(cx).clear(cx));

            tab.update(cx, |tab, _| tab.apply_snapshot(repo.snapshot.clone()));
            app.update(cx, |app, cx| {
                app.prefill_merge_commit_message_if_needed(&tab, false, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            with_app(cx, |cx| {
                let app_ref = app.read(cx);
                let tab_ref = tab.read(cx);
                assert!(tab_ref.merge_head().is_none());
                assert!(
                    tab_ref.commit_message().is_empty(),
                    "stale merge commit message should be cleared after returning from submodule, got: {:?}",
                    tab_ref.commit_message()
                );
                assert!(
                    app_ref
                        .search_inputs
                        .commit_summary_input
                        .read(cx)
                        .value()
                        .is_empty(),
                    "commit summary input should be cleared"
                );
                assert!(
                    app_ref
                        .search_inputs
                        .commit_input
                        .read(cx)
                        .value()
                        .is_empty(),
                    "commit description input should be cleared"
                );
            });
        },
    );
}

#[test]
fn normal_commit_draft_is_preserved_across_submodule_switch_and_snapshot_refresh() {
    with_test_context(
        "normal_commit_draft_is_preserved_across_submodule_switch_and_snapshot_refresh",
        |cx| {
            let repo = test_repo();
            let (app, cx) = mount_repo(cx, &repo);
            let tab = with_app(cx, |cx| app.read(cx).active_tab().expect("active tab"));

            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.apply_commit_inputs(
                        "feat: keep normal draft".to_owned(),
                        "Manual description stays intact".to_owned(),
                        false,
                        window,
                        cx,
                    );
                });
            });
            cx.run_until_parked();

            let parent_worktree = repo.path.clone();
            let submodule_worktree = repo.path.join("vendor/sub");
            assert!(tab.update(cx, |tab, _| {
                tab.begin_context_switch(submodule_worktree.clone(), vec![parent_worktree.clone()])
            }));
            let mut sub_snapshot = repo.snapshot.clone();
            sub_snapshot.context.work_dir = submodule_worktree.clone();
            sub_snapshot.context.git_dir = submodule_worktree.join(".git");
            sub_snapshot.context.parent_stack = vec![parent_worktree.clone()];
            tab.update(cx, |tab, _| tab.apply_snapshot(sub_snapshot));
            cx.update(|window, cx| window.draw(cx).clear(cx));

            assert!(tab.update(cx, |tab, _| {
                tab.begin_context_switch(parent_worktree.clone(), Vec::new())
            }));
            tab.update(cx, |tab, _| tab.apply_snapshot(repo.snapshot.clone()));
            app.update(cx, |app, cx| {
                app.prefill_merge_commit_message_if_needed(&tab, false, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
            });

            with_app(cx, |cx| {
                let app_ref = app.read(cx);
                let tab_ref = tab.read(cx);
                assert_eq!(
                    tab_ref.commit_message(),
                    "feat: keep normal draft\n\nManual description stays intact"
                );
                assert_eq!(
                    app_ref
                        .search_inputs
                        .commit_summary_input
                        .read(cx)
                        .value()
                        .as_str(),
                    "feat: keep normal draft"
                );
                assert_eq!(
                    app_ref.search_inputs.commit_input.read(cx).value().as_str(),
                    "Manual description stays intact"
                );
            });
        },
    );
}
