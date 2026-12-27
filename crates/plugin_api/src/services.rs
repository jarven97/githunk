use std::cell::RefCell;
use std::rc::Rc;

pub use githunk_plugin_core::{ServiceKey, ServiceRegistry, ServiceRegistryView};

/// Scope of repositories included in an asynchronous commit activity summary scan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActivitySummaryScope {
    /// Aggregate commit activity across all open and recent local repositories.
    #[default]
    AllRepositories,
    /// Restrict commit activity to the currently active repository tab.
    CurrentRepository,
}

/// Host-provided asynchronous commit activity summary scanner.
///
/// Plugins opt in by calling [`Self::request_summary`]; when the background
/// scan finishes, the host broadcasts [`crate::WorkbenchEvent::ActivitySummaryUpdated`].
pub trait ActivitySummaryService: 'static {
    fn request_summary(&self, scope: ActivitySummaryScope, cx: &mut gpui_kit::App);
}

/// [`ServiceKey`] for discovering the host's optional [`ActivitySummaryService`].
pub struct ActivitySummaryServiceKey;
impl ServiceKey for ActivitySummaryServiceKey {
    type Service = dyn ActivitySummaryService;
}

/// Scope describing which repository tabs or panels are about to be closed
/// when querying registered [`CloseGuard`]s.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloseGuardScope {
    pub closing_all: bool,
    pub closing_tab_ids: Vec<u64>,
    pub closing_repo_ids: Vec<String>,
    pub closing_active_tab: bool,
    /// When `Some(has_repo)`, the user is closing the bottom panel rather than
    /// repository tabs (`true` for repository-scoped panel, `false` for
    /// non-repo/fallback scope).
    pub closing_bottom_panel_has_repo: Option<bool>,
}

/// Human-readable blocker reported by a [`CloseGuard`] explaining why closing
/// tabs, a window, or the application should prompt for confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloseBlocker {
    pub source_id: String,
    pub message: String,
}

/// Background closure returned by [`CloseGuard::prepare_async_check`] for
/// off-main-thread inspection (such as probing OS child processes).
pub type CloseGuardBackgroundTask = Box<dyn FnOnce() -> Vec<CloseBlocker> + Send + 'static>;

/// Guard registered with [`CloseGuardRegistry`] by any plugin or subsystem
/// that owns unsaved work or running tasks and needs to intercept close events.
pub trait CloseGuard: 'static {
    fn check(&self, scope: &CloseGuardScope, cx: &gpui_kit::App) -> Vec<CloseBlocker>;

    /// Optional background check for guards that inspect external OS resources
    /// without blocking the UI thread. Returning `Some(task)` schedules `task`
    /// on a background executor instead of running [`Self::check`] synchronously.
    fn prepare_async_check(
        &self,
        _scope: &CloseGuardScope,
        _cx: &gpui_kit::App,
    ) -> Option<CloseGuardBackgroundTask> {
        None
    }

    fn on_discard(&self, _scope: &CloseGuardScope, _cx: &mut gpui_kit::App) {}
}

/// Host-provided registry of [`CloseGuard`]s queried before closing tabs,
/// closing a window, or quitting the application.
#[derive(Default)]
pub struct CloseGuardRegistry {
    guards: RefCell<Vec<(&'static str, Rc<dyn CloseGuard>)>>,
}

impl CloseGuardRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers or replaces the [`CloseGuard`] owned by `owner`.
    pub(crate) fn register(&self, owner: &'static str, guard: Rc<dyn CloseGuard>) {
        let mut guards = self.guards.borrow_mut();
        if let Some((_, existing)) = guards.iter_mut().find(|(id, _)| *id == owner) {
            *existing = guard;
        } else {
            guards.push((owner, guard));
        }
    }

    /// Removes all guards owned by `owner`, returning how many were dropped.
    pub(crate) fn unregister_by_owner(&self, owner: &str) -> usize {
        let mut guards = self.guards.borrow_mut();
        let before = guards.len();
        guards.retain(|(id, _)| *id != owner);
        before - guards.len()
    }

    /// Collects all [`CloseBlocker`]s synchronously across registered guards for `scope`.
    pub fn check(&self, scope: &CloseGuardScope, cx: &gpui_kit::App) -> Vec<CloseBlocker> {
        let guards: Vec<(&'static str, Rc<dyn CloseGuard>)> = self
            .guards
            .borrow()
            .iter()
            .map(|(owner, guard)| (*owner, Rc::clone(guard)))
            .collect();
        let mut blockers = Vec::new();
        for (owner, guard) in guards {
            if let Ok(items) =
                crate::host::run_isolated(owner, "close_guard.check", || guard.check(scope, cx))
            {
                blockers.extend(items);
            }
        }
        blockers
    }

    /// Runs synchronous checks for guards that do not require background work,
    /// and collects background tasks for guards that implement
    /// [`CloseGuard::prepare_async_check`].
    pub fn check_or_prepare_async(
        &self,
        scope: &CloseGuardScope,
        cx: &gpui_kit::App,
    ) -> (Vec<CloseBlocker>, Vec<CloseGuardBackgroundTask>) {
        let guards: Vec<(&'static str, Rc<dyn CloseGuard>)> = self
            .guards
            .borrow()
            .iter()
            .map(|(owner, guard)| (*owner, Rc::clone(guard)))
            .collect();
        let mut blockers = Vec::new();
        let mut async_tasks = Vec::new();
        for (owner, guard) in guards {
            match crate::host::run_isolated(owner, "close_guard.prepare_async_check", || {
                guard.prepare_async_check(scope, cx)
            }) {
                Ok(Some(task)) => async_tasks.push(task),
                Ok(None) => {
                    if let Ok(items) = crate::host::run_isolated(owner, "close_guard.check", || {
                        guard.check(scope, cx)
                    }) {
                        blockers.extend(items);
                    }
                }
                Err(_) => {}
            }
        }
        (blockers, async_tasks)
    }

    /// Notifies all registered guards that the user confirmed discarding
    /// unsaved state for `scope`.
    pub fn notify_discarded(&self, scope: &CloseGuardScope, cx: &mut gpui_kit::App) {
        let guards: Vec<(&'static str, Rc<dyn CloseGuard>)> = self
            .guards
            .borrow()
            .iter()
            .map(|(owner, guard)| (*owner, Rc::clone(guard)))
            .collect();
        for (owner, guard) in guards {
            let _ = crate::host::run_isolated(owner, "close_guard.on_discard", || {
                guard.on_discard(scope, cx)
            });
        }
    }

    pub fn len(&self) -> usize {
        self.guards.borrow().len()
    }

    pub fn is_empty(&self) -> bool {
        self.guards.borrow().is_empty()
    }
}

/// [`ServiceKey`] for discovering the host's [`CloseGuardRegistry`].
pub struct CloseGuardServiceKey;
impl ServiceKey for CloseGuardServiceKey {
    type Service = CloseGuardRegistry;
}

/// Host-provided mutable slot holding an optional remote/virtual
/// [`githunk_backend::AsyncTerminalExecutor`].
#[derive(Default)]
pub struct HostTerminalExecutor {
    executor: RefCell<Option<Rc<dyn githunk_backend::AsyncTerminalExecutor>>>,
}

impl HostTerminalExecutor {
    pub fn new(executor: Option<Rc<dyn githunk_backend::AsyncTerminalExecutor>>) -> Self {
        Self {
            executor: RefCell::new(executor),
        }
    }

    pub fn get(&self) -> Option<Rc<dyn githunk_backend::AsyncTerminalExecutor>> {
        self.executor.borrow().clone()
    }

    pub fn set(&self, executor: Option<Rc<dyn githunk_backend::AsyncTerminalExecutor>>) {
        *self.executor.borrow_mut() = executor;
    }
}

/// [`ServiceKey`] for discovering the host's [`HostTerminalExecutor`].
pub struct HostTerminalExecutorKey;
impl ServiceKey for HostTerminalExecutorKey {
    type Service = HostTerminalExecutor;
}

/// Host-provided mutable slot holding an optional
/// [`githunk_backend::AsyncActivityBackend`].
#[derive(Default)]
pub struct HostActivityBackend {
    backend: RefCell<Option<Rc<dyn githunk_backend::AsyncActivityBackend>>>,
}

impl HostActivityBackend {
    pub fn new(backend: Option<Rc<dyn githunk_backend::AsyncActivityBackend>>) -> Self {
        Self {
            backend: RefCell::new(backend),
        }
    }

    pub fn get(&self) -> Option<Rc<dyn githunk_backend::AsyncActivityBackend>> {
        self.backend.borrow().clone()
    }

    pub fn set(&self, backend: Option<Rc<dyn githunk_backend::AsyncActivityBackend>>) {
        *self.backend.borrow_mut() = backend;
    }
}

/// [`ServiceKey`] for discovering the host's [`HostActivityBackend`].
pub struct HostActivityBackendKey;
impl ServiceKey for HostActivityBackendKey {
    type Service = HostActivityBackend;
}

/// Optional plugin-provided preference controlling whether Git `.mailmap`
/// resolution should be applied when aggregating author identities.
pub trait MailmapPreferenceProvider: 'static {
    fn use_mailmap(&self) -> bool;
}

/// [`ServiceKey`] for discovering the optional [`MailmapPreferenceProvider`].
pub struct MailmapPreferenceKey;
impl ServiceKey for MailmapPreferenceKey {
    type Service = dyn MailmapPreferenceProvider;
}

/// Snapshot of open and recent repository paths for the host's default origin.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceRepoSources {
    pub open_paths: Vec<std::path::PathBuf>,
    pub recent_paths: Vec<std::path::PathBuf>,
}

/// Read-only snapshot of open tabs, workspaces, and repository resolution
/// metadata exposed by the workbench shell without borrowing `AppShell`.
pub trait HostWorkspaceCatalog: 'static {
    /// Returns open and recent repository paths for the host's default origin.
    fn repo_sources(&self) -> WorkspaceRepoSources;

    /// Returns `(open_local_roots_and_extra_worktrees, recent_local_paths)` for
    /// background local repository scanning.
    fn local_repo_sources(
        &self,
    ) -> (
        Vec<(std::path::PathBuf, Option<std::path::PathBuf>)>,
        Vec<std::path::PathBuf>,
    );

    /// Returns the active local repository's `common_dir`, if the active tab is
    /// a local repository.
    fn active_local_repo_common_dir(&self) -> Option<std::path::PathBuf>;

    /// Resolves a human-readable display name (including submodule breadcrumb)
    /// for `repo_id`.
    fn resolve_repo_display_name(&self, repo_id: &str, submodule_path: Option<&str>) -> String;

    /// Resolves the stable workspace `repo_id` for a local repository path.
    fn resolve_repo_id_for_path(&self, path: &std::path::Path) -> Option<String>;

    /// Resolves the working directory and backend service bundle for `repo_id`
    /// (and optional submodule path).
    fn resolve_repo_work_dir_and_bundle(
        &self,
        repo_id: &str,
        submodule_path: Option<&str>,
    ) -> Option<(std::path::PathBuf, Rc<githunk_backend::RepoServiceBundle>)>;
}

/// [`ServiceKey`] for discovering the host's [`HostWorkspaceCatalog`].
pub struct HostWorkspaceCatalogKey;
impl ServiceKey for HostWorkspaceCatalogKey {
    type Service = dyn HostWorkspaceCatalog;
}

#[cfg(test)]
mod tests {
    use super::*;

    trait GreetingService {
        fn greet(&self) -> &'static str;
    }

    struct HelloService;
    impl GreetingService for HelloService {
        fn greet(&self) -> &'static str {
            "hello"
        }
    }

    struct GreetingKey;
    impl ServiceKey for GreetingKey {
        type Service = dyn GreetingService;
    }

    #[test]
    fn service_key_supports_unsized_trait_object_lookup() {
        let reg = ServiceRegistry::new();
        assert!(!reg.has::<GreetingKey>());
        assert!(reg.get::<GreetingKey>().is_none());

        let svc: Rc<dyn GreetingService> = Rc::new(HelloService);
        reg.provide::<GreetingKey>(svc);
        assert!(reg.has::<GreetingKey>());
        assert_eq!(reg.get::<GreetingKey>().unwrap().greet(), "hello");

        assert!(reg.remove::<GreetingKey>());
        assert!(reg.get::<GreetingKey>().is_none());
    }

    #[gpui_kit::test]
    fn close_guard_registry_registers_checks_discards_and_unregisters(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use std::cell::Cell;

        struct TestGuard {
            discarded: Rc<Cell<bool>>,
        }
        impl CloseGuard for TestGuard {
            fn check(&self, scope: &CloseGuardScope, _cx: &gpui_kit::App) -> Vec<CloseBlocker> {
                if scope.closing_all || scope.closing_repo_ids.iter().any(|r| r == "repo-1") {
                    vec![CloseBlocker {
                        source_id: "test".to_owned(),
                        message: "1 unsaved draft".to_owned(),
                    }]
                } else {
                    Vec::new()
                }
            }
            fn on_discard(&self, _scope: &CloseGuardScope, _cx: &mut gpui_kit::App) {
                self.discarded.set(true);
            }
        }

        let reg = CloseGuardRegistry::new();
        let discarded = Rc::new(Cell::new(false));
        reg.register(
            "test",
            Rc::new(TestGuard {
                discarded: Rc::clone(&discarded),
            }),
        );
        assert_eq!(reg.len(), 1);

        let scope = CloseGuardScope {
            closing_all: false,
            closing_tab_ids: vec![1],
            closing_repo_ids: vec!["repo-1".to_owned()],
            closing_active_tab: true,
            closing_bottom_panel_has_repo: None,
        };
        cx.update(|cx| {
            let blockers = reg.check(&scope, cx);
            assert_eq!(blockers.len(), 1);
            assert_eq!(blockers[0].source_id, "test");
            assert_eq!(blockers[0].message, "1 unsaved draft");

            reg.notify_discarded(&scope, cx);
            assert!(discarded.get());
        });

        assert_eq!(reg.unregister_by_owner("test"), 1);
        assert!(reg.is_empty());
    }
}
