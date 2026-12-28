use super::*;
use githunk_workbench::plugin::{
    WindowOverlay, WindowOverlayHost, WindowOverlayHostKey, WorkbenchEvent,
};
use gpui_kit::{
    AnyWindowHandle, EntityId, InteractiveElement, MouseButton, MouseMoveEvent, MouseUpEvent,
    Pixels, Point, StyleRefinement, Subscription, WeakEntity, WindowHandle,
};

struct WebShellOverlayHost {
    target: WeakEntity<WebShellHost>,
    window_handle: Option<AnyWindowHandle>,
    embedded: bool,
}

impl WindowOverlayHost for WebShellOverlayHost {
    fn main_window(&self) -> Option<WindowHandle<gpui_kit::base::Root>> {
        None
    }

    fn window_handle(&self) -> Option<AnyWindowHandle> {
        self.window_handle
    }

    fn is_embedded(&self) -> bool {
        self.embedded
    }

    fn overlay_id(&self, cx: &App) -> Option<EntityId> {
        self.target
            .upgrade()
            .and_then(|host| host.read(cx).overlay_id())
    }

    fn attach_overlay(&self, overlay: Rc<dyn WindowOverlay>, cx: &mut App) {
        if let Some(host) = self.target.upgrade() {
            host.update(cx, |host, cx| host.attach_overlay(overlay, cx));
        }
    }

    fn detach_overlay(&self, cx: &mut App) {
        if let Some(host) = self.target.upgrade() {
            host.update(cx, |host, cx| host.detach_overlay(cx));
        }
    }
}

/// Full-window Web host that mounts `AppShell` alongside any plugin-registered
/// [`WindowOverlay`]. `AppShell` is only wrapped in `.cached(size_full())` while
/// an attached in-window overlay is actively animating so inner `.cached()`
/// views keep working normally.
pub struct WebShellHost {
    content: Entity<AppShell>,
    overlay: Option<Rc<dyn WindowOverlay>>,
    cache_content: bool,
    _overlay_sub: Option<Subscription>,
    embedded: bool,
}

impl WebShellHost {
    /// Opens the Workspaces Hub tab inside the hosted shell.
    pub fn open_hub(&self, cx: &mut App) {
        self.content.update(cx, |app, cx| app.open_hub(cx));
    }

    /// Opens the Settings tab inside the hosted shell.
    pub fn open_settings(&self, cx: &mut App) {
        self.content.update(cx, |app, cx| app.open_settings(cx));
    }

    /// Refreshes the active repository tab, if one is open.
    pub fn refresh_active_tab(&self, cx: &mut App) {
        self.content.update(cx, |app, cx| {
            if let Some(tab) = app.active_tab() {
                app.refresh_tab_with_fetch(tab, cx);
            }
        });
    }

    /// Returns `(label, path)` pairs for repositories known to the hosted shell.
    pub fn recent_repositories(&self, cx: &App) -> Vec<(String, PathBuf)> {
        let shell = self.content.read(cx);
        let mut entries: Vec<(String, PathBuf)> = shell
            .tab_state
            .workspaces
            .repositories()
            .iter()
            .map(|entry| {
                let label = entry
                    .display_name
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(str::to_owned)
                    .or_else(|| {
                        entry
                            .path
                            .file_name()
                            .map(|name| name.to_string_lossy().into_owned())
                    })
                    .unwrap_or_else(|| entry.path.display().to_string());
                (label, entry.path.clone())
            })
            .collect();

        if entries.is_empty() {
            for tab in shell.repository_tabs() {
                let tab_ref = tab.read(cx);
                let path = shell.persisted_tab_path_for(tab_ref);
                if entries.iter().any(|(_, existing)| existing == &path) {
                    continue;
                }
                let label = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
                entries.push((label, path));
            }
        }
        entries
    }

    /// Opens or focuses a repository path in the hosted shell.
    pub fn open_repository(&self, path: PathBuf, cx: &mut App) {
        self.content.update(cx, |app, cx| {
            let origin = app.default_origin();
            app.open_repository_for_origin(origin, path, true, cx);
        });
    }

    fn overlay_id(&self) -> Option<EntityId> {
        self.overlay.as_ref().map(|overlay| overlay.overlay_id())
    }

    fn attach_overlay(&mut self, overlay: Rc<dyn WindowOverlay>, cx: &mut Context<Self>) {
        let cache_content = overlay.is_active_in_main_window(cx);
        let weak = cx.weak_entity();
        let overlay_sub = overlay.observe_active_state(
            Box::new(move |active, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if this.cache_content != active {
                        this.cache_content = active;
                        cx.notify();
                    }
                });
            }),
            cx,
        );
        self.overlay = Some(overlay);
        self.cache_content = cache_content;
        self._overlay_sub = Some(overlay_sub);
        cx.notify();
    }

    fn detach_overlay(&mut self, cx: &mut Context<Self>) {
        if self.overlay.is_none() {
            return;
        }
        self.overlay = None;
        self.cache_content = false;
        self._overlay_sub = None;
        cx.notify();
    }

    fn install_host(
        shell: Entity<AppShell>,
        window_handle: Option<AnyWindowHandle>,
        embedded: bool,
        cx: &mut App,
    ) -> Entity<Self> {
        let host_view = cx.new(|_| Self {
            content: shell.clone(),
            overlay: None,
            cache_content: false,
            _overlay_sub: None,
            embedded,
        });
        let overlay_host: Rc<dyn WindowOverlayHost> = Rc::new(WebShellOverlayHost {
            target: host_view.downgrade(),
            window_handle,
            embedded,
        });
        shell
            .read(cx)
            .plugins
            .services()
            .provide_protected::<WindowOverlayHostKey>(overlay_host);
        shell.update(cx, |app, cx| {
            app.emit_plugin_event(WorkbenchEvent::HostWindowReady, cx);
        });
        host_view
    }

    fn wrap(shell: Entity<AppShell>, window: &Window, cx: &mut App) -> Entity<Self> {
        Self::install_host(shell, Some(window.window_handle()), false, cx)
    }

    pub(crate) fn wrap_embedded(shell: Entity<AppShell>, cx: &mut App) -> Entity<Self> {
        Self::install_host(shell, None, true, cx)
    }

    fn handle_overlay_mouse_move(
        &mut self,
        position: Point<Pixels>,
        pressed_button: Option<MouseButton>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(overlay) = self.overlay.clone() {
            overlay.handle_mouse_move(position, pressed_button, window, cx);
        }
    }

    fn handle_overlay_mouse_up(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(overlay) = self.overlay.clone() {
            overlay.handle_mouse_up(position, window, cx);
        }
    }
}

impl Render for WebShellHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div().size_full().relative();
        if self.embedded {
            let overlay = self.overlay.clone();
            let embedded_bounds = Rc::clone(&self.content.read(cx).embedded_bounds);
            root = root.child(
                gpui_kit::canvas(
                    move |bounds, _, cx| {
                        let origin = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                        let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                        embedded_bounds.set(Some((origin.0, origin.1, size.0, size.1)));
                        if let Some(overlay) = overlay.as_ref() {
                            overlay.set_embedded_bounds(origin, size, cx);
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            );
        }
        let content = if self.cache_content {
            gpui_kit::base::cached_unless_a11y(
                self.content.clone().into(),
                StyleRefinement::default().size_full(),
                window,
            )
        } else {
            self.content.clone().into_any_element()
        };
        root = root.child(content);
        if let Some(overlay) = self.overlay.clone() {
            root = root
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                    this.handle_overlay_mouse_move(
                        event.position,
                        event.pressed_button,
                        window,
                        cx,
                    );
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseUpEvent, window, cx| {
                        this.handle_overlay_mouse_up(event.position, window, cx);
                    }),
                )
                .children(overlay.render_layers(window, cx));
        }
        root
    }
}

/// Launches the GitHunk Web shell directly with an interactive in-memory
/// demo repository (no backend server or URL parameters required).
pub fn launch_demo_workbench() {
    web_application()
        .with_assets(assets::WebAssets::new())
        .run(move |cx: &mut App| {
            init_web_runtime(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                let (services, demo_path) = build_demo_services();
                let startup = web_startup_config();
                let paths = web_bootstrap_paths();
                let host: Arc<dyn AppHost> = Arc::new(WebAppHost);
                let shell = cx.new(|cx| {
                    let mut hooks = WebPluginHooks::default();
                    let mut app = attach_web_plugins(
                        AppShell::new_with_services(
                            startup,
                            paths,
                            services,
                            host,
                            standalone_web_platform_callbacks(),
                            window,
                            cx,
                        ),
                        &mut hooks,
                    );
                    app.mount_plugins(cx);
                    app.open_repository_for_origin(RepoOrigin::Demo, demo_path, true, cx);
                    app
                });
                let host_view = WebShellHost::wrap(shell, window, cx);
                cx.new(|cx| gpui_kit::component::Root::new(host_view, window, cx))
            })
            .detach_and_log_err(cx);
        });
}

/// Launches the GitHunk Web shell connected to a `githunk-server` WebSocket RPC endpoint.
pub fn launch_web_workbench(endpoint_label: Option<String>) {
    web_application()
        .with_assets(assets::WebAssets::new())
        .run(move |cx: &mut App| {
            init_web_runtime(cx);
            let endpoint = endpoint_label.clone();
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                let origin = RepoOrigin::RemoteWeb {
                    endpoint: endpoint.clone().unwrap_or_else(|| "/ws".to_owned()),
                };
                let initial_state = if endpoint.is_some() {
                    OriginConnectionState::Connecting
                } else {
                    OriginConnectionState::Disconnected
                };
                let router = Rc::new(WebBackendRouter::new(origin.clone(), initial_state));
                let services = AppServices {
                    router: router.clone(),
                    persistence: Rc::new(MemoryAsyncPersistenceStore::default()),
                    activity: None,
                    terminal: None,
                };
                let startup = web_startup_config();
                let paths = web_bootstrap_paths();
                let host: Arc<dyn AppHost> = Arc::new(WebAppHost);
                let mut hooks = WebPluginHooks::default();
                let shell = cx.new(|cx| {
                    let mut app = attach_web_plugins(
                        AppShell::new_with_services(
                            startup,
                            paths,
                            services,
                            host,
                            standalone_web_platform_callbacks(),
                            window,
                            cx,
                        ),
                        &mut hooks,
                    );
                    app.mount_plugins(cx);
                    app.show_initial_hub(cx);
                    app
                });

                #[cfg(target_family = "wasm")]
                if let Some(ws_url) = endpoint.clone() {
                    let repo_param = current_repo_query_param();
                    let auth_token = take_token_query_param_and_scrub_url();
                    let shell_weak = shell.downgrade();
                    let window_handle = window.window_handle();
                    let router_for_connect = Rc::clone(&router);
                    let ws_hooks_for_connect = std::mem::take(&mut hooks.on_ws_connected);
                    let origin_for_connect = origin.clone();

                    cx.spawn(async move |cx| {
                        let mut initialized = false;
                        let mut backoff_ms: u64 = 1_000;
                        loop {
                            let result = connect_web_session(&ws_url, auth_token.clone()).await;
                            let connected_client = match result {
                                Ok(session) => {
                                    backoff_ms = 1_000;
                                    let client_for_watch = Rc::clone(&session.client);
                                    let first_connect = !initialized;
                                    initialized = true;
                                    let updated = window_handle.update(cx, |_, window, cx| {
                                        shell_weak.update(cx, |app, cx| {
                                            let bundle = Rc::new(
                                                githunk_remote_client::WebSocketAsyncGitService::new(
                                                    origin_for_connect.clone(),
                                                    Rc::clone(&session.client),
                                                    GitBackendCapabilities::remote_full(
                                                        session.read_only,
                                                    ),
                                                ),
                                            )
                                            .into_bundle();
                                            router_for_connect.set_connected(
                                                bundle,
                                                format!("RPC v{}", session.protocol_version),
                                                session.read_only,
                                            );
                                            app.set_activity_backend(
                                                Some(Rc::new(
                                                    githunk_remote_client::WebSocketAsyncActivityBackend::new(
                                                        Rc::clone(&session.client),
                                                    ),
                                                )),
                                                cx,
                                            );
                                            for hook in &ws_hooks_for_connect {
                                                hook(Rc::clone(&session.client), session.read_only);
                                            }
                                            app.services.persistence = Rc::new(
                                                githunk_remote_client::WebSocketAsyncPersistenceStore::new(
                                                    Rc::clone(&session.client),
                                                    session.read_only
                                                        || !session.workspaces_loaded_ok,
                                                ),
                                            );
                                            app.set_terminal_executor(
                                                Some(Rc::new(
                                                    githunk_remote_client::WebSocketAsyncTerminalExecutor::new(
                                                        Rc::clone(&session.client),
                                                        session.read_only,
                                                    ),
                                                )),
                                                cx,
                                            );
                                            if !session.read_only {
                                                if session.settings_loaded_ok {
                                                    let client_settings =
                                                        Rc::clone(&session.client);
                                                    app.platform_callbacks.on_save_settings_json =
                                                        Some(Rc::new(move |json: String| {
                                                            let client =
                                                                Rc::clone(&client_settings);
                                                            wasm_bindgen_futures::spawn_local(
                                                                async move {
                                                                    if let Err(err) = client
                                                                        .save_settings_json(json)
                                                                        .await
                                                                    {
                                                                        log::warn!(
                                                                            "Could not save remote settings: {err}"
                                                                        );
                                                                    }
                                                                },
                                                            );
                                                        }));
                                                }
                                                if session.keymap_loaded_ok {
                                                    let client_keymap = Rc::clone(&session.client);
                                                    app.platform_callbacks.on_save_keymap_json =
                                                        Some(Rc::new(move |json: String| {
                                                            let client = Rc::clone(&client_keymap);
                                                            wasm_bindgen_futures::spawn_local(
                                                                async move {
                                                                    if let Err(err) = client
                                                                        .save_keymap_json(json)
                                                                        .await
                                                                    {
                                                                        log::warn!(
                                                                            "Could not save remote keymap: {err}"
                                                                        );
                                                                    }
                                                                },
                                                            );
                                                        }));
                                                }
                                            }

                                            if first_connect {
                                                app.apply_remote_bootstrap_state(
                                                    origin_for_connect.clone(),
                                                    session.settings_json.as_deref(),
                                                    session.keymap_json.as_deref(),
                                                    session.workspaces_json.as_deref(),
                                                    &session.discovered_repos,
                                                    window,
                                                    cx,
                                                );

                                                let has_saved_tabs =
                                                    !app.tab_state.workspaces.tabs().is_empty();
                                                if has_saved_tabs {
                                                    app.restore_repositories(cx);
                                                } else {
                                                    app.tab_state.session_restored = true;
                                                }

                                                if let Some(repo) = repo_param.clone() {
                                                    app.open_repository_for_origin(
                                                        origin_for_connect.clone(),
                                                        PathBuf::from(repo),
                                                        true,
                                                        cx,
                                                    );
                                                } else if !has_saved_tabs
                                                    && let Some(repo) = session
                                                        .discovered_repos
                                                        .first()
                                                        .map(|r| r.path.clone())
                                                {
                                                    app.open_repository_for_origin(
                                                        origin_for_connect.clone(),
                                                        PathBuf::from(repo),
                                                        true,
                                                        cx,
                                                    );
                                                }
                                            } else {
                                                app.tab_state.open_error = None;
                                                app.sync_remote_connection_badge(cx);
                                                cx.notify();
                                            }
                                        })
                                    });
                                    if updated.is_err() {
                                        break;
                                    }
                                    Some(client_for_watch)
                                }
                                Err(err) => {
                                    let updated = window_handle.update(cx, |_, _, cx| {
                                        shell_weak.update(cx, |app, cx| {
                                            router_for_connect.set_error(err.clone());
                                            app.tab_state.open_error = Some(err.clone());
                                            app.sync_remote_connection_badge(cx);
                                            cx.notify();
                                        })
                                    });
                                    if updated.is_err() {
                                        break;
                                    }
                                    None
                                }
                            };

                            if let Some(client) = connected_client {
                                let reason = client
                                    .wait_closed()
                                    .await
                                    .unwrap_or_else(|_| "connection closed".to_owned());
                                let updated = window_handle.update(cx, |_, _, cx| {
                                    shell_weak.update(cx, |app, cx| {
                                        router_for_connect.disconnect(&origin_for_connect);
                                        router_for_connect.set_error(format!(
                                            "{reason}; reconnecting..."
                                        ));
                                        app.sync_remote_connection_badge(cx);
                                        cx.notify();
                                    })
                                });
                                if updated.is_err() {
                                    break;
                                }
                            }

                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(backoff_ms))
                                .await;
                            backoff_ms = (backoff_ms * 2).min(15_000);
                        }
                    })
                    .detach();
                }

                let _ = (&hooks, &endpoint);
                let host_view = WebShellHost::wrap(shell, window, cx);
                cx.new(|cx| gpui_kit::component::Root::new(host_view, window, cx))
            })
            .detach_and_log_err(cx);
        });
}

#[cfg(target_family = "wasm")]
pub(crate) struct WebConnectedSession {
    client: Rc<githunk_remote_client::WebSocketRpcClient>,
    discovered_repos: Vec<githunk_core::RepoSummary>,
    settings_json: Option<String>,
    settings_loaded_ok: bool,
    keymap_json: Option<String>,
    keymap_loaded_ok: bool,
    workspaces_json: Option<String>,
    workspaces_loaded_ok: bool,
    read_only: bool,
    protocol_version: u32,
}

#[cfg(target_family = "wasm")]
pub(crate) async fn connect_web_session(
    ws_url: &str,
    auth_token: Option<String>,
) -> Result<WebConnectedSession, String> {
    let client = Rc::new(
        githunk_remote_client::WebSocketRpcClient::connect(ws_url)
            .await
            .map_err(|e| e.to_string())?,
    );
    let caps = client
        .handshake("githunk-web", auth_token)
        .await
        .map_err(|e| e.to_string())?;
    let discovered_repos = match client.discover_repos().await {
        Ok(repos) => repos,
        Err(err) => {
            log::warn!("Could not discover remote repositories: {err}");
            Vec::new()
        }
    };
    let (settings_json, settings_loaded_ok) = match client.load_settings_json().await {
        Ok(val) => (val, true),
        Err(err) => {
            log::warn!(
                "Could not load remote settings; auto-save disabled for this session: {err}"
            );
            (None, false)
        }
    };
    let (keymap_json, keymap_loaded_ok) = match client.load_keymap_json().await {
        Ok(val) => (val, true),
        Err(err) => {
            log::warn!("Could not load remote keymap; auto-save disabled for this session: {err}");
            (None, false)
        }
    };
    let (workspaces_json, workspaces_loaded_ok) = match client.load_workspaces_json().await {
        Ok(val) => (val, true),
        Err(err) => {
            log::warn!(
                "Could not load remote workspaces; auto-save disabled for this session: {err}"
            );
            (None, false)
        }
    };

    Ok(WebConnectedSession {
        client,
        discovered_repos,
        settings_json,
        settings_loaded_ok,
        keymap_json,
        keymap_loaded_ok,
        workspaces_json,
        workspaces_loaded_ok,
        read_only: caps.read_only,
        protocol_version: caps.protocol_version,
    })
}

#[cfg(target_family = "wasm")]
pub(crate) fn current_ws_url() -> String {
    if let Some(window) = web_sys::window() {
        let location = window.location();
        if let (Ok(protocol), Ok(host)) = (location.protocol(), location.host()) {
            return derive_ws_url(&protocol, &host);
        }
    }
    "/ws".to_owned()
}

#[cfg(target_family = "wasm")]
pub(crate) fn current_repo_query_param() -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    parse_query_param(&search, "repo")
}

#[cfg(target_family = "wasm")]
pub(crate) fn take_token_query_param_and_scrub_url() -> Option<String> {
    let window = web_sys::window()?;
    let location = window.location();
    let search = location.search().ok()?;
    let token = parse_query_param(&search, "token")?;
    let cleaned_search = strip_query_param(&search, "token");
    if let (Ok(pathname), Ok(hash), Ok(history)) =
        (location.pathname(), location.hash(), window.history())
    {
        let new_url = format!("{pathname}{cleaned_search}{hash}");
        let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&new_url));
    }
    Some(token)
}
