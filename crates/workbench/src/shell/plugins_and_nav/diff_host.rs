use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_backend::BackendRouter;
use githunk_core::{CommitPair, FileBlame, oid_hex};
use githunk_diff::{DiffLinePosition, DiffLineRange, NativeDiffState as DiffState};
use githunk_platform::AppHost;
use githunk_plugin_api::{
    ActiveDiffContext, ActiveDiffTarget, BranchRefInfo, DiffSide, ResolvedRepoInfo,
    WorkbenchDiffHost, WorkbenchEvent,
};
use gpui_kit::{App, Entity, ScrollStrategy, WeakEntity};

use crate::shell::detached_diff::{DetachedRepoContext, DetachedRepoSnapshot, DetachedRepoWindowSlot};
use crate::shell::diff_trees::normalize_diff_line_range;
use crate::shell::tabs::{
    format_repo_breadcrumb, join_safe_submodule_dir, submodule_relative_path,
};
use crate::shell::{AppShell, BlameCacheEntry, RepoTab};
use githunk_ui::state::repo_tab::{ActiveDiff, Comparison};

/// Snapshot captured while `AppShell` is mutably leased by GPUI (e.g. during
/// `AppShell::render` or `app.update(cx, ...)`). Reading from this snapshot
/// prevents GPUI double-borrow panics when a plugin calls back into
/// [`WorkbenchDiffHost`] synchronously during a shell render or update frame.
struct LeasedShellSnapshot {
    active_diff_context: Option<ActiveDiffContext>,
    active_workspace_info: Option<(String, String)>,
    active_code_file_path: Option<String>,
    active_diff_state: Option<Entity<DiffState>>,
    active_blame_file: Option<Arc<FileBlame>>,
    active_tab: Option<Entity<RepoTab>>,
}

/// RAII guard that clears [`LeasedShellSnapshot`] when the enclosing
/// `AppShell` render/update scope exits (even on unwind).
pub(crate) struct DiffHostLeaseGuard {
    slot: Rc<RefCell<Option<LeasedShellSnapshot>>>,
    active: bool,
}

impl Drop for DiffHostLeaseGuard {
    fn drop(&mut self) {
        if self.active {
            *self.slot.borrow_mut() = None;
        }
    }
}

/// Generic workbench implementation of [`WorkbenchDiffHost`].
///
/// Exposes read-only diff target snapshots, code excerpt capture, branch ref
/// lookup, and diff navigation to any diff-aware plugin (Code Review, AI
/// Review, Coverage, Blame extensions) without holding any plugin-specific
/// state.
pub(crate) struct WorkbenchDiffHostImpl {
    app: WeakEntity<AppShell>,
    host: Arc<dyn AppHost>,
    router: Rc<dyn BackendRouter>,
    leased: Rc<RefCell<Option<LeasedShellSnapshot>>>,
    /// Window ID of the currently active detached Repository Diff window, if any.
    /// Used outside render leases (e.g. async ReviewController callbacks triggered
    /// by inline comment buttons inside a detached window) so diff context, file
    /// path, and code excerpts resolve against the detached window instead of the
    /// main window's active tab.
    active_detached_window: Rc<RefCell<Option<u64>>>,
}

impl WorkbenchDiffHostImpl {
    pub(crate) fn new(
        app: WeakEntity<AppShell>,
        host: Arc<dyn AppHost>,
        router: Rc<dyn BackendRouter>,
    ) -> Self {
        Self {
            app,
            host,
            router,
            leased: Rc::new(RefCell::new(None)),
            active_detached_window: Rc::new(RefCell::new(None)),
        }
    }

    pub(crate) fn set_active_detached_window(&self, window_id: Option<u64>) {
        *self.active_detached_window.borrow_mut() = window_id;
    }

    pub(crate) fn clear_active_detached_window_if(&self, window_id: u64) {
        let mut slot = self.active_detached_window.borrow_mut();
        if *slot == Some(window_id) {
            *slot = None;
        }
    }

    fn active_detached_slot<'a>(&self, shell: &'a AppShell) -> Option<&'a DetachedRepoWindowSlot> {
        let id = *self.active_detached_window.borrow();
        id.and_then(|id| shell.detached_diff.repo_window(id))
    }

    fn lease_with(&self, snapshot: LeasedShellSnapshot) -> DiffHostLeaseGuard {
        *self.leased.borrow_mut() = Some(snapshot);
        DiffHostLeaseGuard {
            slot: Rc::clone(&self.leased),
            active: true,
        }
    }

    fn inactive_lease(&self) -> DiffHostLeaseGuard {
        DiffHostLeaseGuard {
            slot: Rc::clone(&self.leased),
            active: false,
        }
    }

    fn workspace_info_for_tab(
        shell: &AppShell,
        tab: &Entity<RepoTab>,
        cx: &App,
    ) -> Option<(String, String)> {
        let repo_id = tab.read(cx).session_id.clone();
        let ws = shell.tab_state.workspaces.workspace_for_repo_id(&repo_id)?;
        Some((ws.id.clone(), ws.name.clone()))
    }

    pub(crate) fn enter_lease(&self, shell: &AppShell, cx: &App) -> DiffHostLeaseGuard {
        if self.leased.borrow().is_some() {
            return self.inactive_lease();
        }
        let active_tab = shell.active_tab();
        let active_diff_context = active_tab
            .as_ref()
            .and_then(|tab| Self::diff_context_for_tab(shell, tab, cx));
        let active_workspace_info = active_tab
            .as_ref()
            .and_then(|tab| Self::workspace_info_for_tab(shell, tab, cx));
        let active_blame_file = shell
            .file_tree_diff
            .diff_blame_enabled
            .then(|| shell.active_blame_key(cx))
            .flatten()
            .and_then(|key| match shell.file_tree_diff.blame_cache.peek(&key) {
                Some(BlameCacheEntry::Loaded(file_blame)) => Some(Arc::clone(file_blame)),
                _ => None,
            });
        self.lease_with(LeasedShellSnapshot {
            active_diff_context,
            active_workspace_info,
            active_code_file_path: shell.active_code_file_path(cx),
            active_diff_state: shell.peek_active_diff_state(cx),
            active_blame_file,
            active_tab,
        })
    }

    /// Enters a synchronous lease using an already-borrowed detached window
    /// snapshot and `DiffState`, avoiding any re-entrant `Entity::read(cx)` on
    /// `DetachedRepoDiffWindowView` while it is being rendered or updated.
    pub(crate) fn enter_detached_lease_with_snapshot(
        &self,
        shell: &AppShell,
        detached: &DetachedRepoSnapshot,
        diff_state: Entity<DiffState>,
        cx: &App,
    ) -> DiffHostLeaseGuard {
        if self.leased.borrow().is_some() {
            return self.inactive_lease();
        }
        let active_tab = shell.repository_tab(detached.tab_id, cx);
        let active_diff_context = active_tab
            .as_ref()
            .and_then(|tab| Self::diff_context_for_detached(shell, tab, detached, cx));
        let active_workspace_info = active_tab
            .as_ref()
            .and_then(|tab| Self::workspace_info_for_tab(shell, tab, cx));
        self.lease_with(LeasedShellSnapshot {
            active_diff_context,
            active_workspace_info,
            active_code_file_path: detached.path.as_ref().map(|p| p.display().to_string()),
            active_diff_state: Some(diff_state),
            active_blame_file: None,
            active_tab,
        })
    }

    pub(crate) fn enter_detached_lease(
        &self,
        shell: &AppShell,
        window_id: u64,
        cx: &App,
    ) -> DiffHostLeaseGuard {
        if self.leased.borrow().is_some() {
            return self.inactive_lease();
        }
        let Some(slot) = shell.detached_diff.repo_window(window_id) else {
            return self.lease_with(LeasedShellSnapshot {
                active_diff_context: None,
                active_workspace_info: None,
                active_code_file_path: None,
                active_diff_state: None,
                active_blame_file: None,
                active_tab: None,
            });
        };
        let (snap, diff_state) = {
            let v = slot.view.read(cx);
            (v.snapshot().clone(), v.diff_state_entity())
        };
        self.enter_detached_lease_with_snapshot(shell, &snap, diff_state, cx)
    }

    fn is_leased(&self) -> bool {
        self.leased.borrow().is_some()
    }

    fn branch_ref_info_from_tab(
        tab: &Entity<RepoTab>,
        branch_name: &str,
        cx: &App,
    ) -> Option<BranchRefInfo> {
        let tab_ref = tab.read(cx);
        let snap = tab_ref.snapshot.as_ref()?;
        let branch_ref = if branch_name.starts_with("refs/") {
            branch_name.to_owned()
        } else {
            format!("refs/heads/{branch_name}")
        };
        let tip = snap
            .branch_tips
            .iter()
            .find(|(name, _)| name.as_ref() == branch_name)
            .map(|(_, oid)| *oid)?;
        Some(BranchRefInfo {
            tab_id: tab_ref.id,
            worktree: tab_ref.active_worktree.clone(),
            generation: tab_ref.generation,
            repo_context: snap.context.clone(),
            branches: snap.branches.iter().map(|s| s.to_string()).collect(),
            remote_branches: snap.remote_branches.iter().map(|s| s.to_string()).collect(),
            branch_tips: snap
                .branch_tips
                .iter()
                .map(|(s, oid)| (s.to_string(), *oid))
                .collect(),
            tip,
            branch_ref,
        })
    }

    fn build_diff_context(
        shell: &AppShell,
        tab_ref: &RepoTab,
        target: ActiveDiffTarget,
        total_files: u32,
        target_author: Option<(String, String)>,
    ) -> Option<ActiveDiffContext> {
        let snap = tab_ref.snapshot.as_ref()?;
        let root_path = AppShell::persisted_tab_path(tab_ref);
        let normalize = |p: &Path| {
            if tab_ref.origin.is_local() {
                shell.host.normalize_path(p)
            } else {
                githunk_platform::normalize_lexical_path(p)
            }
        };
        let repo_id = shell
            .tab_state
            .workspaces
            .repo_id_for_origin_and_path_with(&tab_ref.origin, &root_path, normalize)
            .map(str::to_owned)
            .unwrap_or_else(|| tab_ref.session_id.clone());
        let root_name = shell
            .tab_state
            .workspaces
            .display_name_for_path_with(&root_path, normalize)
            .map(str::to_owned)
            .unwrap_or_else(|| {
                root_path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| root_path.display().to_string())
            });
        let submodule_path = submodule_relative_path(
            &root_path,
            &snap.context.work_dir,
            !tab_ref.parent_stack.is_empty(),
        );
        let repo_name = format_repo_breadcrumb(&root_name, submodule_path.as_deref());
        Some(ActiveDiffContext {
            repo_id,
            repo_name,
            submodule_path,
            work_dir: snap.context.work_dir.clone(),
            common_dir: snap.context.common_dir.clone(),
            origin: tab_ref.origin.clone(),
            target,
            total_files,
            target_author,
            repo_context: Some(snap.context.clone()),
            use_mailmap: shell
                .plugins
                .services()
                .get::<githunk_shell_services::MailmapPreferenceKey>()
                .is_none_or(|svc| svc.use_mailmap()),
        })
    }

    fn commit_author_for_oid(tab_ref: &RepoTab, oid: [u8; 20]) -> Option<(String, String)> {
        tab_ref.history().and_then(|h| {
            h.commits
                .iter()
                .find(|c| c.oid == oid)
                .map(|c| (c.author_name().to_owned(), c.author_email().to_owned()))
        })
    }

    fn diff_context_for_tab(
        shell: &AppShell,
        tab: &Entity<RepoTab>,
        cx: &App,
    ) -> Option<ActiveDiffContext> {
        let tab_ref = tab.read(cx);
        if matches!(
            tab_ref.active_diff_target(),
            Some(ActiveDiff::WorkingTree { .. })
        ) {
            return None;
        }
        let (target, total_files, author) = if let Some(comparison) = tab_ref.comparison_target() {
            match comparison {
                Comparison::WorkingTree { .. } => return None,
                Comparison::Commits(pair) => (
                    ActiveDiffTarget::CommitRange {
                        base_oid: oid_hex(&pair.base),
                        target_oid: oid_hex(&pair.target),
                        branch_name: None,
                    },
                    tab_ref.comparison_files(comparison).map_or(0, |f| f.len() as u32),
                    Self::commit_author_for_oid(tab_ref, pair.target),
                ),
            }
        } else {
            let oid = tab_ref.selected_commit()?;
            (
                ActiveDiffTarget::Commit { oid: oid_hex(&oid) },
                tab_ref.commit_files(oid).map_or(0, |f| f.len() as u32),
                Self::commit_author_for_oid(tab_ref, oid),
            )
        };
        Self::build_diff_context(shell, tab_ref, target, total_files, author)
    }

    pub(crate) fn diff_context_for_detached(
        shell: &AppShell,
        tab: &Entity<RepoTab>,
        detached: &DetachedRepoSnapshot,
        cx: &App,
    ) -> Option<ActiveDiffContext> {
        if detached.is_working_tree {
            return None;
        }
        let tab_ref = tab.read(cx);
        let (target, total_files, author) = match &detached.context {
            DetachedRepoContext::WorkingTree => return None,
            DetachedRepoContext::Commit { oid, .. } => (
                ActiveDiffTarget::Commit { oid: oid_hex(oid) },
                tab_ref
                    .commit_files(*oid)
                    .map_or(detached.files.len() as u32, |f| f.len() as u32),
                Self::commit_author_for_oid(tab_ref, *oid),
            ),
            DetachedRepoContext::Comparison { comparison, .. } => match comparison {
                Comparison::WorkingTree { .. } => return None,
                Comparison::Commits(pair) => (
                    ActiveDiffTarget::CommitRange {
                        base_oid: oid_hex(&pair.base),
                        target_oid: oid_hex(&pair.target),
                        branch_name: None,
                    },
                    tab_ref
                        .comparison_files(*comparison)
                        .map_or(detached.files.len() as u32, |f| f.len() as u32),
                    Self::commit_author_for_oid(tab_ref, pair.target),
                ),
            },
        };
        Self::build_diff_context(shell, tab_ref, target, total_files, author)
    }
}

impl WorkbenchDiffHost for WorkbenchDiffHostImpl {
    fn active_diff_context(&self, cx: &App) -> Option<ActiveDiffContext> {
        if let Some(snap) = self.leased.borrow().as_ref() {
            return snap.active_diff_context.clone();
        }
        let entity = self.app.upgrade()?;
        let shell = entity.read(cx);
        if let Some(slot) = self.active_detached_slot(shell)
            && let Some(tab) = shell.repository_tab(slot.tab_id, cx)
        {
            return Self::diff_context_for_detached(shell, &tab, slot.view.read(cx).snapshot(), cx);
        }
        let tab = shell.active_tab()?;
        Self::diff_context_for_tab(shell, &tab, cx)
    }

    fn open_diff_contexts(&self, cx: &App) -> Vec<ActiveDiffContext> {
        if let Some(snap) = self.leased.borrow().as_ref() {
            return snap.active_diff_context.clone().into_iter().collect();
        }
        let Some(entity) = self.app.upgrade() else {
            return Vec::new();
        };
        let shell = entity.read(cx);
        shell
            .repository_tabs()
            .filter_map(|tab| Self::diff_context_for_tab(shell, &tab, cx))
            .collect()
    }

    fn resolve_repo_info(
        &self,
        repo_id: &str,
        submodule_path: Option<&str>,
        cx: &App,
    ) -> ResolvedRepoInfo {
        let default_origin = self.router.default_origin();
        if self.is_leased() {
            return ResolvedRepoInfo {
                display_name: format_repo_breadcrumb(repo_id, submodule_path),
                work_dir: None,
                origin: default_origin,
                workspace_id: None,
                workspace_name: None,
            };
        }
        let Some(entity) = self.app.upgrade() else {
            return ResolvedRepoInfo {
                display_name: format_repo_breadcrumb(repo_id, submodule_path),
                work_dir: None,
                origin: default_origin,
                workspace_id: None,
                workspace_name: None,
            };
        };
        let shell = entity.read(cx);
        let root_path = shell
            .tab_state
            .workspaces
            .repo_path(repo_id)
            .cloned()
            .or_else(|| {
                shell.repository_tabs().find_map(|tab| {
                    let t = tab.read(cx);
                    (t.session_id == repo_id).then(|| shell.persisted_tab_path_for(t))
                })
            });
        let origin = shell
            .tab_state
            .workspaces
            .repo_entry(repo_id)
            .map(|e| e.origin.clone())
            .or_else(|| {
                shell.repository_tabs().find_map(|tab| {
                    let t = tab.read(cx);
                    (t.session_id == repo_id).then(|| t.origin.clone())
                })
            })
            .unwrap_or(default_origin);
        let root_name = root_path
            .as_deref()
            .map(|path| {
                shell
                    .tab_state
                    .workspaces
                    .display_name_for_path_with(path, |p| shell.host.normalize_path(p))
                    .map(str::to_owned)
                    .unwrap_or_else(|| {
                        path.file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.display().to_string())
                    })
            })
            .unwrap_or_else(|| repo_id.to_owned());
        let work_dir = root_path
            .as_deref()
            .and_then(|root| join_safe_submodule_dir(root, submodule_path));
        let workspace_id = shell
            .tab_state
            .workspaces
            .workspace_for_repo_id(repo_id)
            .map(|ws| ws.id.clone());
        let workspace_name = shell
            .tab_state
            .workspaces
            .workspace_for_repo_id(repo_id)
            .map(|ws| ws.name.clone());
        ResolvedRepoInfo {
            display_name: format_repo_breadcrumb(&root_name, submodule_path),
            work_dir,
            origin,
            workspace_id,
            workspace_name,
        }
    }

    fn active_workspace_info(&self, cx: &App) -> Option<(String, String)> {
        if let Some(snap) = self.leased.borrow().as_ref() {
            return snap.active_workspace_info.clone();
        }
        let entity = self.app.upgrade()?;
        let shell = entity.read(cx);
        let tab = self
            .active_detached_slot(shell)
            .and_then(|slot| shell.repository_tab(slot.tab_id, cx))
            .or_else(|| shell.active_tab())?;
        let repo_id = tab.read(cx).session_id.clone();
        let ws = shell.tab_state.workspaces.workspace_for_repo_id(&repo_id)?;
        Some((ws.id.clone(), ws.name.clone()))
    }

    fn workspace_name(&self, workspace_id: &str, cx: &App) -> Option<String> {
        if let Some(snap) = self.leased.borrow().as_ref() {
            return snap
                .active_workspace_info
                .as_ref()
                .filter(|(id, _)| id == workspace_id)
                .map(|(_, name)| name.clone());
        }
        let entity = self.app.upgrade()?;
        let shell = entity.read(cx);
        shell
            .tab_state
            .workspaces
            .workspaces()
            .iter()
            .find(|ws| ws.id == workspace_id)
            .map(|ws| ws.name.clone())
    }

    fn active_code_file_path(&self, cx: &App) -> Option<String> {
        if let Some(snap) = self.leased.borrow().as_ref() {
            return snap.active_code_file_path.clone();
        }
        let entity = self.app.upgrade()?;
        let shell = entity.read(cx);
        if let Some(slot) = self.active_detached_slot(shell) {
            return slot
                .view
                .read(cx)
                .snapshot()
                .path
                .as_ref()
                .map(|p| p.display().to_string());
        }
        shell.active_code_file_path(cx)
    }

    fn normalize_diff_range(
        &self,
        path: &str,
        side: DiffSide,
        start_line: usize,
        end_line: usize,
        cx: &App,
    ) -> (DiffSide, usize, usize) {
        let diff_state = if let Some(snap) = self.leased.borrow().as_ref() {
            snap.active_diff_state.clone()
        } else {
            self.app.upgrade().and_then(|entity| {
                let shell = entity.read(cx);
                if let Some(slot) = self.active_detached_slot(shell) {
                    return Some(slot.view.read(cx).diff_state_entity());
                }
                shell.peek_active_diff_state(cx)
            })
        };
        let files = diff_state
            .map(|state| state.read(cx).files().to_vec())
            .unwrap_or_default();
        let range = DiffLineRange::new(path.to_owned(), side, start_line, end_line);
        normalize_diff_line_range(&range, &files)
    }

    fn capture_active_diff_excerpt(
        &self,
        path: &str,
        side: Option<&str>,
        start_line: Option<u32>,
        end_line: Option<u32>,
        cx: &App,
    ) -> Option<String> {
        let (blame_file, diff_state) = if let Some(snap) = self.leased.borrow().as_ref() {
            (
                snap.active_blame_file.clone(),
                snap.active_diff_state.clone(),
            )
        } else {
            let entity = self.app.upgrade()?;
            let shell = entity.read(cx);
            if let Some(slot) = self.active_detached_slot(shell) {
                (None, Some(slot.view.read(cx).diff_state_entity()))
            } else {
                let blame = if shell.file_tree_diff.diff_blame_enabled {
                    shell.active_blame_key(cx).and_then(|key| {
                        match shell.file_tree_diff.blame_cache.peek(&key) {
                            Some(BlameCacheEntry::Loaded(b)) => Some(Arc::clone(b)),
                            _ => None,
                        }
                    })
                } else {
                    None
                };
                (blame, shell.peek_active_diff_state(cx))
            }
        };
        if let Some(file_blame) = blame_file {
            let start = start_line? as usize;
            let end = end_line.map(|n| n as usize).unwrap_or(start).max(start);
            let mut lines = Vec::new();
            for line_no in start..=end {
                if let Some(line) = file_blame.line(line_no) {
                    lines.push(line.content.clone());
                }
            }
            if !lines.is_empty() {
                return Some(lines.join("\n"));
            }
        }
        let state = diff_state?;
        let files = state.read(cx).files().to_vec();
        let file = files.iter().find(|f| f.path() == path)?;
        let source_lines: Vec<(DiffSide, usize, &str)> = file
            .source_lines()
            .into_iter()
            .map(|(pos, text)| (pos.side(), pos.line(), text))
            .collect();
        githunk_diff::extract_code_excerpt_from_source_lines(
            &source_lines,
            side,
            start_line,
            end_line,
        )
    }

    fn branch_ref_info(&self, branch_name: &str, cx: &App) -> Option<BranchRefInfo> {
        let tab = if let Some(snap) = self.leased.borrow().as_ref() {
            snap.active_tab.clone()?
        } else {
            let entity = self.app.upgrade()?;
            entity.read(cx).active_tab()?
        };
        Self::branch_ref_info_from_tab(&tab, branch_name, cx)
    }

    fn is_tab_current(&self, tab_id: u64, worktree: &Path, generation: u64, cx: &App) -> bool {
        let tab = if let Some(snap) = self.leased.borrow().as_ref() {
            snap.active_tab.clone()
        } else {
            self.app
                .upgrade()
                .and_then(|entity| entity.read(cx).active_tab())
        };
        tab.is_some_and(|tab| {
            let t = tab.read(cx);
            t.id == tab_id && t.active_worktree == worktree && t.generation == generation
        })
    }

    fn select_diff_file(&self, path: PathBuf, is_comparison: bool, cx: &mut App) {
        let app = self.app.clone();
        let run = move |cx: &mut App| {
            let _ = app.update(cx, |app, cx| {
                if is_comparison {
                    app.select_comparison_path(path, cx);
                } else {
                    app.select_commit_path(path, cx);
                }
            });
        };
        if self.is_leased() {
            cx.defer(run);
        } else {
            run(cx);
        }
    }

    fn scroll_and_focus_code_line(
        &self,
        path: &str,
        side: DiffSide,
        line: usize,
        cx: &mut App,
    ) -> bool {
        let path_owned = path.to_owned();
        let diff_side = side;
        if self.is_leased() {
            let app = self.app.clone();
            cx.defer(move |cx| {
                let _ = app.update(cx, |app, cx| {
                    if let Some(diff_state) = app.active_diff_state(cx) {
                        let pos = DiffLinePosition::new(path_owned, diff_side, line);
                        if diff_state.read(cx).has_line(&pos) {
                            app.set_code_cursor(pos.clone(), cx);
                            diff_state.update(cx, |state, cx| state.scroll_to_line(pos, cx));
                            cx.notify();
                        }
                    }
                });
            });
            return true;
        }
        self.app
            .update(cx, |app, cx| {
                if app.file_tree_diff.diff_blame_enabled {
                    let Some(key) = app.active_blame_key(cx) else {
                        return false;
                    };
                    let Some(BlameCacheEntry::Loaded(file_blame)) =
                        app.file_tree_diff.blame_cache.peek(&key).cloned()
                    else {
                        return false;
                    };
                    if line == 0 || line > file_blame.lines.len() {
                        return false;
                    }
                    let pos = DiffLinePosition::new(path_owned, DiffSide::Modified, line);
                    app.set_code_cursor(pos.clone(), cx);
                    app.file_tree_diff.blame_expanded_line = Some(pos);
                    app.file_tree_diff
                        .blame_scroll
                        .scroll_to_item(line - 1, ScrollStrategy::Center);
                    cx.notify();
                    return true;
                }
                let Some(diff_state) = app.active_diff_state(cx) else {
                    return false;
                };
                let pos = DiffLinePosition::new(path_owned, diff_side, line);
                if !diff_state.read(cx).has_line(&pos) {
                    return false;
                }
                app.set_code_cursor(pos.clone(), cx);
                diff_state.update(cx, |state, cx| state.scroll_to_line(pos, cx));
                cx.notify();
                true
            })
            .unwrap_or(false)
    }

    fn set_code_cursor(&self, path: &str, side: DiffSide, line: usize, cx: &mut App) {
        let pos = DiffLinePosition::new(path.to_owned(), side, line);
        let app = self.app.clone();
        let run = move |cx: &mut App| {
            let _ = app.update(cx, |app, cx| app.set_code_cursor(pos, cx));
        };
        if self.is_leased() {
            cx.defer(run);
        } else {
            run(cx);
        }
    }

    fn clear_diff_selection(&self, cx: &mut App) {
        if let Some(state) = self
            .leased
            .borrow()
            .as_ref()
            .and_then(|snap| snap.active_diff_state.clone())
        {
            state.update(cx, |state, cx| state.set_selected_lines(None, cx));
            return;
        }
        let detached_state = self.app.upgrade().and_then(|entity| {
            let shell = entity.read(cx);
            self.active_detached_slot(shell)
                .map(|slot| slot.view.read(cx).diff_state_entity())
        });
        if let Some(state) = detached_state {
            state.update(cx, |state, cx| state.set_selected_lines(None, cx));
            return;
        }
        let _ = self.app.update(cx, |app, cx| {
            if let Some(state) = app.active_diff_state(cx) {
                state.update(cx, |state, cx| state.set_selected_lines(None, cx));
            }
        });
    }

    fn open_commit_target(&self, oid: [u8; 20], cx: &mut App) {
        let app = self.app.clone();
        let run = move |cx: &mut App| {
            let _ = app.update(cx, |app, cx| {
                if let Some(tab) = app.active_tab() {
                    tab.update(cx, |tab, _| tab.clear_commit_selection());
                }
                app.select_commit(oid, cx);
            });
        };
        if self.is_leased() {
            cx.defer(run);
        } else {
            run(cx);
        }
    }

    fn open_commit_pair_target(&self, base: [u8; 20], target: [u8; 20], cx: &mut App) {
        let app = self.app.clone();
        let run = move |cx: &mut App| {
            let _ = app.update(cx, |app, cx| {
                let Some(tab) = app.active_tab() else {
                    return;
                };
                let pair = CommitPair::new(base, target);
                let comparison = Comparison::Commits(pair);
                tab.update(cx, |tab, cx| {
                    tab.compare_commit_pair(base, target);
                    cx.notify();
                });
                app.sync_commit_file_tree(cx);
                app.load_comparison_files(tab.clone(), comparison, cx);
                app.load_comparison_diff(tab, cx);
                cx.notify();
            });
        };
        if self.is_leased() {
            cx.defer(run);
        } else {
            run(cx);
        }
    }

    fn show_tab_notice(&self, message: String, cx: &mut App) {
        if let Some(tab) = self
            .leased
            .borrow()
            .as_ref()
            .and_then(|snap| snap.active_tab.clone())
        {
            tab.update(cx, |tab, cx| {
                tab.notice = Some(message);
                cx.notify();
            });
            return;
        }
        let _ = self.app.update(cx, |app, cx| {
            if let Some(tab) = app.active_tab() {
                tab.update(cx, |tab, cx| {
                    tab.notice = Some(message);
                    cx.notify();
                });
            }
        });
    }

    fn emit_event(&self, event: WorkbenchEvent, cx: &mut App) {
        let app = self.app.clone();
        let run = move |cx: &mut App| {
            let _ = app.update(cx, |app, cx| {
                app.emit_plugin_event(event, cx);
            });
        };
        if self.is_leased() {
            cx.defer(run);
        } else {
            run(cx);
        }
    }

    fn notify_shell(&self, cx: &mut App) {
        let app = self.app.clone();
        let notify_detached = move |views: Vec<Entity<crate::shell::detached_diff::DetachedRepoDiffWindowView>>, cx: &mut App| {
            if !views.is_empty() {
                cx.defer(move |cx| {
                    for view in views {
                        view.update(cx, |_, cx| cx.notify());
                    }
                });
            }
        };
        if self.is_leased() {
            cx.defer(move |cx| {
                let views = app
                    .update(cx, |shell, cx| {
                        cx.notify();
                        shell
                            .detached_diff
                            .repo_windows
                            .iter()
                            .map(|slot| slot.view.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                notify_detached(views, cx);
            });
            return;
        }
        let views = app
            .update(cx, |shell, cx| {
                cx.notify();
                shell
                    .detached_diff
                    .repo_windows
                    .iter()
                    .map(|slot| slot.view.clone())
                    .collect()
            })
            .unwrap_or_default();
        notify_detached(views, cx);
    }

    fn can_edit_working_tree_file(&self, _rel_path: &str, cx: &App) -> bool {
        if !self.host.capabilities().is_desktop {
            return false;
        }
        let tab = if let Some(snap) = self.leased.borrow().as_ref() {
            snap.active_tab.clone()
        } else {
            self.app
                .upgrade()
                .and_then(|entity| entity.read(cx).active_tab())
        };
        tab.is_some_and(|tab| tab.read(cx).origin.is_local())
    }

    fn apply_working_tree_line_replacement(
        &self,
        rel_path: &str,
        start_line: usize,
        end_line: usize,
        expected_lines: &[String],
        replacement: &str,
        cx: &mut App,
    ) -> Result<(), String> {
        if !self.host.capabilities().is_desktop {
            return Err("Editing working tree files is only supported on desktop.".to_owned());
        }
        let tab = if let Some(snap) = self.leased.borrow().as_ref() {
            snap.active_tab.clone()
        } else {
            self.app
                .upgrade()
                .and_then(|entity| entity.read(cx).active_tab())
        }
        .ok_or_else(|| "No active repository tab.".to_owned())?;
        let (is_local, work_dir) = {
            let t = tab.read(cx);
            let dir = t.snapshot.as_ref().map(|s| s.context.work_dir.clone());
            (t.origin.is_local(), dir)
        };
        if !is_local {
            return Err("Editing files in remote repositories is not supported.".to_owned());
        }
        let work_dir =
            work_dir.ok_or_else(|| "Repository worktree path is unavailable.".to_owned())?;
        let bytes = self
            .host
            .read_workspace_file(&work_dir, Path::new(rel_path))
            .map_err(|err| err.to_string())?;
        let source = String::from_utf8(bytes)
            .map_err(|_| "File is not valid UTF-8 and cannot be patched in place.".to_owned())?;
        let updated = githunk_platform::replace_lines_in_text(
            &source,
            start_line,
            end_line,
            expected_lines,
            replacement,
        )
        .map_err(|err| match err {
            githunk_platform::TextLineReplaceError::OutOfRange {
                start_line,
                end_line,
                total_lines,
            } => format!(
                "Line range {start_line}-{end_line} is out of range (file has {total_lines} lines)."
            ),
            githunk_platform::TextLineReplaceError::ContentMismatch { line } => {
                format!(
                    "File changed on disk at line {line}; replacement could not be applied safely."
                )
            }
        })?;
        self.host
            .write_workspace_file(&work_dir, Path::new(rel_path), updated.as_bytes())
            .map_err(|err| err.to_string())?;
        let app = self.app.clone();
        let tab_for_refresh = tab.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| {
                app.refresh_tab_inner(tab_for_refresh, cx, false, false, false);
            });
        });
        Ok(())
    }

    fn host(&self) -> Arc<dyn AppHost> {
        Arc::clone(&self.host)
    }

    fn router(&self) -> Rc<dyn BackendRouter> {
        Rc::clone(&self.router)
    }

    fn diff_view_preferences(&self, cx: &App) -> githunk_plugin_api::DiffViewPreferences {
        let Some(entity) = self.app.upgrade() else {
            return githunk_plugin_api::DiffViewPreferences::default();
        };
        let shell = entity.read(cx);
        githunk_plugin_api::DiffViewPreferences {
            mode: shell.file_tree_diff.diff_mode,
            full_context: shell.file_tree_diff.diff_full_context,
            inline_unit: shell.file_tree_diff.diff_inline_mode.to_inline_unit(),
            multi_file: shell.file_tree_diff.diff_multi_file,
        }
    }

    fn set_diff_view_preferences(
        &self,
        prefs: githunk_plugin_api::DiffViewPreferences,
        cx: &mut App,
    ) {
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |shell, cx| {
                let inline_mode = match prefs.inline_unit {
                    Some(githunk_diff::DiffInlineUnit::Word) => {
                        githunk_ui::settings::DiffInlineMode::Words
                    }
                    Some(githunk_diff::DiffInlineUnit::Character) => {
                        githunk_ui::settings::DiffInlineMode::Characters
                    }
                    None => githunk_ui::settings::DiffInlineMode::WholeLines,
                };
                shell.file_tree_diff.diff_mode = prefs.mode;
                shell.file_tree_diff.diff_full_context = prefs.full_context;
                shell.file_tree_diff.diff_inline_mode = inline_mode;
                shell.file_tree_diff.diff_multi_file = prefs.multi_file;
                shell.settings_form.settings.diff_mode = prefs.mode;
                shell.settings_form.settings.diff_full_context = prefs.full_context;
                shell.settings_form.settings.diff_inline_mode = inline_mode;
                shell.settings_form.settings.diff_multi_file = prefs.multi_file;
                shell.save_settings();
                cx.notify();
            });
        });
    }
}
