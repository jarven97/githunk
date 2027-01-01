mod pages;

use super::*;

mod hosts;
mod inspector;
mod settings_tab;
mod status_bar;
mod titlebar;
mod toolbar;
mod workspace;

fn sync_cached_observer<T: 'static, V: 'static>(
    slot: &mut Option<(gpui_kit::EntityId, Subscription)>,
    entity: Option<Entity<T>>,
    cx: &mut Context<V>,
) -> bool {
    let next_id = entity.as_ref().map(Entity::entity_id);
    if slot.as_ref().map(|(id, _)| *id) == next_id {
        return false;
    }
    *slot = entity.map(|entity| {
        let id = entity.entity_id();
        let sub = cx.observe(&entity, |_, _, cx| cx.notify());
        (id, sub)
    });
    true
}

/// Central diff/conflict viewer isolated from unrelated `AppShell` updates
/// (such as typing in the right-hand commit message box).
///
/// Intentionally rendered without GPUI `.cached(...)` because `gpui 0.3.0`
/// `LineLayoutCache::reuse_layouts` can panic with an out-of-range slice index
/// when cached views containing virtualized lists/inputs are unmounted or
/// invalidated across frames.
pub struct DiffCenterView {
    app: WeakEntity<AppShell>,
    last_tab_id: Option<u64>,
    diff_state_obs: Option<(gpui_kit::EntityId, Subscription)>,
    conflict_editor_obs: Option<(gpui_kit::EntityId, Subscription)>,
    search_left_obs: Option<(gpui_kit::EntityId, Subscription)>,
    search_right_obs: Option<(gpui_kit::EntityId, Subscription)>,
    editor_search_obs: Option<(gpui_kit::EntityId, Subscription)>,
}

impl DiffCenterView {
    pub fn new(app: WeakEntity<AppShell>) -> Self {
        Self {
            app,
            last_tab_id: None,
            diff_state_obs: None,
            conflict_editor_obs: None,
            search_left_obs: None,
            search_right_obs: None,
            editor_search_obs: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sync(
        &mut self,
        tab_id: u64,
        diff_state: Entity<DiffState>,
        conflict_editor: Option<Entity<EditorState>>,
        search_left: Entity<InputState>,
        search_right: Entity<InputState>,
        editor_search: Entity<InputState>,
        cx: &mut Context<Self>,
    ) {
        self.last_tab_id = Some(tab_id);
        sync_cached_observer(&mut self.diff_state_obs, Some(diff_state), cx);
        sync_cached_observer(&mut self.conflict_editor_obs, conflict_editor, cx);
        sync_cached_observer(&mut self.search_left_obs, Some(search_left), cx);
        sync_cached_observer(&mut self.search_right_obs, Some(search_right), cx);
        sync_cached_observer(&mut self.editor_search_obs, Some(editor_search), cx);
    }

    pub fn clear(&mut self) {
        self.last_tab_id = None;
        self.diff_state_obs = None;
        self.conflict_editor_obs = None;
        self.search_left_obs = None;
        self.search_right_obs = None;
        self.editor_search_obs = None;
    }

    pub fn clear_if_tab(&mut self, tab_id: u64) {
        if self.last_tab_id == Some(tab_id) {
            self.clear();
        }
    }
}

impl Render for DiffCenterView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = self.app.clone();
        app.update(cx, |app, cx| app.render_diff_center_body(window, cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}

/// Unstaged/Staged file tree pane isolated from Commit box edits.
pub struct ChangedFilesSectionView {
    app: WeakEntity<AppShell>,
    section: ui::ChangeSection,
    _tree_observer: Subscription,
}

impl ChangedFilesSectionView {
    pub fn new(
        app: WeakEntity<AppShell>,
        section: ui::ChangeSection,
        tree: Entity<TreeState>,
        cx: &mut Context<Self>,
    ) -> Self {
        let _tree_observer = cx.observe(&tree, |_, _, cx| cx.notify());
        Self {
            app,
            section,
            _tree_observer,
        }
    }
}

impl Render for ChangedFilesSectionView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = self.app.clone();
        let section = self.section;
        app.update(cx, |app, cx| {
            app.render_changed_files_section_body(section, cx)
        })
        .unwrap_or_else(|_| div().into_any_element())
    }
}

/// Commit Detail / Comparison file tree body isolated from review and
/// unrelated workspace updates.
pub struct CommitDetailFilesView {
    app: WeakEntity<AppShell>,
    _commit_tree_observer: Subscription,
    _comparison_tree_observer: Subscription,
}

impl CommitDetailFilesView {
    pub fn new(
        app: WeakEntity<AppShell>,
        commit_tree: Entity<TreeState>,
        comparison_tree: Entity<TreeState>,
        cx: &mut Context<Self>,
    ) -> Self {
        let _commit_tree_observer = cx.observe(&commit_tree, |_, _, cx| cx.notify());
        let _comparison_tree_observer = cx.observe(&comparison_tree, |_, _, cx| cx.notify());
        Self {
            app,
            _commit_tree_observer,
            _comparison_tree_observer,
        }
    }
}

impl Render for CommitDetailFilesView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = self.app.clone();
        app.update(cx, |app, cx| app.render_commit_detail_files_body(cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}

/// Window titlebar isolated from workspace diff, tree, and input updates.
pub struct TitlebarView {
    app: WeakEntity<AppShell>,
    active: Option<AppTabId>,
}

impl TitlebarView {
    pub fn new(app: WeakEntity<AppShell>) -> Self {
        Self { app, active: None }
    }

    pub fn set_active(&mut self, active: Option<AppTabId>) {
        self.active = active;
    }
}

impl Render for TitlebarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = self.app.clone();
        let active = self.active;
        app.update(cx, |app, cx| app.render_titlebar_body(active, window, cx))
            .unwrap_or_else(|_| div().size_full().into_any_element())
    }
}

impl AppShell {
    fn has_pending_dialog(&self) -> bool {
        self.pending_push_rejected.is_some()
            || self.pending_remote_branch_prompt.is_some()
            || self.pending_missing_git_lfs.is_some()
            || self.pending_bound_remote_auth_prompt.is_some()
            || self.pending_force_remove_worktree.is_some()
    }

    fn drain_pending_dialogs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_dialog_drain_scheduled = false;
        if let Some(pending) = self.pending_push_rejected.take() {
            self.open_push_rejected_dialog(pending, window, cx);
        }
        if let Some(pending) = self.pending_remote_branch_prompt.take() {
            self.open_remote_branch_tracking_dialog(pending, window, cx);
        }
        if let Some(pending) = self.pending_missing_git_lfs.take() {
            self.open_missing_git_lfs_dialog(pending, window, cx);
        }
        if let Some(pending) = self.pending_bound_remote_auth_prompt.take() {
            self.open_bound_remote_auth_dialog(pending, window, cx);
        }
        if let Some(pending) = self.pending_force_remove_worktree.take() {
            self.open_force_remove_worktree_dialog(pending, window, cx);
        }
    }
}

impl Render for AppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.detached_diff_host.is_some() {
            return self.render_detached_diff_window(window, cx);
        }
        let _diff_host_lease = self.lease_diff_host(cx);
        if self.has_pending_dialog() && !self.pending_dialog_drain_scheduled {
            self.pending_dialog_drain_scheduled = true;
            cx.defer_in(window, |app, window, cx| {
                app.drain_pending_dialogs(window, cx);
            });
        }
        if !cx.has_active_drag() {
            self.tab_state.tab_drag_indicator = None;
            self.tab_state.tab_drag_cursor_x = None;
            self.tab_state.tab_drag_auto_scroll_task = None;
            self.graph_ui.commit_graph_column_drag_indicator = None;
            self.activity_bar_drag_indicator = None;
        }
        self.sync_commit_input(window, cx);
        self.sync_commit_search_input(window, cx);
        self.sync_sidebar_search_input(window, cx);
        let sidebar_host = self.sidebar_host.clone();
        let sidebar_close_popover = self.is_nav_popover_active(cx).then(|| {
            let app = cx.weak_entity();
            std::rc::Rc::new(move |window: &mut Window, cx: &mut App| {
                app.update(cx, |app, cx| {
                    app.dismiss_nav_popover_sidebar(window, cx);
                })
                .ok();
            }) as ui::sidebar::SidebarWindowFn
        });
        let active_tab = self.active_tab();
        let remote_account_badges = self.remote_account_badges_for_tab(active_tab.as_ref(), cx);
        let popover_visible = self.is_nav_popover_active(cx)
            || (active_tab
                .as_ref()
                .is_some_and(|tab| tab.read(cx).is_sidebar_collapsed())
                && self.workspace_dock.is_popover_rendered());
        ui::sidebar::sync(
            &self.sidebar_view,
            ui::sidebar::SidebarSyncProps {
                tab: active_tab,
                active_group: self
                    .active_sidebar_panel
                    .sidebar_group()
                    .unwrap_or(SidebarGroup::Local),
                grouping_separator: self
                    .settings_form
                    .settings
                    .branch_grouping_separator
                    .cache_key(),
                branch_view_mode: self.settings_form.settings.branch_view_mode,
                branch_sort_order: self.settings_form.settings.branch_sort_order,
                popover_visible,
                search_input: self.search_inputs.sidebar_search_input.clone(),
                remote_account_badges,
                host: sidebar_host,
                on_close_popover: sidebar_close_popover,
            },
            cx,
        );
        self.sync_plugin_runtime(window, cx);
        self.sync_bottom_panel_visibility(cx);
        let active = self.active_app_tab().map(|tab| tab.id);
        let colors = cx.theme().colors;

        self.sync_repo_error_to_console(window, cx);
        let has_repository_tab = self.active_tab().is_some();
        if has_repository_tab && self.search_inputs.pending_blur_commit_inputs {
            self.search_inputs.pending_blur_commit_inputs = false;
            let app = cx.weak_entity();
            window.defer(cx, move |window, cx| {
                app.update(cx, |app, cx| {
                    if app.has_commit_selection(cx) {
                        app.blur_commit_inputs_if_focused(window, cx);
                    }
                })
                .ok();
            });
        }

        self.workspace_dock.set_dock_active(has_repository_tab, cx);
        let tab_bar_placement = self.settings_form.settings.dock.tab_bar_placement;
        let vertical_width = self
            .settings_form
            .settings
            .dock
            .vertical_tab_bar_width
            .map(px)
            .unwrap_or_else(|| {
                rems(githunk_ui::VERTICAL_TAB_BAR_DEFAULT_WIDTH).to_pixels(window.rem_size())
            });
        let standalone_on_right = self
            .settings_form
            .settings
            .dock
            .standalone_tab_bar_side
            .is_right();
        let is_hub_workspaces = matches!(active, None | Some(AppTabId::Hub))
            && self.tab_state.hub_section == HubSection::Workspaces;
        let active_plugin_nav_view_id = match active {
            Some(AppTabId::Plugin(view_id)) => Some(view_id),
            None | Some(AppTabId::Hub) => match self.tab_state.hub_section {
                HubSection::Plugin(view_id) => Some(view_id),
                HubSection::Workspaces => None,
            },
            _ => None,
        };
        let (non_repo_icon, non_repo_title) =
            if active_plugin_nav_view_id == Some(detached_diff::COMPARE_TAB_PLUGIN_ID) {
                (
                    Some(AssetIconName::Columns2),
                    t!("compare.window_title").to_string(),
                )
            } else if let Some(view_id) = active_plugin_nav_view_id {
                let locale = rust_i18n::locale();
                let views =
                    self.visible_plugin_views_for_slot(crate::plugin::ViewSlot::NavigationPage, cx);
                let matched = views
                    .iter()
                    .find(|v| v.id == view_id)
                    .or_else(|| views.iter().find(|v| v.plugin_id == view_id));
                let icon = matched.map(|v| v.icon);
                let title = matched
                    .map(|v| v.resolved_title(&locale).to_owned())
                    .or_else(|| self.plugins.get(view_id).map(|p| p.display_name()))
                    .unwrap_or_else(|| view_id.to_owned());
                (icon, title)
            } else if active == Some(AppTabId::Settings) {
                (
                    Some(AssetIconName::Settings),
                    t!("settings.title").to_string(),
                )
            } else {
                (
                    Some(AssetIconName::LayoutDashboard),
                    t!("hub.title").to_string(),
                )
            };
        let header_element = if tab_bar_placement.is_vertical() {
            if has_repository_tab {
                self.render_command_toolbar(window, cx)
            } else {
                let (subtitle, header_actions) = if is_hub_workspaces {
                    (
                        self.tab_state.open_busy.clone(),
                        self.render_hub_header_actions(cx),
                    )
                } else if let Some(view_id) = active_plugin_nav_view_id {
                    match self.render_plugin_navigation_header(view_id, true, window, cx) {
                        Some(parts) => (parts.subtitle, parts.actions),
                        None => (None, Vec::new()),
                    }
                } else {
                    (None, Vec::new())
                };
                githunk_ui::ui::titlebar::render_unified_non_repo_header(
                    githunk_ui::ui::titlebar::UnifiedHeaderProps {
                        icon: non_repo_icon,
                        title: non_repo_title,
                        subtitle,
                        leading_controls: Vec::new(),
                        header_actions,
                        trailing_actions: self.render_header_global_actions(active, cx),
                    },
                    window,
                    cx,
                )
            }
        } else {
            if !has_repository_tab && let Some(view_id) = active_plugin_nav_view_id {
                let _ = self.render_plugin_navigation_header(view_id, false, window, cx);
            }
            self.render_titlebar(active, window, cx)
        };
        let command_toolbar = (!tab_bar_placement.is_vertical() && has_repository_tab)
            .then(|| self.render_command_toolbar(window, cx));
        let main_body = if !has_repository_tab {
            let page = match active {
                Some(AppTabId::Plugin(view_id))
                    if view_id == detached_diff::COMPARE_TAB_PLUGIN_ID =>
                {
                    self.render_compare_fallback_tab(window, cx)
                }
                Some(AppTabId::Plugin(view_id)) => {
                    self.render_plugin_navigation_page(view_id, window, cx)
                }
                Some(AppTabId::Settings) => self.render_settings_tab(window, cx),
                _ => self.render_hub_page(window, cx),
            };
            let bottom_console = self.bottom_panel.log_panel_open.then(|| {
                let panel = self.render_workspace_log_panel(window, cx);
                let panel_height = self
                    .settings_form
                    .settings
                    .dock
                    .bottom_height
                    .map(px)
                    .unwrap_or_else(|| {
                        rems(ui::LOG_PANEL_DEFAULT_HEIGHT).to_pixels(window.rem_size())
                    })
                    .max(px(140.0));
                div()
                    .debug_selector(|| "non-repo-bottom-log-panel".into())
                    .key_context("BottomPanel")
                    .flex_shrink_0()
                    .w_full()
                    .when(!self.bottom_panel.log_panel_minimized, |el| {
                        el.h(panel_height)
                    })
                    .border_t_1()
                    .border_color(colors.border)
                    .bg(colors.background)
                    .child(panel)
            });
            let page_stack = div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(div().flex_1().min_h_0().overflow_hidden().child(page))
                .when_some(bottom_console, |this, panel| this.child(panel))
                .into_any_element();
            if tab_bar_placement.is_embedded() {
                let nav_on_right = self
                    .settings_form
                    .settings
                    .dock
                    .sidebar_placement
                    .is_swapped();
                let vtabs = self.render_vertical_tabs(
                    active,
                    githunk_ui::ui::titlebar::VerticalTabBarPresentation::Docked {
                        width: vertical_width,
                        on_right: nav_on_right,
                    },
                    window,
                    cx,
                );
                let row = div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .items_stretch();
                let row = if nav_on_right {
                    row.child(page_stack).child(vtabs)
                } else {
                    row.child(vtabs).child(page_stack)
                };
                row.into_any_element()
            } else {
                page_stack
            }
        } else {
            div()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .key_context("Workspace")
                .child(self.render_repository_workspace(window, cx))
                .into_any_element()
        };
        let vertical_standalone_bar = tab_bar_placement.is_standalone().then(|| {
            self.render_vertical_tabs(
                active,
                githunk_ui::ui::titlebar::VerticalTabBarPresentation::StandaloneRail {
                    expanded_width: vertical_width,
                    expanded: self.vertical_tab_hover.expanded,
                    motion_epoch: self.vertical_tab_hover.motion_epoch,
                    on_right: standalone_on_right,
                },
                window,
                cx,
            )
        });
        let status_bar = self.render_status_bar(active, has_repository_tab, window, cx);

        let embedded_palette = (self.command_palette_open
            && self.command_palette_dialog_id.is_none())
        .then(|| self.command_palette_view.clone())
        .flatten();
        let palette_motion = githunk_motion::sample_floating_panel(
            "embedded-command-palette",
            embedded_palette.is_some(),
            githunk_motion::SlideEdge::FromTop,
            window,
            cx,
        );

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.background)
            .text_color(colors.foreground)
            .track_focus(&self.focus_handle)
            .key_context("GitHunk")
            .when(
                self.settings_form.recording_keymap_action.is_some(),
                |this| {
                    this.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|app, _, _, cx| {
                            app.cancel_recording_keymap_action(cx);
                        }),
                    )
                    .capture_key_down(cx.listener(
                        |app, event: &KeyDownEvent, _, cx| {
                            let key = event.keystroke.key.to_ascii_lowercase();
                            let no_mods = !event.keystroke.modifiers.control
                                && !event.keystroke.modifiers.alt
                                && !event.keystroke.modifiers.shift
                                && !event.keystroke.modifiers.platform;
                            if key == "escape" && no_mods {
                                app.cancel_recording_keymap_action(cx);
                                cx.stop_propagation();
                                return;
                            }
                            if app.record_keymap_keystroke(&event.keystroke, cx) {
                                cx.stop_propagation();
                            }
                        },
                    ))
                },
            )
            .on_action(
                cx.listener(|app, _: &OpenRepository, window, cx| app.open_picker(window, cx)),
            )
            .on_action(cx.listener(|app, _: &OpenCommandPalette, window, cx| {
                app.open_command_palette(window, cx)
            }))
            .on_action(cx.listener(
                |app, action: &githunk_ui::actions::DispatchCommand, window, cx| {
                    app.execute_plugin_command(&action.id, window, cx);
                },
            ))
            .on_action(
                cx.listener(|app, _: &OpenFilePalette, window, cx| {
                    app.open_file_palette(window, cx)
                }),
            )
            .on_action(cx.listener(|app, _: &Refresh, _, cx| {
                if let Some(tab) = app.active_tab() {
                    app.refresh_tab_with_fetch(tab, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &CommitActive, _, cx| app.commit_active(cx)))
            .when(cfg!(debug_assertions), |this| {
                this.on_action(|_: &githunk_ui::actions::ToggleInspector, window, cx| {
                    #[cfg(debug_assertions)]
                    window.toggle_inspector(cx);
                    #[cfg(not(debug_assertions))]
                    let _ = (window, cx);
                })
            })
            .on_action(cx.listener(|app, _: &CloseDiff, window, cx| {
                if app.command_palette_open && app.command_palette_dialog_id.is_none() {
                    if let Some(view) = app.command_palette_view.clone() {
                        view.update(cx, |palette, cx| palette.handle_escape(window, cx));
                    } else {
                        app.command_palette_open = false;
                        cx.notify();
                    }
                    return;
                }
                let dismissed = app
                    .sidebar_view
                    .update(cx, |view, cx| view.dismiss_context_menu(cx));
                if dismissed {
                    return;
                }
                if app.dismiss_nav_popover_sidebar(window, cx) {
                    return;
                }
                if app.dismiss_vertical_tab_hover(cx) {
                    return;
                }
                if app.search_inputs.editor_search_open
                    && app.search_inputs.editor_search_target == EditorSearchTarget::FilePreview
                {
                    app.close_editor_search(window, cx);
                    return;
                }
                if app.is_file_preview_editing(cx) {
                    if !app.file_tree_diff.file_preview_dirty {
                        app.cancel_file_preview_edit(window, cx);
                    }
                    return;
                }
                if app.is_showing_text_diff(cx) {
                    if app.search_inputs.diff_search.is_any_open() {
                        app.close_all_diff_searches(window, cx);
                        return;
                    }
                    if app.search_inputs.diff_search.has_multi_selection() {
                        app.clear_diff_multi_selection(cx);
                        return;
                    }
                    if app.file_tree_diff.diff_blame_enabled {
                        app.reset_blame_view();
                        cx.notify();
                        return;
                    }
                }
                if let Some(tab) = app.active_tab() {
                    let tab_ref = tab.read(cx);
                    if matches!(
                        tab_ref.center_view(),
                        CenterView::Diff | CenterView::FilePreview
                    ) {
                        app.show_graph(cx);
                    } else if tab_ref.selected_commit().is_some()
                        || tab_ref.comparison_target().is_some()
                        || !tab_ref.selected_commits().is_empty()
                    {
                        app.select_working_tree(cx);
                    }
                }
            }))
            .on_action(cx.listener(|app, _: &FocusCommitSearch, window, cx| {
                if app.is_left_sidebar_search_context(window, cx) {
                    app.focus_left_sidebar_search(window, cx);
                } else if app.is_showing_text_diff(cx) {
                    app.open_diff_search(window, cx);
                } else if app.active_tab().is_some_and(|tab| {
                    matches!(
                        tab.read(cx).center_view(),
                        CenterView::Diff | CenterView::FilePreview
                    )
                }) {
                    // Stay in Diff / FilePreview when showing non-searchable or loading content
                    // instead of closing Diff view to open Commit Graph search.
                } else {
                    app.focus_commit_search(window, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &FocusBranchSearch, window, cx| {
                app.focus_branch_search(window, cx);
            }))
            .on_action(cx.listener(|app, _: &NextDiffSearchMatch, window, cx| {
                app.step_focused_diff_search(true, window, cx);
            }))
            .on_action(cx.listener(|app, _: &PreviousDiffSearchMatch, window, cx| {
                app.step_focused_diff_search(false, window, cx);
            }))
            .on_action(cx.listener(|app, _: &CloseDiffSearch, window, cx| {
                app.close_focused_diff_search(window, cx);
            }))
            .on_action(
                cx.listener(|app, _: &gpui_kit::component::input::Search, window, cx| {
                    if app.focused_editor_search(window, cx) {
                        let input = app.search_inputs.editor_search_input.clone();
                        AppShell::focus_and_select_all_input(input, window, cx);
                    } else if app.is_showing_file_preview_editor(cx) {
                        app.open_editor_search(EditorSearchTarget::FilePreview, window, cx);
                    } else if app.is_showing_structured_conflict(cx)
                        && app
                            .file_tree_diff
                            .conflict_result_textarea
                            .as_ref()
                            .is_some_and(|e| e.read(cx).focus_handle(cx).is_focused(window))
                    {
                        app.open_editor_search(EditorSearchTarget::ConflictResult, window, cx);
                    } else if app.is_left_sidebar_search_context(window, cx) {
                        app.focus_left_sidebar_search(window, cx);
                    } else if app.is_showing_text_diff(cx) {
                        app.open_diff_search(window, cx);
                    } else if app.active_tab().is_some_and(|tab| {
                        matches!(
                            tab.read(cx).center_view(),
                            CenterView::Diff | CenterView::FilePreview
                        )
                    }) {
                        // Keep Diff / FilePreview open.
                    } else {
                        cx.propagate();
                    }
                }),
            )
            .on_action(cx.listener(|app, _: &DiffSelectNextMatch, _, cx| {
                app.diff_select_next_occurrence(cx);
            }))
            .on_action(cx.listener(|app, _: &DiffNextHunk, _, cx| {
                if !app.diff_step_hunk(1, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|app, _: &DiffPrevHunk, _, cx| {
                if !app.diff_step_hunk(-1, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|app, _: &CodeCursorUp, window, cx| {
                if !app.step_code_cursor(-1, window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|app, _: &CodeCursorDown, window, cx| {
                if !app.step_code_cursor(1, window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|app, _: &SaveResolvedConflict, _, cx| {
                if !app.save_active_file_preview_edit(cx) && !app.save_active_resolved_conflict(cx)
                {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|app, _: &ConflictUndo, window, cx| {
                if !app.conflict_undo(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|app, _: &ConflictRedo, window, cx| {
                if !app.conflict_redo(window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|app, _: &ZoomIn, window, cx| {
                app.zoom_in(window, cx);
            }))
            .on_action(cx.listener(|app, _: &ZoomOut, window, cx| {
                app.zoom_out(window, cx);
            }))
            .on_action(cx.listener(|app, _: &ZoomReset, window, cx| {
                app.zoom_reset(window, cx);
            }))
            .on_action(cx.listener(|app, _: &NextTab, _, cx| {
                app.switch_tab(1, cx);
            }))
            .on_action(cx.listener(|app, _: &PrevTab, _, cx| {
                app.switch_tab(-1, cx);
            }))
            .map(|this| {
                if let Some(vtabs) = vertical_standalone_bar {
                    let rail_slot = div()
                        .id("vertical-tab-bar-slot")
                        .flex_none()
                        .w(rems(githunk_ui::VERTICAL_TAB_BAR_RAIL_WIDTH))
                        .h_full();
                    let row = div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_stretch()
                        .overflow_hidden();
                    let body = if standalone_on_right {
                        row.child(main_body).child(rail_slot)
                    } else {
                        row.child(rail_slot).child(main_body)
                    }
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .when(!standalone_on_right, |el| el.left_0())
                            .when(standalone_on_right, |el| el.right_0())
                            .child(vtabs),
                    );
                    this.child(header_element)
                        .when_some(command_toolbar, |col, bar| col.child(bar))
                        .child(body)
                } else {
                    this.child(header_element)
                        .when_some(command_toolbar, |col, bar| col.child(bar))
                        .child(main_body)
                }
            })
            .child(status_bar)
            .when_some(embedded_palette, |this, palette_view| {
                this.child(
                    div()
                        .id("embedded-command-palette-backdrop")
                        .absolute()
                        .inset_0()
                        .flex()
                        .justify_center()
                        .items_start()
                        .pt_9()
                        .px_4()
                        .pb_4()
                        .bg(colors.background.opacity(0.60 * palette_motion.opacity))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|app, _, window, cx| {
                                app.command_palette_open = false;
                                app.command_palette_dialog_id = None;
                                app.command_palette_view = None;
                                app.focus_handle.focus(window, cx);
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .id("embedded-command-palette-surface")
                                .mt(palette_motion.offset_y)
                                .opacity(palette_motion.opacity)
                                .w_full()
                                .max_w(rems(40.0))
                                .max_h_full()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .rounded(cx.theme().radius_lg)
                                .overflow_hidden()
                                .bg(colors.popover)
                                .text_color(colors.popover_foreground)
                                .border_1()
                                .border_color(colors.border)
                                .shadow_lg()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(palette_view),
                        ),
                )
            })
    }
}
