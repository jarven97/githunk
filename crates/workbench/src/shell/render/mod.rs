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
    review_comment_obs: Option<(gpui_kit::EntityId, Subscription)>,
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
            review_comment_obs: None,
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
        review_comment: Option<Entity<TextareaState>>,
        cx: &mut Context<Self>,
    ) {
        self.last_tab_id = Some(tab_id);
        sync_cached_observer(&mut self.diff_state_obs, Some(diff_state), cx);
        sync_cached_observer(&mut self.conflict_editor_obs, conflict_editor, cx);
        sync_cached_observer(&mut self.search_left_obs, Some(search_left), cx);
        sync_cached_observer(&mut self.search_right_obs, Some(search_right), cx);
        sync_cached_observer(&mut self.review_comment_obs, review_comment, cx);
    }

    pub fn clear(&mut self) {
        self.last_tab_id = None;
        self.diff_state_obs = None;
        self.conflict_editor_obs = None;
        self.search_left_obs = None;
        self.search_right_obs = None;
        self.review_comment_obs = None;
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

/// RepoLog / Reflog / AppLog body isolated from unrelated workspace updates.
pub struct LogPanelBodyView {
    app: WeakEntity<AppShell>,
}

impl LogPanelBodyView {
    pub fn new(app: WeakEntity<AppShell>) -> Self {
        Self { app }
    }
}

impl Render for LogPanelBodyView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = self.app.clone();
        app.update(cx, |app, cx| app.render_log_panel_list_body(cx))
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

impl Render for AppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(pending) = self.pending_push_rejected.take() {
            self.open_push_rejected_dialog(pending, window, cx);
        }
        if let Some(pending) = self.pending_remote_branch_prompt.take() {
            self.open_remote_branch_tracking_dialog(pending, window, cx);
        }
        if let Some(pending) = self.pending_missing_git_lfs.take() {
            self.open_missing_git_lfs_dialog(pending, window, cx);
        }
        if let Some(pending) = self.pending_force_remove_worktree.take() {
            self.open_force_remove_worktree_dialog(pending, window, cx);
        }
        if !cx.has_active_drag() {
            self.tab_state.tab_drag_indicator = None;
            self.tab_state.tab_drag_cursor_x = None;
            self.tab_state.tab_drag_auto_scroll_task = None;
            self.bottom_panel.terminal_tab_drag_indicator = None;
            self.bottom_panel.terminal_tab_drag_cursor_x = None;
            self.bottom_panel.terminal_tab_drag_auto_scroll_task = None;
            self.graph_ui.commit_graph_column_drag_indicator = None;
            self.activity_bar_drag_indicator = None;
        }
        self.sync_commit_input(window, cx);
        self.sync_commit_search_input(window, cx);
        self.sync_sidebar_search_input(window, cx);
        self.sync_review_summary(window, cx);
        self.sync_pending_review_popover(window, cx);
        let sidebar_host = self.sidebar_host.clone();
        ui::sidebar::sync(
            &self.sidebar_view,
            ui::sidebar::SidebarSyncProps {
                tab: self.active_tab(),
                active_group: self
                    .active_sidebar_panel
                    .sidebar_group()
                    .unwrap_or(SidebarGroup::Local),
                grouping_separator: self
                    .settings_form
                    .settings
                    .branch_grouping_separator
                    .cache_key(),
                search_input: self.search_inputs.sidebar_search_input.clone(),
                host: sidebar_host,
            },
            cx,
        );
        self.sync_pet_runtime(window, cx);
        self.sync_terminal_visibility(cx);
        let active = self.active_app_tab().map(|tab| tab.id);
        let colors = cx.theme().colors;

        self.sync_repo_error_to_console(window, cx);
        let has_repository_tab = self.active_tab().is_some();
        let has_commit_selection = self.active_tab().is_some_and(|tab| {
            let tab = tab.read(cx);
            tab.selected_commit().is_some()
                || tab.comparison_target().is_some()
                || !tab.selected_commits().is_empty()
        });
        if has_repository_tab
            && has_commit_selection
            && (self
                .search_inputs
                .commit_summary_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
                || self
                    .search_inputs
                    .commit_input
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window))
        {
            self.focus_handle.focus(window, cx);
        }

        self.workspace_dock.set_dock_active(has_repository_tab, cx);
        let titlebar = self.render_titlebar(active, window, cx);
        let command_toolbar = has_repository_tab.then(|| self.render_command_toolbar(window, cx));
        let main_body = if !has_repository_tab {
            let page = match active {
                Some(AppTabId::Activity) => div()
                    .size_full()
                    .child(self.ensure_activity_view(window, cx))
                    .into_any_element(),
                Some(AppTabId::Settings) => self.render_settings_tab(window, cx),
                _ => self.render_hub_page(window, cx),
            };
            div()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(page)
                .into_any_element()
        } else {
            self.render_repository_workspace(window, cx)
        };
        let status_bar = self.render_status_bar(active, has_repository_tab, cx);

        let embedded_palette = (self.command_palette_open
            && self.command_palette_dialog_id.is_none())
        .then(|| self.command_palette_view.clone())
        .flatten();

        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .when_some(
                self.platform_callbacks.window_chrome.window_corner_radius,
                |this, radius| this.rounded(radius).overflow_hidden(),
            )
            .bg(colors.background)
            .text_color(colors.foreground)
            .track_focus(&self.focus_handle)
            .key_context("GitHunk")
            .when(
                self.settings_form.recording_keymap_action.is_some(),
                |this| {
                    this.capture_key_down(cx.listener(|app, event: &KeyDownEvent, _, cx| {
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
                    }))
                },
            )
            .on_action(
                cx.listener(|app, _: &OpenRepository, window, cx| app.open_picker(window, cx)),
            )
            .on_action(
                cx.listener(|app, _: &OpenActivity, window, cx| {
                    app.open_activity(None, window, cx)
                }),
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
                if app.review.active_popover.is_some() || app.review.pending.is_some() {
                    app.close_review_popover(cx);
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
            .on_action(cx.listener(|app, _: &DiffStageHunk, window, cx| {
                if !app.diff_active_hunk_action(PartialPatchKind::Stage, window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|app, _: &DiffUnstageHunk, window, cx| {
                if !app.diff_active_hunk_action(PartialPatchKind::Unstage, window, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|app, _: &DiffDiscardHunk, window, cx| {
                if !app.diff_active_hunk_action(PartialPatchKind::Discard, window, cx) {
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
                if !app.save_active_resolved_conflict(cx) {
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
            .on_action(cx.listener(|app, _: &NextWorkspaceGroup, _, cx| {
                app.switch_workspace_group(1, cx);
            }))
            .on_action(cx.listener(|app, _: &PrevWorkspaceGroup, _, cx| {
                app.switch_workspace_group(-1, cx);
            }))
            .child(titlebar)
            .when_some(command_toolbar, |this, bar| this.child(bar))
            .child(main_body)
            .child(status_bar)
            .children({
                let overlays = self.plugin_views_for_slot(crate::plugin::ViewSlot::WindowOverlay);
                let mut elements = Vec::with_capacity(overlays.len());
                if !overlays.is_empty() {
                    let read_ctx = self.plugin_read_context(cx);
                    for overlay in overlays {
                        elements.push((overlay.render)(&read_ctx, window, cx));
                    }
                }
                elements
            })
            .when_some(embedded_palette, |this, palette_view| {
                this.child(
                    div()
                        .id("embedded-command-palette-backdrop")
                        .absolute()
                        .inset_0()
                        .flex()
                        .justify_center()
                        .items_start()
                        .pt(px(36.0))
                        .px(px(16.0))
                        .pb(px(16.0))
                        .bg(gpui_kit::black().opacity(0.35))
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
                                .w_full()
                                .max_w(rems(40.0))
                                .max_h_full()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .rounded(px(10.0))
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

impl AppShell {
    #[inline(never)]
    fn render_hub_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let recent = self.tab_state.workspaces.repository_paths();
        let workspaces_list = self.tab_state.workspaces.workspaces().to_vec();
        let should_group = self.tab_state.workspaces.should_group();
        let grouped = self.tab_state.workspaces.group_repositories(&recent);
        let open_error = self.tab_state.open_error.clone();
        let open_busy = self.tab_state.open_busy.clone();
        if self.tab_state.hub_section == HubSection::Activity {
            div()
                .size_full()
                .child(self.ensure_activity_view(window, cx))
                .into_any_element()
        } else {
            self.ensure_hub_repo_statuses(false, cx);
            let app_handle = cx.weak_entity();
            let app_nav_activity = app_handle.clone();
            let activity_labels = githunk_activity::ActivityLabels::localized();
            let navigation_rail = githunk_activity::render_navigation_rail(
                true,
                githunk_activity::ActivityDimension::AllRepositories,
                false,
                &activity_labels,
                std::rc::Rc::new(|_, _| {}),
                std::rc::Rc::new(move |dim, window, cx| {
                    app_nav_activity
                        .update(cx, |app, cx| {
                            app.tab_state.hub_section = HubSection::Activity;
                            let view = app.ensure_activity_view(window, cx);
                            view.update(cx, |view, cx| {
                                view.set_visible(true, cx);
                                view.select_dimension(dim, window, cx);
                                view.refresh_if_needed(cx);
                            });
                            cx.notify();
                        })
                        .ok();
                }),
                cx,
            );
            let app_open_picker = app_handle.clone();
            let app_plugin_action = app_handle.clone();
            let app_clone_repo = app_handle.clone();
            let app_init_repo = app_handle.clone();

            let app_create_workspace = app_handle.clone();
            let app_refresh_statuses = app_handle.clone();
            let app_open_repo = app_handle.clone();
            let app_toggle_ws = app_handle.clone();
            let app_open_ws_all = app_handle.clone();
            let app_batch_pull_ws = app_handle.clone();
            let app_edit_ws = app_handle.clone();
            let app_delete_ws = app_handle.clone();
            let app_assign_repo = app_handle.clone();
            let app_rename_repo = app_handle.clone();
            let app_remove_repo = app_handle.clone();
            let app_open_in_app = app_handle.clone();
            let app_origin_filter = app_handle.clone();
            let open_in_app_pref = self.settings_form.settings.open_in_app.as_deref();
            let to_hub_app = |app: &githunk_platform::ExternalAppDescriptor| {
                let app_for_icon = app.clone();
                ui::HubExternalApp {
                    id: app.id,
                    label: githunk_ui::ui::external_apps::display_label(app),
                    render_icon: std::rc::Rc::new(move |size| {
                        githunk_ui::ui::external_apps::render_app_icon(&app_for_icon, size)
                    }),
                }
            };
            let (preferred_open_in_app, installed_open_in_apps): (
                Option<ui::HubExternalApp>,
                std::rc::Rc<[ui::HubExternalApp]>,
            ) = if self.host.capabilities().can_open_in_external_app {
                let snapshot = self.host.external_apps_snapshot(open_in_app_pref, false);
                let preferred = snapshot.selected.as_ref().map(to_hub_app);
                let installed: std::rc::Rc<[ui::HubExternalApp]> = snapshot
                    .installed
                    .iter()
                    .map(to_hub_app)
                    .collect::<Vec<_>>()
                    .into();
                (preferred, installed)
            } else {
                (None, Vec::new().into())
            };
            let display_names = self.tab_state.workspaces.display_names_map();
            let mut repo_statuses: HashMap<PathBuf, ui::HubRepoBadgeState> = self
                .tab_state
                .hub_repo_statuses
                .iter()
                .map(|(path, (state, _))| (path.clone(), state.clone()))
                .collect();
            let mut repo_sync_meta: HashMap<PathBuf, ui::HubRepoSyncMeta> = HashMap::new();
            for entry in self.tab_state.workspaces.repositories() {
                let id = entry.id.as_str();
                if self.sync_registry.is_syncing(id) {
                    repo_statuses.insert(entry.path.clone(), ui::HubRepoBadgeState::Loading);
                }
                let last_fetched_at = self.tab_state.workspaces.last_fetched_at(id);
                let last_error = self.sync_registry.last_error(id).map(str::to_owned);
                if last_fetched_at.is_some() || last_error.is_some() {
                    repo_sync_meta.insert(
                        entry.path.clone(),
                        ui::HubRepoSyncMeta {
                            last_fetched_at,
                            last_error,
                        },
                    );
                }
            }
            let mut repo_origin_meta: HashMap<PathBuf, ui::HubRepoOriginMeta> = HashMap::new();
            let mut local_repo_count = 0usize;
            let mut remote_repo_count = 0usize;
            for entry in self.tab_state.workspaces.repositories() {
                let is_remote = entry.origin.is_remote();
                if is_remote {
                    remote_repo_count += 1;
                } else {
                    local_repo_count += 1;
                }
                let connection_state = if is_remote {
                    Some(match self.services.router.connection_state(&entry.origin) {
                        githunk_backend::OriginConnectionState::Connected { .. } => {
                            ui::HubOriginConnectionState::Connected
                        }
                        githunk_backend::OriginConnectionState::Connecting => {
                            ui::HubOriginConnectionState::Connecting
                        }
                        githunk_backend::OriginConnectionState::Error(err) => {
                            ui::HubOriginConnectionState::Error(err)
                        }
                        githunk_backend::OriginConnectionState::Disconnected
                        | githunk_backend::OriginConnectionState::Local => {
                            ui::HubOriginConnectionState::Disconnected
                        }
                    })
                } else {
                    None
                };
                let caps = self.capabilities_for_origin(&entry.origin);
                let display_path = self.plugins.origin_display_path(&entry.origin);
                let web_url = display_path
                    .as_ref()
                    .filter(|p| p.starts_with("http://") || p.starts_with("https://"))
                    .cloned();
                let can_open_external = self.host.capabilities().can_open_in_external_app
                    && caps.supports_local_filesystem;
                repo_origin_meta.insert(
                    entry.path.clone(),
                    ui::HubRepoOriginMeta {
                        is_remote,
                        can_open_external,
                        badge_label: entry.origin.short_badge_label(),
                        connection_state,
                        display_path,
                        web_url,
                    },
                );
            }
            let has_remote_repos = remote_repo_count > 0;
            let origin_filter = self.tab_state.hub_origin_filter;
            let batch_pull_states = self.tab_state.hub_batch_pull_states.clone();
            let pulling_workspaces: HashSet<String> = self
                .tab_state
                .hub_batch_pull_tasks
                .keys()
                .cloned()
                .collect();
            let refreshing_statuses = self.tab_state.hub_status_scan_task.is_some()
                || self.sync_registry.is_any_hub_batch_syncing();
            let has_pending_hub_batch = self.sync_registry.has_pending_hub_batch();
            ui::render_hub(
                ui::HubProps {
                    navigation_rail,
                    recent,
                    display_names,
                    repo_statuses,
                    repo_sync_meta,
                    repo_origin_meta,
                    batch_pull_states,
                    pulling_workspaces,
                    refreshing_statuses,
                    has_pending_hub_batch,
                    workspaces: workspaces_list,
                    should_group,
                    grouped,
                    open_error: open_error.as_deref(),
                    busy_message: open_busy.as_deref(),
                    preferred_open_in_app,
                    installed_open_in_apps,
                    plugin_actions: self
                        .plugins
                        .collect_ui_items(
                            crate::plugin::UiSlot::HubHeader,
                            &self.plugin_read_context(cx),
                        )
                        .into_iter()
                        .map(crate::plugin::ui_item_to_action_item)
                        .collect(),
                    open_repo_dropdown_items: self
                        .plugins
                        .collect_ui_items(
                            crate::plugin::UiSlot::HubOpenRepoDropdown,
                            &self.plugin_read_context(cx),
                        )
                        .into_iter()
                        .map(crate::plugin::ui_item_to_action_item)
                        .collect(),
                    origin_filter,
                    has_remote_repos,
                    local_repo_count,
                    remote_repo_count,
                },
                ui::HubCallbacks {
                    on_open_picker: std::rc::Rc::new(move |_, window, cx| {
                        app_open_picker
                            .update(cx, |app, cx| app.open_picker(window, cx))
                            .ok();
                    }),
                    on_plugin_action: std::rc::Rc::new(move |id, window, cx| {
                        app_plugin_action
                            .update(cx, |app, cx| app.execute_plugin_command(&id, window, cx))
                            .ok();
                    }),
                    on_clone_repo: std::rc::Rc::new(move |_, window, cx| {
                        app_clone_repo
                            .update(cx, |app, cx| app.open_clone_dialog(window, cx))
                            .ok();
                    }),
                    on_init_repo: std::rc::Rc::new(move |_, window, cx| {
                        app_init_repo
                            .update(cx, |app, cx| app.open_init_dialog(window, cx))
                            .ok();
                    }),
                    on_create_workspace: std::rc::Rc::new(move |_, window, cx| {
                        app_create_workspace
                            .update(cx, |app, cx| app.open_create_workspace_dialog(window, cx))
                            .ok();
                    }),
                    on_refresh_statuses: std::rc::Rc::new(move |_, _, cx| {
                        app_refresh_statuses
                            .update(cx, |app, cx| app.refresh_hub_repositories_with_fetch(cx))
                            .ok();
                    }),
                    on_open_repo: std::rc::Rc::new(move |path, _, cx| {
                        app_open_repo
                            .update(cx, |app, cx| {
                                let origin = app
                                    .tab_state
                                    .workspaces
                                    .repositories()
                                    .iter()
                                    .find(|entry| entry.path == path)
                                    .map(|entry| entry.origin.clone())
                                    .unwrap_or_else(|| app.default_origin());
                                app.open_repository_for_origin(origin, path, true, cx);
                            })
                            .ok();
                    }),
                    on_open_in_app: std::rc::Rc::new(move |path, app_id, cx| {
                        app_open_in_app
                            .update(cx, |app, _| {
                                app.open_path_in_app(&path, app_id);
                            })
                            .ok();
                    }),
                    on_open_url: {
                        let app_open_url = app_handle.clone();
                        std::rc::Rc::new(move |url, cx| {
                            app_open_url
                                .update(cx, |app, _| {
                                    if let Err(err) = app.host.open_url(&url) {
                                        log::warn!("Could not open url {url}: {err}");
                                    }
                                })
                                .ok();
                        })
                    },
                    on_toggle_workspace: std::rc::Rc::new(move |ws_id, _, cx| {
                        app_toggle_ws
                            .update(cx, |app, cx| {
                                app.toggle_workspace_home_collapsed(&ws_id, cx)
                            })
                            .ok();
                    }),
                    on_open_workspace_all: std::rc::Rc::new(move |ws_id, _, cx| {
                        app_open_ws_all
                            .update(cx, |app, cx| app.open_workspace_repositories(&ws_id, cx))
                            .ok();
                    }),
                    on_batch_pull_workspace: std::rc::Rc::new(move |ws_id, strategy, _, cx| {
                        app_batch_pull_ws
                            .update(cx, |app, cx| app.batch_pull_workspace(&ws_id, strategy, cx))
                            .ok();
                    }),
                    on_edit_workspace: std::rc::Rc::new(move |ws_id, window, cx| {
                        app_edit_ws
                            .update(cx, |app, cx| {
                                app.open_edit_workspace_dialog(ws_id, window, cx)
                            })
                            .ok();
                    }),
                    on_delete_workspace: std::rc::Rc::new(move |ws_id, _, cx| {
                        app_delete_ws
                            .update(cx, |app, cx| app.delete_workspace(&ws_id, cx))
                            .ok();
                    }),
                    on_assign_repo: std::rc::Rc::new(move |path, ws_id, cx| {
                        app_assign_repo
                            .update(cx, |app, cx| {
                                app.assign_repo_to_workspace(&path, ws_id.as_deref(), cx)
                            })
                            .ok();
                    }),
                    on_rename_repo: std::rc::Rc::new(move |path, window, cx| {
                        app_rename_repo
                            .update(cx, |app, cx| {
                                app.open_rename_repository_dialog(path, window, cx)
                            })
                            .ok();
                    }),
                    on_remove_repo: std::rc::Rc::new(move |path, cx| {
                        app_remove_repo
                            .update(cx, |app, cx| app.remove_repository_from_hub(&path, cx))
                            .ok();
                    }),
                    on_origin_filter_change: std::rc::Rc::new(move |filter, _, cx| {
                        app_origin_filter
                            .update(cx, |app, cx| {
                                app.tab_state.hub_origin_filter = filter;
                                cx.notify();
                            })
                            .ok();
                    }),
                },
                cx,
            )
        }
    }

    #[inline(never)]
    fn render_repository_workspace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_tab = self.active_tab();
        let sidebar_collapsed = active_tab
            .as_ref()
            .is_some_and(|tab| tab.read(cx).is_sidebar_collapsed());
        let sidebar_view = self.sidebar_view.clone();
        let dock = self.workspace_dock.clone();
        let app_weak = cx.weak_entity();
        let rail_host = self.sidebar_host.clone();
        let active_panel = self.active_sidebar_panel;
        let show_repo_files =
            !sidebar_collapsed && active_panel == settings::SidebarPanel::FileTree;
        let repo_files = if show_repo_files {
            active_tab
                .as_ref()
                .map(|t| t.read(cx).repo_files_arc())
                .unwrap_or_else(|| Arc::from([]))
        } else {
            Arc::from([])
        };
        let repo_status_maps = if show_repo_files {
            self.ensure_repo_files_status_maps(cx)
        } else {
            Arc::default()
        };
        let repo_all_expanded = self.file_tree_diff.repo_files_all_expanded;
        let repo_tree = self.file_tree_diff.repo_file_tree.clone();
        let repo_search_input = self.search_inputs.repo_files_search_input.clone();
        let repo_search_options = self.search_inputs.repo_files_search_options;
        let repo_search_error = self.search_inputs.repo_files_search_error.clone();
        let repo_view = self.file_tree_diff.repo_file_tree_view;
        let repo_files_loading = active_tab
            .as_ref()
            .is_some_and(|t| t.read(cx).repo_files_loading());
        let repo_busy = active_tab.as_ref().is_some_and(|t| {
            let t = t.read(cx);
            t.busy.is_some() || t.repo_files_loading()
        });
        let repo_app = app_weak.clone();
        let activity_items = self.build_activity_bar_items();
        let activity_drag_indicator = self.activity_bar_drag_indicator.clone();
        let active_plugin_sidebar = if !sidebar_collapsed {
            self.active_plugin_sidebar_view
                .as_deref()
                .and_then(|view_id| {
                    let contribution = self
                        .plugin_views_for_slot(crate::plugin::ViewSlot::SidebarSection)
                        .into_iter()
                        .find(|v| v.id == view_id)?;
                    let read_ctx = self.plugin_read_context(cx);
                    Some((contribution.render)(&read_ctx, window, cx))
                })
        } else {
            None
        };
        dock.render(
            ui::WorkspaceDockRenderProps {
                sidebar_collapsed,
                sidebar_expanded_width: self.sidebar_expanded_width,
                sidebar_panel: active_panel,
                activity_items,
                activity_drag_indicator,
                active_plugin_sidebar,
                log_panel_open: self.bottom_panel.log_panel_open,
                log_panel_minimized: self.bottom_panel.log_panel_minimized,
                inspector_collapsed: self.inspector_collapsed,
                on_notify: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |cx| {
                        app.update(cx, |_, cx| cx.notify()).ok();
                    }
                }),
                on_commit_sidebar_width: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |live, window, cx| {
                        app.update(cx, |app, cx| {
                            app.commit_sidebar_live_width(live, window, cx);
                        })
                        .ok();
                    }
                }),
                on_select_activity_item: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |target, window, cx| {
                        app.update(cx, |app, cx| {
                            app.select_activity_bar_item(target, window, cx);
                        })
                        .ok();
                    }
                }),
                on_activity_drag_hover: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |indicator, cx| {
                        app.update(cx, |app, cx| {
                            if app.activity_bar_drag_indicator != indicator {
                                app.activity_bar_drag_indicator = indicator;
                                cx.notify();
                            }
                        })
                        .ok();
                    }
                }),
                on_reorder_activity_items: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |dragged, target, edge, cx| {
                        app.update(cx, |app, cx| {
                            app.reorder_activity_bar_item(dragged, target, edge, cx);
                        })
                        .ok();
                    }
                }),
                on_sidebar_hover: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |hovered, cx| {
                        app.update(cx, |app, _| {
                            app.search_inputs.pointer_in_left_sidebar = hovered;
                        })
                        .ok();
                    }
                }),
            },
            move |window, cx| {
                if !sidebar_collapsed && active_panel == settings::SidebarPanel::FileTree {
                    githunk_file_tree::render_repo_files(
                        githunk_file_tree::RepoFilesProps {
                            files: &repo_files,
                            status_maps: Arc::clone(&repo_status_maps),
                            all_expanded: repo_all_expanded,
                            tree: repo_tree.clone(),
                            search_input: repo_search_input.clone(),
                            search_options: repo_search_options,
                            search_error: repo_search_error.as_deref(),
                            view: repo_view,
                            busy: repo_busy,
                            refreshing: repo_files_loading,
                        },
                        githunk_file_tree::RepoFilesCallbacks {
                            on_refresh: std::rc::Rc::new({
                                let app = repo_app.clone();
                                move |cx| {
                                    app.update(cx, |app, cx| {
                                        if let Some(tab) = app.active_tab() {
                                            app.load_repo_files(tab, cx);
                                        }
                                    })
                                    .ok();
                                }
                            }),
                            on_set_view: std::rc::Rc::new({
                                let app = repo_app.clone();
                                move |view, cx| {
                                    app.update(cx, |app, cx| app.set_repo_file_tree_view(view, cx))
                                        .ok();
                                }
                            }),
                            on_set_all_expanded: std::rc::Rc::new({
                                let app = repo_app.clone();
                                move |expanded, cx| {
                                    app.update(cx, |app, cx| {
                                        app.set_all_repo_file_items_expanded(expanded, cx)
                                    })
                                    .ok();
                                }
                            }),
                            on_set_search_options: std::rc::Rc::new({
                                let app = repo_app.clone();
                                move |options, cx| {
                                    app.update(cx, |app, cx| {
                                        app.set_repo_files_search_options(options, cx)
                                    })
                                    .ok();
                                }
                            }),
                            on_select_file: std::rc::Rc::new({
                                let app = repo_app.clone();
                                move |path, cx| {
                                    app.update(cx, |app, cx| app.open_repo_file(path, cx)).ok();
                                }
                            }),
                            on_append_open_with: std::rc::Rc::new({
                                let app = repo_app.clone();
                                move |menu, path, window, cx| {
                                    AppShell::append_open_with_menu_for_path(
                                        app.clone(),
                                        menu,
                                        path,
                                        true,
                                        window,
                                        cx,
                                    )
                                }
                            }),
                            on_copy_path: std::rc::Rc::new({
                                let app = repo_app.clone();
                                move |path, cx| {
                                    app.update(cx, |app, cx| app.copy_worktree_path(path, cx))
                                        .ok();
                                }
                            }),
                        },
                        cx,
                    )
                    .into_any_element()
                } else {
                    ui::sidebar::render_collapsed(
                        &sidebar_view,
                        active_tab.clone(),
                        rail_host.clone(),
                        window,
                        cx,
                    )
                    .into_any_element()
                }
            },
            window,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// Regression guard for `gpui 0.3.0` panic at
    /// `text_system/line_layout.rs:745` (`LineLayoutCache::reuse_layouts`
    /// `previous_frame.used_lines` slice out of range).
    ///
    /// Production render modules must not wrap dynamic views in `.cached(...)`
    /// until upstream GPUI fixes `reuse_layouts` bounds / frame invalidation.
    #[test]
    fn production_render_modules_do_not_use_gpui_cached_views() {
        let render_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/shell/render");
        let entries = std::fs::read_dir(&render_dir).expect("read shell/render directory");
        let mut violations = Vec::new();

        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
                continue;
            }
            let content = std::fs::read_to_string(&path).expect("read render module");
            let prod_part = content.split("#[cfg(test)]").next().unwrap_or(&content);
            for (idx, line) in prod_part.lines().enumerate() {
                let trimmed = line.trim_start();
                if trimmed.starts_with("//") {
                    continue;
                }
                if trimmed.contains(".cached(") {
                    violations.push(format!("{}:{}", path.display(), idx + 1));
                }
            }
        }

        assert!(
            violations.is_empty(),
            "Found forbidden `.cached(` in production render modules (triggers gpui 0.3.0 LineLayoutCache::reuse_layouts panic): {violations:?}"
        );
    }

    #[test]
    fn titlebar_and_diff_views_sync_without_notifying_during_render() {
        use std::cell::Cell;
        use std::rc::Rc;

        use gpui_kit::{AppContext, TestAppContext};

        let cx = TestAppContext::single();
        cx.update(|cx| {
            gpui_kit::init(cx);
        });

        let notified = Rc::new(Cell::new(0usize));
        let notified_for_obs = Rc::clone(&notified);

        cx.update(|cx| {
            let titlebar =
                cx.new(|_| super::TitlebarView::new(gpui_kit::WeakEntity::new_invalid()));
            let _sub = cx.observe(&titlebar, move |_, _| {
                notified_for_obs.set(notified_for_obs.get() + 1);
            });
            titlebar.update(cx, |view, _| {
                view.set_active(Some(crate::shell::AppTabId::Hub));
                view.set_active(Some(crate::shell::AppTabId::Settings));
            });
        });

        assert_eq!(
            notified.get(),
            0,
            "TitlebarView::set_active must not call cx.notify() during parent render"
        );
    }
}
