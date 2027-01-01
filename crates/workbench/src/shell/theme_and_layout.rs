use super::*;

/// GitHunk scrollbar auto-hide timing: 700ms idle hold + 300ms fade-out = 1.0s total.
const GITHUNK_SCROLLBAR_IDLE: Duration = Duration::from_millis(700);
const GITHUNK_SCROLLBAR_ENTER: Duration = Duration::from_millis(200);
const GITHUNK_SCROLLBAR_EXIT: Duration = Duration::from_millis(300);
const GITHUNK_SCROLLBAR_EXPAND: Duration = Duration::from_millis(200);
const GITHUNK_SCROLLBAR_THUMB_ALPHA: f32 = 0.42;
const GITHUNK_SCROLLBAR_THUMB_HOVER_ALPHA: f32 = 0.64;

fn apply_githunk_scrollbar_motion(cx: &mut App) {
    let mode = gpui_kit::component::Theme::global(cx).scrollbar_mode;
    let motion = gpui_kit::base::ScrollbarMotion::default()
        .with_idle(GITHUNK_SCROLLBAR_IDLE)
        .with_enter(GITHUNK_SCROLLBAR_ENTER)
        .with_exit(GITHUNK_SCROLLBAR_EXIT)
        .with_expand(GITHUNK_SCROLLBAR_EXPAND)
        .with_entrance(gpui_kit::base::ScrollbarEntrance::Fade)
        .with_thumb_hover_entrance(match mode {
            gpui_kit::component::scroll::ScrollbarMode::Scrolling
            | gpui_kit::component::scroll::ScrollbarMode::Always => {
                gpui_kit::base::ScrollbarEntrance::Fade
            }
            gpui_kit::component::scroll::ScrollbarMode::Hover => {
                gpui_kit::base::ScrollbarEntrance::SlideAndFade
            }
        });
    if cx.has_global::<gpui_kit::base::Theme>() {
        let base = cx.global_mut::<gpui_kit::base::Theme>();
        base.scrollbar = base.scrollbar.clone().with_motion(motion);
    }
}

fn apply_app_theme_defaults(
    theme: &mut gpui_kit::component::Theme,
    zoom: f32,
    code_font_size: f32,
    code_font_family: SharedString,
) {
    theme.mono_font_family = code_font_family;
    theme.font_size = DEFAULT_APP_FONT_SIZE * zoom;
    // Scale diff/blame code font size with UI zoom: gpui-component Diff computes
    // `window.rem_size() * (mono_font_size / 16.0)` where `window.rem_size() = 16.0 * zoom`.
    theme.mono_font_size = px(code_font_size);
    theme.focus_ring = false;
    theme.cursor_blink = gpui_kit::base::input::CursorBlink::blinking(Duration::from_millis(500))
        .with_idle_timeout(Duration::from_secs(10));
    theme.scrollbar_mode = gpui_kit::component::scroll::ScrollbarMode::Hover;
    theme.colors.scrollbar = theme.transparent;
    theme.tokens.scrollbar = theme.transparent.into();
    let thumb = theme
        .colors
        .muted_foreground
        .alpha(GITHUNK_SCROLLBAR_THUMB_ALPHA);
    let thumb_hover = theme
        .colors
        .muted_foreground
        .alpha(GITHUNK_SCROLLBAR_THUMB_HOVER_ALPHA);
    theme.colors.scrollbar_thumb = thumb;
    theme.tokens.scrollbar_thumb = thumb.into();
    theme.colors.scrollbar_thumb_hover = thumb_hover;
    theme.tokens.scrollbar_thumb_hover = thumb_hover.into();
    theme.colors.caret = theme.colors.foreground;
    theme.tokens.caret = theme.colors.foreground.into();
    githunk_ui::themes::ThemeService::normalize_runtime_theme(theme);
}

pub fn apply_ui_zoom_to_window(scale: f32, window: &mut Window, cx: &mut App) {
    let scale = settings::sanitize_ui_zoom(scale);
    let code_font_size = base_code_diff_font_size_f32(cx);
    cx.set_global(CurrentUiZoom(scale));
    gpui_kit::component::Theme::update(cx, |theme| {
        theme.font_size = DEFAULT_APP_FONT_SIZE * scale;
        theme.mono_font_size = px(code_font_size);
    });
    apply_githunk_scrollbar_motion(cx);
    let target_rem = BASE_REM_SIZE * scale;
    window.set_rem_size(target_rem);
    #[cfg(target_os = "macos")]
    let traffic_light_pos = githunk_ui::ui::titlebar::macos_traffic_light_position(scale);
    #[cfg(target_os = "macos")]
    window.set_traffic_light_position(traffic_light_pos);
    let current_id = window.window_handle().window_id();
    for handle in cx.windows() {
        if handle.window_id() != current_id {
            let _ = handle.update(cx, |_, other_window, _| {
                other_window.set_rem_size(target_rem);
                #[cfg(target_os = "macos")]
                other_window.set_traffic_light_position(traffic_light_pos);
                other_window.refresh();
            });
        }
    }
    window.refresh();
}

pub fn apply_code_diff_font_size_to_window(size: f32, window: &mut Window, cx: &mut App) {
    let size = settings::sanitize_code_diff_font_size(size);
    cx.set_global(CurrentCodeDiffFontSize(size));
    gpui_kit::component::Theme::update(cx, |theme| {
        theme.mono_font_size = px(size);
    });
    apply_githunk_scrollbar_motion(cx);
    let current_id = window.window_handle().window_id();
    for handle in cx.windows() {
        if handle.window_id() != current_id {
            let _ = handle.update(cx, |_, other_window, _| {
                other_window.refresh();
            });
        }
    }
    window.refresh();
}

pub fn apply_code_font_family_to_window(
    family: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) {
    let family: SharedString = settings::sanitize_code_font_family(family.into().as_ref()).into();
    cx.set_global(githunk_ui::CurrentCodeFontFamily(family.clone()));
    gpui_kit::component::Theme::update(cx, |theme| {
        theme.mono_font_family = family.clone();
    });
    apply_githunk_scrollbar_motion(cx);
    let current_id = window.window_handle().window_id();
    for handle in cx.windows() {
        if handle.window_id() != current_id {
            let _ = handle.update(cx, |_, other_window, _| {
                other_window.refresh();
            });
        }
    }
    window.refresh();
}

/// Applies `locale` directly to GitHunk's i18n globals.
/// Embedded hosts call this inside a render/layout scope to isolate GitHunk's locale.
pub fn apply_locale_direct(locale: &str) {
    i18n::apply_locale(locale);
}

pub fn apply_theme(preference: ThemePreference, window: Option<&mut Window>, cx: &mut App) {
    apply_theme_inner(preference, window, true, cx);
}

/// Applies `preference` directly to the active GPUI global `Theme` without
/// changing OS window appearance. Embedded hosts call this inside a
/// theme-capture scope to compute GitHunk's isolated theme snapshot.
pub fn apply_theme_direct(preference: ThemePreference, window: Option<&mut Window>, cx: &mut App) {
    apply_theme_inner(preference, window, false, cx);
}

/// Applies a transient live-preview color [`ThemeConfig`] without modifying
/// persisted settings. Call [`revert_color_theme_preview`] to restore the
/// committed theme.
pub fn apply_color_theme_preview(
    draft: gpui_kit::component::ThemeConfig,
    window: Option<&mut Window>,
    cx: &mut App,
) {
    githunk_ui::themes::ThemeService::set_color_preview(draft.clone(), cx);
    let zoom = current_ui_zoom(cx);
    let code_font_size = base_code_diff_font_size_f32(cx);
    let code_font_family = githunk_ui::current_code_font_family(cx);
    let appearance = if draft.mode.is_dark() {
        WindowAppearance::Dark
    } else {
        WindowAppearance::Light
    };
    cx.set_window_appearance(Some(appearance));
    let draft_rc = Rc::new(draft);
    gpui_kit::component::Theme::update(cx, |theme| {
        theme.apply_config(&draft_rc);
        apply_app_theme_defaults(theme, zoom, code_font_size, code_font_family.clone());
    });
    apply_githunk_scrollbar_motion(cx);
    if let Some(window) = window {
        window.refresh();
    }
}

/// Discards any active live-preview color theme and restores the committed theme.
pub fn revert_color_theme_preview(window: Option<&mut Window>, cx: &mut App) {
    githunk_ui::themes::ThemeService::revert_color_preview(cx);
    let committed = githunk_ui::themes::ThemeService::committed_color_preference(cx);
    apply_theme(committed, window, cx);
}

fn apply_theme_inner(
    preference: ThemePreference,
    window: Option<&mut Window>,
    sync_window_appearance: bool,
    cx: &mut App,
) {
    githunk_ui::themes::ThemeService::ensure_initialized(cx);
    githunk_ui::themes::ThemeService::revert_color_preview(cx);
    githunk_ui::themes::ThemeService::set_committed_color_preference(preference.clone(), cx);
    cx.set_global(CurrentThemePreference(preference.clone()));
    let zoom = current_ui_zoom(cx);
    let code_font_size = base_code_diff_font_size_f32(cx);
    let code_font_family = githunk_ui::current_code_font_family(cx);
    if let ThemePreference::Named(ref name) = preference
        && let Some(config) =
            githunk_ui::themes::ThemeService::resolve_color_theme(name.as_str(), cx)
    {
        let appearance = if config.mode.is_dark() {
            WindowAppearance::Dark
        } else {
            WindowAppearance::Light
        };
        if sync_window_appearance {
            cx.set_window_appearance(Some(appearance));
        }
        gpui_kit::component::Theme::update(cx, |theme| {
            theme.apply_config(&config);
            apply_app_theme_defaults(theme, zoom, code_font_size, code_font_family.clone());
        });
        apply_githunk_scrollbar_motion(cx);
        let _ = window;
        return;
    }

    // Reset back to GitHunk's built-in default light/dark themes (Light Modern / Dark Modern)
    // and apply mode + app defaults in a single Theme::update pass.
    let default_light = githunk_ui::themes::ThemeService::default_light_theme(cx);
    let default_dark = githunk_ui::themes::ThemeService::default_dark_theme(cx);
    if sync_window_appearance {
        cx.set_window_appearance(match preference {
            ThemePreference::Light => Some(WindowAppearance::Light),
            ThemePreference::Dark => Some(WindowAppearance::Dark),
            ThemePreference::System | ThemePreference::Named(_) => None,
        });
    }
    let target_dark = match preference {
        ThemePreference::Light => false,
        ThemePreference::Dark => true,
        ThemePreference::System | ThemePreference::Named(_) => matches!(
            window
                .as_ref()
                .map(|w| w.appearance())
                .unwrap_or_else(|| cx.window_appearance()),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
    };
    gpui_kit::component::Theme::update(cx, |theme| {
        theme.light_theme = default_light.clone();
        theme.dark_theme = default_dark.clone();
        let active = if target_dark {
            &default_dark
        } else {
            &default_light
        };
        theme.apply_config(active);
    });
    // Apply GitHunk overrides after mode transitions settle so gpui-component's
    // `Theme::edit` mode-change re-apply cannot overwrite custom scrollbar/caret colors.
    gpui_kit::component::Theme::update(cx, |theme| {
        apply_app_theme_defaults(theme, zoom, code_font_size, code_font_family.clone());
    });
    apply_githunk_scrollbar_motion(cx);
}

#[cfg(any(test, feature = "test-support"))]
pub fn layout_history_graph(
    history: &githunk_core::CommitHistory,
    complete: bool,
    reserve_wip_lane: bool,
) -> githunk_core::GraphLayout {
    layout_history_graph_with_colors(history, complete, reserve_wip_lane, None, None)
}

pub fn layout_history_graph_with_colors(
    history: &githunk_core::CommitHistory,
    complete: bool,
    reserve_wip_lane: bool,
    merge_head: Option<[u8; 20]>,
    pinned_colors: Option<&std::collections::HashMap<[u8; 20], usize>>,
) -> githunk_core::GraphLayout {
    let mut wip_parents: Vec<[u8; 20]> = Vec::with_capacity(2);
    if reserve_wip_lane
        && !history.commits.is_empty()
        && let Some(head) = history.head
        && (!complete || history.commits.iter().any(|commit| commit.oid == head))
    {
        wip_parents.push(head);
        if let Some(merge_oid) = merge_head
            && merge_oid != head
            && (!complete || history.commits.iter().any(|commit| commit.oid == merge_oid))
        {
            wip_parents.push(merge_oid);
        }
    }
    let commits = history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    });
    if wip_parents.is_empty() {
        layout_graph_with_head_and_colors(commits, history.head, !complete, false, pinned_colors)
    } else {
        layout_graph_with_wip_and_colors(
            commits,
            !complete,
            Some(wip_parents.as_slice()),
            pinned_colors,
        )
    }
}

impl AppShell {
    pub fn new_with_services(
        startup: StartupConfig,
        paths: AppBootstrapPaths,
        services: githunk_backend::AppServices,
        host: Arc<dyn githunk_platform::AppHost>,
        platform_callbacks: githunk_ui::ShellPlatformCallbacks,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build_shell_core(
            startup,
            paths,
            services,
            host,
            platform_callbacks,
            None,
            window,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build_shell_core(
        startup: StartupConfig,
        paths: AppBootstrapPaths,
        services: githunk_backend::AppServices,
        host: Arc<dyn githunk_platform::AppHost>,
        platform_callbacks: githunk_ui::ShellPlatformCallbacks,
        detached_diff_host: Option<detached_diff::DetachedDiffHostContext>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let is_detached = detached_diff_host.is_some();
        if !is_detached {
            #[cfg(all(not(target_family = "wasm"), not(any(test, feature = "test-support"))))]
            githunk_executor::GithunkExecutor::global().spawn(
                githunk_executor::GithunkExecutorPool::Compute,
                githunk_diff::warm_up_syntax_set,
            );
            #[cfg(any(target_family = "wasm", test, feature = "test-support"))]
            cx.background_executor()
                .spawn(async { githunk_diff::warm_up_syntax_set() })
                .detach();
            githunk_ui::themes::register_builtin_themes(cx);
            // Contextual widget-navigation bindings that remain fixed regardless of user keymap.
            cx.bind_keys([
                KeyBinding::new("enter", NextCommitSearchMatch, Some("CommitSearch")),
                KeyBinding::new(
                    "shift-enter",
                    PreviousCommitSearchMatch,
                    Some("CommitSearch"),
                ),
                KeyBinding::new("escape", ClearCommitSearch, Some("CommitSearch")),
                KeyBinding::new("enter", NextDiffSearchMatch, Some("DiffSearch")),
                KeyBinding::new("shift-enter", PreviousDiffSearchMatch, Some("DiffSearch")),
                KeyBinding::new("escape", CloseDiffSearch, Some("DiffSearch")),
                KeyBinding::new("escape", ClearSidebarSearch, Some("SidebarSearch")),
                KeyBinding::new("up", CodeCursorUp, Some("Diff")),
                KeyBinding::new("down", CodeCursorDown, Some("Diff")),
                KeyBinding::new("up", CodeCursorUp, Some("CodeCursorView")),
                KeyBinding::new("down", CodeCursorDown, Some("CodeCursorView")),
                KeyBinding::new(
                    "ctrl-space",
                    ShowCompletions,
                    Some("Input && mode == editor"),
                ),
                KeyBinding::new("alt-space", ShowHover, Some("Input && mode == editor")),
            ]);
        }

        let StartupConfig {
            settings,
            workspaces,
            keymap,
        } = startup;
        let AppBootstrapPaths {
            settings_path,
            keymap_path,
            workspaces_path,
        } = paths;
        let on_theme_change = platform_callbacks.on_theme_change.clone();
        if !is_detached {
            githunk_ui::keymap::apply_keybindings(&keymap, cx);
            let initial_code_font_size =
                settings::sanitize_code_diff_font_size(settings.code_diff_font_size);
            cx.set_global(CurrentCodeDiffFontSize(initial_code_font_size));
            let initial_code_font_family =
                settings::sanitize_code_font_family(&settings.code_font_family);
            cx.set_global(githunk_ui::CurrentCodeFontFamily(
                initial_code_font_family.into(),
            ));
            let initial_zoom = settings::sanitize_ui_zoom(settings.ui_zoom);
            if let Some(on_ui_zoom_change) = platform_callbacks.on_ui_zoom_change.as_ref() {
                cx.set_global(CurrentUiZoom(initial_zoom));
                if (initial_zoom - settings::UI_ZOOM_DEFAULT).abs() >= 0.001 {
                    on_ui_zoom_change(initial_zoom, cx);
                }
            } else {
                apply_ui_zoom_to_window(initial_zoom, window, cx);
            }
        }
        let settings_form =
            SettingsFormState::new_with(settings, keymap, settings_path, keymap_path);
        let file_tree_diff = FileTreeDiffState::new(&settings_form.settings, cx);
        let search_inputs = SearchInputState::new(window, cx);
        let graph_ui = CommitGraphUiState::new(cx, &settings_form.settings);
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
        let _focus_lost_subscription = cx.on_focus_lost(window, |app, window, cx| {
            let has_modal = window
                .root::<gpui_kit::component::Root>()
                .flatten()
                .is_some()
                && (window.has_active_dialog(cx) || window.has_active_sheet(cx));
            if has_modal || !app.focus_handle.is_rendered(window) {
                return;
            }
            let target = window
                .focus_lost_restore_target(cx)
                .filter(|target| app.focus_handle.contains(target, window))
                .unwrap_or_else(|| app.focus_handle.clone());
            window.focus(&target, cx);
            // GPUI does not schedule a redraw for focus moved inside a focus-lost
            // listener, so refresh on the next tick to keep `rendered_frame.focus`
            // synchronized with `window.focus`.
            window.defer(cx, |window, _| window.refresh());
        });
        let appearance_app_weak = cx.weak_entity();
        let _appearance_subscription = window.observe_window_appearance(move |window, cx| {
            let follows_system = appearance_app_weak.upgrade().is_some_and(|entity| {
                entity.read(cx).settings_form.settings.theme == ThemePreference::System
            });
            if follows_system {
                if let Some(callback) = on_theme_change.as_ref() {
                    callback(ThemePreference::System, cx);
                } else {
                    let zoom = current_ui_zoom(cx);
                    let code_font_size = base_code_diff_font_size_f32(cx);
                    let code_font_family = githunk_ui::current_code_font_family(cx);
                    gpui_kit::component::Theme::sync_system_appearance(Some(window), cx);
                    gpui_kit::component::Theme::update(cx, |theme| {
                        apply_app_theme_defaults(
                            theme,
                            zoom,
                            code_font_size,
                            code_font_family.clone(),
                        );
                    });
                }
            }
        });
        let _activation_subscription = cx.observe_window_activation(window, |app, window, cx| {
            let focused = window.is_window_active();
            if let Some(detached) = app.detached_diff_host.as_ref() {
                let window_id = detached.window_id;
                let parent = detached.parent.clone();
                parent
                    .update(cx, |parent, _| {
                        if focused {
                            parent.diff_host.set_active_detached_window(Some(window_id));
                        } else {
                            parent.diff_host.clear_active_detached_window_if(window_id);
                        }
                    })
                    .ok();
                return;
            }
            if !focused {
                app.cancel_nav_popover_hover_tasks();
                app.dismiss_vertical_tab_hover(cx);
            }
            app.emit_plugin_event(
                crate::plugin::WorkbenchEvent::AppFocusChanged { focused },
                cx,
            );
        });
        let sidebar_view = cx.new(ui::sidebar::SidebarView::new);
        let rem_size = window.rem_size();
        let dock_settings = settings_form.settings.dock.clone();
        let sidebar_expanded_width = dock_settings
            .left_width
            .map(px)
            .unwrap_or_else(|| rems(SIDEBAR_DEFAULT_WIDTH).to_pixels(rem_size));
        let initial_right_width = dock_settings
            .right_width
            .map(px)
            .unwrap_or_else(|| rems(ui::INSPECTOR_DEFAULT_WIDTH).to_pixels(rem_size));
        let initial_bottom_height = dock_settings
            .bottom_height
            .map(px)
            .unwrap_or_else(|| rems(ui::LOG_PANEL_DEFAULT_HEIGHT).to_pixels(rem_size));
        let app_weak = cx.weak_entity();
        let host_adapter = Self::workspace_host_adapter(app_weak.clone());
        let sidebar_host = host_adapter.sidebar_host();
        let workspace_dock = ui::WorkspaceDock::new(
            sidebar_view.clone(),
            ui::WorkspaceDockInitialLayout {
                left_width: sidebar_expanded_width,
                right_width: initial_right_width,
                right_collapsed: dock_settings.right_collapsed,
                bottom_height: initial_bottom_height,
                bottom_open: false,
                bottom_minimized: false,
                sidebar_placement: dock_settings.sidebar_placement,
            },
            ui::WorkspaceDockCallbacks {
                render_center: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |window, cx| {
                        app.update(cx, |app, cx| app.render_workspace_center(window, cx))
                            .unwrap_or_else(|_| div().into_any_element())
                    }
                }),
                render_inspector: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |window, cx| {
                        app.update(cx, |app, cx| app.render_workspace_inspector(window, cx))
                            .unwrap_or_else(|_| div().into_any_element())
                    }
                }),
                render_log_panel: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |window, cx| {
                        app.update(cx, |app, cx| app.render_workspace_log_panel(window, cx))
                            .unwrap_or_else(|_| div().into_any_element())
                    }
                }),
                on_bottom_toggled: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |is_expanded, cx| {
                        let app = app.clone();
                        cx.defer(move |cx| {
                            app.update(cx, |app, cx| {
                                if !app.bottom_panel.log_panel_open {
                                    return;
                                }
                                let minimized = !is_expanded;
                                if app.bottom_panel.log_panel_minimized != minimized {
                                    app.bottom_panel.log_panel_minimized = minimized;
                                    cx.notify();
                                }
                            })
                            .ok();
                        });
                    }
                }),
                on_layout_changed: std::rc::Rc::new(move |snapshot, cx| {
                    let app = app_weak.clone();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| {
                            app.apply_dock_layout_snapshot(snapshot, cx);
                        })
                        .ok();
                    });
                }),
            },
            window,
            cx,
        );
        let titlebar_app_weak = cx.weak_entity();
        let titlebar_view = cx.new(|_| render::TitlebarView::new(titlebar_app_weak));
        let bottom_panel = BottomPanelState {
            log_panel_open: false,
            log_panel_minimized: false,
            bottom_panel_tab: dock_settings.bottom_tab,
            ..BottomPanelState::default()
        };
        let plugins = crate::plugin::PluginHost::new();
        let nav = Rc::new(plugins_and_nav::AppShellNavigator::new(
            cx.weak_entity(),
            Rc::clone(&bottom_panel.log_panel_maximized),
        ));
        plugins
            .services()
            .provide_protected::<githunk_plugin_api::ShellNavigatorKey>(Rc::new(
                githunk_plugin_api::SharedShellNavigator(
                    Rc::clone(&nav) as Rc<dyn githunk_plugin_api::ShellNavigator>
                ),
            ));
        plugins
            .services()
            .provide_protected::<githunk_shell_services::BuiltinPanelNavigatorKey>(Rc::new(
                githunk_shell_services::SharedBuiltinPanelNavigator(
                    nav as Rc<dyn githunk_shell_services::BuiltinPanelNavigator>,
                ),
            ));
        let diff_host = Rc::new(plugins_and_nav::WorkbenchDiffHostImpl::new(
            cx.weak_entity(),
            Arc::clone(&host),
            Rc::clone(&services.router),
        ));
        plugins
            .services()
            .provide_protected::<githunk_plugin_api::WorkbenchDiffHostKey>(
                Rc::clone(&diff_host) as Rc<dyn githunk_plugin_api::WorkbenchDiffHost>
            );
        plugins
            .services()
            .provide_protected::<githunk_shell_services::HostTerminalExecutorKey>(Rc::new(
                githunk_shell_services::HostTerminalExecutor::new(services.terminal.clone()),
            ));
        plugins
            .services()
            .provide_protected::<githunk_shell_services::HostActivityBackendKey>(Rc::new(
                githunk_shell_services::HostActivityBackend::new(services.activity.clone()),
            ));
        let workspace_catalog = Rc::new(std::cell::RefCell::new(tabs::HostWorkspaceSnapshot {
            services: services.clone(),
            host: Arc::clone(&host),
            open_repo_tabs: Vec::new(),
            local_open_paths: Vec::new(),
            active_local_common_dir: None,
            workspaces: workspaces.clone(),
        }));
        plugins
            .services()
            .provide_protected::<githunk_plugin_api::HostWorkspaceCatalogKey>(Rc::new(
                tabs::AppShellWorkspaceCatalog::new(Rc::clone(&workspace_catalog)),
            ));
        let mut app = Self {
            tab_state: TabState::new_with(workspaces, workspaces_path),
            embedded_bounds: std::rc::Rc::new(std::cell::Cell::new(None)),
            last_plugin_runtime_sync: None,
            window_bounds_save_task: None,
            author_identity_listener_bound: std::cell::Cell::new(false),
            graph_ui,
            file_tree_diff,
            search_inputs,
            watcher: WatcherState::default(),
            bottom_panel,
            settings_form,
            services,
            host,
            platform_callbacks,
            plugins,
            diff_host,
            titlebar_view,
            sidebar_view,
            host_adapter,
            sidebar_host,
            workspace_dock,
            sidebar_expanded_width,
            active_sidebar_panel: settings::SidebarPanel::Local,
            active_plugin_sidebar_view: None,
            activity_bar_drag_indicator: None,
            sidebar_panel_overrides: HashMap::new(),
            nav_popover: NavPopoverState::new(cx.focus_handle()),
            vertical_tab_hover: VerticalTabHoverState::default(),
            focus_handle,
            _focus_lost_subscription,
            _appearance_subscription,
            _activation_subscription,
            inspector_collapsed: dock_settings.right_collapsed,
            commit_box_collapsed: false,
            workspace_catalog,
            remote_connection_badge: None,
            command_palette_open: false,
            command_palette_dialog_id: None,
            command_palette_view: None,
            command_palette_is_commands: false,
            pending_push_rejected: None,
            pending_remote_branch_prompt: None,
            pending_missing_git_lfs: None,
            pending_bound_remote_auth_prompt: None,
            pending_force_remove_worktree: None,
            pending_dialog_drain_scheduled: false,
            remote_auth_ui_cache: std::cell::RefCell::new(
                git_ops::remote_auth::RemoteAuthUiCache::default(),
            ),
            git_lfs_checked_repos: std::collections::HashSet::new(),
            git_slots: GitTaskSlots::default(),
            sync_registry: sync_registry::RepoSyncRegistry::default(),
            detached_diff: detached_diff::DetachedDiffState::new(),
            detached_diff_host,
        };
        if !is_detached {
            app.restart_auto_refresh_timer(cx);
            app.start_idle_repo_park_timer(cx);
            app.start_remote_state_watcher(cx);
            if app
                .active_app_tab()
                .is_none_or(|tab| tab.id == AppTabId::Hub)
                && app.tab_state.hub_section == HubSection::Workspaces
            {
                app.ensure_hub_repo_statuses(false, cx);
            }
        }
        app
    }
}
