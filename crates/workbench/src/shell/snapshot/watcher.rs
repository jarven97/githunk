use super::*;

impl AppShell {
    pub fn suppress_watcher_after_internal_op(&mut self) {
        self.watcher.watch_suppress_until = Some(Instant::now() + Duration::from_millis(750));
    }

    pub fn record_worktree_scan_duration(&mut self, elapsed: Duration) {
        self.watcher.last_worktree_scan_duration = elapsed;
        let cooldown_ms = (elapsed.as_millis() as u64)
            .saturating_mul(3)
            .clamp(300, 5_000);
        self.watcher.next_worktree_refresh_after =
            Some(Instant::now() + Duration::from_millis(cooldown_ms));
    }

    pub fn watch_active(&mut self, cx: &mut Context<Self>) {
        use futures::{FutureExt as _, StreamExt as _};

        let Some((origin, path)) = self.active_tab().and_then(|tab| {
            let tab_ref = tab.read(cx);
            tab_ref
                .snapshot
                .as_ref()
                .map(|snapshot| (tab_ref.origin.clone(), snapshot.context.work_dir.clone()))
        }) else {
            self.watcher.watch_generation += 1;
            let old_guard = self.watcher._watch_guard.take();
            drop_watch_guard_in_background(old_guard, cx.background_executor());
            self.watcher.watch_task = None;
            self.watcher.watched_key = None;
            self.watcher.next_worktree_refresh_after = None;
            self.watcher.pending_worktree_refresh_scope = None;
            return;
        };
        let watch_key = (origin.connection_key(), path.clone());
        if self.watcher.watched_key.as_ref() == Some(&watch_key)
            && self.watcher._watch_guard.is_some()
        {
            return;
        }
        self.watcher.watch_generation += 1;
        let generation = self.watcher.watch_generation;
        let old_guard = self.watcher._watch_guard.take();
        drop_watch_guard_in_background(old_guard, cx.background_executor());
        self.watcher.watch_task = None;
        self.watcher.watched_key = Some(watch_key);
        self.watcher.next_worktree_refresh_after = None;
        self.watcher.pending_worktree_refresh_scope = None;
        // Never spawn real OS FSEvents/notify watcher threads under GPUI's
        // deterministic `TestScheduler`: waking a local GPUI foreground task
        // from an external OS thread triggers a non-determinism panic/SIGABRT.
        if cfg!(any(test, feature = "test-support")) {
            return;
        }
        let Some(bundle) = self.bundle_for_origin(&origin) else {
            return;
        };
        if !bundle.capabilities.supports_watch {
            return;
        }
        let app = cx.weak_entity();
        self.watcher.watch_task = Some(cx.spawn(async move |_, cx| {
            let subscription = match bundle.watch.subscribe(vec![path]).await {
                Ok(sub) => sub,
                Err(error) => {
                    app_log::warn("repo", "watcher-init", error.to_string());
                    return;
                }
            };
            let (mut rx, guard) = subscription.into_parts();
            let mut guard_slot = Some(guard);
            let Ok(attached) = app.update(cx, |app_cx, _| {
                if app_cx.watcher.watch_generation != generation {
                    return false;
                }
                app_cx.watcher._watch_guard = guard_slot.take();
                true
            }) else {
                drop_watch_guard_in_background(guard_slot.take(), cx.background_executor());
                return;
            };
            if !attached {
                drop_watch_guard_in_background(guard_slot.take(), cx.background_executor());
                return;
            }
            let mut pending_cooldown_wait: Option<Duration> = None;
            loop {
                // Pure event-driven wait when idle (0 timers, 0 main-thread wakeups).
                // Only arm a one-shot timer when a worktree-files refresh was
                // deferred by the adaptive scan cooldown.
                let first_event: Option<WatchEvent> =
                    if let Some(wait) = pending_cooldown_wait.take() {
                        let mut next_fut = rx.next().fuse();
                        let mut timer_fut = cx.background_executor().timer(wait).fuse();
                        futures::select_biased! {
                            ev = next_fut => {
                                let Some(ev) = ev else { break; };
                                Some(ev)
                            }
                            _ = timer_fut => None,
                        }
                    } else {
                        let Some(ev) = rx.next().await else {
                            break;
                        };
                        Some(ev)
                    };

                let mut incoming_scope = WatchScope::EMPTY;
                let mut failed_error = None;
                if let Some(ev) = first_event {
                    match ev {
                        WatchEvent::Changed(scope) => {
                            incoming_scope = incoming_scope.union(scope);
                        }
                        WatchEvent::Failed(error) => {
                            failed_error = Some(error);
                        }
                    }
                }
                if failed_error.is_none() {
                    while let Ok(ev) = rx.try_recv() {
                        match ev {
                            WatchEvent::Changed(scope) => {
                                incoming_scope = incoming_scope.union(scope);
                            }
                            WatchEvent::Failed(error) => {
                                failed_error = Some(error);
                                break;
                            }
                        }
                    }
                }

                let Ok((running, changed_scope, retry_watcher, next_cooldown)) =
                    app.update(cx, |app_cx, cx| {
                        if app_cx.watcher.watch_generation != generation {
                            return (false, WatchScope::EMPTY, false, None);
                        }
                        if let Some(error) = failed_error {
                            let message = t!("commit.file_watcher", error = error).to_string();
                            if let Some(tab) = app_cx.active_tab() {
                                tab.update(cx, |tab, _| tab.notice = Some(message));
                            }
                            let failed_guard = app_cx.watcher._watch_guard.take();
                            drop_watch_guard_in_background(failed_guard, cx.background_executor());
                            app_cx.watcher.watched_key = None;
                            app_cx.watcher.pending_worktree_refresh_scope = None;
                            return (true, WatchScope::EMPTY, true, None);
                        }

                        let now = Instant::now();
                        let suppressed = app_cx
                            .watcher
                            .watch_suppress_until
                            .is_some_and(|until| now < until);
                        if !suppressed {
                            app_cx.watcher.watch_suppress_until = None;
                        }
                        if suppressed {
                            incoming_scope = WatchScope::EMPTY;
                        }
                        let cooldown_remaining = app_cx
                            .watcher
                            .next_worktree_refresh_after
                            .and_then(|until| until.checked_duration_since(now));
                        if !incoming_scope.is_empty() {
                            if incoming_scope.is_worktree_files_only()
                                && let Some(rem) = cooldown_remaining
                            {
                                let merged = app_cx
                                    .watcher
                                    .pending_worktree_refresh_scope
                                    .unwrap_or(WatchScope::EMPTY)
                                    .union(incoming_scope);
                                app_cx.watcher.pending_worktree_refresh_scope = Some(merged);
                                (true, WatchScope::EMPTY, false, Some(rem))
                            } else {
                                let pending = app_cx
                                    .watcher
                                    .pending_worktree_refresh_scope
                                    .take()
                                    .unwrap_or(WatchScope::EMPTY);
                                (true, incoming_scope.union(pending), false, None)
                            }
                        } else if cooldown_remaining.is_none()
                            && let Some(pending) =
                                app_cx.watcher.pending_worktree_refresh_scope.take()
                        {
                            (true, pending, false, None)
                        } else {
                            let rem = if app_cx.watcher.pending_worktree_refresh_scope.is_some() {
                                cooldown_remaining
                            } else {
                                None
                            };
                            (true, WatchScope::EMPTY, false, rem)
                        }
                    })
                else {
                    break;
                };
                if !running {
                    break;
                }
                pending_cooldown_wait = next_cooldown;
                if !changed_scope.is_empty() {
                    let Ok(keep_watching) = app.update(cx, |app, cx| {
                        if let Some(tab) = app.active_tab() {
                            if changed_scope.bits() == WatchScope::REFS_OR_HEAD.bits() {
                                let tab_ref = tab.read(cx);
                                let root_repo_id = app
                                    .tab_state
                                    .workspaces
                                    .repo_id_for_origin_and_path_with(
                                        &tab_ref.origin,
                                        &tab_ref.root_repo_path,
                                        |p| {
                                            if tab_ref.origin.is_local() {
                                                app.host.normalize_path(p)
                                            } else {
                                                githunk_platform::normalize_lexical_path(p)
                                            }
                                        },
                                    );
                                let bg_auto_fetch_active = root_repo_id
                                    .into_iter()
                                    .chain(std::iter::once(tab_ref.session_id.as_str()))
                                    .any(|id| {
                                        app.sync_registry.is_syncing(id)
                                            && !app.sync_registry.is_manual_syncing(id)
                                    });
                                if bg_auto_fetch_active {
                                    // Background auto-fetch is actively updating remote refs and
                                    // will invoke `refresh_tab_after_auto_fetch` upon completion.
                                    return true;
                                }
                            }
                            let path = tab.read(cx).active_worktree.display().to_string();
                            app_log::info(
                                "watcher",
                                "repo-changed",
                                format!("{path} ({changed_scope:?})"),
                            );
                            let scan_other_worktrees =
                                changed_scope.intersects(WatchScope::WORKTREES_META);
                            app.refresh_tab_scoped(tab, changed_scope, scan_other_worktrees, cx);
                            true
                        } else {
                            false
                        }
                    }) else {
                        break;
                    };
                    if !keep_watching {
                        break;
                    }
                }
                if retry_watcher {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let _ = app.update(cx, |app, cx| {
                        if app.watcher.watch_generation == generation {
                            app.watch_active(cx);
                        }
                    });
                    break;
                }
            }
        }));
    }
}

/// Drops an OS file-watcher guard on a background thread so macOS FSEvents
/// teardown (`FSEventStreamStop` / `Invalidate`) never stalls the GPUI main
/// thread during tab switches or window teardown.
pub(super) fn drop_watch_guard_in_background(
    guard: Option<githunk_backend::WatchGuard>,
    executor: &gpui_kit::BackgroundExecutor,
) {
    let Some(guard) = guard else {
        return;
    };
    #[cfg(all(not(target_family = "wasm"), not(any(test, feature = "test-support"))))]
    {
        executor
            .spawn(async move {
                drop(guard);
            })
            .detach();
    }
    #[cfg(any(target_family = "wasm", test, feature = "test-support"))]
    {
        let _ = executor;
        drop(guard);
    }
}

pub(super) fn format_merge_commit_message(
    merge_msg: Option<&str>,
    conflict_paths: &[String],
    fallback_summary: &str,
) -> String {
    let summary = merge_msg
        .and_then(|raw| {
            raw.lines()
                .map(str::trim)
                .find(|line| !line.is_empty() && !line.starts_with('#'))
        })
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| fallback_summary.to_owned());
    let description = if conflict_paths.is_empty() {
        String::new()
    } else {
        format!("Conflicts:\n{}", conflict_paths.join("\n"))
    };
    ui::join_commit_message(&summary, &description)
}

/// Returns `true` when an active merge/rebase/cherry-pick/revert conflict
/// session ended externally (e.g. completed or aborted in another client or
/// terminal) during a background/watcher refresh.
pub(super) fn detect_external_conflict_exit(
    is_external_refresh: bool,
    had_conflicts: bool,
    had_in_progress_op: bool,
    has_conflicts_now: bool,
    has_in_progress_op_now: bool,
) -> bool {
    is_external_refresh
        && (had_conflicts || had_in_progress_op)
        && !has_conflicts_now
        && !has_in_progress_op_now
}
