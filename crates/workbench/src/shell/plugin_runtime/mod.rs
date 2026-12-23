mod runtime;
#[cfg(test)]
mod tests;

use githunk_plugin_api::{
    ActivityRuntimeServiceKey, ActivitySummaryScope, ActivitySummaryService,
    ActivitySummarySnapshot, GitOperationKind, WorkbenchEvent, WorkspaceAlertState,
};

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PluginRuntimeFastKey {
    win_w_bits: u32,
    win_h_bits: u32,
    rem_scale_bits: u32,
    pub(crate) is_busy: bool,
    modal_open: bool,
    active_tab_id: Option<u64>,
    active_tab_generation: u64,
    changes_ptr: usize,
    changes_len: usize,
    merge_head_present: bool,
    rebase_in_progress: bool,
    bisect_in_progress: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RuntimeWorkspaceSnapshot {
    repo_name: Option<String>,
    alert_state: WorkspaceAlertState,
    conflict_count: usize,
    dirty_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginRuntimeSyncKey {
    pub(crate) fast: PluginRuntimeFastKey,
    raw_busy_label: Option<String>,
    busy_label: Option<String>,
    workspace: RuntimeWorkspaceSnapshot,
}

impl AppShell {
    pub fn update_activity_summary(
        &mut self,
        summary: ActivitySummarySnapshot,
        cx: &mut Context<Self>,
    ) {
        self.emit_plugin_event(WorkbenchEvent::ActivitySummaryUpdated { summary }, cx);
    }
}

#[cfg(not(any(test, feature = "test-support")))]
const ACTIVITY_SUMMARY_REFRESH_DEBOUNCE: Duration = Duration::from_millis(300);

/// Host [`ActivitySummaryService`] implementation registered in
/// [`githunk_plugin_api::ServiceRegistry`] under
/// [`githunk_plugin_api::ActivitySummaryServiceKey`].
pub(crate) struct AppShellActivitySummaryService {
    app: WeakEntity<AppShell>,
}

impl AppShellActivitySummaryService {
    pub(crate) fn new(app: WeakEntity<AppShell>) -> Self {
        Self { app }
    }
}

impl ActivitySummaryService for AppShellActivitySummaryService {
    fn request_summary(&self, scope: ActivitySummaryScope, cx: &mut App) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| app.request_activity_summary(scope, cx));
        });
    }
}

impl AppShell {
    /// Schedules an asynchronous background commit-activity summary scan for
    /// `scope` (debounced in production to coalesce bursts of repo events) and
    /// broadcasts [`WorkbenchEvent::ActivitySummaryUpdated`] when complete.
    pub fn request_activity_summary(
        &mut self,
        scope: ActivitySummaryScope,
        cx: &mut Context<Self>,
    ) {
        #[cfg(any(test, feature = "test-support"))]
        let debounce = None;
        #[cfg(not(any(test, feature = "test-support")))]
        let debounce = Some(ACTIVITY_SUMMARY_REFRESH_DEBOUNCE);
        self.spawn_activity_summary_scan(scope, debounce, cx);
    }

    pub(crate) fn spawn_activity_summary_scan(
        &mut self,
        scope: ActivitySummaryScope,
        debounce: Option<Duration>,
        cx: &mut Context<Self>,
    ) {
        let Some(activity_backend) = self.services.activity.clone() else {
            self.activity_summary_scan_task = None;
            return;
        };
        let Some(svc) = self.plugins.services().get::<ActivityRuntimeServiceKey>() else {
            self.activity_summary_scan_task = None;
            return;
        };
        let mut raw_open_paths: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
        for tab in self.repository_tabs() {
            let tab_ref = tab.read(cx);
            if !tab_ref.origin.is_local() {
                continue;
            }
            let extra_worktree =
                (!tab_ref.parent_stack.is_empty()).then(|| tab_ref.active_worktree.clone());
            raw_open_paths.push((tab_ref.root_repo_path.clone(), extra_worktree));
        }
        let recent_paths: Vec<PathBuf> = self
            .tab_state
            .workspaces
            .repositories()
            .iter()
            .filter(|entry| entry.origin.is_local())
            .map(|entry| entry.path.clone())
            .collect();
        if raw_open_paths.is_empty() && recent_paths.is_empty() {
            self.activity_summary_scan_task = None;
            return;
        }
        let scope_repo = match scope {
            ActivitySummaryScope::CurrentRepository => self.active_tab().and_then(|tab| {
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
            ActivitySummaryScope::AllRepositories => None,
        };
        let prefs = self
            .settings_form
            .settings
            .activity
            .to_activity_preferences();
        let cache_dir = self.activity_cache_dir.clone();
        let host = Arc::clone(&self.host);
        self.activity_summary_scan_gen = self.activity_summary_scan_gen.wrapping_add(1);
        let scan_gen = self.activity_summary_scan_gen;
        let app_weak = cx.weak_entity();
        let resolve_open_paths: Box<dyn FnOnce() -> Vec<PathBuf> + Send> = Box::new(move || {
            let mut paths = Vec::with_capacity(raw_open_paths.len());
            for (root, extra_worktree) in raw_open_paths {
                paths.push(host.normalize_path(&root));
                if let Some(worktree) = extra_worktree {
                    paths.push(worktree);
                }
            }
            paths
        });
        let on_done: githunk_plugin_api::ActivityHostSummaryFn =
            std::rc::Rc::new(move |summary, cx| {
                app_weak
                    .update(cx, |app, cx| {
                        if app.activity_summary_scan_gen == scan_gen {
                            app.update_activity_summary(summary, cx);
                        }
                    })
                    .ok();
            });
        self.activity_summary_scan_task = Some(svc.request_summary_scan(
            activity_backend,
            Some(cache_dir),
            resolve_open_paths,
            recent_paths,
            scope_repo,
            prefs,
            debounce,
            on_done,
            cx,
        ));
    }
}
