use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::{Local, NaiveDate};

use super::{digest_repo_activity_scan, merge_pet_activity_digests};

fn make_commit(
    oid_byte: u8,
    author_ix: u32,
    ts: i64,
    is_merge: bool,
) -> githunk_core::ActivityCommitRecord {
    let mut oid = [0u8; 20];
    oid[0] = oid_byte;
    githunk_core::ActivityCommitRecord {
        oid,
        author_ix,
        authored_ts: ts,
        committed_ts: ts,
        is_merge,
    }
}

#[test]
fn pet_activity_digest_matches_build_pet_activity_summary() {
    let local_offset_secs = i64::from(Local::now().offset().local_minus_utc());
    let ts_for = |date: NaiveDate, h: u32, m: u32| -> i64 {
        date.and_hms_opt(h, m, 0)
            .unwrap()
            .and_utc()
            .timestamp()
            .saturating_sub(local_offset_secs)
    };

    let day_a = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
    let day_b = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
    let day_c = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();

    let scan_a = githunk_core::RepoActivityHeaderScan {
        common_dir: PathBuf::from("/tmp/repo-a/.git"),
        refs_fingerprint: 111,
        tip_oids: Vec::new(),
        authors: vec![
            githunk_core::RawActivityAuthor {
                name: "Me".into(),
                email: "me@example.com".into(),
            },
            githunk_core::RawActivityAuthor {
                name: "Other".into(),
                email: "other@example.com".into(),
            },
        ],
        commits: vec![
            make_commit(1, 0, ts_for(day_a, 7, 15), false),
            make_commit(2, 0, ts_for(day_a, 23, 30), false),
            make_commit(3, 0, ts_for(day_a, 12, 0), true),
            make_commit(4, 1, ts_for(day_b, 10, 0), false),
            make_commit(5, 0, ts_for(day_c, 14, 0), false),
        ],
    };

    let scan_b = githunk_core::RepoActivityHeaderScan {
        common_dir: PathBuf::from("/tmp/repo-b/.git"),
        refs_fingerprint: 222,
        tip_oids: Vec::new(),
        authors: vec![githunk_core::RawActivityAuthor {
            name: "Me".into(),
            email: "me@example.com".into(),
        }],
        commits: vec![
            make_commit(6, 0, ts_for(day_b, 8, 30), false),
            make_commit(7, 0, ts_for(day_b, 2, 59), false),
        ],
    };

    let self_emails = HashSet::from(["me@example.com".to_string()]);
    let resolver = githunk_activity::AuthorIdentityResolver::new(&[], &self_emails);
    let empty_stats = HashMap::new();
    let inputs = vec![
        githunk_activity::model::RepoActivityInput {
            common_dir: scan_a.common_dir.as_path(),
            work_dir: Path::new("/tmp/repo-a"),
            display_name: "repo-a",
            scan: &scan_a,
            line_stats: &empty_stats,
        },
        githunk_activity::model::RepoActivityInput {
            common_dir: scan_b.common_dir.as_path(),
            work_dir: Path::new("/tmp/repo-b"),
            display_name: "repo-b",
            scan: &scan_b,
            line_stats: &empty_stats,
        },
    ];

    let expected = githunk_activity::build_pet_activity_summary(
        &inputs,
        &resolver,
        githunk_activity::ActivityDateBasis::AuthorDate,
        None,
    );

    let digest_a = digest_repo_activity_scan(
        &scan_a,
        &resolver,
        githunk_activity::ActivityDateBasis::AuthorDate,
        local_offset_secs,
    );
    let digest_b = digest_repo_activity_scan(
        &scan_b,
        &resolver,
        githunk_activity::ActivityDateBasis::AuthorDate,
        local_offset_secs,
    );
    let actual = merge_pet_activity_digests(&[&digest_a, &digest_b]);

    assert_eq!(actual, expected);
    assert_eq!(actual.early_bird_commits, 2);
    assert_eq!(actual.night_owl_commits, 2);
    assert_eq!(actual.max_weekly_repos, 2);
}

#[test]
fn pet_runtime_fast_key_detects_state_changes() {
    use super::PetRuntimeFastKey;
    let base = PetRuntimeFastKey {
        win_w_bits: 1200.0_f32.to_bits(),
        win_h_bits: 800.0_f32.to_bits(),
        rem_scale_bits: 1.0_f32.to_bits(),
        is_busy: false,
        modal_open: false,
        review_viewed: 0,
        review_total: 3,
        active_tab_id: Some(1),
        active_tab_generation: 4,
        changes_ptr: 0x1000,
        changes_len: 2,
        merge_head_present: false,
        rebase_in_progress: false,
        bisect_in_progress: false,
    };
    assert_eq!(base, base);
    let mut changed = base;
    changed.changes_len = 3;
    assert_ne!(base, changed);
    let mut busy = base;
    busy.is_busy = true;
    assert_ne!(base, busy);
}

#[test]
fn pet_controller_ticks_do_not_invalidate_cached_app_shell() {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::{
        AnyView, AppContext, Context, Entity, IntoElement, ParentElement, Render, StyleRefinement,
        Styled, TestAppContext, Window, div,
    };

    struct CountingShell {
        shell: Entity<super::AppShell>,
        renders: Rc<Cell<usize>>,
    }

    impl Render for CountingShell {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.renders.set(self.renders.get() + 1);
            div().size_full().child(self.shell.clone())
        }
    }

    struct CachedHost {
        inner: Entity<CountingShell>,
    }

    impl Render for CachedHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                AnyView::from(self.inner.clone()).cached(StyleRefinement::default().size_full()),
            )
        }
    }

    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });

    let renders = Rc::new(Cell::new(0usize));
    let renders_for_view = Rc::clone(&renders);
    let shell_holder: Rc<Cell<Option<Entity<super::AppShell>>>> = Rc::new(Cell::new(None));
    let shell_holder_for_win = Rc::clone(&shell_holder);

    let window = cx.add_window(move |window, cx| {
        let mut startup = crate::tests::platform_host::load_startup_config();
        startup.settings.pet.species = githunk_pet::PetSpecies::Cat;
        startup.settings.pet.habitat = githunk_pet::PetHabitatMode::FreeRoam;
        let shell = cx.new(|cx| crate::tests::platform_host::new_desktop_app(startup, window, cx));
        shell_holder_for_win.set(Some(shell.clone()));
        let inner = cx.new(|_| CountingShell {
            shell,
            renders: renders_for_view,
        });
        CachedHost { inner }
    });

    // Draw initial frames and let deferred startup/pet sync tasks settle.
    cx.run_until_parked();
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();

    let shell = shell_holder
        .take()
        .expect("AppShell should be initialized inside test window");
    let pet_controller = cx.read(|cx| shell.read(cx).pet_controller.clone());

    // Verify shared embedded-bounds handle stays in sync without reading
    // `pet_controller` during `AppShell::render`.
    cx.update(|cx| {
        pet_controller.update(cx, |ctrl, _| {
            ctrl.set_embedded_bounds((12.0, 24.0), (960.0, 640.0));
        });
        assert_eq!(
            shell.read(cx).pet_embedded_bounds.get(),
            Some((12.0, 24.0, 960.0, 640.0))
        );
        shell.read(cx).pet_embedded_bounds.set(None);
    });

    let baseline_renders = renders.get();
    assert!(baseline_renders >= 1, "initial draw must render AppShell");

    // Simulate 60fps pet animation ticks notifying `PetController`, then
    // redraw the host window. `.cached()` must replay without re-rendering
    // `AppShell` because `sync_pet_runtime` must never access `pet_controller`.
    for _ in 0..3 {
        cx.update(|cx| {
            pet_controller.update(cx, |_, cx| cx.notify());
        });
        let _ = cx.update_window(window.into(), |root, window, cx| {
            cx.notify(root.entity_id());
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }

    assert_eq!(
        renders.get(),
        baseline_renders,
        "PetController ticks must not invalidate `.cached()` around AppShell"
    );
}

#[test]
fn background_pet_activity_scan_matches_inline_digest() {
    use gpui_kit::TestAppContext;

    struct StubActivityBackend {
        context: githunk_core::RepoContext,
        scan: githunk_core::RepoActivityHeaderScan,
    }

    impl githunk_backend::AsyncActivityBackend for StubActivityBackend {
        fn resolve_repositories(
            &self,
            _roots: Vec<PathBuf>,
        ) -> githunk_backend::BoxFuture<'_, Vec<githunk_core::ActivityRepoEntry>> {
            let context = self.context.clone();
            Box::pin(async move {
                vec![githunk_core::ActivityRepoEntry {
                    input_path: context.work_dir.clone(),
                    status: githunk_core::ActivityRepoStatus::Ready {
                        context,
                        display_name: "stub".to_owned(),
                        local_branches: Vec::new(),
                    },
                }]
            })
        }

        fn read_configured_user_emails(
            &self,
            _repo_roots: Vec<PathBuf>,
        ) -> githunk_backend::BoxFuture<'_, HashSet<String>> {
            Box::pin(async { HashSet::from(["me@example.com".to_owned()]) })
        }

        fn scan_headers_incremental(
            &self,
            _context: githunk_core::RepoContext,
            _scope: githunk_core::ActivityBranchScope,
            _use_mailmap: bool,
            cached_fingerprint: Option<u64>,
        ) -> githunk_backend::BoxFuture<
            '_,
            Result<githunk_core::IncrementalHeaderScanOutcome, githunk_backend::BackendError>,
        > {
            let scan = self.scan.clone();
            Box::pin(async move {
                if cached_fingerprint == Some(scan.refs_fingerprint) {
                    Ok(githunk_core::IncrementalHeaderScanOutcome::Unchanged)
                } else {
                    Ok(githunk_core::IncrementalHeaderScanOutcome::Updated(scan))
                }
            })
        }

        fn scan_line_stats_for_oids(
            &self,
            _context: githunk_core::RepoContext,
            _oids: Vec<[u8; 20]>,
        ) -> githunk_backend::BoxFuture<
            '_,
            Result<HashMap<[u8; 20], githunk_core::CommitLineStats>, githunk_backend::BackendError>,
        > {
            Box::pin(async { Ok(HashMap::new()) })
        }

        fn scan_line_stats_since(
            &self,
            _context: githunk_core::RepoContext,
            _scope: githunk_core::ActivityBranchScope,
            _since_ts: Option<i64>,
        ) -> githunk_backend::BoxFuture<
            '_,
            Result<HashMap<[u8; 20], githunk_core::CommitLineStats>, githunk_backend::BackendError>,
        > {
            Box::pin(async { Ok(HashMap::new()) })
        }

        fn load_commits_summary(
            &self,
            _context: githunk_core::RepoContext,
            _oids: Vec<[u8; 20]>,
            _use_mailmap: bool,
        ) -> githunk_backend::BoxFuture<
            '_,
            Result<Vec<githunk_core::ActivityCommitDetail>, githunk_backend::BackendError>,
        > {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

    let local_offset_secs = i64::from(Local::now().offset().local_minus_utc());
    let day = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
    let ts = day
        .and_hms_opt(7, 30, 0)
        .unwrap()
        .and_utc()
        .timestamp()
        .saturating_sub(local_offset_secs);
    let common_dir = PathBuf::from("/tmp/stub-bg-pet/.git");
    let work_dir = PathBuf::from("/tmp/stub-bg-pet");
    let backend = StubActivityBackend {
        context: githunk_core::RepoContext {
            work_dir: work_dir.clone(),
            git_dir: common_dir.clone(),
            common_dir: common_dir.clone(),
            parent_stack: Vec::new(),
        },
        scan: githunk_core::RepoActivityHeaderScan {
            common_dir: common_dir.clone(),
            refs_fingerprint: 777,
            tip_oids: Vec::new(),
            authors: vec![githunk_core::RawActivityAuthor {
                name: "Me".into(),
                email: "me@example.com".into(),
            }],
            commits: vec![make_commit(1, 0, ts, false)],
        },
    };
    let prefs = githunk_activity::ActivityPreferences::default();
    let empty_cache = super::PetActivityHeaderCache::default();

    let (inline_summary, inline_cache, inline_rescanned) =
        futures::executor::block_on(super::scan_pet_activity_with_cache_async(
            &backend,
            None,
            std::slice::from_ref(&work_dir),
            &[],
            None,
            &prefs,
            &empty_cache,
        ));

    let cx = TestAppContext::single();
    let bg = cx.background_executor.clone();
    let out = std::rc::Rc::new(std::cell::RefCell::new(None));
    let out_slot = std::rc::Rc::clone(&out);
    let task = cx.spawn(async move |_| {
        let res = super::scan_pet_activity_with_cache_impl(
            &backend,
            None,
            std::slice::from_ref(&work_dir),
            &[],
            None,
            &prefs,
            &empty_cache,
            Some(&bg),
        )
        .await;
        *out_slot.borrow_mut() = Some(res);
    });
    cx.run_until_parked();
    drop(task);
    let (bg_summary, bg_cache, bg_rescanned) = out
        .borrow_mut()
        .take()
        .expect("background pet activity scan should complete");

    assert_eq!(bg_summary, inline_summary);
    assert_eq!(bg_cache.repos, inline_cache.repos);
    assert_eq!(bg_rescanned, 1);
    assert_eq!(inline_rescanned, 1);
}
