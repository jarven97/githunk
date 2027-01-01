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
    DEFAULT_REMOTE_SOCKET, RemoteAsyncGitService, RemoteClient, ServerCapabilities, SshProxyConfig,
    SshProxyTransport,
};

pub type SshOnCloseFn = Arc<dyn Fn(String) + Send + Sync>;

pub type SshConnectorFn = Rc<
    dyn Fn(
        &RepoOrigin,
        Option<SshOnCloseFn>,
    )
        -> BoxFuture<'static, Result<(Rc<RepoServiceBundle>, ServerCapabilities), BackendError>>,
>;

struct RemoteOriginSlot {
    origin: RepoOrigin,
    state: OriginConnectionState,
    bundle: Option<Rc<RepoServiceBundle>>,
    intentional_disconnect: Arc<AtomicBool>,
}

type DropEventReceiver = Rc<RefCell<Option<UnboundedReceiver<(String, String)>>>>;

/// [`OriginBackendProvider`] managing Remote-SSH connections and transport
/// lifecycle for [`RepoOrigin::Plugin`] (`remote_ssh`) origins.
pub struct SshOriginBackendProvider {
    remotes: Rc<RefCell<HashMap<String, RemoteOriginSlot>>>,
    ssh_connector: SshConnectorFn,
    drop_tx: UnboundedSender<(String, String)>,
    drop_rx: DropEventReceiver,
}

impl SshOriginBackendProvider {
    pub const ID: &'static str = "remote-ssh";

    pub fn new(delivery_runner: Option<AsyncDeliveryRunner>) -> Self {
        Self::with_connector(default_ssh_connector(delivery_runner))
    }

    pub fn with_connector(ssh_connector: SshConnectorFn) -> Self {
        let (drop_tx, drop_rx) = mpsc::unbounded();
        Self {
            remotes: Rc::new(RefCell::new(HashMap::new())),
            ssh_connector,
            drop_tx,
            drop_rx: Rc::new(RefCell::new(Some(drop_rx))),
        }
    }
}

fn default_ssh_connector(delivery_runner: Option<AsyncDeliveryRunner>) -> SshConnectorFn {
    Rc::new(move |origin, on_close| {
        let origin_owned = origin.clone();
        let runner = delivery_runner.clone();
        Box::pin(async move {
            let Some(githunk_plugin_remote_api::SshOriginSpec {
                destination,
                port,
                remote_binary,
                remote_socket,
                identity_file,
            }) = githunk_plugin_remote_api::SshOriginSpec::from_origin(&origin_owned)
            else {
                return Err(BackendError::Unsupported(format!(
                    "origin {} is not an SSH target",
                    origin_owned.connection_key()
                )));
            };

            let mut cfg = SshProxyConfig::new(
                destination,
                remote_binary.unwrap_or_else(|| "githunk-server".to_owned()),
                remote_socket.unwrap_or_else(|| DEFAULT_REMOTE_SOCKET.to_owned()),
            );
            cfg.port = port;
            cfg.identity_file = identity_file;
            cfg.strict_host_key_checking = true;

            let inner_rx = GithunkExecutor::global().spawn_oneshot(
                GithunkExecutorPool::Interactive,
                move || {
                    let transport = SshProxyTransport::spawn_with_on_close(&cfg, true, on_close)?;
                    let client = RemoteClient::new(Arc::new(transport));
                    let caps = client.handshake("githunk-desktop", None)?;
                    Ok((client, caps))
                },
            );
            let (client, caps) = if let Some(deliver) = &runner {
                let (tx, rx) = futures::channel::oneshot::channel();
                deliver(Box::new(move || {
                    let result = futures::executor::block_on(inner_rx)
                        .map_err(|_| {
                            BackendError::Transport("SSH connect worker task dropped".to_owned())
                        })
                        .and_then(|res| res);
                    let _ = tx.send(result);
                }));
                rx.await.map_err(|_| {
                    BackendError::Transport("SSH connect worker task dropped".to_owned())
                })??
            } else {
                inner_rx.await.map_err(|_| {
                    BackendError::Transport("SSH connect worker task dropped".to_owned())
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

impl OriginBackendProvider for SshOriginBackendProvider {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn supports(&self, origin: &RepoOrigin) -> bool {
        githunk_plugin_remote_api::is_ssh_origin(origin)
    }

    fn resolve(&self, origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>> {
        if !githunk_plugin_remote_api::is_ssh_origin(origin) {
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
        if !githunk_plugin_remote_api::is_ssh_origin(&origin) {
            return Box::pin(async move {
                Err(BackendError::Unsupported(format!(
                    "origin {} is not supported by remote-ssh provider",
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

        let intentional = Arc::new(AtomicBool::new(false));
        self.remotes.borrow_mut().insert(
            key.clone(),
            RemoteOriginSlot {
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
        let fut = (self.ssh_connector)(&origin, Some(on_close));
        Box::pin(async move {
            match fut.await {
                Ok((bundle, caps)) => {
                    let mut map = remotes.borrow_mut();
                    map.insert(
                        key,
                        RemoteOriginSlot {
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
                        RemoteOriginSlot {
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
        if !githunk_plugin_remote_api::is_ssh_origin(origin) {
            return;
        }
        if let Some(slot) = self.remotes.borrow_mut().remove(&origin.connection_key()) {
            slot.intentional_disconnect.store(true, Ordering::Release);
        }
    }

    fn connection_state(&self, origin: &RepoOrigin) -> OriginConnectionState {
        if !githunk_plugin_remote_api::is_ssh_origin(origin) {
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

impl RemoteTransportProvider for SshOriginBackendProvider {
    fn display_name(&self) -> &str {
        "Remote SSH"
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
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;

    use super::*;
    use githunk_backend::{BackendRouter as _, CompositeBackendRouter};
    use githunk_remote_client::RpcTransport;
    use githunk_remote_client::proto::{
        MAX_FRAME_SIZE, MAX_IN_FLIGHT, PROTOCOL_VERSION, RequestEnvelope, ResponseEnvelope,
        RpcResponse,
    };

    struct StubTransport;

    impl RpcTransport for StubTransport {
        fn call(&self, envelope: RequestEnvelope) -> Result<ResponseEnvelope, BackendError> {
            Ok(ResponseEnvelope {
                id: envelope.id,
                result: Ok(RpcResponse::Pong),
            })
        }
    }

    fn make_ssh_origin(host: &str) -> RepoOrigin {
        githunk_plugin_remote_api::SshOriginSpec {
            destination: host.to_owned(),
            port: None,
            remote_binary: None,
            remote_socket: None,
            identity_file: None,
        }
        .to_origin()
    }

    #[test]
    fn ssh_provider_deduplicates_connections_and_disconnects_cleanly() {
        let connect_calls = Arc::new(AtomicUsize::new(0));
        let calls_for_closure = Arc::clone(&connect_calls);

        let connector: SshConnectorFn = Rc::new(move |origin, _on_close| {
            let calls = Arc::clone(&calls_for_closure);
            let origin = origin.clone();
            Box::pin(async move {
                calls.fetch_add(1, Ordering::SeqCst);
                let client = RemoteClient::new(Arc::new(StubTransport));
                let bundle = Rc::new(RemoteAsyncGitService::new(
                    origin,
                    client,
                    GitBackendCapabilities::remote_basic(false),
                ))
                .into_bundle();
                let caps = ServerCapabilities {
                    protocol_version: PROTOCOL_VERSION,
                    server_version: "0.0.1-test".to_owned(),
                    read_only: false,
                    compression_zstd: false,
                    max_frame_size: MAX_FRAME_SIZE as u32,
                    max_in_flight: MAX_IN_FLIGHT as u32,
                };
                Ok((bundle, caps))
            })
        });

        let router = CompositeBackendRouter::new(RepoOrigin::Local)
            .with_provider(Rc::new(SshOriginBackendProvider::with_connector(connector)));
        let ssh = make_ssh_origin("dev@host-a");
        assert!(router.supports(&ssh));
        assert!(router.resolve(&ssh).is_none());

        futures::executor::block_on(async {
            let first = router.connect(ssh.clone()).await.unwrap();
            assert_eq!(first.origin, ssh);
            assert_eq!(
                router.connection_state(&ssh),
                OriginConnectionState::Connected {
                    server_version: "0.0.1-test".to_owned(),
                    read_only: false,
                }
            );

            let _second = router.connect(ssh.clone()).await.unwrap();
            assert_eq!(connect_calls.load(Ordering::SeqCst), 1);

            router.disconnect(&ssh);
            assert!(router.resolve(&ssh).is_none());
            assert_eq!(
                router.connection_state(&ssh),
                OriginConnectionState::Disconnected
            );
        });
    }

    #[test]
    fn ssh_provider_records_error_state_on_connection_failure() {
        let connector: SshConnectorFn = Rc::new(|origin, _on_close| {
            let origin = origin.clone();
            Box::pin(async move {
                Err(BackendError::Transport(format!(
                    "refused {}",
                    origin.connection_key()
                )))
            })
        });
        let router = CompositeBackendRouter::new(RepoOrigin::Local)
            .with_provider(Rc::new(SshOriginBackendProvider::with_connector(connector)));
        let ssh = make_ssh_origin("dev@down");

        futures::executor::block_on(async {
            let err = match router.connect(ssh.clone()).await {
                Ok(_) => panic!("expected SSH connection failure"),
                Err(err) => err,
            };
            assert!(matches!(err, BackendError::Transport(_)));
            assert!(matches!(
                router.connection_state(&ssh),
                OriginConnectionState::Error(msg) if msg.contains("refused")
            ));
            assert!(router.resolve(&ssh).is_none());
        });
    }

    #[test]
    fn unexpected_ssh_drop_transitions_slot_to_error_and_clears_bundle() {
        let captured_on_close: Arc<Mutex<Option<SshOnCloseFn>>> = Arc::new(Mutex::new(None));
        let capture_clone = Arc::clone(&captured_on_close);

        let connector: SshConnectorFn = Rc::new(move |origin, on_close| {
            *capture_clone.lock().unwrap() = on_close;
            let origin = origin.clone();
            Box::pin(async move {
                let client = RemoteClient::new(Arc::new(StubTransport));
                let bundle = Rc::new(RemoteAsyncGitService::new(
                    origin,
                    client,
                    GitBackendCapabilities::remote_basic(false),
                ))
                .into_bundle();
                let caps = ServerCapabilities {
                    protocol_version: PROTOCOL_VERSION,
                    server_version: "0.0.1-test".to_owned(),
                    read_only: false,
                    compression_zstd: false,
                    max_frame_size: MAX_FRAME_SIZE as u32,
                    max_in_flight: MAX_IN_FLIGHT as u32,
                };
                Ok((bundle, caps))
            })
        });

        let router = CompositeBackendRouter::new(RepoOrigin::Local)
            .with_provider(Rc::new(SshOriginBackendProvider::with_connector(connector)));
        let ssh = make_ssh_origin("dev@drop-test");

        futures::executor::block_on(async {
            router.connect(ssh.clone()).await.unwrap();
            assert!(router.resolve(&ssh).is_some());

            let cb = captured_on_close.lock().unwrap().clone().unwrap();
            cb("SSH remote closed connection\nBroken pipe".to_owned());

            assert!(router.wait_for_state_change().await);
            assert!(router.resolve(&ssh).is_none());
            assert!(matches!(
                router.connection_state(&ssh),
                OriginConnectionState::Error(msg) if msg.contains("Broken pipe")
            ));
        });
    }
}
