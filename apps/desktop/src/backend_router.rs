use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use githunk_backend::{
    AsyncDeliveryRunner, BackendError, BackendRouter, BoxFuture, GitBackendCapabilities,
    OriginConnectionState, RepoServiceBundle,
};
use githunk_executor::{GitExecutor, GitExecutorPool};
use githunk_git_core::{GitCli, LocalAsyncGitService};
use githunk_git_types::RepoOrigin;
use githunk_remote_client::{
    RemoteAsyncGitService, RemoteClient, ServerCapabilities, SshProxyConfig, SshProxyTransport,
};

pub(crate) type SshConnectorFn = Rc<
    dyn Fn(
        &RepoOrigin,
    )
        -> BoxFuture<'static, Result<(Rc<RepoServiceBundle>, ServerCapabilities), BackendError>>,
>;

struct RemoteOriginSlot {
    origin: RepoOrigin,
    state: OriginConnectionState,
    bundle: Option<Rc<RepoServiceBundle>>,
}

/// Multi-origin [`BackendRouter`] for desktop windows hosting concurrent Local
/// repositories and Remote SSH repositories.
pub(crate) struct DesktopBackendRouter {
    local_service: Rc<LocalAsyncGitService>,
    local_bundle: Rc<RepoServiceBundle>,
    remotes: Rc<RefCell<HashMap<String, RemoteOriginSlot>>>,
    ssh_connector: SshConnectorFn,
}

impl DesktopBackendRouter {
    #[allow(dead_code)]
    pub(crate) fn new(
        local_service: Rc<LocalAsyncGitService>,
        delivery_runner: Option<AsyncDeliveryRunner>,
    ) -> Self {
        let ssh_connector = default_ssh_connector(delivery_runner);
        Self::with_ssh_connector(local_service, ssh_connector)
    }

    pub(crate) fn with_ssh_connector(
        local_service: Rc<LocalAsyncGitService>,
        ssh_connector: SshConnectorFn,
    ) -> Self {
        let local_bundle = Rc::clone(&local_service).into_bundle();
        Self {
            local_service,
            local_bundle,
            remotes: Rc::new(RefCell::new(HashMap::new())),
            ssh_connector,
        }
    }

    #[allow(dead_code)]
    pub(crate) fn local_service(&self) -> &Rc<LocalAsyncGitService> {
        &self.local_service
    }

    #[allow(dead_code)]
    pub(crate) fn update_local_cli(&self, cli: GitCli) {
        self.local_service.set_cli(cli);
    }
}

fn default_ssh_connector(delivery_runner: Option<AsyncDeliveryRunner>) -> SshConnectorFn {
    Rc::new(move |origin| {
        let origin_owned = origin.clone();
        let runner = delivery_runner.clone();
        Box::pin(async move {
            let RepoOrigin::RemoteSsh {
                destination,
                port,
                remote_binary,
                remote_socket,
                identity_file,
            } = origin_owned.clone()
            else {
                return Err(BackendError::Unsupported(format!(
                    "origin {} is not an SSH target",
                    origin_owned.connection_key()
                )));
            };

            let mut cfg = SshProxyConfig::new(
                destination,
                remote_binary.unwrap_or_else(|| "githunk-server".to_owned()),
                remote_socket.unwrap_or_else(|| "/tmp/githunk.sock".to_owned()),
            );
            cfg.port = port;
            cfg.identity_file = identity_file;
            cfg.strict_host_key_checking = true;

            let inner_rx =
                GitExecutor::global().spawn_oneshot(GitExecutorPool::Interactive, move || {
                    let transport = SshProxyTransport::spawn(&cfg, true)?;
                    let client = RemoteClient::new(Arc::new(transport));
                    let caps = client.handshake("githunk-desktop", None)?;
                    Ok((client, caps))
                });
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

impl BackendRouter for DesktopBackendRouter {
    fn default_origin(&self) -> RepoOrigin {
        RepoOrigin::Local
    }

    fn resolve(&self, origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>> {
        if origin.is_local() {
            return Some(Rc::clone(&self.local_bundle));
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
        if origin.is_local() {
            let bundle = Rc::clone(&self.local_bundle);
            return Box::pin(async move { Ok(bundle) });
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

        self.remotes.borrow_mut().insert(
            key.clone(),
            RemoteOriginSlot {
                origin: origin.clone(),
                state: OriginConnectionState::Connecting,
                bundle: None,
            },
        );

        let remotes = Rc::clone(&self.remotes);
        let fut = (self.ssh_connector)(&origin);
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
                        },
                    );
                    Err(err)
                }
            }
        })
    }

    fn disconnect(&self, origin: &RepoOrigin) {
        if origin.is_local() {
            return;
        }
        self.remotes.borrow_mut().remove(&origin.connection_key());
    }

    fn connection_state(&self, origin: &RepoOrigin) -> OriginConnectionState {
        if origin.is_local() {
            return OriginConnectionState::Local;
        }
        let key = origin.connection_key();
        self.remotes
            .borrow()
            .get(&key)
            .map(|slot| slot.state.clone())
            .unwrap_or(OriginConnectionState::Disconnected)
    }

    fn connected_origins(&self) -> Vec<RepoOrigin> {
        let mut origins = vec![RepoOrigin::Local];
        for slot in self.remotes.borrow().values() {
            if slot.bundle.is_some() {
                origins.push(slot.origin.clone());
            }
        }
        origins
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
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
        RepoOrigin::RemoteSsh {
            destination: host.to_owned(),
            port: None,
            remote_binary: None,
            remote_socket: None,
            identity_file: None,
        }
    }

    #[test]
    fn router_hosts_local_and_ssh_origins_concurrently_and_deduplicates_connections() {
        let local_service = Rc::new(LocalAsyncGitService::new(GitCli::default()));
        let connect_calls = Arc::new(AtomicUsize::new(0));
        let calls_for_closure = Arc::clone(&connect_calls);

        let connector: SshConnectorFn = Rc::new(move |origin| {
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

        let router = DesktopBackendRouter::with_ssh_connector(local_service, connector);
        assert_eq!(router.default_origin(), RepoOrigin::Local);
        assert!(router.resolve(&RepoOrigin::Local).is_some());
        assert_eq!(
            router.connection_state(&RepoOrigin::Local),
            OriginConnectionState::Local
        );

        let ssh = make_ssh_origin("dev@host-a");
        assert!(router.resolve(&ssh).is_none());
        assert_eq!(
            router.connection_state(&ssh),
            OriginConnectionState::Disconnected
        );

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
            // Both Local and SSH resolve simultaneously
            assert!(router.resolve(&RepoOrigin::Local).is_some());
            assert!(router.resolve(&ssh).is_some());
            assert_eq!(router.connected_origins().len(), 2);

            // Second connect deduplicates by connection_key without reconnecting
            let _second = router.connect(ssh.clone()).await.unwrap();
            assert_eq!(connect_calls.load(Ordering::SeqCst), 1);

            router.disconnect(&ssh);
            assert!(router.resolve(&ssh).is_none());
            assert_eq!(
                router.connection_state(&ssh),
                OriginConnectionState::Disconnected
            );
            assert!(router.resolve(&RepoOrigin::Local).is_some());
            assert_eq!(router.connected_origins(), vec![RepoOrigin::Local]);
        });
    }

    #[test]
    fn router_records_error_state_on_connection_failure() {
        let local_service = Rc::new(LocalAsyncGitService::new(GitCli::default()));
        let connector: SshConnectorFn = Rc::new(|origin| {
            let origin = origin.clone();
            Box::pin(async move {
                Err(BackendError::Transport(format!(
                    "refused {}",
                    origin.connection_key()
                )))
            })
        });
        let router = DesktopBackendRouter::with_ssh_connector(local_service, connector);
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
            assert_eq!(router.connected_origins(), vec![RepoOrigin::Local]);
        });
    }
}
