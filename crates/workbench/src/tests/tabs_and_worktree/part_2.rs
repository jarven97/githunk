use super::super::*;

#[gpui_kit::test]
fn watcher_scoped_refresh_does_not_trigger_titlebar_progress(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);
    app.update(cx, |app, cx| {
        app.open_repository(repo.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active repository tab");
        app.refresh_tab_scoped(
            tab.clone(),
            githunk_git_core::WatchScope::WORKTREE_FILES,
            false,
            cx,
        );
        let tab_ref = tab.read(cx);
        assert!(tab_ref.refreshing);
        assert!(!tab_ref.manual_refreshing);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));

    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());
    app.read_with(cx, |app, cx| {
        assert!(!app.pet_controller.read(cx).runtime.is_busy);
    });

    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());
    app.read_with(cx, |app, cx| {
        assert!(!app.pet_controller.read(cx).runtime.is_busy);
    });
}

#[gpui_kit::test]
fn status_bar_pet_tracks_active_tab_busy_state_across_switches(cx: &mut gpui_kit::TestAppContext) {
    let repo1 = test_repo();
    let repo2 = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);
    app.update(cx, |app, cx| {
        app.open_repository(repo1.path.clone(), cx);
        app.open_repository(repo2.path.clone(), cx);
    });
    cx.run_until_parked();

    let (tab1_index, tab2_index, tab1_id) = app.update(cx, |app, cx| {
        let repo_indices: Vec<usize> = app
            .tab_state
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(ix, tab)| tab.repository.as_ref().map(|_| ix))
            .collect();
        assert_eq!(repo_indices.len(), 2, "expected two open repository tabs");
        let tab1_index = repo_indices[0];
        let tab2_index = repo_indices[1];
        app.activate_app_tab(tab1_index, cx);
        let tab1_id = app.active_tab().expect("tab1 active").read(cx).id;
        (tab1_index, tab2_index, tab1_id)
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    assert!(cx.debug_bounds("status-bar-pet-slot").is_some());
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());

    app.update(cx, |app, cx| {
        let tab1 = app.repository_tab(tab1_id, cx).expect("tab1");
        tab1.update(cx, |tab, cx| {
            tab.busy = Some("Pulling…".to_owned());
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        let rt = &app.pet_controller.read(cx).runtime;
        assert!(rt.is_busy);
        assert_eq!(rt.motion, githunk_pet::PetMotion::Busy);
    });

    // Switching to an idle tab clears busy motion for the active view.
    app.update(cx, |app, cx| app.activate_app_tab(tab2_index, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        let rt = &app.pet_controller.read(cx).runtime;
        assert!(!rt.is_busy);
        assert_ne!(rt.motion, githunk_pet::PetMotion::Busy);
    });

    // Switching back resumes busy motion because tab1 is still busy.
    app.update(cx, |app, cx| app.activate_app_tab(tab1_index, cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        let rt = &app.pet_controller.read(cx).runtime;
        assert!(rt.is_busy);
        assert_eq!(rt.motion, githunk_pet::PetMotion::Busy);
    });
}

#[gpui_kit::test]
fn titlebar_nprogress_tracks_repository_loading_stages(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);

    // 1. Opening a repository immediately activates pet busy motion while `tab.loading` is true.
    app.update(cx, |app, cx| {
        app.open_repository(repo.path.clone(), cx);
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        let rt = &app.pet_controller.read(cx).runtime;
        assert!(rt.is_busy);
        assert_eq!(rt.motion, githunk_pet::PetMotion::Busy);
    });

    // Once initial load settles, pet returns to non-busy state.
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        assert!(!app.pet_controller.read(cx).runtime.is_busy);
    });

    // 2. Head-only bootstrap (working_tree_loading + local/remote refs loading) keeps busy active
    // until all three concurrent scans finish.
    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.apply_head_only_snapshot(repo.snapshot.clone());
            assert!(tab.shows_titlebar_progress());
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        assert!(app.pet_controller.read(cx).runtime.is_busy);
    });

    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.finish_working_tree_load();
            tab.finish_local_refs_load();
            assert!(
                tab.shows_titlebar_progress(),
                "progress stays active while remote refs are still loading"
            );
            tab.finish_remote_refs_load();
            assert!(!tab.shows_titlebar_progress());
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        assert!(!app.pet_controller.read(cx).runtime.is_busy);
    });

    // 3. Full-repo file tree scan (`repo_files_loading`) activates pet busy motion.
    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.set_repo_files_loading(true);
            assert!(tab.shows_titlebar_progress());
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        assert!(app.pet_controller.read(cx).runtime.is_busy);
    });

    app.update(cx, |app, cx| {
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, cx| {
            tab.set_repo_files_loading(false);
            assert!(!tab.shows_titlebar_progress());
            cx.notify();
        });
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        assert!(!app.pet_controller.read(cx).runtime.is_busy);
    });
}

#[gpui_kit::test]
fn branch_switch_keeps_titlebar_progress_continuous_without_restarting(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    let cli = GitCli::default();
    cli.run(&repo.path, &["branch", "feature/progress-once"])
        .unwrap();
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let (app, cx) = cx.add_window_view(crate::platform_host::new_test_desktop_app);
    app.update(cx, |app, cx| {
        app.open_repository(repo.path.clone(), cx);
    });
    cx.run_until_parked();

    let tab = cx.read(|cx| app.read(cx).active_tab().expect("active tab"));
    let _tab_id = cx.read(|cx| tab.read(cx).id);

    // Ensure progress is idle before switching branches.
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.background_executor
        .advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("titlebar-nprogress-bar").is_none());

    // Start branch switch: `tab.busy` activates progress.
    app.update(cx, |app, cx| {
        app.switch_branch("feature/progress-once".to_owned(), cx);
    });
    assert!(
        cx.read(|cx| tab.read(cx).shows_titlebar_progress()),
        "switch_branch must immediately activate titlebar progress"
    );
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        let rt = &app.pet_controller.read(cx).runtime;
        assert!(rt.is_busy);
        assert_eq!(rt.motion, githunk_pet::PetMotion::Busy);
    });

    // When `refresh_tab` runs right after an operation finishes, it must keep
    // `shows_titlebar_progress()` active (no false gap before history reload).
    app.update(cx, |app, cx| {
        tab.update(cx, |tab, _| {
            tab.busy = None;
        });
        app.refresh_tab(tab.clone(), cx);
    });
    assert!(
        cx.read(|cx| tab.read(cx).shows_titlebar_progress()),
        "post-operation refresh_tab must keep busy state continuous"
    );
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        let rt = &app.pet_controller.read(cx).runtime;
        assert!(rt.is_busy);
        assert_eq!(rt.motion, githunk_pet::PetMotion::Busy);
    });

    cx.run_until_parked();
}

#[gpui_kit::test]
fn auto_refresh_setting_updates_persists_and_restarts_timer(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let settings_path = std::env::temp_dir().join(format!(
        "githunk-auto-refresh-ui-{}-{}.json",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    app.update(cx, |app, cx| {
        app.settings_form.settings_path = Some(settings_path.clone());
        app.open_settings(cx);
    });
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(2200.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    let gen_initial = cx.read(|cx| app.read(cx).watcher.auto_refresh_generation);
    cx.update(|window, cx| window.click("settings-auto-refresh-5m", cx));
    cx.run_until_parked();
    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert_eq!(
            app_ref.settings_form.settings.auto_refresh_interval_secs,
            Some(300)
        );
        assert!(app_ref.watcher.auto_refresh_generation > gen_initial);
    });
    assert_eq!(
        crate::settings::AppSettings::load(&settings_path).auto_refresh_interval_secs,
        Some(300)
    );

    let gen_after_5m = cx.read(|cx| app.read(cx).watcher.auto_refresh_generation);
    cx.update(|window, cx| window.click("settings-auto-refresh-off", cx));
    cx.run_until_parked();
    with_app(cx, |cx| {
        let app_ref = app.read(cx);
        assert_eq!(
            app_ref.settings_form.settings.auto_refresh_interval_secs,
            None
        );
        assert!(app_ref.watcher.auto_refresh_generation > gen_after_5m);
    });
    assert_eq!(
        crate::settings::AppSettings::load(&settings_path).auto_refresh_interval_secs,
        None
    );

    fs::remove_file(settings_path).expect("remove auto refresh settings fixture");
}

#[gpui_kit::test]
fn auto_refresh_tick_skips_when_disabled_or_busy_and_refreshes_external_changes(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);

    // 1. Disabled => returns false.
    app.update(cx, |app, cx| {
        app.settings_form.settings.auto_refresh_interval_secs = None;
        assert!(!app.trigger_auto_refresh_tick(cx));
    });

    // 2. Busy => returns false.
    app.update(cx, |app, cx| {
        app.settings_form.settings.auto_refresh_interval_secs = Some(60);
        let tab = app.active_tab().expect("active tab");
        tab.update(cx, |tab, _| tab.busy = Some("Working…".into()));
        assert!(!app.trigger_auto_refresh_tick(cx));
        tab.update(cx, |tab, _| {
            tab.busy = None;
            tab.notice = Some("keep-notice".into());
        });
    });

    // 3. Enabled & idle => silently picks up external changes without disturbing notice/progress.
    fs::write(repo.path.join("auto_refreshed.txt"), "hello\n").unwrap();
    app.update(cx, |app, cx| {
        assert!(app.trigger_auto_refresh_tick(cx));
    });
    cx.run_until_parked();

    with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("active tab").read(cx);
        assert!(
            tab.changes()
                .iter()
                .any(|c| c.path == Path::new("auto_refreshed.txt")),
            "auto refresh tick should reload external working tree changes"
        );
        assert_eq!(tab.notice.as_deref(), Some("keep-notice"));
        assert!(!tab.manual_refreshing);
    });
}

#[gpui_kit::test]
fn auto_refresh_tick_is_noop_when_repo_unchanged(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.run_until_parked();

    let (tab_entity, sidebar_rev_before, tab_gen_before, history_len_before) = with_app(cx, |cx| {
        let tab = app.read(cx).active_tab().expect("active tab");
        let tab_ref = tab.read(cx);
        (
            tab.clone(),
            tab_ref.sidebar_revision(),
            tab_ref.generation,
            tab_ref.history().map_or(0, |h| h.commits.len()),
        )
    });

    app.update(cx, |app, cx| {
        app.settings_form.settings.auto_refresh_interval_secs = Some(60);
        assert!(app.trigger_auto_refresh_tick(cx));
    });
    cx.run_until_parked();

    with_app(cx, |cx| {
        let tab_ref = tab_entity.read(cx);
        assert!(!tab_ref.refreshing);
        assert!(!tab_ref.manual_refreshing);
        assert_eq!(tab_ref.sidebar_revision(), sidebar_rev_before);
        assert_eq!(tab_ref.generation, tab_gen_before);
        assert_eq!(
            tab_ref.history().map_or(0, |h| h.commits.len()),
            history_len_before
        );
        assert!(!tab_ref.history_needs_load());
    });
}

#[gpui_kit::test]
fn auto_refresh_tick_detects_external_commit_and_file_change(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    cx.run_until_parked();

    let prev_head = with_app(cx, |cx| {
        app.read(cx)
            .active_tab()
            .and_then(|tab| tab.read(cx).snapshot.as_ref().and_then(|s| s.head))
    });

    fs::write(repo.path.join("README.md"), "updated externally\n").unwrap();
    let cli = githunk_git_core::cli_runner::GitCli::default();
    cli.run(&repo.path, &["add", "README.md"]).unwrap();
    cli.run(
        &repo.path,
        &["commit", "-m", "External commit for auto refresh"],
    )
    .unwrap();
    fs::write(repo.path.join("untracked_external.txt"), "dirty\n").unwrap();

    app.update(cx, |app, cx| {
        app.settings_form.settings.auto_refresh_interval_secs = Some(60);
        assert!(app.trigger_auto_refresh_tick(cx));
    });
    cx.run_until_parked();

    with_app(cx, |cx| {
        let tab_ref = app.read(cx).active_tab().expect("active tab").read(cx);
        let new_head = tab_ref.snapshot.as_ref().and_then(|s| s.head);
        assert_ne!(prev_head, new_head);
        assert!(
            tab_ref
                .changes()
                .iter()
                .any(|c| c.path == Path::new("untracked_external.txt"))
        );
        assert!(tab_ref.history().is_some_and(|h| {
            h.commits
                .iter()
                .any(|c| &*c.subject == "External commit for auto refresh")
        }));
    });
}

#[gpui_kit::test]
fn desktop_pet_supports_feed_treat_trick_cursor_chase_and_zone_petting(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = test_repo();
    let (app, cx) = mount_repo(cx, &repo);
    let now = std::time::Instant::now();

    // 1. Feed treat once -> Eating; 3 feeds -> TummyFull.
    assert!(!githunk_pet::tr("pet.action.feed_treat").is_empty());
    assert!(!githunk_pet::tr("pet.action.do_trick").is_empty());
    assert!(!githunk_pet::tr("pet.action.chase_cursor").is_empty());

    app.update(cx, |app, cx| {
        app.pet_controller.update(cx, |ctrl, cx| {
            ctrl.feed_treat(cx);
        });
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        let ctrl = app.pet_controller.read(cx);
        assert_eq!(ctrl.runtime.motion, githunk_pet::PetMotion::Eating);
        assert!(ctrl.runtime.active_treat.is_some());
        let expected_msg = ctrl.settings.species.feed_message();
        assert_eq!(
            ctrl.runtime.active_speech_bubble(now),
            Some(expected_msg.as_str())
        );
    });

    app.update(cx, |app, cx| {
        app.pet_controller.update(cx, |ctrl, cx| {
            ctrl.feed_treat(cx);
            ctrl.feed_treat(cx);
        });
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        let ctrl = app.pet_controller.read(cx);
        assert_eq!(ctrl.runtime.motion, githunk_pet::PetMotion::TummyFull);
        let expected_full = githunk_pet::tr("pet.feed.full");
        assert_eq!(
            ctrl.runtime.active_speech_bubble(now),
            Some(expected_full.as_str())
        );
    });

    // 2. Double-click triggers species trick.
    app.update(cx, |app, cx| {
        app.pet_controller.update(cx, |ctrl, cx| {
            ctrl.handle_docked_mouse_down_with_clicks((100.0, 100.0), 2, cx);
        });
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, cx| {
        let ctrl = app.pet_controller.read(cx);
        assert_eq!(ctrl.runtime.motion, githunk_pet::PetMotion::Trick);
        let expected_trick = ctrl.settings.species.trick_message();
        assert_eq!(
            ctrl.runtime.active_speech_bubble(now),
            Some(expected_trick.as_str())
        );
    });

    // 3. Belly tickle and tail poke zone petting.
    app.update(cx, |app, cx| {
        app.pet_controller.update(cx, |ctrl, cx| {
            ctrl.handle_zone_click(githunk_pet::PetTouchZone::Belly, cx);
        });
    });
    app.read_with(cx, |app, cx| {
        let ctrl = app.pet_controller.read(cx);
        assert_eq!(ctrl.runtime.motion, githunk_pet::PetMotion::BellyTickle);
        let expected_belly = githunk_pet::tr("pet.touch.belly_tickle");
        assert_eq!(
            ctrl.runtime.active_speech_bubble(now),
            Some(expected_belly.as_str())
        );
    });

    let facing_before = cx.read(|cx| app.read(cx).pet_controller.read(cx).runtime.facing);
    app.update(cx, |app, cx| {
        app.pet_controller.update(cx, |ctrl, cx| {
            ctrl.handle_zone_click(githunk_pet::PetTouchZone::Tail, cx);
        });
    });
    app.read_with(cx, |app, cx| {
        let ctrl = app.pet_controller.read(cx);
        assert_eq!(ctrl.runtime.motion, githunk_pet::PetMotion::TailPoke);
        assert_ne!(ctrl.runtime.facing, facing_before);
    });

    // 4. Cursor chase toggles on in FreeRoam, tracks cursor movement directly
    // anywhere in the window without a laser dot, and auto-cancels when command palette opens.
    app.update(cx, |app, cx| {
        app.pet_controller.update(cx, |ctrl, cx| {
            ctrl.set_habitat(githunk_pet::PetHabitatMode::FreeRoam, cx);
            ctrl.toggle_cursor_chase(cx);
        });
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.read(|cx| app.read(cx).pet_controller.read(cx).runtime.cursor_chase));

    app.update(cx, |app, cx| {
        app.pet_controller.update(cx, |ctrl, cx| {
            ctrl.handle_window_mouse_move((640.0, 360.0), (1280.0, 800.0), cx);
        });
    });
    assert_eq!(
        cx.read(|cx| app.read(cx).pet_controller.read(cx).cursor_px),
        Some((640.0, 360.0)),
        "cursor chase must track cursor movement directly without a laser dot"
    );

    app.update(cx, |app, cx| {
        app.command_palette_open = true;
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        !cx.read(|cx| app.read(cx).pet_controller.read(cx).runtime.cursor_chase),
        "opening modal must auto-cancel cursor chase"
    );
    app.update(cx, |app, cx| {
        app.command_palette_open = false;
        cx.notify();
    });

    // 5. Git StashSaved and TagCreated events trigger Celebrate + localized bubble.
    app.update(cx, |app, cx| {
        app.pet_git_event(githunk_pet::PetGitEvent::StashSaved, cx);
    });
    app.read_with(cx, |app, cx| {
        let ctrl = app.pet_controller.read(cx);
        assert_eq!(ctrl.runtime.motion, githunk_pet::PetMotion::Celebrate);
        let expected_stash = githunk_pet::tr("pet.event.stash");
        assert_eq!(
            ctrl.runtime.active_speech_bubble(now),
            Some(expected_stash.as_str())
        );
    });

    app.update(cx, |app, cx| {
        app.pet_git_event(githunk_pet::PetGitEvent::TagCreated, cx);
    });
    app.read_with(cx, |app, cx| {
        let ctrl = app.pet_controller.read(cx);
        assert_eq!(ctrl.runtime.motion, githunk_pet::PetMotion::Celebrate);
        let expected_tag = githunk_pet::tr("pet.event.tag");
        assert_eq!(
            ctrl.runtime.active_speech_bubble(now),
            Some(expected_tag.as_str())
        );
    });
}

#[gpui_kit::test]
fn command_palette_toggle_close_does_not_reentrantly_update_app(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    cx.update(|cx| {
        gpui_kit::init(cx);
        Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let mut app_slot = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let app = cx.new(|cx| crate::platform_host::new_test_desktop_app(window, cx));
        app_slot = Some(app.clone());
        gpui_kit::base::Root::new(app, window, cx)
    });
    let app = app_slot.expect("GitHunk mounted inside Root");
    app.update(cx, |app, cx| {
        app.open_repository(repo.path.clone(), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));

    // Open command palette.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_command_palette(window, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, _| {
        assert!(app.command_palette_open);
        assert!(app.command_palette_dialog_id.is_some());
    });

    // Toggling while open calls `window.close_dialog_by_id` inside `app.update(...)`;
    // `on_close` must defer its cleanup so GPUI does not panic with re-entrant update.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_command_palette(window, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    app.read_with(cx, |app, _| {
        assert!(!app.command_palette_open);
        assert!(app.command_palette_dialog_id.is_none());
    });
}

#[gpui_kit::test]
fn pet_activity_summary_refreshes_without_opening_activity_view(cx: &mut gpui_kit::TestAppContext) {
    let repo = test_repo();
    let cli = GitCli::default();
    let self_email = "githunk-pet-test@example.invalid";
    cli.run(&repo.path, &["config", "user.email", self_email])
        .unwrap();
    cli.run(&repo.path, &["config", "user.name", "Pet Test"])
        .unwrap();
    fs::write(repo.path.join("pet_commit.txt"), "today\n").unwrap();
    cli.run(&repo.path, &["add", "pet_commit.txt"]).unwrap();
    cli.run(&repo.path, &["commit", "-m", "Commit today for pet"])
        .unwrap();

    let (app, cx) = mount_repo(cx, &repo);
    cx.run_until_parked();

    app.update(cx, |app, cx| {
        assert!(
            app.activity_view.is_none(),
            "ActivityView must remain uncreated"
        );
        app.refresh_pet_activity_summary(cx);
    });
    cx.run_until_parked();

    app.read_with(cx, |app, cx| {
        assert!(app.activity_view.is_none());
        assert!(
            app.pet_growth.total_commits >= 1,
            "pet growth should reflect commits without opening ActivityView: {:?}",
            app.pet_growth
        );
        assert!(
            app.pet_growth.today_commits >= 1,
            "pet growth should count today's commit: {:?}",
            app.pet_growth
        );
        assert!(
            app.pet_controller.read(cx).growth.total_commits >= 1,
            "pet controller should receive updated growth snapshot"
        );
    });
}

#[test]
fn pet_activity_header_cache_skips_unchanged_repos_and_rescans_only_modified_repo() {
    let repo_a = test_repo();
    let repo_b = test_repo();
    let cli = githunk_git_core::GitCli::default();
    let backend = githunk_git_core::LocalAsyncActivityBackend::new(cli.clone());
    let prefs = crate::settings::ActivitySettings::default().to_activity_preferences();

    let cache_dir = std::env::temp_dir().join(format!(
        "githunk-pet-hdr-cache-{}-{}",
        std::process::id(),
        NEXT_REPO.fetch_add(1, Ordering::Relaxed)
    ));
    let open_paths = vec![repo_a.path.clone(), repo_b.path.clone()];
    let empty_cache = crate::app::pet::PetActivityHeaderCache::default();

    // First scan populates both repositories and writes .hdr disk caches.
    let (summary_1, cache_1, rescanned_1) =
        futures::executor::block_on(crate::app::pet::scan_pet_activity_with_cache_async(
            &backend,
            Some(cache_dir.as_path()),
            &open_paths,
            &[],
            None,
            &prefs,
            &empty_cache,
        ));
    assert_eq!(rescanned_1, 2, "initial scan must scan both repositories");
    assert_eq!(
        githunk_activity::cache::line_stats_cache_summary(&cache_dir).files,
        2,
        "initial scan should persist header cache files for both repositories"
    );

    // Second scan with no ref changes hits cache for both repositories (0 rescans).
    let (summary_2, cache_2, rescanned_2) =
        futures::executor::block_on(crate::app::pet::scan_pet_activity_with_cache_async(
            &backend,
            Some(cache_dir.as_path()),
            &open_paths,
            &[],
            None,
            &prefs,
            &cache_1,
        ));
    assert_eq!(
        rescanned_2, 0,
        "unchanged repositories must reuse cached header scans without running git log"
    );
    assert_eq!(summary_2, summary_1);

    // Commit in repo_a only: only repo_a should be updated incrementally; repo_b stays cached.
    std::fs::write(repo_a.path.join("extra.txt"), "hello\n").unwrap();
    cli.run(&repo_a.path, &["add", "extra.txt"]).unwrap();
    cli.run(&repo_a.path, &["commit", "-m", "New commit in A"])
        .unwrap();

    let (summary_3, _cache_3, rescanned_3) =
        futures::executor::block_on(crate::app::pet::scan_pet_activity_with_cache_async(
            &backend,
            Some(cache_dir.as_path()),
            &open_paths,
            &[],
            None,
            &prefs,
            &cache_2,
        ));
    assert_eq!(
        rescanned_3, 1,
        "only the repository whose refs changed should be rescanned"
    );
    let total =
        |s: &githunk_pet::PetActivitySummary| -> u32 { s.days.iter().map(|day| day.commits).sum() };
    assert_eq!(
        total(&summary_3),
        total(&summary_1) + 1,
        "updated summary must include the new commit from repo_a"
    );

    // Simulated cold start with an empty in-memory cache reuses disk .hdr caches.
    let (summary_cold, _cache_cold, _) =
        futures::executor::block_on(crate::app::pet::scan_pet_activity_with_cache_async(
            &backend,
            Some(cache_dir.as_path()),
            &open_paths,
            &[],
            None,
            &prefs,
            &empty_cache,
        ));
    assert_eq!(summary_cold, summary_3);

    let _ = fs::remove_dir_all(&cache_dir);
}
