use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use futures::future::select_all;
use githunk_backend::{
    BackendError, BoxFuture, OriginBackendProvider, OriginConnectionState, RepoServiceBundle,
};
use githunk_core::RepoOrigin;
use githunk_plugin_core::ServiceKey;
use serde::{Deserialize, Serialize};

/// Stable [`RepoOrigin::Plugin`] kind identifier owned by the Remote-SSH plugin.
pub const REMOTE_SSH_ORIGIN_KIND: &str = "remote_ssh";

/// Plugin-owned SSH connection specification serialized into [`RepoOrigin::Plugin`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshOriginSpec {
    pub destination: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_binary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_socket: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity_file: Option<PathBuf>,
}

impl SshOriginSpec {
    pub fn connection_key(&self) -> String {
        let mut key = format!("ssh://{}", self.destination);
        if let Some(port) = self.port {
            key.push_str(&format!(":{port}"));
        }
        if let Some(socket) = self.remote_socket.as_deref()
            && !socket.is_empty()
        {
            key.push('#');
            key.push_str(socket);
        }
        key
    }

    pub fn to_origin(&self) -> RepoOrigin {
        let payload = serde_json::to_string(self).unwrap_or_default();
        RepoOrigin::Plugin {
            kind: REMOTE_SSH_ORIGIN_KIND.to_owned(),
            connection_key: self.connection_key(),
            display_name: Some(format!("SSH · {}", self.destination)),
            payload,
        }
    }

    pub fn from_origin(origin: &RepoOrigin) -> Option<Self> {
        let RepoOrigin::Plugin { kind, payload, .. } = origin else {
            return None;
        };
        if kind != REMOTE_SSH_ORIGIN_KIND {
            return None;
        }
        serde_json::from_str(payload).ok()
    }
}

pub fn is_ssh_origin(origin: &RepoOrigin) -> bool {
    origin.is_plugin_kind(REMOTE_SSH_ORIGIN_KIND)
}

/// Snapshot of a single remote transport session managed by a
/// [`RemoteTransportProvider`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteSessionInfo {
    /// Transport provider ID (e.g. `"remote-ssh"`, `"remote-ws"`, `"remote-wsl"`).
    pub transport_id: String,
    /// Stable connection key from [`RepoOrigin::connection_key`].
    pub connection_key: String,
    /// Origin descriptor for this remote session.
    pub origin: RepoOrigin,
    /// Current connection lifecycle state.
    pub state: OriginConnectionState,
}

/// Transport-agnostic contract implemented by each remote access backend
/// (SSH, WebSocket, WSL, Docker, DevBox, etc.).
///
/// Mirrors `githunk_plugin_forge_api::ForgeProvider`: each concrete remote transport
/// implements this trait and registers into [`RemoteRegistry`], while
/// `plugins/remote/ui` exposes a single unified [`OriginBackendProvider`] and
/// [`RemoteSessionKey`] service to the rest of GitHunk.
pub trait RemoteTransportProvider: OriginBackendProvider + 'static {
    /// Human-readable transport name (e.g. `"Remote SSH"`, `"Remote WebSocket"`).
    fn display_name(&self) -> &str;

    /// Returns snapshots of all known/active remote sessions managed by this
    /// transport.
    fn active_sessions(&self) -> Vec<RemoteSessionInfo>;
}

/// Registry aggregating one or more [`RemoteTransportProvider`] implementations
/// behind a single [`OriginBackendProvider`] and [`RemoteSessionProvider`].
#[derive(Clone, Default)]
pub struct RemoteRegistry {
    providers: Rc<RefCell<Vec<Rc<dyn RemoteTransportProvider>>>>,
}

impl RemoteRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a transport provider (replaces any existing provider with the
    /// same `id()`).
    pub fn register(&self, provider: Rc<dyn RemoteTransportProvider>) {
        let mut providers = self.providers.borrow_mut();
        providers.retain(|existing| existing.id() != provider.id());
        providers.push(provider);
    }

    /// Builder-style helper for registering a transport provider.
    pub fn with_provider(self, provider: Rc<dyn RemoteTransportProvider>) -> Self {
        self.register(provider);
        self
    }

    pub fn is_empty(&self) -> bool {
        self.providers.borrow().is_empty()
    }

    pub fn providers(&self) -> Vec<Rc<dyn RemoteTransportProvider>> {
        self.providers.borrow().clone()
    }

    pub fn transport_names(&self) -> Vec<String> {
        self.providers
            .borrow()
            .iter()
            .map(|p| p.display_name().to_owned())
            .collect()
    }

    pub fn active_sessions(&self) -> Vec<RemoteSessionInfo> {
        self.providers
            .borrow()
            .iter()
            .flat_map(|p| p.active_sessions())
            .collect()
    }

    fn find_provider(&self, origin: &RepoOrigin) -> Option<Rc<dyn RemoteTransportProvider>> {
        self.providers
            .borrow()
            .iter()
            .find(|p| p.supports(origin))
            .cloned()
    }
}

impl OriginBackendProvider for RemoteRegistry {
    fn id(&self) -> &'static str {
        "remote"
    }

    fn supports(&self, origin: &RepoOrigin) -> bool {
        self.find_provider(origin).is_some()
    }

    fn resolve(&self, origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>> {
        self.find_provider(origin)
            .and_then(|provider| provider.resolve(origin))
    }

    fn connect(
        &self,
        origin: RepoOrigin,
    ) -> BoxFuture<'_, Result<Rc<RepoServiceBundle>, BackendError>> {
        let Some(provider) = self.find_provider(&origin) else {
            return Box::pin(async move {
                Err(BackendError::Unsupported(format!(
                    "no remote transport provider handles origin {}",
                    origin.connection_key()
                )))
            });
        };
        Box::pin(async move { provider.connect(origin).await })
    }

    fn disconnect(&self, origin: &RepoOrigin) {
        if let Some(provider) = self.find_provider(origin) {
            provider.disconnect(origin);
        }
    }

    fn connection_state(&self, origin: &RepoOrigin) -> OriginConnectionState {
        self.find_provider(origin)
            .map(|provider| provider.connection_state(origin))
            .unwrap_or(OriginConnectionState::Disconnected)
    }

    fn connected_origins(&self) -> Vec<RepoOrigin> {
        self.providers
            .borrow()
            .iter()
            .flat_map(|provider| provider.connected_origins())
            .collect()
    }

    fn wait_for_state_change(&self) -> BoxFuture<'static, bool> {
        let futures: Vec<BoxFuture<'static, bool>> = self
            .providers
            .borrow()
            .iter()
            .map(|provider| provider.wait_for_state_change())
            .collect();
        if futures.is_empty() {
            return Box::pin(async { false });
        }
        Box::pin(async move {
            let (changed, _, _) = select_all(futures).await;
            changed
        })
    }
}

/// Pure cross-plugin contract trait enabling downstream plugins (such as
/// `TerminalPlugin` or `AiReviewPlugin`) to inspect active remote sessions
/// through [`RemoteSessionKey`] without depending on `githunk-plugin-remote-ui` or
/// `githunk-workbench`.
pub trait RemoteSessionProvider: 'static {
    /// Lists human-readable names of registered remote transports.
    fn transport_names(&self) -> Vec<String>;

    /// Lists all active/known remote sessions across registered transports.
    fn active_sessions(&self) -> Vec<RemoteSessionInfo>;

    /// Returns the connection state for `origin` if managed by any registered
    /// remote transport.
    fn connection_state(&self, origin: &RepoOrigin) -> Option<OriginConnectionState>;
}

/// Strongly-typed [`ServiceKey`] binding [`RemoteSessionProvider`] in
/// [`githunk_plugin_core::ServiceRegistry`].
///
/// Downstream plugins only need to depend on `githunk-plugin-remote-api` and look up
/// `ctx.service::<RemoteSessionKey>()` — no dependency on `githunk-plugin-remote-ui`
/// and no manual wiring in `apps/desktop` or `apps/web`.
pub struct RemoteSessionKey;

impl ServiceKey for RemoteSessionKey {
    type Service = dyn RemoteSessionProvider;
}

impl RemoteSessionProvider for RemoteRegistry {
    fn transport_names(&self) -> Vec<String> {
        RemoteRegistry::transport_names(self)
    }

    fn active_sessions(&self) -> Vec<RemoteSessionInfo> {
        RemoteRegistry::active_sessions(self)
    }

    fn connection_state(&self, origin: &RepoOrigin) -> Option<OriginConnectionState> {
        self.find_provider(origin)
            .map(|provider| provider.connection_state(origin))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use githunk_plugin_core::ServiceRegistry;

    struct DummyTransport {
        id: &'static str,
        name: &'static str,
        origin: RepoOrigin,
        state: OriginConnectionState,
    }

    impl OriginBackendProvider for DummyTransport {
        fn id(&self) -> &'static str {
            self.id
        }

        fn supports(&self, origin: &RepoOrigin) -> bool {
            origin.connection_key() == self.origin.connection_key()
        }

        fn resolve(&self, _origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>> {
            None
        }

        fn connect(
            &self,
            origin: RepoOrigin,
        ) -> BoxFuture<'_, Result<Rc<RepoServiceBundle>, BackendError>> {
            Box::pin(async move {
                Err(BackendError::Unsupported(format!(
                    "stub transport {}",
                    origin.connection_key()
                )))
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
            vec![self.origin.clone()]
        }
    }

    impl RemoteTransportProvider for DummyTransport {
        fn display_name(&self) -> &str {
            self.name
        }

        fn active_sessions(&self) -> Vec<RemoteSessionInfo> {
            vec![RemoteSessionInfo {
                transport_id: self.id.to_owned(),
                connection_key: self.origin.connection_key(),
                origin: self.origin.clone(),
                state: self.state.clone(),
            }]
        }
    }

    #[test]
    fn remote_registry_routes_and_exposes_service_key_without_remote_ui() {
        let ssh_origin = SshOriginSpec {
            destination: "dev@box".to_owned(),
            port: None,
            remote_binary: None,
            remote_socket: None,
            identity_file: None,
        }
        .to_origin();
        assert!(is_ssh_origin(&ssh_origin));
        assert_eq!(
            SshOriginSpec::from_origin(&ssh_origin).map(|spec| spec.destination),
            Some("dev@box".to_owned())
        );
        let connected_state = OriginConnectionState::Connected {
            server_version: "1.0.0".to_owned(),
            read_only: false,
        };
        let registry = RemoteRegistry::new().with_provider(Rc::new(DummyTransport {
            id: "remote-ssh",
            name: "Remote SSH",
            origin: ssh_origin.clone(),
            state: connected_state.clone(),
        }));

        assert!(registry.supports(&ssh_origin));
        assert_eq!(
            OriginBackendProvider::connection_state(&registry, &ssh_origin),
            connected_state
        );
        assert_eq!(registry.active_sessions().len(), 1);

        let services = ServiceRegistry::new();
        assert!(services.get::<RemoteSessionKey>().is_none());

        services.provide::<RemoteSessionKey>(Rc::new(registry));
        let discovered = services
            .get::<RemoteSessionKey>()
            .expect("RemoteSessionKey should resolve after self-registration");
        assert_eq!(discovered.transport_names(), vec!["Remote SSH".to_owned()]);
        assert_eq!(
            discovered.connection_state(&ssh_origin),
            Some(connected_state)
        );
    }
}
