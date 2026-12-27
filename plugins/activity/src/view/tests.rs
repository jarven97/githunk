use githunk_backend::{ActivityBranchScope, ActivityRepoStatus, RepoActivityHeaderScan};
use githunk_core::RepoContext;

use super::*;
use std::cell::Cell;
use std::sync::Mutex;

struct TestActivityBackend;

impl ActivityBackend for TestActivityBackend {
    fn resolve_repositories(&self, _roots: &[PathBuf]) -> Vec<ActivityRepoEntry> {
        Vec::new()
    }

    fn read_configured_user_emails(&self, _repo_roots: &[PathBuf]) -> HashSet<String> {
        HashSet::new()
    }

    fn scan_headers_incremental(
        &self,
        _context: &RepoContext,
        _scope: &ActivityBranchScope,
        _use_mailmap: bool,
        _cached: Option<&RepoActivityHeaderScan>,
    ) -> Result<githunk_backend::IncrementalHeaderScanOutcome, githunk_backend::BackendError> {
        Err(githunk_backend::BackendError::Unsupported("test".into()))
    }

    fn scan_line_stats_for_oids(
        &self,
        _context: &RepoContext,
        _oids: &[[u8; 20]],
    ) -> Result<HashMap<[u8; 20], githunk_backend::CommitLineStats>, githunk_backend::BackendError>
    {
        Ok(HashMap::new())
    }

    fn scan_line_stats_since(
        &self,
        _context: &RepoContext,
        _scope: &ActivityBranchScope,
        _since_ts: Option<i64>,
    ) -> Result<HashMap<[u8; 20], githunk_backend::CommitLineStats>, githunk_backend::BackendError>
    {
        Ok(HashMap::new())
    }

    fn load_commits_summary(
        &self,
        _context: &RepoContext,
        _oids: &[[u8; 20]],
        _use_mailmap: bool,
    ) -> Result<Vec<githunk_backend::ActivityCommitDetail>, githunk_backend::BackendError> {
        Ok(Vec::new())
    }
}

fn test_host(
    sources: Arc<Mutex<ActivityRepoSnapshotInput>>,
    pref_saves: Rc<Cell<usize>>,
) -> ActivityHost {
    ActivityHost {
        repo_sources: Rc::new(move |_| sources.lock().unwrap().clone()),
        activity_backend: Rc::new(|_| Arc::new(TestActivityBackend)),
        async_activity_backend: None,
        on_open_hub: Rc::new(|_, _| {}),
        on_open_repo: Rc::new(|_, _, _| {}),
        on_reveal_commit: Rc::new(|_, _, _, _| {}),
        on_filter_author_in_repo: Rc::new(|_, _, _, _| {}),
        on_open_alias_settings: Rc::new(|_, _| {}),
        on_create_alias_group: Rc::new(|_, _, _, _| {}),
        on_update_preferences: Rc::new(move |_, _, _| {
            pref_saves.set(pref_saves.get() + 1);
        }),
        on_export_file: Rc::new(|_, _, _, _| {}),
        on_preview_markdown: Rc::new(|_, _, _, _, _| {}),
        on_notify_toast: Rc::new(|_, _, _| {}),
        render_extra_cards: None,
        on_activity_summary: None,
        enabled_nav_dimensions: None,
        render_monthly_report: None,
    }
}

#[gpui_kit::test]
fn select_dimension_before_scan_preserves_loading_skeleton_and_avoids_double_scan(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let sources = Arc::new(Mutex::new(ActivityRepoSnapshotInput::default()));
    let pref_saves = Rc::new(Cell::new(0));
    let host = test_host(sources, pref_saves.clone());
    let temp_dir = std::env::temp_dir().join(format!(
        "githunk-activity-view-test-1-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let window = cx.add_window(|window, cx| {
        ActivityView::new(
            ActivityPreferences::default(),
            temp_dir.join("cache"),
            host,
            window,
            cx,
        )
    });

    window
        .update(cx, |view, window, cx| {
            view.refresh(false, cx);
            assert_eq!(view.scan_generation, 1);

            view.select_dimension(ActivityDimension::Author, window, cx);
            view.refresh_if_needed(cx);

            assert_eq!(view.dimension(), ActivityDimension::Author);
            assert!(view.aggregation().is_none());
            assert!(view.is_initial_loading());
            assert_eq!(view.scan_generation, 1);
            assert_eq!(pref_saves.get(), 0);
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[gpui_kit::test]
fn refresh_if_needed_reuses_warm_cache_until_sources_change(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let sources_a = ActivityRepoSnapshotInput {
        open_paths: vec![PathBuf::from("/tmp/repo-a")],
        recent_paths: Vec::new(),
    };
    let sources = Arc::new(Mutex::new(sources_a.clone()));
    let pref_saves = Rc::new(Cell::new(0));
    let host = test_host(sources.clone(), pref_saves);
    let temp_dir = std::env::temp_dir().join(format!(
        "githunk-activity-view-test-2-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let window = cx.add_window(|window, cx| {
        ActivityView::new(
            ActivityPreferences::default(),
            temp_dir.join("cache"),
            host,
            window,
            cx,
        )
    });

    window
        .update(cx, |view, _window, cx| {
            view.scan_generation = 1;
            view.scan_dirty = false;
            view.scan_progress.phase = ScanPhase::Ready;
            view.last_repo_sources = Some(sources_a);
            view.refresh_if_needed(cx);
        })
        .unwrap();
    cx.run_until_parked();

    window
        .update(cx, |view, _window, _cx| {
            assert_eq!(view.scan_generation, 1);
        })
        .unwrap();

    sources
        .lock()
        .unwrap()
        .open_paths
        .push(PathBuf::from("/tmp/repo-b"));
    window
        .update(cx, |view, _window, cx| {
            view.refresh_if_needed(cx);
        })
        .unwrap();
    cx.run_until_parked();

    window
        .update(cx, |view, _window, _cx| {
            assert_eq!(view.scan_generation, 2);
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[gpui_kit::test]
fn mark_repo_dirty_defers_rescan_until_refresh_if_needed(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let sources = Arc::new(Mutex::new(ActivityRepoSnapshotInput {
        open_paths: vec![PathBuf::from("/tmp/repo-a")],
        recent_paths: Vec::new(),
    }));
    let pref_saves = Rc::new(Cell::new(0));
    let host = test_host(sources, pref_saves);
    let temp_dir = std::env::temp_dir().join(format!(
        "githunk-activity-view-test-dirty-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let window = cx.add_window(|window, cx| {
        ActivityView::new(
            ActivityPreferences::default(),
            temp_dir.join("cache"),
            host,
            window,
            cx,
        )
    });

    window
        .update(cx, |view, _window, cx| {
            view.refresh_if_needed(cx);
        })
        .unwrap();
    cx.run_until_parked();

    window
        .update(cx, |view, _window, _cx| {
            assert_eq!(view.scan_generation, 1);
            assert!(!view.scan_dirty);
            view.mark_repo_dirty(Path::new("/tmp/repo-a/.git"));
            assert_eq!(view.scan_generation, 1);
            assert!(view.scan_dirty);
        })
        .unwrap();

    window
        .update(cx, |view, _window, cx| {
            view.refresh_if_needed(cx);
        })
        .unwrap();
    cx.run_until_parked();

    window
        .update(cx, |view, _window, _cx| {
            assert_eq!(view.scan_generation, 2);
            assert!(!view.scan_dirty);
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[gpui_kit::test]
fn select_dimension_switches_immediately_with_skeleton_then_finishes_in_background(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let sources = Arc::new(Mutex::new(ActivityRepoSnapshotInput::default()));
    let pref_saves = Rc::new(Cell::new(0));
    let host = test_host(sources, pref_saves);
    let temp_dir = std::env::temp_dir().join(format!(
        "githunk-activity-view-test-3-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let window = cx.add_window(|window, cx| {
        ActivityView::new(
            ActivityPreferences::default(),
            temp_dir.join("cache"),
            host,
            window,
            cx,
        )
    });

    let common_dir = PathBuf::from("/tmp/mock-repo/.git");
    window
        .update(cx, |view, window, cx| {
            view.repos.push(ActivityRepoEntry {
                input_path: PathBuf::from("/tmp/mock-repo"),
                status: ActivityRepoStatus::Ready {
                    context: RepoContext {
                        work_dir: PathBuf::from("/tmp/mock-repo"),
                        git_dir: common_dir.clone(),
                        common_dir: common_dir.clone(),
                        parent_stack: Vec::new(),
                    },
                    display_name: "mock-repo".to_owned(),
                    local_branches: Vec::new(),
                },
            });
            view.scan_progress.phase = ScanPhase::Ready;
            view.select_dimension(ActivityDimension::MonthlyReport, window, cx);

            // Switches immediately and shows skeleton before background task completes.
            assert_eq!(view.dimension(), ActivityDimension::MonthlyReport);
            assert!(view.aggregation_loading);
        })
        .unwrap();

    cx.run_until_parked();

    window
        .update(cx, |view, _window, _cx| {
            assert!(!view.aggregation_loading);
            assert!(view.aggregation().is_some());
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[gpui_kit::test]
fn host_update_reentrancy_never_reads_leased_parent_entity(cx: &mut gpui_kit::TestAppContext) {
    struct ParentHost {
        view: Entity<ActivityView>,
    }

    impl Render for ParentHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            self.view.clone()
        }
    }

    cx.update(gpui_kit::init);
    let backend_reads = Rc::new(Cell::new(0_usize));
    let source_reads = Rc::new(Cell::new(0_usize));
    let temp_dir = std::env::temp_dir().join(format!(
        "githunk-activity-view-test-reentrancy-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));

    let cache_dir = temp_dir.join("cache");
    let window = cx.add_window({
        let backend_reads = backend_reads.clone();
        let source_reads = source_reads.clone();
        move |window, cx: &mut Context<ParentHost>| {
            let parent_weak = cx.weak_entity();
            let mut host = test_host(
                Arc::new(Mutex::new(ActivityRepoSnapshotInput::default())),
                Rc::new(Cell::new(0)),
            );
            host.repo_sources = Rc::new({
                let parent = parent_weak.clone();
                let source_reads = source_reads.clone();
                move |cx| {
                    let _ = parent.upgrade().expect("parent alive").read(cx);
                    source_reads.set(source_reads.get() + 1);
                    ActivityRepoSnapshotInput::default()
                }
            });
            host.activity_backend = Rc::new({
                let parent = parent_weak.clone();
                let backend_reads = backend_reads.clone();
                move |cx| {
                    let _ = parent.upgrade().expect("parent alive").read(cx);
                    backend_reads.set(backend_reads.get() + 1);
                    Arc::new(TestActivityBackend)
                }
            });

            let view = cx.new(|cx| {
                ActivityView::new(ActivityPreferences::default(), cache_dir, host, window, cx)
            });
            ParentHost { view }
        }
    });

    let common_dir = PathBuf::from("/tmp/reentrancy-repo/.git");
    let work_dir = PathBuf::from("/tmp/reentrancy-repo");

    // Hold an active update lease on `ParentHost` while calling ActivityView methods,
    // mirroring `GitHunk::open_activity` and Hub nav rail clicks.
    window
        .update(cx, |parent, window, cx| {
            parent.view.update(cx, |view, cx| {
                view.repos.push(ActivityRepoEntry {
                    input_path: work_dir.clone(),
                    status: ActivityRepoStatus::Ready {
                        context: RepoContext {
                            work_dir: work_dir.clone(),
                            git_dir: common_dir.clone(),
                            common_dir: common_dir.clone(),
                            parent_stack: Vec::new(),
                        },
                        display_name: "reentrancy-repo".to_owned(),
                        local_branches: Vec::new(),
                    },
                });
                view.memory_cache.put_headers(
                    view.prefs.branch_scope.clone(),
                    view.prefs.use_mailmap,
                    RepoActivityHeaderScan {
                        common_dir: common_dir.clone(),
                        refs_fingerprint: 1,
                        tip_oids: Vec::new(),
                        authors: Vec::new(),
                        commits: Vec::new(),
                    },
                );
                view.selected_repos = Some(std::iter::once(common_dir.clone()).collect());
                view.scan_generation = 1;
                view.scan_dirty = false;
                view.scan_progress.phase = ScanPhase::Ready;
                view.last_repo_sources = Some(ActivityRepoSnapshotInput::default());

                view.select_dimension(ActivityDimension::MonthlyReport, window, cx);
                view.open_target(
                    ActivityLaunchTarget::MonthlyReport {
                        year: 2026,
                        month: 12,
                    },
                    cx,
                );
                view.update_preferences(ActivityPreferences::default(), cx);
                view.notify_data_invalidated(cx);
                view.refresh(false, cx);
            });
        })
        .unwrap();

    cx.run_until_parked();

    assert!(
        backend_reads.get() >= 1,
        "expected deferred activity_backend host read to execute"
    );
    assert!(
        source_reads.get() >= 1,
        "expected deferred repo_sources host read to execute"
    );
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[gpui_kit::test]
fn set_visible_defers_notifications_until_visible_again(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
    });
    let temp_dir = std::env::temp_dir().join(format!(
        "githunk-activity-visible-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let sources = Arc::new(Mutex::new(ActivityRepoSnapshotInput::default()));
    let saves = Rc::new(Cell::new(0));
    let host = test_host(sources, saves);
    let cache_dir = temp_dir.join("cache");
    let window = cx.add_window(|window, cx| {
        ActivityView::new(ActivityPreferences::default(), cache_dir, host, window, cx)
    });
    window
        .update(cx, |view, _window, cx| {
            view.set_visible(false, cx);
            assert!(!view.visible);
            view.notify_if_visible(cx);
            assert!(view.dirty_while_hidden);
            view.set_visible(true, cx);
            assert!(view.visible);
            assert!(!view.dirty_while_hidden);
        })
        .unwrap();
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[gpui_kit::test]
fn monthly_report_fills_body_height_and_scales_with_rem_size(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let temp_dir = std::env::temp_dir().join(format!(
        "githunk-activity-monthly-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let sources = Arc::new(Mutex::new(ActivityRepoSnapshotInput::default()));
    let saves = Rc::new(Cell::new(0));
    let mut host = test_host(sources, saves);
    host.render_monthly_report = Some(Rc::new(|_, _, _, _| {
        Some(
            gpui_kit::div()
                .child("Monthly report body")
                .into_any_element(),
        )
    }));
    let cache_dir = temp_dir.join("cache");
    let (view, cx) = cx.add_window_view(|window, cx| {
        ActivityView::new(ActivityPreferences::default(), cache_dir, host, window, cx)
    });
    let common_dir = PathBuf::from("/tmp/mock-monthly/.git");
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.repos.push(ActivityRepoEntry {
                input_path: PathBuf::from("/tmp/mock-monthly"),
                status: ActivityRepoStatus::Ready {
                    context: RepoContext {
                        work_dir: PathBuf::from("/tmp/mock-monthly"),
                        git_dir: common_dir.clone(),
                        common_dir: common_dir.clone(),
                        parent_stack: Vec::new(),
                    },
                    display_name: "mock-monthly".to_owned(),
                    local_branches: Vec::new(),
                },
            });
            view.scan_progress.phase = ScanPhase::Ready;
            view.select_dimension(ActivityDimension::MonthlyReport, window, cx);
        });
        window.set_rem_size(px(16.0));
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });

    let bounds = cx
        .debug_bounds("activity-monthly-scroll")
        .expect("activity-monthly-scroll bounds");
    assert!(
        bounds.size.height > px(200.0),
        "expected monthly report scroll container to stretch to body height, got {bounds:?}"
    );

    cx.update(|window, cx| {
        window.set_rem_size(px(20.0));
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("activity-monthly-scroll").is_some());
    let _ = std::fs::remove_dir_all(&temp_dir);
}
