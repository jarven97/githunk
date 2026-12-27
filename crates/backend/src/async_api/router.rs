use std::path::PathBuf;
use std::rc::Rc;

use githunk_core::RepoOrigin;

use crate::BackendError;

use super::*;

/// Complete per-origin repository service bundle injected by [`BackendRouter`].
#[derive(Clone)]
pub struct RepoServiceBundle {
    pub origin: RepoOrigin,
    pub capabilities: GitBackendCapabilities,
    pub read: Rc<dyn AsyncRepoReadService>,
    pub write: Rc<dyn AsyncRepoWriteService>,
    pub advanced: Rc<dyn AsyncRepoAdvancedService>,
    pub watch: Rc<dyn AsyncRepoWatchService>,
}

impl RepoServiceBundle {
    /// Builds a disconnected no-op bundle backed by local origin metadata for tests.
    pub fn noop() -> Self {
        Self {
            origin: RepoOrigin::Local,
            capabilities: GitBackendCapabilities::remote_basic(true),
            read: Rc::new(NoopRepoReadService),
            write: Rc::new(NoopRepoWriteService),
            advanced: Rc::new(UnsupportedAdvancedService),
            watch: Rc::new(NoopRepoWatchService),
        }
    }
}

/// Pluggable backend provider responsible for one or more [`RepoOrigin`]
/// schemes (e.g. Local Git, Remote SSH, Remote WebSocket, Forge VFS).
pub trait OriginBackendProvider {
    /// Stable identifier for this provider (e.g. `"local"`, `"ssh"`, `"forge-vfs"`).
    fn id(&self) -> &'static str;

    /// Returns `true` if this provider handles `origin`.
    fn supports(&self, origin: &RepoOrigin) -> bool;

    /// Synchronously returns an already-connected service bundle if available.
    fn resolve(&self, origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>>;

    /// Asynchronously connects or initializes a service bundle for `origin`.
    fn connect(
        &self,
        origin: RepoOrigin,
    ) -> BoxFuture<'_, Result<Rc<RepoServiceBundle>, BackendError>>;

    /// Disconnects an active origin managed by this provider.
    fn disconnect(&self, _origin: &RepoOrigin) {}

    /// Returns the current connection state for `origin`.
    fn connection_state(&self, origin: &RepoOrigin) -> OriginConnectionState {
        if self.resolve(origin).is_some() {
            OriginConnectionState::Local
        } else {
            OriginConnectionState::Disconnected
        }
    }

    /// Returns all origins currently connected through this provider.
    fn connected_origins(&self) -> Vec<RepoOrigin> {
        Vec::new()
    }

    /// Optional background state-change notification future (returns `false`
    /// if this provider does not emit unsolicited connection events).
    fn wait_for_state_change(&self) -> BoxFuture<'static, bool> {
        Box::pin(async { false })
    }
}

/// Multi-origin router enabling a single `AppShell` window to host mixed
/// local tabs and remote SSH/Web/Forge tabs concurrently.
pub trait BackendRouter {
    fn default_origin(&self) -> RepoOrigin;

    /// Returns `true` if this router has a provider capable of handling `origin`
    /// (even if it is not yet connected).
    fn supports(&self, origin: &RepoOrigin) -> bool {
        self.resolve(origin).is_some()
    }

    fn resolve(&self, origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>>;

    fn connect(
        &self,
        origin: RepoOrigin,
    ) -> BoxFuture<'_, Result<Rc<RepoServiceBundle>, BackendError>>;

    fn disconnect(&self, origin: &RepoOrigin);

    fn connection_state(&self, origin: &RepoOrigin) -> OriginConnectionState;

    fn connected_origins(&self) -> Vec<RepoOrigin>;

    /// Registers an additional [`OriginBackendProvider`] dynamically (for
    /// example, when a workbench plugin supplies its own repository backend).
    /// Routers that do not support dynamic composition ignore this call.
    fn register_provider(&self, _provider: Rc<dyn OriginBackendProvider>) {}

    /// Waits for the next asynchronous remote connection state change (such as
    /// an unexpected SSH disconnect) and returns `true` when UI state should
    /// refresh. Returns `false` if this router does not emit background events.
    fn wait_for_state_change(&self) -> BoxFuture<'static, bool> {
        Box::pin(async { false })
    }
}

/// Simple [`OriginBackendProvider`] wrapping a pre-built static [`RepoServiceBundle`].
#[derive(Clone)]
pub struct StaticOriginBackendProvider {
    id: &'static str,
    bundle: Rc<RepoServiceBundle>,
    state: OriginConnectionState,
}

impl StaticOriginBackendProvider {
    pub fn new(
        id: &'static str,
        bundle: Rc<RepoServiceBundle>,
        state: OriginConnectionState,
    ) -> Self {
        Self { id, bundle, state }
    }
}

impl OriginBackendProvider for StaticOriginBackendProvider {
    fn id(&self) -> &'static str {
        self.id
    }

    fn supports(&self, origin: &RepoOrigin) -> bool {
        self.bundle.origin.connection_key() == origin.connection_key()
    }

    fn resolve(&self, origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>> {
        self.supports(origin).then(|| Rc::clone(&self.bundle))
    }

    fn connect(
        &self,
        origin: RepoOrigin,
    ) -> BoxFuture<'_, Result<Rc<RepoServiceBundle>, BackendError>> {
        let resolved = self.resolve(&origin);
        Box::pin(async move {
            resolved.ok_or_else(|| {
                BackendError::Unsupported(format!(
                    "origin {} is not supported by provider {}",
                    origin.connection_key(),
                    self.id
                ))
            })
        })
    }

    fn connection_state(&self, origin: &RepoOrigin) -> OriginConnectionState {
        if self.supports(origin) {
            self.state.clone()
        } else {
            OriginConnectionState::Disconnected
        }
    }

    fn connected_origins(&self) -> Vec<RepoOrigin> {
        vec![self.bundle.origin.clone()]
    }
}

/// Composable [`BackendRouter`] that dispatches each [`RepoOrigin`] to the
/// first matching registered [`OriginBackendProvider`].
///
/// Hosts register core providers (such as Local or WebSocket) at startup, and
/// plugins can register additional providers (such as Remote SSH or Forge VFS)
/// via [`BackendRouter::register_provider`] without modifying any core crate.
#[derive(Clone)]
pub struct CompositeBackendRouter {
    default_origin: RepoOrigin,
    providers: Rc<std::cell::RefCell<Vec<Rc<dyn OriginBackendProvider>>>>,
}

impl CompositeBackendRouter {
    pub fn new(default_origin: RepoOrigin) -> Self {
        Self {
            default_origin,
            providers: Rc::new(std::cell::RefCell::new(Vec::new())),
        }
    }

    pub fn with_provider(self, provider: Rc<dyn OriginBackendProvider>) -> Self {
        self.add_provider(provider);
        self
    }

    pub fn add_provider(&self, provider: Rc<dyn OriginBackendProvider>) {
        let mut list = self.providers.borrow_mut();
        if let Some(slot) = list.iter_mut().find(|p| p.id() == provider.id()) {
            *slot = provider;
        } else {
            list.push(provider);
        }
    }

    fn find_provider(&self, origin: &RepoOrigin) -> Option<Rc<dyn OriginBackendProvider>> {
        self.providers
            .borrow()
            .iter()
            .find(|p| p.supports(origin))
            .cloned()
    }
}

impl BackendRouter for CompositeBackendRouter {
    fn default_origin(&self) -> RepoOrigin {
        self.default_origin.clone()
    }

    fn supports(&self, origin: &RepoOrigin) -> bool {
        self.providers.borrow().iter().any(|p| p.supports(origin))
    }

    fn resolve(&self, origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>> {
        self.find_provider(origin)?.resolve(origin)
    }

    fn connect(
        &self,
        origin: RepoOrigin,
    ) -> BoxFuture<'_, Result<Rc<RepoServiceBundle>, BackendError>> {
        let provider = self.find_provider(&origin);
        Box::pin(async move {
            let Some(provider) = provider else {
                return Err(BackendError::Unsupported(format!(
                    "no backend provider registered for origin {}",
                    origin.connection_key()
                )));
            };
            provider.connect(origin).await
        })
    }

    fn disconnect(&self, origin: &RepoOrigin) {
        if let Some(provider) = self.find_provider(origin) {
            provider.disconnect(origin);
        }
    }

    fn connection_state(&self, origin: &RepoOrigin) -> OriginConnectionState {
        self.find_provider(origin)
            .map(|p| p.connection_state(origin))
            .unwrap_or(OriginConnectionState::Disconnected)
    }

    fn connected_origins(&self) -> Vec<RepoOrigin> {
        let mut origins = Vec::new();
        for provider in self.providers.borrow().iter() {
            for origin in provider.connected_origins() {
                if !origins
                    .iter()
                    .any(|o: &RepoOrigin| o.connection_key() == origin.connection_key())
                {
                    origins.push(origin);
                }
            }
        }
        origins
    }

    fn register_provider(&self, provider: Rc<dyn OriginBackendProvider>) {
        self.add_provider(provider);
    }

    fn wait_for_state_change(&self) -> BoxFuture<'static, bool> {
        let mut futures: Vec<BoxFuture<'static, bool>> = self
            .providers
            .borrow()
            .iter()
            .map(|p| p.wait_for_state_change())
            .collect();
        Box::pin(async move {
            while !futures.is_empty() {
                let (changed, _index, remaining) = futures::future::select_all(futures).await;
                if changed {
                    return true;
                }
                futures = remaining;
            }
            false
        })
    }
}

/// Simple single-origin [`BackendRouter`] wrapping a pre-built [`RepoServiceBundle`].
#[derive(Clone)]
pub struct StaticBackendRouter {
    bundle: Rc<RepoServiceBundle>,
    state: OriginConnectionState,
}

impl StaticBackendRouter {
    pub fn new(bundle: Rc<RepoServiceBundle>, state: OriginConnectionState) -> Self {
        Self { bundle, state }
    }
}

impl BackendRouter for StaticBackendRouter {
    fn default_origin(&self) -> RepoOrigin {
        self.bundle.origin.clone()
    }

    fn resolve(&self, origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>> {
        (self.bundle.origin.connection_key() == origin.connection_key())
            .then(|| Rc::clone(&self.bundle))
    }

    fn connect(
        &self,
        origin: RepoOrigin,
    ) -> BoxFuture<'_, Result<Rc<RepoServiceBundle>, BackendError>> {
        let resolved = self.resolve(&origin);
        Box::pin(async move {
            resolved.ok_or_else(|| {
                BackendError::Unsupported(format!(
                    "origin {} is not configured on this static router",
                    origin.connection_key()
                ))
            })
        })
    }

    fn disconnect(&self, _origin: &RepoOrigin) {}

    fn connection_state(&self, origin: &RepoOrigin) -> OriginConnectionState {
        if self.bundle.origin.connection_key() == origin.connection_key() {
            self.state.clone()
        } else {
            OriginConnectionState::Disconnected
        }
    }

    fn connected_origins(&self) -> Vec<RepoOrigin> {
        vec![self.bundle.origin.clone()]
    }
}

/// Result of executing a command in a remote or demo terminal backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalCommandOutput {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i32,
    pub cwd: String,
    pub truncated: bool,
}

/// Asynchronous terminal command executor used by Web/Demo shells to run
/// interactive commands against a remote `githunk-server` or in-memory demo.
pub trait AsyncTerminalExecutor {
    fn run_command(
        &self,
        cwd: PathBuf,
        command: String,
    ) -> BoxFuture<'_, Result<TerminalCommandOutput, BackendError>>;
}

/// Top-level backend services bundle passed into the shared `AppShell`.
#[derive(Clone)]
pub struct AppServices {
    pub router: Rc<dyn BackendRouter>,
    pub persistence: Rc<dyn AsyncPersistenceStore>,
    pub activity: Option<Rc<dyn AsyncActivityBackend>>,
    pub terminal: Option<Rc<dyn AsyncTerminalExecutor>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_async_persistence_store_round_trips() {
        futures::executor::block_on(async {
            let persistence = MemoryAsyncPersistenceStore::default();
            assert_eq!(persistence.load_settings_json().await.unwrap(), None);
            persistence
                .save_settings_json("{\"zoom\":1.1}".to_owned())
                .await
                .unwrap();
            assert_eq!(
                persistence.load_settings_json().await.unwrap().as_deref(),
                Some("{\"zoom\":1.1}")
            );
            persistence
                .save_keymap_json("{\"bindings\":{}}".to_owned())
                .await
                .unwrap();
            persistence
                .save_workspaces_json("{\"tabs\":[]}".to_owned())
                .await
                .unwrap();
            assert!(persistence.load_keymap_json().await.unwrap().is_some());
            assert!(persistence.load_workspaces_json().await.unwrap().is_some());
        });
    }

    #[test]
    fn static_backend_router_resolves_matching_origin_and_watch_empty_closes() {
        struct DummyRead;
        impl AsyncRepoReadService for DummyRead {}
        struct DummyWrite;
        impl AsyncRepoWriteService for DummyWrite {}

        let bundle = Rc::new(RepoServiceBundle {
            origin: RepoOrigin::Local,
            capabilities: GitBackendCapabilities::local_full(),
            read: Rc::new(DummyRead),
            write: Rc::new(DummyWrite),
            advanced: Rc::new(UnsupportedAdvancedService),
            watch: Rc::new(NoopRepoWatchService),
        });
        let router = StaticBackendRouter::new(bundle, OriginConnectionState::Local);
        assert_eq!(router.default_origin(), RepoOrigin::Local);
        assert!(router.resolve(&RepoOrigin::Local).is_some());
        assert!(router.resolve(&RepoOrigin::Demo).is_none());
        assert_eq!(router.connected_origins(), vec![RepoOrigin::Local]);

        let mut sub = WatchSubscription::empty();
        assert!(sub.events.try_recv().is_err());
    }

    #[test]
    fn composite_backend_router_dispatches_and_supports_dynamic_registration() {
        let local_bundle = Rc::new(RepoServiceBundle {
            origin: RepoOrigin::Local,
            capabilities: GitBackendCapabilities::local_full(),
            read: Rc::new(NoopRepoReadService),
            write: Rc::new(NoopRepoWriteService),
            advanced: Rc::new(UnsupportedAdvancedService),
            watch: Rc::new(NoopRepoWatchService),
        });
        let demo_bundle = Rc::new(RepoServiceBundle {
            origin: RepoOrigin::Demo,
            capabilities: GitBackendCapabilities::demo(),
            read: Rc::new(NoopRepoReadService),
            write: Rc::new(NoopRepoWriteService),
            advanced: Rc::new(UnsupportedAdvancedService),
            watch: Rc::new(NoopRepoWatchService),
        });

        let router = CompositeBackendRouter::new(RepoOrigin::Local).with_provider(Rc::new(
            StaticOriginBackendProvider::new("local", local_bundle, OriginConnectionState::Local),
        ));

        assert_eq!(router.default_origin(), RepoOrigin::Local);
        assert!(router.supports(&RepoOrigin::Local));
        assert!(!router.supports(&RepoOrigin::Demo));
        assert!(router.resolve(&RepoOrigin::Local).is_some());
        assert!(router.resolve(&RepoOrigin::Demo).is_none());
        assert_eq!(router.connected_origins(), vec![RepoOrigin::Local]);

        let router_trait: &dyn BackendRouter = &router;
        router_trait.register_provider(Rc::new(StaticOriginBackendProvider::new(
            "demo",
            demo_bundle,
            OriginConnectionState::Connected {
                server_version: "demo".to_owned(),
                read_only: false,
            },
        )));

        assert!(router.supports(&RepoOrigin::Demo));
        assert!(router.resolve(&RepoOrigin::Demo).is_some());
        assert_eq!(router.connected_origins().len(), 2);

        futures::executor::block_on(async {
            let demo = router.connect(RepoOrigin::Demo).await.unwrap();
            assert_eq!(demo.origin, RepoOrigin::Demo);
            let ssh = RepoOrigin::Plugin {
                kind: "remote_ssh".to_owned(),
                connection_key: "ssh://dev@missing".to_owned(),
                display_name: Some("SSH · dev@missing".to_owned()),
                payload: r#"{"destination":"dev@missing"}"#.to_owned(),
            };
            assert!(matches!(
                router.connect(ssh).await,
                Err(BackendError::Unsupported(_))
            ));
            assert!(!router.wait_for_state_change().await);
        });
    }
}
