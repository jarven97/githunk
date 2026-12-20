use super::*;

fn apply_app_theme_defaults(
    theme: &mut gpui_kit::component::Theme,
    zoom: f32,
    code_font_size: f32,
) {
    #[cfg(target_os = "macos")]
    {
        theme.font_family = "Helvetica".into();
        theme.mono_font_family = "Menlo".into();
    }
    #[cfg(target_family = "wasm")]
    {
        theme.font_family = "Noto Sans".into();
        theme.mono_font_family = "Fira Mono".into();
    }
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
}

pub fn apply_ui_zoom_to_window(scale: f32, window: &mut Window, cx: &mut App) {
    let scale = settings::sanitize_ui_zoom(scale);
    let code_font_size = base_code_diff_font_size_f32(cx);
    cx.set_global(CurrentUiZoom(scale));
    gpui_kit::component::Theme::update(cx, |theme| {
        theme.font_size = DEFAULT_APP_FONT_SIZE * scale;
        theme.mono_font_size = px(code_font_size);
    });
    let target_rem = BASE_REM_SIZE * scale;
    window.set_rem_size(target_rem);
    let current_id = window.window_handle().window_id();
    for handle in cx.windows() {
        if handle.window_id() != current_id {
            let _ = handle.update(cx, |_, other_window, _| {
                other_window.set_rem_size(target_rem);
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

fn apply_theme_inner(
    preference: ThemePreference,
    window: Option<&mut Window>,
    sync_window_appearance: bool,
    cx: &mut App,
) {
    cx.set_global(CurrentThemePreference(preference));
    let zoom = current_ui_zoom(cx);
    let code_font_size = base_code_diff_font_size_f32(cx);
    if let Some(spec) = githunk_ui::themes::builtin_theme_spec(preference) {
        let appearance = if spec.is_dark {
            WindowAppearance::Dark
        } else {
            WindowAppearance::Light
        };
        if sync_window_appearance {
            cx.set_window_appearance(Some(appearance));
        }
        let config = spec.to_theme_config();
        gpui_kit::component::Theme::update(cx, |theme| {
            theme.apply_config(&config);
            apply_app_theme_defaults(theme, zoom, code_font_size);
        });
        let _ = window;
        return;
    }

    // Reset back to gpui-kit's built-in default light/dark themes and apply
    // mode + app defaults in a single Theme::update pass.
    let default_light = gpui_kit::component::ThemeRegistry::global(cx)
        .default_light_theme()
        .clone();
    let default_dark = gpui_kit::component::ThemeRegistry::global(cx)
        .default_dark_theme()
        .clone();
    if sync_window_appearance {
        cx.set_window_appearance(match preference {
            ThemePreference::System => None,
            ThemePreference::Light => Some(WindowAppearance::Light),
            ThemePreference::Dark => Some(WindowAppearance::Dark),
            _ => unreachable!(),
        });
    }
    let target_dark = match preference {
        ThemePreference::Light => false,
        ThemePreference::Dark => true,
        ThemePreference::System => matches!(
            window
                .as_ref()
                .map(|w| w.appearance())
                .unwrap_or_else(|| cx.window_appearance()),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
        _ => unreachable!(),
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
        apply_app_theme_defaults(theme, zoom, code_font_size);
    });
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

        let StartupConfig {
            settings,
            workspaces,
            keymap,
        } = startup;
        let AppBootstrapPaths {
            activity_cache_dir,
            reviews_dir,
            settings_path,
            keymap_path,
            workspaces_path,
        } = paths;
        githunk_ui::keymap::apply_keybindings(&keymap, cx);
        let on_theme_change = platform_callbacks.on_theme_change.clone();
        let initial_code_font_size =
            settings::sanitize_code_diff_font_size(settings.code_diff_font_size);
        cx.set_global(CurrentCodeDiffFontSize(initial_code_font_size));
        let initial_zoom = settings::sanitize_ui_zoom(settings.ui_zoom);
        if let Some(on_ui_zoom_change) = platform_callbacks.on_ui_zoom_change.as_ref() {
            cx.set_global(CurrentUiZoom(initial_zoom));
            if (initial_zoom - settings::UI_ZOOM_DEFAULT).abs() >= 0.001 {
                on_ui_zoom_change(initial_zoom, cx);
            }
        } else {
            apply_ui_zoom_to_window(initial_zoom, window, cx);
        }
        let settings_form =
            SettingsFormState::new_with(settings, keymap, settings_path, keymap_path);
        let file_tree_diff = FileTreeDiffState::new(&settings_form.settings, cx);
        let search_inputs = SearchInputState::new(window, cx);
        let graph_ui = CommitGraphUiState::new(cx, &settings_form.settings);
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);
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
                    gpui_kit::component::Theme::sync_system_appearance(Some(window), cx);
                    gpui_kit::component::Theme::update(cx, |theme| {
                        apply_app_theme_defaults(theme, zoom, code_font_size);
                    });
                }
            }
        });
        let _activation_subscription = cx.observe_window_activation(window, |app, window, cx| {
            let focused = window.is_window_active();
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
        let log_app_weak = cx.weak_entity();
        let log_body_view = cx.new(|_| render::LogPanelBodyView::new(log_app_weak.clone()));
        let titlebar_view = cx.new(|_| render::TitlebarView::new(log_app_weak));
        let bottom_panel = BottomPanelState {
            log_panel_open: false,
            log_panel_minimized: false,
            bottom_panel_tab: dock_settings.bottom_tab,
            log_body_view: Some(log_body_view),
            ..BottomPanelState::default()
        };
        let pet_growth = githunk_pet::compute_pet_growth(
            &githunk_pet::PetActivitySummary::default(),
            &settings_form.settings.pet,
            chrono::Local::now().date_naive(),
        );
        let pet_controller = cx.new(|_| {
            githunk_pet::PetController::new(settings_form.settings.pet.clone(), pet_growth.clone())
        });
        let pet_embedded_bounds = pet_controller.read(cx).embedded_bounds_handle();
        let pet_status_bar_view =
            cx.new(|cx| githunk_pet::PetStatusBarView::new(pet_controller.clone(), cx));
        let pet_roam_overlay_view =
            cx.new(|cx| githunk_pet::PetRoamOverlayView::new(pet_controller.clone(), cx));

        let _pet_controller_subscription = cx.subscribe_in(
            &pet_controller,
            window,
            |app, _, event: &githunk_pet::PetControllerEvent, window, cx| match event {
                githunk_pet::PetControllerEvent::SettingsChanged(next) => {
                    if app.settings_form.settings.pet != *next {
                        let growth_inputs_changed = app.settings_form.settings.pet.bond
                            != next.bond
                            || app.settings_form.settings.pet.unlocked_accessories
                                != next.unlocked_accessories
                            || app.settings_form.settings.pet.unlocked_species
                                != next.unlocked_species;
                        app.settings_form.settings.pet = next.clone();
                        app.save_settings();
                        if growth_inputs_changed {
                            app.recompute_pet_growth(cx);
                        }
                    }
                }
                githunk_pet::PetControllerEvent::OpenGrowthCard => {
                    app.open_activity(None, window, cx);
                }
                githunk_pet::PetControllerEvent::OpenSettings => {
                    app.open_settings_section(SettingsSection::Pet, cx);
                }
                githunk_pet::PetControllerEvent::OpenTerminal => {
                    app.set_log_panel_open(true, window, cx);
                    app.set_bottom_panel_tab(BottomPanelTab::Terminal, window, cx);
                }
                githunk_pet::PetControllerEvent::FloatingPointerOverChanged(_) => {}
            },
        );
        let plugins = crate::plugin::PluginRegistry::new();
        let activity_host_state = cx.new(|_| tabs::ActivityHostState {
            services: services.clone(),
            review_store: None,
            plugin_settings: std::rc::Rc::clone(plugins.settings_store()),
            host: Arc::clone(&host),
            open_repo_tabs: Vec::new(),
            workspaces: workspaces.clone(),
        });
        let mut app = Self {
            tab_state: TabState::new_with(workspaces, workspaces_path),
            pet_controller,
            pet_embedded_bounds,
            pet_status_bar_view,
            pet_roam_overlay_view,
            pet_preview_stage_view: None,
            _pet_controller_subscription,
            pet_growth,
            pet_activity_summary: githunk_pet::PetActivitySummary::default(),
            pet_activity_cache: pet::PetActivityHeaderCache::default(),
            pet_activity_scan_gen: 0,
            pet_activity_scan_task: None,
            last_pet_runtime_sync: None,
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
            focus_handle,
            _appearance_subscription,
            _activation_subscription,
            inspector_collapsed: dock_settings.right_collapsed,
            commit_box_collapsed: false,
            review_panel_collapsed: false,
            activity_view: None,
            activity_host_state,
            activity_view_last_active_at: None,
            activity_cache_dir,
            review: review::ReviewWorkspace::new(),
            reviews_dir,
            remote_connection_badge: None,
            command_palette_open: false,
            command_palette_dialog_id: None,
            command_palette_view: None,
            command_palette_is_commands: false,
            pending_push_rejected: None,
            pending_remote_branch_prompt: None,
            pending_missing_git_lfs: None,
            pending_force_remove_worktree: None,
            git_lfs_checked_repos: std::collections::HashSet::new(),
            git_slots: GitTaskSlots::default(),
            sync_registry: sync_registry::RepoSyncRegistry::default(),
        };
        app.restart_auto_refresh_timer(cx);
        app.start_idle_repo_park_timer(cx);
        app.start_remote_state_watcher(cx);
        app
    }
}
