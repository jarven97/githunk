use super::*;

/// Full-window Web host that mounts `AppShell` alongside the optional
/// free-roaming pet overlay (backed by an independent Canvas 2D DOM overlay on
/// WebAssembly so pet animation never triggers full-window redraws). `AppShell`
/// is only wrapped in `.cached(size_full())` while the in-window GPUI pet
/// overlay is actively animating so inner `.cached()` views keep working
/// normally.
pub struct WebShellHost {
    content: Entity<AppShell>,
    #[cfg(feature = "plugin-pet")]
    pet_controller: Option<Entity<githunk_pet::PetController>>,
    #[cfg(feature = "plugin-pet")]
    pet_overlay: Option<Entity<githunk_pet::PetRoamOverlayView>>,
    #[cfg(feature = "plugin-pet")]
    context_menu_host: Option<Entity<pet_canvas::WebPetContextMenuHost>>,
    embedded: bool,
    #[cfg(feature = "plugin-pet")]
    cache_content: bool,
    #[cfg(feature = "plugin-pet")]
    _pet_overlay_sub: Option<gpui_kit::Subscription>,
    #[cfg(feature = "plugin-pet")]
    _shell_sub: gpui_kit::Subscription,
    #[cfg(all(feature = "plugin-pet", target_family = "wasm"))]
    window_handle: Option<gpui_kit::AnyWindowHandle>,
    #[cfg(all(feature = "plugin-pet", target_family = "wasm"))]
    _pet_canvas_host: Option<Rc<pet_canvas::WebPetCanvasHost>>,
    #[cfg(all(feature = "plugin-pet", target_family = "wasm"))]
    _pet_canvas_subs: Vec<gpui_kit::Subscription>,
    #[cfg(all(feature = "plugin-pet", target_family = "wasm"))]
    _pet_canvas_task: Option<gpui_kit::Task<()>>,
}

impl WebShellHost {
    #[cfg(feature = "plugin-pet")]
    fn observe_pet_overlay(
        pet_overlay: &Entity<githunk_pet::PetRoamOverlayView>,
        cx: &mut Context<Self>,
    ) -> (bool, gpui_kit::Subscription) {
        let cache_content = pet_overlay.read(cx).is_active_in_main_window();
        let sub = cx.observe(pet_overlay, |this, overlay, cx| {
            let active = overlay.read(cx).is_active_in_main_window();
            if this.cache_content != active {
                this.cache_content = active;
                cx.notify();
            }
        });
        (cache_content, sub)
    }

    #[cfg(feature = "plugin-pet")]
    fn sync_pet_runtime(&mut self, cx: &mut Context<Self>) {
        let next_pet = self
            .content
            .read(cx)
            .plugins
            .services()
            .get::<githunk_pet::PetRuntimeServiceKey>()
            .map(|pet| (pet.controller.clone(), pet.roam_overlay.clone()));
        let next_id = next_pet.as_ref().map(|(ctrl, _)| ctrl.entity_id());
        let current_id = self.pet_controller.as_ref().map(|ctrl| ctrl.entity_id());
        if current_id == next_id {
            return;
        }

        // Detach previous pet runtime state first.
        self.pet_controller = None;
        self.pet_overlay = None;
        self.context_menu_host = None;
        self._pet_overlay_sub = None;
        self.cache_content = false;
        #[cfg(target_family = "wasm")]
        {
            self._pet_canvas_host = None;
            self._pet_canvas_subs.clear();
            self._pet_canvas_task = None;
        }

        if let Some((pet_controller, pet_overlay)) = next_pet {
            let context_menu_host =
                cx.new(|_| pet_canvas::WebPetContextMenuHost::new(pet_controller.clone()));

            #[cfg(target_family = "wasm")]
            if !self.embedded
                && let Some(window_handle) = self.window_handle
            {
                pet_overlay.update(cx, |ov, cx| {
                    ov.set_floating_window_active(true, cx);
                    ov.set_external_handles_toy(true, cx);
                });
                let (cmd_tx, mut cmd_rx) = futures::channel::mpsc::unbounded();
                let canvas_host = pet_canvas::WebPetCanvasHost::mount(cmd_tx).map(Rc::new);
                if let Some(host) = canvas_host.as_ref() {
                    if let Some(visible) = web_sys::window()
                        .and_then(|w| w.document())
                        .map(|d| !d.hidden())
                    {
                        pet_controller.update(cx, |ctrl, cx| {
                            ctrl.set_window_visible(visible, cx);
                        });
                    }
                    host.sync(&pet_controller, &pet_overlay, &context_menu_host, cx);

                    let host_ctrl = Rc::clone(host);
                    let overlay_ctrl = pet_overlay.clone();
                    let menu_ctrl = context_menu_host.clone();
                    self._pet_canvas_subs.push(cx.observe(
                        &pet_controller,
                        move |_, pet_ctrl, cx| {
                            host_ctrl.sync(&pet_ctrl, &overlay_ctrl, &menu_ctrl, cx);
                        },
                    ));

                    let host_menu = Rc::clone(host);
                    let pet_for_menu = pet_controller.clone();
                    let overlay_menu = pet_overlay.clone();
                    self._pet_canvas_subs.push(cx.observe(
                        &context_menu_host,
                        move |_, menu_host, cx| {
                            host_menu.sync(&pet_for_menu, &overlay_menu, &menu_host, cx);
                        },
                    ));

                    let host_cmds = Rc::downgrade(host);
                    let pet_for_cmds = pet_controller.clone();
                    let overlay_for_cmds = pet_overlay.clone();
                    let menu_for_cmds = context_menu_host.clone();
                    self._pet_canvas_task = Some(cx.spawn(async move |_, cx| {
                        use futures::StreamExt as _;
                        while let Some(cmd) = cmd_rx.next().await {
                            let Some(host_cmds) = host_cmds.upgrade() else {
                                break;
                            };
                            let updated = window_handle.update(cx, |_, window, cx| {
                                pet_canvas::apply_dom_command(
                                    cmd,
                                    &pet_for_cmds,
                                    &overlay_for_cmds,
                                    &menu_for_cmds,
                                    &host_cmds,
                                    window,
                                    cx,
                                );
                            });
                            if updated.is_err() {
                                break;
                            }
                        }
                    }));
                }
                self._pet_canvas_host = canvas_host;
            }

            let (cache_content, pet_overlay_sub) = Self::observe_pet_overlay(&pet_overlay, cx);
            self.pet_controller = Some(pet_controller);
            self.pet_overlay = Some(pet_overlay);
            self.context_menu_host = Some(context_menu_host);
            self.cache_content = cache_content;
            self._pet_overlay_sub = Some(pet_overlay_sub);
        }

        cx.notify();
    }

    fn wrap(shell: Entity<AppShell>, window: &Window, cx: &mut App) -> Entity<Self> {
        #[cfg(all(feature = "plugin-pet", target_family = "wasm"))]
        let window_handle = Some(window.window_handle());
        #[cfg(not(all(feature = "plugin-pet", target_family = "wasm")))]
        let _ = window;

        cx.new(|cx| {
            #[cfg(feature = "plugin-pet")]
            let shell_sub = cx.observe(&shell, |this: &mut Self, _, cx| {
                this.sync_pet_runtime(cx);
            });
            #[cfg(feature = "plugin-pet")]
            let mut host = Self {
                content: shell,
                pet_controller: None,
                pet_overlay: None,
                context_menu_host: None,
                embedded: false,
                cache_content: false,
                _pet_overlay_sub: None,
                _shell_sub: shell_sub,
                #[cfg(target_family = "wasm")]
                window_handle,
                #[cfg(target_family = "wasm")]
                _pet_canvas_host: None,
                #[cfg(target_family = "wasm")]
                _pet_canvas_subs: Vec::new(),
                #[cfg(target_family = "wasm")]
                _pet_canvas_task: None,
            };
            #[cfg(feature = "plugin-pet")]
            host.sync_pet_runtime(cx);
            #[cfg(not(feature = "plugin-pet"))]
            let _ = cx;
            #[cfg(not(feature = "plugin-pet"))]
            let host = Self {
                content: shell,
                embedded: false,
            };
            host
        })
    }

    pub(crate) fn wrap_embedded(shell: Entity<AppShell>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            #[cfg(feature = "plugin-pet")]
            let shell_sub = cx.observe(&shell, |this: &mut Self, _, cx| {
                this.sync_pet_runtime(cx);
            });
            #[cfg(feature = "plugin-pet")]
            let mut host = Self {
                content: shell,
                pet_controller: None,
                pet_overlay: None,
                context_menu_host: None,
                embedded: true,
                cache_content: false,
                _pet_overlay_sub: None,
                _shell_sub: shell_sub,
                #[cfg(target_family = "wasm")]
                window_handle: None,
                #[cfg(target_family = "wasm")]
                _pet_canvas_host: None,
                #[cfg(target_family = "wasm")]
                _pet_canvas_subs: Vec::new(),
                #[cfg(target_family = "wasm")]
                _pet_canvas_task: None,
            };
            #[cfg(feature = "plugin-pet")]
            host.sync_pet_runtime(cx);
            #[cfg(not(feature = "plugin-pet"))]
            let _ = cx;
            #[cfg(not(feature = "plugin-pet"))]
            let host = Self {
                content: shell,
                embedded: true,
            };
            host
        })
    }

    #[cfg(feature = "plugin-pet")]
    fn handle_pet_mouse_move(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(pet_controller) = self.pet_controller.clone() {
            githunk_pet::PetController::dispatch_host_mouse_move(
                &pet_controller,
                position,
                None,
                false,
                window,
                cx,
            );
        }
    }

    #[cfg(feature = "plugin-pet")]
    fn handle_pet_mouse_up(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(pet_controller) = self.pet_controller.clone() {
            githunk_pet::PetController::dispatch_host_mouse_up(
                &pet_controller,
                position,
                window,
                cx,
            );
        }
    }
}

impl Render for WebShellHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div().size_full().relative();
        if self.embedded {
            #[cfg(feature = "plugin-pet")]
            let ctrl = self.pet_controller.clone();
            let embedded_bounds = Rc::clone(&self.content.read(cx).embedded_bounds);
            root = root.child(
                gpui_kit::canvas(
                    move |bounds, _, cx| {
                        let origin = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
                        let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                        embedded_bounds.set(Some((origin.0, origin.1, size.0, size.1)));
                        #[cfg(feature = "plugin-pet")]
                        if let Some(ctrl) = ctrl.as_ref() {
                            ctrl.read(cx).set_embedded_bounds(origin, size);
                        }
                        #[cfg(not(feature = "plugin-pet"))]
                        let _ = cx;
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            );
        }
        #[cfg(feature = "plugin-pet")]
        let content = if self.cache_content {
            gpui_kit::base::cached_unless_a11y(
                self.content.clone().into(),
                StyleRefinement::default().size_full(),
                window,
            )
        } else {
            self.content.clone().into_any_element()
        };
        #[cfg(not(feature = "plugin-pet"))]
        let content = {
            let _ = window;
            self.content.clone().into_any_element()
        };
        root = root.child(content);
        #[cfg(feature = "plugin-pet")]
        {
            if self.pet_controller.is_some() {
                root = root
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        this.handle_pet_mouse_move(event.position, window, cx);
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseUpEvent, window, cx| {
                            this.handle_pet_mouse_up(event.position, window, cx);
                        }),
                    );
            }
            if let Some(overlay) = self.pet_overlay.clone() {
                root = root.child(overlay);
            }
            if let Some(menu_host) = self.context_menu_host.clone() {
                root = root.child(menu_host);
            }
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
                    #[cfg(feature = "plugin-review")]
                    let review_store: Rc<
                        dyn githunk_plugin_review_api::AsyncReviewStore,
                    > = Rc::new(githunk_plugin_review_api::MemoryAsyncReviewStore::default());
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
                        #[cfg(feature = "plugin-review")]
                        review_store,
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
                #[cfg(feature = "plugin-review")]
                let swappable_review_store =
                    Rc::new(githunk_plugin_review_api::SwappableAsyncReviewStore::new(Rc::new(
                        githunk_plugin_review_api::MemoryAsyncReviewStore::default(),
                    )));
                let services = AppServices {
                    router: router.clone(),
                    persistence: Rc::new(MemoryAsyncPersistenceStore::default()),
                    activity: None,
                    terminal: None,
                };
                let startup = web_startup_config();
                let paths = web_bootstrap_paths();
                let host: Arc<dyn AppHost> = Arc::new(WebAppHost);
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
                        #[cfg(feature = "plugin-review")]
                        {
                            Rc::clone(&swappable_review_store)
                                as Rc<dyn githunk_plugin_review_api::AsyncReviewStore>
                        },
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
                    #[cfg(feature = "plugin-review")]
                    let review_store_for_connect = Rc::clone(&swappable_review_store);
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
                                                githunk_plugin_remote_client::WebSocketAsyncGitService::new(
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
                                                    githunk_plugin_remote_client::WebSocketAsyncActivityBackend::new(
                                                        Rc::clone(&session.client),
                                                    ),
                                                )),
                                                cx,
                                            );
                                            #[cfg(feature = "plugin-review")]
                                            review_store_for_connect.replace(Rc::new(
                                                githunk_plugin_review_remote::WebSocketAsyncReviewStore::new(
                                                    Rc::clone(&session.client),
                                                    session.read_only,
                                                ),
                                            ));
                                            app.services.persistence = Rc::new(
                                                githunk_plugin_remote_client::WebSocketAsyncPersistenceStore::new(
                                                    Rc::clone(&session.client),
                                                    session.read_only
                                                        || !session.workspaces_loaded_ok,
                                                ),
                                            );
                                            app.set_terminal_executor(
                                                Some(Rc::new(
                                                    githunk_plugin_remote_client::WebSocketAsyncTerminalExecutor::new(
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

                #[cfg(feature = "plugin-review")]
                let _ = &swappable_review_store;
                let _ = &endpoint;
                let host_view = WebShellHost::wrap(shell, window, cx);
                cx.new(|cx| gpui_kit::component::Root::new(host_view, window, cx))
            })
            .detach_and_log_err(cx);
        });
}

#[cfg(target_family = "wasm")]
pub(crate) struct WebConnectedSession {
    client: Rc<githunk_plugin_remote_client::WebSocketRpcClient>,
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
        githunk_plugin_remote_client::WebSocketRpcClient::connect(ws_url)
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
