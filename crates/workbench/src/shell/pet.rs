use std::collections::BTreeMap;

use chrono::{DateTime, Datelike, Local, NaiveDate, Timelike};
use githunk_pet::{
    PetActivityDay, PetActivityScope, PetActivitySummary, PetGitEvent, PetHabitatMode,
    PetRepoAlertState, PetSpecies, PetWanderZone, PetWorkspaceContext, compute_pet_growth,
};

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PetRuntimeFastKey {
    win_w_bits: u32,
    win_h_bits: u32,
    rem_scale_bits: u32,
    is_busy: bool,
    modal_open: bool,
    review_viewed: u32,
    review_total: u32,
    active_tab_id: Option<u64>,
    active_tab_generation: u64,
    changes_ptr: usize,
    changes_len: usize,
    merge_head_present: bool,
    rebase_in_progress: bool,
    bisect_in_progress: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetRuntimeSyncKey {
    fast: PetRuntimeFastKey,
    raw_busy_label: Option<String>,
    busy_label: Option<String>,
    workspace: PetWorkspaceContext,
}

impl AppShell {
    pub fn sync_pet_controller_settings(&self, cx: &mut Context<Self>) {
        let next = self.settings_form.settings.pet.clone();
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.sync_settings(next, cx);
        });
    }

    pub fn recompute_pet_growth(&mut self, cx: &mut Context<Self>) {
        let today = Local::now().date_naive();
        let prev_total_commits = self.pet_growth.total_commits;
        let snapshot = compute_pet_growth(
            &self.pet_activity_summary,
            &self.settings_form.settings.pet,
            today,
        );
        let unlocked_new = self.settings_form.settings.pet.merge_unlocks(&snapshot);
        self.pet_growth = snapshot.clone();
        if unlocked_new {
            self.save_settings();
            self.sync_pet_controller_settings(cx);
        }
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.set_growth(snapshot, cx);
            if prev_total_commits > 0 && unlocked_new {
                ctrl.trigger_git_event(PetGitEvent::LevelUpOrUnlock, cx);
            }
        });
    }

    pub fn update_pet_activity_summary(
        &mut self,
        summary: PetActivitySummary,
        cx: &mut Context<Self>,
    ) {
        if self.pet_activity_summary == summary {
            return;
        }
        self.pet_activity_summary = summary.clone();
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.set_activity_summary(summary, cx);
        });
        self.recompute_pet_growth(cx);
    }
}

/// Compact per-repository activity digest retained in memory for the desktop pet.
///
/// Storing pre-aggregated daily commit counts, early-bird/night-owl totals, and
/// active ISO weeks avoids keeping full `RepoActivityHeaderScan` commit arrays
/// for every open and recent repository in RAM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetRepoActivityDigest {
    pub refs_fingerprint: u64,
    pub days: Vec<(NaiveDate, u32)>,
    pub early_bird_commits: u32,
    pub night_owl_commits: u32,
    pub active_weeks: Vec<(i32, u32)>,
}

/// In-memory per-repository activity digest cache keyed by `common_dir` and
/// `refs_fingerprint` so unchanged repositories skip loading disk caches or
/// spawning `git log`, without retaining raw commit arrays in memory.
#[derive(Clone, Default)]
pub struct PetActivityHeaderCache {
    pub branch_scope: Option<githunk_git_types::ActivityBranchScope>,
    pub use_mailmap: bool,
    pub date_basis: githunk_activity::ActivityDateBasis,
    pub author_alias_groups: Vec<githunk_activity::AuthorAliasGroupConfig>,
    pub self_emails: Vec<String>,
    pub local_offset_secs: i64,
    pub repos: HashMap<PathBuf, PetRepoActivityDigest>,
}

const PET_ACTIVITY_REFRESH_DEBOUNCE: Duration = Duration::from_millis(300);

pub fn digest_repo_activity_scan(
    scan: &githunk_git_types::RepoActivityHeaderScan,
    resolver: &githunk_activity::AuthorIdentityResolver,
    date_basis: githunk_activity::ActivityDateBasis,
    local_offset_secs: i64,
) -> PetRepoActivityDigest {
    let author_is_me: Vec<bool> = scan
        .authors
        .iter()
        .map(|raw| resolver.resolve(&raw.name, &raw.email).is_me)
        .collect();
    let any_me = author_is_me.iter().any(|&v| v);

    let mut day_counts: BTreeMap<NaiveDate, u32> = BTreeMap::new();
    let mut active_weeks: HashSet<(i32, u32)> = HashSet::new();
    let mut early_bird_commits: u32 = 0;
    let mut night_owl_commits: u32 = 0;

    for commit in &scan.commits {
        if commit.is_merge {
            continue;
        }
        if any_me
            && !author_is_me
                .get(commit.author_ix as usize)
                .copied()
                .unwrap_or(false)
        {
            continue;
        }
        let ts = match date_basis {
            githunk_activity::ActivityDateBasis::AuthorDate => commit.authored_ts,
            githunk_activity::ActivityDateBasis::CommitterDate => commit.committed_ts,
        };
        let Some(dt) = DateTime::from_timestamp(ts.saturating_add(local_offset_secs), 0) else {
            continue;
        };
        let date = dt.date_naive();
        let hour = dt.hour();
        let minute = dt.minute();

        day_counts
            .entry(date)
            .and_modify(|count| *count = count.saturating_add(1))
            .or_insert(1);

        if (hour == 6) || (hour == 7) || (hour == 8 && minute <= 30) {
            early_bird_commits = early_bird_commits.saturating_add(1);
        }
        if !(3..23).contains(&hour) {
            night_owl_commits = night_owl_commits.saturating_add(1);
        }

        let iso = date.iso_week();
        active_weeks.insert((iso.year(), iso.week()));
    }

    let mut active_weeks: Vec<(i32, u32)> = active_weeks.into_iter().collect();
    active_weeks.sort_unstable();

    PetRepoActivityDigest {
        refs_fingerprint: scan.refs_fingerprint,
        days: day_counts.into_iter().collect(),
        early_bird_commits,
        night_owl_commits,
        active_weeks,
    }
}

pub fn merge_pet_activity_digests(
    digests: &[&PetRepoActivityDigest],
) -> githunk_pet::PetActivitySummary {
    let mut day_map: BTreeMap<NaiveDate, PetActivityDay> = BTreeMap::new();
    let mut weekly_repo_counts: HashMap<(i32, u32), usize> = HashMap::new();
    let mut early_bird_commits: u32 = 0;
    let mut night_owl_commits: u32 = 0;

    for digest in digests {
        for &(date, commits) in &digest.days {
            day_map
                .entry(date)
                .and_modify(|day| day.commits = day.commits.saturating_add(commits))
                .or_insert(PetActivityDay {
                    date,
                    commits,
                    insertions: 0,
                    deletions: 0,
                });
        }
        early_bird_commits = early_bird_commits.saturating_add(digest.early_bird_commits);
        night_owl_commits = night_owl_commits.saturating_add(digest.night_owl_commits);
        for &week in &digest.active_weeks {
            *weekly_repo_counts.entry(week).or_insert(0) += 1;
        }
    }

    let max_weekly_repos = weekly_repo_counts.values().copied().max().unwrap_or(0);

    PetActivitySummary {
        days: day_map.into_values().collect(),
        early_bird_commits,
        night_owl_commits,
        max_weekly_repos,
    }
}

pub async fn scan_pet_activity_with_cache_async(
    backend: &dyn githunk_backend::AsyncActivityBackend,
    cache_dir: Option<&Path>,
    open_paths: &[PathBuf],
    recent_paths: &[PathBuf],
    scope_repo: Option<&PathBuf>,
    prefs: &githunk_activity::ActivityPreferences,
    cache: &PetActivityHeaderCache,
) -> (
    githunk_pet::PetActivitySummary,
    PetActivityHeaderCache,
    usize,
) {
    scan_pet_activity_with_cache_impl(
        backend,
        cache_dir,
        open_paths,
        recent_paths,
        scope_repo,
        prefs,
        cache,
        None,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn scan_pet_activity_with_cache_impl(
    backend: &dyn githunk_backend::AsyncActivityBackend,
    cache_dir: Option<&Path>,
    open_paths: &[PathBuf],
    recent_paths: &[PathBuf],
    scope_repo: Option<&PathBuf>,
    prefs: &githunk_activity::ActivityPreferences,
    cache: &PetActivityHeaderCache,
    background_executor: Option<&gpui_kit::BackgroundExecutor>,
) -> (
    githunk_pet::PetActivitySummary,
    PetActivityHeaderCache,
    usize,
) {
    let batch = githunk_activity::scanner::resolve_repos_and_self_emails_async(
        backend,
        open_paths,
        recent_paths,
    )
    .await;
    let mut sorted_self_emails: Vec<String> = batch.self_emails.iter().cloned().collect();
    sorted_self_emails.sort_unstable();
    let local_offset_secs = i64::from(Local::now().offset().local_minus_utc());

    let reusable_repos = if cache.branch_scope.as_ref() == Some(&prefs.branch_scope)
        && cache.use_mailmap == prefs.use_mailmap
        && cache.date_basis == prefs.date_basis
        && cache.author_alias_groups == prefs.author_alias_groups
        && cache.self_emails == sorted_self_emails
        && cache.local_offset_secs == local_offset_secs
    {
        Some(&cache.repos)
    } else {
        None
    };

    let resolver = Arc::new(githunk_activity::AuthorIdentityResolver::new(
        &prefs.author_alias_groups,
        &batch.self_emails,
    ));

    let mut next_repos: HashMap<PathBuf, PetRepoActivityDigest> = HashMap::new();
    let mut active_common_dirs: Vec<PathBuf> = Vec::new();
    let mut rescanned_count = 0usize;

    for entry in batch.entries {
        let githunk_git_types::ActivityRepoStatus::Ready { context, .. } = entry.status else {
            continue;
        };
        let cached_digest = reusable_repos.and_then(|map| map.get(&context.common_dir));
        if let Some(target) = scope_repo
            && &context.common_dir != target
        {
            if let Some(digest) = cached_digest {
                next_repos.insert(context.common_dir.clone(), digest.clone());
            }
            continue;
        }

        let cached_fp = cached_digest.map(|digest| digest.refs_fingerprint);
        #[cfg(not(target_family = "wasm"))]
        let disk_scan = if cached_fp.is_none() {
            if let Some(dir) = cache_dir {
                if let Some(bg) = background_executor {
                    let dir = dir.to_path_buf();
                    let common_dir = context.common_dir.clone();
                    let scope = prefs.branch_scope.clone();
                    let use_mailmap = prefs.use_mailmap;
                    bg.spawn(async move {
                        githunk_activity::cache::load_headers_cache(
                            &dir,
                            &common_dir,
                            &scope,
                            use_mailmap,
                        )
                    })
                    .await
                } else {
                    githunk_activity::cache::load_headers_cache(
                        dir,
                        &context.common_dir,
                        &prefs.branch_scope,
                        prefs.use_mailmap,
                    )
                }
            } else {
                None
            }
        } else {
            None
        };
        #[cfg(target_family = "wasm")]
        let disk_scan: Option<githunk_git_types::RepoActivityHeaderScan> = {
            let _ = cache_dir;
            None
        };
        let effective_fp = cached_fp.or_else(|| disk_scan.as_ref().map(|s| s.refs_fingerprint));

        let scan_to_digest: Option<(githunk_git_types::RepoActivityHeaderScan, bool)> =
            match backend
                .scan_headers_incremental(
                    context.clone(),
                    prefs.branch_scope.clone(),
                    prefs.use_mailmap,
                    effective_fp,
                )
                .await
            {
                Ok(githunk_git_types::IncrementalHeaderScanOutcome::Unchanged) => {
                    disk_scan.map(|scan| (scan, false))
                }
                Ok(githunk_git_types::IncrementalHeaderScanOutcome::Updated(fresh_scan)) => {
                    Some((fresh_scan, true))
                }
                Err(_) => None,
            };

        if let Some((scan, save_to_disk)) = scan_to_digest {
            let digest = if let Some(bg) = background_executor {
                let resolver = Arc::clone(&resolver);
                let date_basis = prefs.date_basis;
                #[cfg(not(target_family = "wasm"))]
                let save_ctx = save_to_disk
                    .then(|| {
                        cache_dir.map(|dir| {
                            (
                                dir.to_path_buf(),
                                prefs.branch_scope.clone(),
                                prefs.use_mailmap,
                                context.common_dir.clone(),
                            )
                        })
                    })
                    .flatten();
                bg.spawn(async move {
                    #[cfg(not(target_family = "wasm"))]
                    if let Some((dir, scope, use_mailmap, common_dir)) = save_ctx
                        && let Err(error) = githunk_activity::cache::save_headers_cache(
                            &dir,
                            &scope,
                            use_mailmap,
                            &scan,
                        )
                    {
                        log::warn!(
                            "Failed to save activity headers cache for {}: {error}",
                            common_dir.display()
                        );
                    }
                    digest_repo_activity_scan(&scan, &resolver, date_basis, local_offset_secs)
                })
                .await
            } else {
                #[cfg(not(target_family = "wasm"))]
                if save_to_disk
                    && let Some(dir) = cache_dir
                    && let Err(error) = githunk_activity::cache::save_headers_cache(
                        dir,
                        &prefs.branch_scope,
                        prefs.use_mailmap,
                        &scan,
                    )
                {
                    log::warn!(
                        "Failed to save activity headers cache for {}: {error}",
                        context.common_dir.display()
                    );
                }
                #[cfg(target_family = "wasm")]
                let _ = save_to_disk;
                digest_repo_activity_scan(&scan, &resolver, prefs.date_basis, local_offset_secs)
            };
            next_repos.insert(context.common_dir.clone(), digest);
            active_common_dirs.push(context.common_dir);
            rescanned_count += 1;
        } else if let Some(digest) = cached_digest {
            next_repos.insert(context.common_dir.clone(), digest.clone());
            active_common_dirs.push(context.common_dir);
        }
    }

    let selected_digests: Vec<&PetRepoActivityDigest> = active_common_dirs
        .iter()
        .filter_map(|dir| next_repos.get(dir))
        .collect();
    let summary = merge_pet_activity_digests(&selected_digests);
    let next_cache = PetActivityHeaderCache {
        branch_scope: Some(prefs.branch_scope.clone()),
        use_mailmap: prefs.use_mailmap,
        date_basis: prefs.date_basis,
        author_alias_groups: prefs.author_alias_groups.clone(),
        self_emails: sorted_self_emails,
        local_offset_secs,
        repos: next_repos,
    };
    (summary, next_cache, rescanned_count)
}

impl AppShell {
    /// Refreshes the pet's commit activity summary immediately in the background
    /// without requiring the user to open the lazy `ActivityView` first.
    pub fn refresh_pet_activity_summary(&mut self, cx: &mut Context<Self>) {
        self.spawn_pet_activity_summary_refresh(None, cx);
    }

    /// Defers the initial startup pet activity scan so it does not compete with
    /// first-frame rendering and initial repository snapshot loading.
    pub fn schedule_startup_pet_activity_summary_refresh(&mut self, cx: &mut Context<Self>) {
        #[cfg(any(test, feature = "test-support"))]
        let delay = None;
        #[cfg(not(any(test, feature = "test-support")))]
        let delay = Some(Duration::from_secs(3));
        self.spawn_pet_activity_summary_refresh(delay, cx);
    }

    /// Coalesces rapid repository invalidations (stage/commit/push/snapshot bursts)
    /// before checking `refs_fingerprint` and rescanning only changed repositories.
    pub fn schedule_pet_activity_summary_refresh(&mut self, cx: &mut Context<Self>) {
        self.spawn_pet_activity_summary_refresh(Some(PET_ACTIVITY_REFRESH_DEBOUNCE), cx);
    }

    fn spawn_pet_activity_summary_refresh(
        &mut self,
        debounce: Option<Duration>,
        cx: &mut Context<Self>,
    ) {
        if self.settings_form.settings.pet.species == PetSpecies::None {
            self.pet_activity_scan_task = None;
            return;
        }
        let Some(activity_backend) = self.services.activity.clone() else {
            self.pet_activity_scan_task = None;
            return;
        };
        let mut open_paths: Vec<PathBuf> = Vec::new();
        for tab in self.repository_tabs() {
            let tab_ref = tab.read(cx);
            if !tab_ref.origin.is_local() {
                continue;
            }
            open_paths.push(self.host.normalize_path(&tab_ref.root_repo_path));
            if !tab_ref.parent_stack.is_empty() {
                open_paths.push(tab_ref.active_worktree.clone());
            }
        }
        let recent_paths: Vec<PathBuf> = self
            .tab_state
            .workspaces
            .repositories()
            .iter()
            .filter(|entry| entry.origin.is_local())
            .map(|entry| entry.path.clone())
            .collect();
        if open_paths.is_empty() && recent_paths.is_empty() {
            self.pet_activity_scan_task = None;
            return;
        }
        let scope_repo = match self.settings_form.settings.pet.activity_scope {
            PetActivityScope::AllRepositories => None,
            PetActivityScope::CurrentRepository => self.active_tab().and_then(|tab| {
                let tab_ref = tab.read(cx);
                if !tab_ref.origin.is_local() {
                    return None;
                }
                tab_ref.common_dir.clone().or_else(|| {
                    tab_ref
                        .snapshot
                        .as_ref()
                        .map(|s| s.context.common_dir.clone())
                })
            }),
        };
        let prefs = self
            .settings_form
            .settings
            .activity
            .to_activity_preferences();
        let cache_dir = self.activity_cache_dir.clone();
        let cache = self.pet_activity_cache.clone();
        self.pet_activity_scan_gen = self.pet_activity_scan_gen.wrapping_add(1);
        let scan_gen = self.pet_activity_scan_gen;
        let app_weak = cx.weak_entity();
        self.pet_activity_scan_task = Some(cx.spawn(async move |_, cx| {
            if let Some(delay) = debounce {
                cx.background_executor().timer(delay).await;
            }
            let bg = cx.background_executor().clone();
            let (summary, next_cache, _rescanned) = scan_pet_activity_with_cache_impl(
                activity_backend.as_ref(),
                Some(cache_dir.as_path()),
                &open_paths,
                &recent_paths,
                scope_repo.as_ref(),
                &prefs,
                &cache,
                Some(&bg),
            )
            .await;
            app_weak
                .update(cx, |app, cx| {
                    app.pet_activity_cache = next_cache;
                    if app.pet_activity_scan_gen == scan_gen {
                        app.update_pet_activity_summary(summary, cx);
                    }
                })
                .ok();
        }));
    }

    pub fn sync_pet_runtime(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (term_scope, _) = self.active_terminal_scope(cx);
        let active_term_view = match term_scope {
            Some(ref key) => self
                .bottom_panel
                .terminal_sessions
                .get(key)
                .and_then(TerminalSessionGroup::active_view),
            None => self.bottom_panel.fallback_terminal_sessions.active_view(),
        };
        self.bottom_panel.terminal_focused = self.bottom_panel.log_panel_open
            && !self.bottom_panel.log_panel_minimized
            && self.bottom_panel.bottom_panel_tab == BottomPanelTab::Terminal
            && active_term_view.is_some_and(|view| {
                use gpui_kit::Focusable;
                view.read(cx).focus_handle(cx).is_focused(window)
            });

        // Read shared embedded bounds directly without calling `pet_controller.read(cx)`
        // during `AppShell::render`: GPUI records every `Entity::read` in the frame's
        // `accessed_entities`, which would invalidate `.cached()` and redraw the entire
        // main window on every 60fps pet animation tick.
        let win_size = githunk_pet::PetController::effective_window_size_from_bounds(
            self.pet_embedded_bounds.get(),
            window,
        );
        let rem_scale = f32::from(window.rem_size()) / 16.0;

        let modal_open = self.command_palette_open
            || self.pending_push_rejected.is_some()
            || self.pending_remote_branch_prompt.is_some()
            || self.pending_missing_git_lfs.is_some()
            || self.pending_force_remove_worktree.is_some();

        let (review_viewed, review_total) = self
            .review_context(cx)
            .map(|ctx| (0, self.review_total_files(&ctx, cx)))
            .unwrap_or((0, 0));

        let win_w_bits = win_size.0.to_bits();
        let win_h_bits = win_size.1.to_bits();
        let rem_scale_bits = rem_scale.to_bits();
        let active_tab = self.active_tab();

        // Zero-allocation fast path: avoid cloning `repo_name`/`busy_label` or
        // scanning `changes` for conflicts on every render frame when nothing
        // feeding the pet runtime has changed.
        let (fast, raw_busy_matches) = if let Some(tab) = active_tab.as_ref() {
            let repo = tab.read(cx);
            let is_busy = repo.shows_titlebar_progress();
            let raw_busy_ref = if is_busy { repo.busy.as_deref() } else { None };
            let changes = repo.changes();
            let snap = repo.snapshot.as_ref();
            let fast = PetRuntimeFastKey {
                win_w_bits,
                win_h_bits,
                rem_scale_bits,
                is_busy,
                modal_open,
                review_viewed,
                review_total,
                active_tab_id: Some(repo.id),
                active_tab_generation: repo.generation,
                changes_ptr: changes.as_ptr() as usize,
                changes_len: changes.len(),
                merge_head_present: snap.is_some_and(|s| s.merge_head.is_some()),
                rebase_in_progress: snap.is_some_and(|s| s.rebase_in_progress),
                bisect_in_progress: snap.is_some_and(|s| s.bisect_in_progress),
            };
            let matches = self.last_pet_runtime_sync.as_ref().is_some_and(|prev| {
                prev.fast == fast && prev.raw_busy_label.as_deref() == raw_busy_ref
            });
            (fast, matches)
        } else {
            let raw_busy_ref = self.tab_state.open_busy.as_deref();
            let fast = PetRuntimeFastKey {
                win_w_bits,
                win_h_bits,
                rem_scale_bits,
                is_busy: raw_busy_ref.is_some(),
                modal_open,
                review_viewed,
                review_total,
                active_tab_id: None,
                active_tab_generation: 0,
                changes_ptr: 0,
                changes_len: 0,
                merge_head_present: false,
                rebase_in_progress: false,
                bisect_in_progress: false,
            };
            let matches = self.last_pet_runtime_sync.as_ref().is_some_and(|prev| {
                prev.fast == fast && prev.raw_busy_label.as_deref() == raw_busy_ref
            });
            (fast, matches)
        };

        if raw_busy_matches {
            return;
        }

        let is_busy = fast.is_busy;
        let (raw_busy_label, busy_label, workspace) = if let Some(tab) = active_tab.as_ref() {
            let repo = tab.read(cx);
            let raw_busy = if is_busy { repo.busy.clone() } else { None };
            let label = if is_busy {
                raw_busy
                    .clone()
                    .or_else(|| Some(t!("common.loading").to_string()))
            } else {
                None
            };
            let repo_name = repo.repo_name();
            let changes = repo.changes();
            let dirty_count = changes.len();
            let conflict_count = changes.iter().filter(|c| c.is_conflict()).count();
            let alert_state = if let Some(snap) = repo.snapshot.as_ref() {
                if conflict_count > 0 || snap.merge_head.is_some() {
                    PetRepoAlertState::Conflict
                } else if snap.rebase_in_progress {
                    PetRepoAlertState::Rebasing
                } else if snap.bisect_in_progress {
                    PetRepoAlertState::Bisecting
                } else {
                    PetRepoAlertState::Normal
                }
            } else {
                PetRepoAlertState::Normal
            };
            (
                raw_busy,
                label,
                PetWorkspaceContext {
                    repo_name,
                    alert_state,
                    conflict_count,
                    dirty_count,
                    review_viewed,
                    review_total,
                },
            )
        } else {
            let open_busy = self.tab_state.open_busy.clone();
            (open_busy.clone(), open_busy, PetWorkspaceContext::default())
        };

        if let Some(prev) = self.last_pet_runtime_sync.as_ref()
            && prev.fast.win_w_bits == win_w_bits
            && prev.fast.win_h_bits == win_h_bits
            && prev.fast.rem_scale_bits == rem_scale_bits
            && prev.fast.is_busy == is_busy
            && prev.fast.modal_open == modal_open
            && prev.busy_label == busy_label
            && prev.workspace == workspace
        {
            self.last_pet_runtime_sync = Some(PetRuntimeSyncKey {
                fast,
                raw_busy_label,
                busy_label,
                workspace,
            });
            return;
        }
        self.last_pet_runtime_sync = Some(PetRuntimeSyncKey {
            fast,
            raw_busy_label,
            busy_label: busy_label.clone(),
            workspace: workspace.clone(),
        });

        // Deferred so the cached main view never records the controller as accessed;
        // otherwise every pet tick would redraw the main window.
        let controller = self.pet_controller.clone();
        cx.defer(move |cx| {
            controller.update(cx, |ctrl, cx| {
                ctrl.sync_window_and_busy(win_size, rem_scale, is_busy, busy_label, modal_open, cx);
                ctrl.sync_workspace_context(workspace, cx);
            });
        });
    }

    pub fn pet_git_event(&mut self, event: PetGitEvent, cx: &mut Context<Self>) {
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.trigger_git_event(event, cx);
        });
        if let Some(info) = self.active_repo_info(cx) {
            let plugin_event = match event {
                PetGitEvent::PushSuccess => Some(crate::plugin::WorkbenchEvent::Pushed {
                    origin: info.origin,
                    worktree_path: info.worktree_path,
                }),
                PetGitEvent::PullUpdated => Some(crate::plugin::WorkbenchEvent::Pulled {
                    origin: info.origin,
                    worktree_path: info.worktree_path,
                }),
                PetGitEvent::MergeConflict => {
                    Some(crate::plugin::WorkbenchEvent::ConflictStateChanged {
                        origin: info.origin,
                        worktree_path: info.worktree_path,
                        has_conflicts: true,
                    })
                }
                PetGitEvent::ConflictResolved => {
                    Some(crate::plugin::WorkbenchEvent::ConflictStateChanged {
                        origin: info.origin,
                        worktree_path: info.worktree_path,
                        has_conflicts: false,
                    })
                }
                _ => None,
            };
            if let Some(ev) = plugin_event {
                self.emit_plugin_event(ev, cx);
            }
        }
    }

    pub fn notify_terminal_pet_alert(
        &mut self,
        _view: &Entity<ui::TerminalView>,
        cx: &mut Context<Self>,
    ) {
        self.trigger_terminal_pet_alert(cx);
    }

    pub fn trigger_terminal_pet_alert(&mut self, cx: &mut Context<Self>) {
        if !self.settings_form.settings.pet.species.is_visible()
            || self.settings_form.settings.pet.quiet_mode
        {
            return;
        }
        let terminal_visible_and_focused = self.bottom_panel.log_panel_open
            && !self.bottom_panel.log_panel_minimized
            && self.bottom_panel.bottom_panel_tab == BottomPanelTab::Terminal
            && self.bottom_panel.terminal_focused;
        if terminal_visible_and_focused {
            return;
        }
        let now = Instant::now();
        if self
            .bottom_panel
            .last_terminal_pet_alert
            .is_some_and(|prev| {
                now.saturating_duration_since(prev) < std::time::Duration::from_secs(15)
            })
        {
            return;
        }
        self.bottom_panel.last_terminal_pet_alert = Some(now);
        self.pet_git_event(PetGitEvent::TerminalCommandFinished, cx);
    }

    pub fn notify_pet_typing_pulse(&mut self, cx: &mut Context<Self>) {
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.notify_typing_pulse(cx);
        });
    }

    pub fn pet_commit_success(&mut self, summary: &str, cx: &mut Context<Self>) {
        let today_str = Local::now().date_naive().format("%Y-%m-%d").to_string();
        self.settings_form
            .settings
            .pet
            .journal
            .record_commit(&today_str);
        self.save_settings();
        self.sync_pet_controller_settings(cx);
        let first_line = summary.lines().next().unwrap_or("").to_owned();
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.trigger_commit_with_summary(&first_line, cx);
        });
        if let Some(info) = self.active_repo_info(cx) {
            self.emit_plugin_event(
                crate::plugin::WorkbenchEvent::Committed {
                    origin: info.origin,
                    worktree_path: info.worktree_path,
                    summary: first_line,
                },
                cx,
            );
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn pet_file_reviewed(&mut self, cx: &mut Context<Self>) {
        let today_str = Local::now().date_naive().format("%Y-%m-%d").to_string();
        self.settings_form
            .settings
            .pet
            .journal
            .record_file_reviewed(&today_str);
        self.save_settings();
        self.sync_pet_controller_settings(cx);
    }

    pub fn set_pet_habitat(&mut self, habitat: PetHabitatMode, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.habitat != habitat {
            self.settings_form.settings.pet.habitat = habitat;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub fn set_pet_species(&mut self, species: PetSpecies, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.species != species {
            let was_none = self.settings_form.settings.pet.species == PetSpecies::None;
            self.settings_form.settings.pet.species = species;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            if was_none && species != PetSpecies::None {
                self.refresh_pet_activity_summary(cx);
            }
            cx.notify();
        }
    }

    pub fn set_pet_nickname(&mut self, nickname: String, cx: &mut Context<Self>) {
        let sanitized = settings::PetSettings::sanitized_nickname(&nickname);
        if self.settings_form.settings.pet.nickname != sanitized {
            self.settings_form.settings.pet.nickname = sanitized;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub fn set_pet_allow_wander(&mut self, allow: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.allow_wander != allow {
            self.settings_form.settings.pet.allow_wander = allow;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub fn set_pet_wander_zone(&mut self, zone: PetWanderZone, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.wander_zone != zone {
            self.settings_form.settings.pet.wander_zone = zone;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub fn set_pet_activity_scope(&mut self, scope: PetActivityScope, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.activity_scope != scope {
            self.settings_form.settings.pet.activity_scope = scope;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            self.refresh_pet_activity_summary(cx);
            cx.notify();
        }
    }

    pub fn set_pet_weekend_freeze(&mut self, freeze: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.weekend_streak_freeze != freeze {
            self.settings_form.settings.pet.weekend_streak_freeze = freeze;
            self.recompute_pet_growth(cx);
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub fn set_pet_typing_accompaniment(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.typing_accompaniment != enabled {
            self.settings_form.settings.pet.typing_accompaniment = enabled;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub fn set_pet_workspace_awareness(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.workspace_awareness != enabled {
            self.settings_form.settings.pet.workspace_awareness = enabled;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub fn set_pet_daily_routine(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.daily_routine_enabled != enabled {
            self.settings_form.settings.pet.daily_routine_enabled = enabled;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub fn set_pet_reduced_motion(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.reduced_motion != enabled {
            self.settings_form.settings.pet.reduced_motion = enabled;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }

    pub fn set_pet_quiet_mode(&mut self, quiet: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.pet.quiet_mode != quiet {
            self.settings_form.settings.pet.quiet_mode = quiet;
            self.save_settings();
            self.sync_pet_controller_settings(cx);
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};
    use std::path::{Path, PathBuf};

    use chrono::{Local, NaiveDate};

    use super::{digest_repo_activity_scan, merge_pet_activity_digests};

    fn make_commit(
        oid_byte: u8,
        author_ix: u32,
        ts: i64,
        is_merge: bool,
    ) -> githunk_git_types::ActivityCommitRecord {
        let mut oid = [0u8; 20];
        oid[0] = oid_byte;
        githunk_git_types::ActivityCommitRecord {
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

        let scan_a = githunk_git_types::RepoActivityHeaderScan {
            common_dir: PathBuf::from("/tmp/repo-a/.git"),
            refs_fingerprint: 111,
            tip_oids: Vec::new(),
            authors: vec![
                githunk_git_types::RawActivityAuthor {
                    name: "Me".into(),
                    email: "me@example.com".into(),
                },
                githunk_git_types::RawActivityAuthor {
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

        let scan_b = githunk_git_types::RepoActivityHeaderScan {
            common_dir: PathBuf::from("/tmp/repo-b/.git"),
            refs_fingerprint: 222,
            tip_oids: Vec::new(),
            authors: vec![githunk_git_types::RawActivityAuthor {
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
            AnyView, AppContext, Context, Entity, IntoElement, ParentElement, Render,
            StyleRefinement, Styled, TestAppContext, Window, div,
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
                    AnyView::from(self.inner.clone())
                        .cached(StyleRefinement::default().size_full()),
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
            let shell =
                cx.new(|cx| crate::tests::platform_host::new_desktop_app(startup, window, cx));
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
            context: githunk_git_types::RepoContext,
            scan: githunk_git_types::RepoActivityHeaderScan,
        }

        impl githunk_backend::AsyncActivityBackend for StubActivityBackend {
            fn resolve_repositories(
                &self,
                _roots: Vec<PathBuf>,
            ) -> githunk_backend::BoxFuture<'_, Vec<githunk_git_types::ActivityRepoEntry>>
            {
                let context = self.context.clone();
                Box::pin(async move {
                    vec![githunk_git_types::ActivityRepoEntry {
                        input_path: context.work_dir.clone(),
                        status: githunk_git_types::ActivityRepoStatus::Ready {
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
                _context: githunk_git_types::RepoContext,
                _scope: githunk_git_types::ActivityBranchScope,
                _use_mailmap: bool,
                cached_fingerprint: Option<u64>,
            ) -> githunk_backend::BoxFuture<
                '_,
                Result<
                    githunk_git_types::IncrementalHeaderScanOutcome,
                    githunk_backend::BackendError,
                >,
            > {
                let scan = self.scan.clone();
                Box::pin(async move {
                    if cached_fingerprint == Some(scan.refs_fingerprint) {
                        Ok(githunk_git_types::IncrementalHeaderScanOutcome::Unchanged)
                    } else {
                        Ok(githunk_git_types::IncrementalHeaderScanOutcome::Updated(
                            scan,
                        ))
                    }
                })
            }

            fn scan_line_stats_for_oids(
                &self,
                _context: githunk_git_types::RepoContext,
                _oids: Vec<[u8; 20]>,
            ) -> githunk_backend::BoxFuture<
                '_,
                Result<
                    HashMap<[u8; 20], githunk_git_types::CommitLineStats>,
                    githunk_backend::BackendError,
                >,
            > {
                Box::pin(async { Ok(HashMap::new()) })
            }

            fn scan_line_stats_since(
                &self,
                _context: githunk_git_types::RepoContext,
                _scope: githunk_git_types::ActivityBranchScope,
                _since_ts: Option<i64>,
            ) -> githunk_backend::BoxFuture<
                '_,
                Result<
                    HashMap<[u8; 20], githunk_git_types::CommitLineStats>,
                    githunk_backend::BackendError,
                >,
            > {
                Box::pin(async { Ok(HashMap::new()) })
            }

            fn load_commits_summary(
                &self,
                _context: githunk_git_types::RepoContext,
                _oids: Vec<[u8; 20]>,
                _use_mailmap: bool,
            ) -> githunk_backend::BoxFuture<
                '_,
                Result<Vec<githunk_git_types::ActivityCommitDetail>, githunk_backend::BackendError>,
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
            context: githunk_git_types::RepoContext {
                work_dir: work_dir.clone(),
                git_dir: common_dir.clone(),
                common_dir: common_dir.clone(),
                parent_stack: Vec::new(),
            },
            scan: githunk_git_types::RepoActivityHeaderScan {
                common_dir: common_dir.clone(),
                refs_fingerprint: 777,
                tip_oids: Vec::new(),
                authors: vec![githunk_git_types::RawActivityAuthor {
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
}
