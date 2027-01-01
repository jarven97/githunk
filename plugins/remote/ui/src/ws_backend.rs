use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures::StreamExt as _;
use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use githunk_backend::{
    AsyncDeliveryRunner, BackendError, BoxFuture, GitBackendCapabilities, OriginBackendProvider,
    OriginConnectionState, RepoServiceBundle,
};
use githunk_core::RepoOrigin;
use githunk_executor::{GithunkExecutor, GithunkExecutorPool};
use githunk_plugin_remote_api::{RemoteSessionInfo, RemoteTransportProvider};
use githunk_remote_client::{
    RemoteAsyncGitService, RemoteClient, ServerCapabilities, WebSocketConnectConfig,
    WebSocketTransport,
};

use crate::ssh_backend::SshOnCloseFn;

pub type WsConnectorFn = Rc<
    dyn Fn(
        &RepoOrigin,
        Option<String>,
        Option<SshOnCloseFn>,
    )
        -> BoxFuture<'static, Result<(Rc<RepoServiceBundle>, ServerCapabilities), BackendError>>,
>;

struct WsOriginSlot {
    origin: RepoOrigin,
    state: OriginConnectionState,
    bundle: Option<Rc<RepoServiceBundle>>,
    intentional_disconnect: Arc<AtomicBool>,
}

fn is_web_origin(origin: &RepoOrigin) -> bool {
    matches!(origin, RepoOrigin::RemoteWeb { .. })
}

/// [`OriginBackendProvider`] managing Desktop HTTPS/WSS WebSocket connections
/// and transport lifecycle for [`RepoOrigin::RemoteWeb`].
type DropEventReceiver = Rc<RefCell<Option<UnboundedReceiver<(String, String)>>>>;

pub struct WebSocketOriginBackendProvider {
    remotes: Rc<RefCell<HashMap<String, WsOriginSlot>>>,
    /// In-memory optional Bearer token cache keyed by normalized endpoint
    /// (never written to `workspaces.json`).
    tokens: Rc<RefCell<HashMap<String, String>>>,
    ws_connector: WsConnectorFn,
    drop_tx: UnboundedSender<(String, String)>,
    drop_rx: DropEventReceiver,
}

impl WebSocketOriginBackendProvider {
    pub const ID: &'static str = "remote-ws";

    pub fn new(delivery_runner: Option<AsyncDeliveryRunner>) -> Self {
        Self::with_connector(default_ws_connector(delivery_runner))
    }

    pub fn with_connector(ws_connector: WsConnectorFn) -> Self {
        let (drop_tx, drop_rx) = mpsc::unbounded();
        Self {
            remotes: Rc::new(RefCell::new(HashMap::new())),
            tokens: Rc::new(RefCell::new(HashMap::new())),
            ws_connector,
            drop_tx,
            drop_rx: Rc::new(RefCell::new(Some(drop_rx))),
        }
    }

    /// Stores or clears the in-memory Bearer token associated with `endpoint`
    /// before calling `connect(RepoOrigin::RemoteWeb { endpoint })`.
    pub fn set_token(&self, endpoint: &str, token: Option<String>) {
        let cleaned = token.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
        let mut map = self.tokens.borrow_mut();
        match cleaned {
            Some(tok) => {
                map.insert(endpoint.to_owned(), tok);
            }
            None => {
                map.remove(endpoint);
            }
        }
    }
}

fn default_ws_connector(delivery_runner: Option<AsyncDeliveryRunner>) -> WsConnectorFn {
    Rc::new(move |origin, token, on_close| {
        let origin_owned = origin.clone();
        let runner = delivery_runner.clone();
        Box::pin(async move {
            let RepoOrigin::RemoteWeb { endpoint } = origin_owned.clone() else {
                return Err(BackendError::Unsupported(format!(
                    "origin {} is not a WebSocket target",
                    origin_owned.connection_key()
                )));
            };

            let cfg = WebSocketConnectConfig::new(&endpoint, token)?;
            let handshake_token = cfg.auth_token.clone();

            let inner_rx = GithunkExecutor::global().spawn_oneshot(
                GithunkExecutorPool::Interactive,
                move || {
                    let transport = WebSocketTransport::connect_with_on_close(&cfg, on_close)?;
                    let client = RemoteClient::new(Arc::new(transport));
                    let caps = client.handshake("githunk-desktop", handshake_token)?;
                    Ok((client, caps))
                },
            );
            let (client, caps) = if let Some(deliver) = &runner {
                let (tx, rx) = futures::channel::oneshot::channel();
                deliver(Box::new(move || {
                    let result = futures::executor::block_on(inner_rx)
                        .map_err(|_| {
                            BackendError::Transport(
                                "WebSocket connect worker task dropped".to_owned(),
                            )
                        })
                        .and_then(|res| res);
                    let _ = tx.send(result);
                }));
                rx.await.map_err(|_| {
                    BackendError::Transport("WebSocket connect worker task dropped".to_owned())
                })??
            } else {
                inner_rx.await.map_err(|_| {
                    BackendError::Transport("WebSocket connect worker task dropped".to_owned())
                })??
            };

            let capabilities = GitBackendCapabilities::remote_basic(caps.read_only);
            let service = match runner {
                Some(deliver) => {
                    RemoteAsyncGitService::with_runner(origin_owned, client, capabilities, deliver)
                }
                None => RemoteAsyncGitService::new(origin_owned, client, capabilities),
            };
            Ok((Rc::new(service).into_bundle(), caps))
        })
    })
}

impl OriginBackendProvider for WebSocketOriginBackendProvider {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn supports(&self, origin: &RepoOrigin) -> bool {
        is_web_origin(origin)
    }

    fn resolve(&self, origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>> {
        if !is_web_origin(origin) {
            return None;
        }
        let key = origin.connection_key();
        self.remotes
            .borrow()
            .get(&key)
            .and_then(|slot| slot.bundle.clone())
    }

    fn connect(
        &self,
        origin: RepoOrigin,
    ) -> BoxFuture<'_, Result<Rc<RepoServiceBundle>, BackendError>> {
        if !is_web_origin(&origin) {
            return Box::pin(async move {
                Err(BackendError::Unsupported(format!(
                    "origin {} is not supported by remote-ws provider",
                    origin.connection_key()
                )))
            });
        }
        let key = origin.connection_key();
        if let Some(existing) = self
            .remotes
            .borrow()
            .get(&key)
            .and_then(|slot| slot.bundle.clone())
        {
            return Box::pin(async move { Ok(existing) });
        }

        let RepoOrigin::RemoteWeb { endpoint } = &origin else {
            return Box::pin(async move {
                Err(BackendError::Unsupported(format!(
                    "origin {} is not supported by remote-ws provider",
                    origin.connection_key()
                )))
            });
        };
        let endpoint = endpoint.clone();
        let token = self.tokens.borrow().get(&endpoint).cloned();

        let intentional = Arc::new(AtomicBool::new(false));
        self.remotes.borrow_mut().insert(
            key.clone(),
            WsOriginSlot {
                origin: origin.clone(),
                state: OriginConnectionState::Connecting,
                bundle: None,
                intentional_disconnect: Arc::clone(&intentional),
            },
        );

        let drop_tx = self.drop_tx.clone();
        let drop_key = key.clone();
        let drop_intentional = Arc::clone(&intentional);
        let on_close: SshOnCloseFn = Arc::new(move |reason| {
            if !drop_intentional.load(Ordering::Acquire) {
                let _ = drop_tx.unbounded_send((drop_key.clone(), reason));
            }
        });

        let remotes = Rc::clone(&self.remotes);
        let fut = (self.ws_connector)(&origin, token, Some(on_close));
        Box::pin(async move {
            match fut.await {
                Ok((bundle, caps)) => {
                    let mut map = remotes.borrow_mut();
                    let still_same_attempt = map
                        .get(&key)
                        .is_some_and(|s| Arc::ptr_eq(&s.intentional_disconnect, &intentional));
                    if !still_same_attempt || intentional.load(Ordering::Acquire) {
                        return Err(BackendError::Transport(
                            "WebSocket connection was cancelled before completing".to_owned(),
                        ));
                    }
                    map.insert(
                        key,
                        WsOriginSlot {
                            origin,
                            state: OriginConnectionState::Connected {
                                server_version: caps.server_version,
                                read_only: caps.read_only,
                            },
                            bundle: Some(Rc::clone(&bundle)),
                            intentional_disconnect: intentional,
                        },
                    );
                    Ok(bundle)
                }
                Err(err) => {
                    let mut map = remotes.borrow_mut();
                    map.insert(
                        key,
                        WsOriginSlot {
                            origin,
                            state: OriginConnectionState::Error(err.to_string()),
                            bundle: None,
                            intentional_disconnect: intentional,
                        },
                    );
                    Err(err)
                }
            }
        })
    }

    fn disconnect(&self, origin: &RepoOrigin) {
        if !is_web_origin(origin) {
            return;
        }
        if let Some(slot) = self.remotes.borrow_mut().remove(&origin.connection_key()) {
            slot.intentional_disconnect.store(true, Ordering::Release);
        }
    }

    fn connection_state(&self, origin: &RepoOrigin) -> OriginConnectionState {
        if !is_web_origin(origin) {
            return OriginConnectionState::Disconnected;
        }
        let key = origin.connection_key();
        self.remotes
            .borrow()
            .get(&key)
            .map(|slot| slot.state.clone())
            .unwrap_or(OriginConnectionState::Disconnected)
    }

    fn connected_origins(&self) -> Vec<RepoOrigin> {
        self.remotes
            .borrow()
            .values()
            .filter(|slot| slot.bundle.is_some())
            .map(|slot| slot.origin.clone())
            .collect()
    }

    fn wait_for_state_change(&self) -> BoxFuture<'static, bool> {
        let drop_rx_slot = Rc::clone(&self.drop_rx);
        let remotes = Rc::clone(&self.remotes);
        Box::pin(async move {
            let mut rx = match drop_rx_slot.borrow_mut().take() {
                Some(rx) => rx,
                None => return false,
            };
            let next_event = rx.next().await;
            *drop_rx_slot.borrow_mut() = Some(rx);
            let Some((key, reason)) = next_event else {
                return false;
            };
            let mut map = remotes.borrow_mut();
            if let Some(slot) = map.get_mut(&key)
                && !slot.intentional_disconnect.load(Ordering::Acquire)
            {
                slot.bundle = None;
                slot.state = OriginConnectionState::Error(reason);
                return true;
            }
            true
        })
    }
}

impl RemoteTransportProvider for WebSocketOriginBackendProvider {
    fn display_name(&self) -> &str {
        "HTTPS / WSS"
    }

    fn active_sessions(&self) -> Vec<RemoteSessionInfo> {
        self.remotes
            .borrow()
            .iter()
            .map(|(key, slot)| RemoteSessionInfo {
                transport_id: Self::ID.to_owned(),
                connection_key: key.clone(),
                origin: slot.origin.clone(),
                state: slot.state.clone(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use githunk_demo_backend::DemoAsyncGitService;
    use githunk_remote_client::proto::{MAX_FRAME_SIZE, MAX_IN_FLIGHT, PROTOCOL_VERSION};

    fn fake_caps() -> ServerCapabilities {
        ServerCapabilities {
            protocol_version: PROTOCOL_VERSION,
            server_version: "test".to_owned(),
            read_only: false,
            compression_zstd: false,
            max_frame_size: MAX_FRAME_SIZE as u32,
            max_in_flight: MAX_IN_FLIGHT as u32,
        }
    }

    #[test]
    fn ws_provider_connects_passes_cached_token_and_disconnects() {
        let seen_token: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let seen_clone = Rc::clone(&seen_token);
        let connector: WsConnectorFn = Rc::new(move |_origin, token, _on_close| {
            *seen_clone.borrow_mut() = token;
            Box::pin(futures::future::ready(Ok((
                Rc::new(DemoAsyncGitService::new()).into_bundle(),
                fake_caps(),
            ))))
        });

        let provider = WebSocketOriginBackendProvider::with_connector(connector);
        let endpoint = format!("{}://localhost:7878/ws", "ws");
        let origin = RepoOrigin::RemoteWeb {
            endpoint: endpoint.clone(),
        };

        assert!(provider.supports(&origin));
        assert!(!provider.supports(&RepoOrigin::Local));
        assert_eq!(
            provider.connection_state(&origin),
            OriginConnectionState::Disconnected
        );

        provider.set_token(&endpoint, Some("  my-secret-token  ".into()));
        let bundle = futures::executor::block_on(provider.connect(origin.clone())).unwrap();
        assert_eq!(seen_token.borrow().as_deref(), Some("my-secret-token"));
        assert!(provider.resolve(&origin).is_some());
        assert!(matches!(
            provider.connection_state(&origin),
            OriginConnectionState::Connected {
                ref server_version,
                read_only: false
            } if server_version == "test"
        ));
        assert_eq!(provider.connected_origins(), vec![origin.clone()]);
        drop(bundle);

        provider.disconnect(&origin);
        assert!(provider.resolve(&origin).is_none());
        assert_eq!(
            provider.connection_state(&origin),
            OriginConnectionState::Disconnected
        );
    }
}
