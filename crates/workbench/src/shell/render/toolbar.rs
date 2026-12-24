use std::rc::Rc;

use githunk_ui::ui::toolbar::{
    ToolbarBreadcrumbCallbacks, ToolbarBreadcrumbProps, ToolbarCallbacks, ToolbarOpenInProps,
    ToolbarProps, build_pull_action_menu, render as render_shared_toolbar,
};

use super::*;

impl AppShell {
    pub fn branch_switcher_state(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        tab: &Entity<RepoTab>,
    ) -> Entity<BranchSwitcherComboboxState> {
        let (scope, sidebar_fp, current) = {
            let tab = tab.read(cx);
            let sidebar_fp = tab
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.sidebar_fingerprint);
            let current = tab
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.branch.clone())
                .unwrap_or_default();
            ((tab.id, tab.active_worktree.clone()), sidebar_fp, current)
        };
        if let Some(state) = self.search_inputs.branch_switcher_comboboxes.get(&scope) {
            let cached_rev = self.search_inputs.branch_switcher_revisions.get(&scope);
            let items_stale = cached_rev.is_none_or(|(fp, _)| *fp != sidebar_fp);
            let branch_stale = cached_rev.is_none_or(|(_, branch)| branch != &current);
            if !items_stale && !branch_stale {
                return state.clone();
            }
            let branches = tab
                .read(cx)
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.branches.clone())
                .unwrap_or_default();
            let desired = if branches.iter().any(|b| b.as_ref() == current) {
                vec![current.clone()]
            } else {
                Vec::new()
            };
            if items_stale {
                state.update(cx, |state, state_cx| {
                    state.set_items(
                        SearchableVec::new(branch_switcher_items(&branches)),
                        window,
                        state_cx,
                    )
                });
            }
            if state.read(cx).selected_values() != desired {
                state.update(cx, |state, state_cx| {
                    state.set_selected_values(&desired, window, state_cx)
                });
            }
            self.search_inputs
                .branch_switcher_revisions
                .insert(scope, (sidebar_fp, current));
            return state.clone();
        }

        let branches = tab
            .read(cx)
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.branches.clone())
            .unwrap_or_default();
        let desired = if branches.iter().any(|b| b.as_ref() == current) {
            vec![current.clone()]
        } else {
            Vec::new()
        };
        let indices = desired
            .first()
            .and_then(|branch| {
                branches
                    .iter()
                    .position(|candidate| candidate.as_ref() == branch)
                    .map(|index| IndexPath::default().row(index))
            })
            .into_iter()
            .collect::<Vec<_>>();
        let state = cx.new(|state_cx| {
            ComboboxState::new(
                SearchableVec::new(branch_switcher_items(&branches)),
                indices,
                window,
                state_cx,
            )
            .multiple(false)
            .searchable(true)
        });
        let subscription_scope = scope.clone();
        let subscription = cx.subscribe(
            &state,
            move |app, _, event: &ComboboxEvent<SearchableVec<BranchSwitcherItem>>, cx| {
                if let ComboboxEvent::Change(values) = event
                    && let Some(branch) = values.first()
                {
                    let is_active = app.active_tab().is_some_and(|tab| {
                        let tab = tab.read(cx);
                        (tab.id, tab.active_worktree.clone()) == subscription_scope
                    });
                    if is_active {
                        app.switch_branch(branch.clone(), cx);
                    }
                }
            },
        );
        self.search_inputs
            .branch_switcher_comboboxes
            .insert(scope.clone(), state.clone());
        self.search_inputs
            .branch_switcher_subscriptions
            .insert(scope.clone(), subscription);
        self.search_inputs
            .branch_switcher_revisions
            .insert(scope, (sidebar_fp, current));
        state
    }

    pub(crate) fn repo_switcher_candidates(&self, cx: &App) -> Vec<RepoSwitcherItem> {
        let home = self.host.home_dir();
        let format_detail = |path: &Path| {
            let parent = path.parent().unwrap_or(path);
            if let Some(home) = home.as_deref()
                && let Ok(stripped) = parent.strip_prefix(home)
            {
                return if stripped.as_os_str().is_empty() {
                    "~".to_owned()
                } else {
                    format!("~/{}", stripped.display())
                };
            }
            parent.display().to_string()
        };

        let mut seen = HashSet::new();
        let mut raw_paths = Vec::new();
        for tab in self.repository_tabs() {
            let p = Self::persisted_tab_path_fast(tab.read(cx));
            if seen.insert(p.clone()) {
                raw_paths.push(p);
            }
        }
        for path in self.tab_state.workspaces.repository_paths() {
            if seen.insert(path.clone()) {
                raw_paths.push(path);
            }
        }

        let make_item = |path: PathBuf, ws_prefix: Option<&str>| -> RepoSwitcherItem {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| path.display().to_string());
            let base_detail = format_detail(&path);
            let detail = match ws_prefix {
                Some(ws) => format!("[{ws}] · {base_detail}"),
                None => base_detail,
            };
            RepoSwitcherItem { path, name, detail }
        };

        if self.tab_state.workspaces.should_group() {
            let grouped = self.tab_state.workspaces.group_repositories(&raw_paths);
            let mut items = Vec::with_capacity(raw_paths.len());
            for group in grouped.groups {
                for path in group.repositories {
                    items.push(make_item(path, Some(&group.workspace.name)));
                }
            }
            let ungrouped_label = t!("workspace.ungrouped").to_string();
            for path in grouped.ungrouped {
                items.push(make_item(path, Some(&ungrouped_label)));
            }
            items
        } else {
            raw_paths
                .into_iter()
                .map(|path| make_item(path, None))
                .collect()
        }
    }

    pub(crate) fn repo_switcher_fingerprint(&self, cx: &App) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        githunk_ui::i18n::current().hash(&mut hasher);
        self.tab_state.workspaces.should_group().hash(&mut hasher);
        for ws in self.tab_state.workspaces.workspaces() {
            ws.id.hash(&mut hasher);
            ws.name.hash(&mut hasher);
            ws.repositories.hash(&mut hasher);
        }
        for tab in self.repository_tabs() {
            Self::persisted_tab_path_fast(tab.read(cx)).hash(&mut hasher);
        }
        self.tab_state
            .workspaces
            .repository_paths()
            .hash(&mut hasher);
        hasher.finish()
    }

    pub fn repo_switcher_state(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        current_root: &Path,
    ) -> Entity<RepoSwitcherComboboxState> {
        let fingerprint = self.repo_switcher_fingerprint(cx);
        if let Some(state) = self.search_inputs.repo_switcher_combobox.clone() {
            if self.search_inputs.repo_switcher_fingerprint != Some(fingerprint) {
                let items = self.repo_switcher_candidates(cx);
                if self.search_inputs.repo_switcher_items != items {
                    state.update(cx, |state, state_cx| {
                        state.set_items(SearchableVec::new(items.clone()), window, state_cx)
                    });
                    self.search_inputs.repo_switcher_items = items;
                }
                self.search_inputs.repo_switcher_fingerprint = Some(fingerprint);
            }
            let desired = if self
                .search_inputs
                .repo_switcher_items
                .iter()
                .any(|item| item.path == current_root)
            {
                vec![current_root.to_path_buf()]
            } else {
                Vec::new()
            };
            if state.read(cx).selected_values() != desired {
                state.update(cx, |state, state_cx| {
                    state.set_selected_values(&desired, window, state_cx)
                });
            }
            return state;
        }
        let items = self.repo_switcher_candidates(cx);
        let desired = if items.iter().any(|item| item.path == current_root) {
            vec![current_root.to_path_buf()]
        } else {
            Vec::new()
        };
        self.search_inputs.repo_switcher_fingerprint = Some(fingerprint);

        let indices = desired
            .first()
            .and_then(|current| {
                items
                    .iter()
                    .position(|candidate| &candidate.path == current)
                    .map(|index| IndexPath::default().row(index))
            })
            .into_iter()
            .collect::<Vec<_>>();
        let state = cx.new(|state_cx| {
            ComboboxState::new(SearchableVec::new(items.clone()), indices, window, state_cx)
                .multiple(false)
                .searchable(true)
        });
        let subscription = cx.subscribe(
            &state,
            |app, _, event: &ComboboxEvent<SearchableVec<RepoSwitcherItem>>, cx| {
                if let ComboboxEvent::Change(values) = event
                    && let Some(target) = values.first()
                {
                    if let Some(tab) = app.active_tab() {
                        let (tab_id, tab_root, in_submodule, in_linked_worktree) = {
                            let tab_ref = tab.read(cx);
                            let in_linked_worktree = tab_ref.snapshot.as_ref().is_some_and(|s| {
                                s.worktrees.iter().any(|wt| wt.is_current && !wt.is_main)
                                    || (s.context.git_dir != s.context.common_dir
                                        && s.context.parent_stack.is_empty())
                            });
                            (
                                tab_ref.id,
                                Self::persisted_tab_path(tab_ref),
                                !tab_ref.parent_stack.is_empty(),
                                in_linked_worktree,
                            )
                        };
                        if &tab_root == target {
                            if in_submodule || in_linked_worktree {
                                app.switch_view(tab_id, target.clone(), Vec::new(), cx);
                            }
                            return;
                        }
                    }
                    app.open_repository(target.clone(), cx);
                }
            },
        );
        self.search_inputs.repo_switcher_combobox = Some(state.clone());
        self.search_inputs.repo_switcher_subscription = Some(subscription);
        self.search_inputs.repo_switcher_items = items;
        state
    }

    pub(crate) fn build_toolbar_breadcrumb_props(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(u64, ToolbarBreadcrumbProps)> {
        let tab = self.active_tab()?;
        let (
            tab_id,
            current_root,
            chain,
            repo_name,
            linked_worktree_crumb,
            branch_name,
            is_linked_worktree,
            worktree_tooltip,
        ) = {
            let tab_ref = tab.read(cx);
            let tab_id = tab_ref.id;
            let current_root = Self::persisted_tab_path_fast(tab_ref);
            let snapshot = tab_ref.snapshot.as_ref();
            let chain = snapshot.map_or_else(
                || vec![tab_ref.path.clone()],
                |snapshot| {
                    if snapshot.context.parent_stack.is_empty() {
                        vec![snapshot.context.work_dir.clone()]
                    } else {
                        let mut chain = snapshot.context.parent_stack.clone();
                        chain.push(snapshot.context.work_dir.clone());
                        chain
                    }
                },
            );
            let linked_worktree_crumb = snapshot.and_then(|snapshot| {
                if !snapshot.context.parent_stack.is_empty() {
                    return None;
                }
                let is_linked = snapshot
                    .worktrees
                    .iter()
                    .find(|wt| wt.is_current)
                    .map_or_else(
                        || snapshot.context.git_dir != snapshot.context.common_dir,
                        |wt| !wt.is_main,
                    );
                if !is_linked {
                    return None;
                }
                let main_path = snapshot
                    .worktrees
                    .iter()
                    .find(|wt| wt.is_main)
                    .map(|wt| wt.path.clone())
                    .or_else(|| {
                        snapshot
                            .context
                            .common_dir
                            .file_name()
                            .is_some_and(|name| name == ".git")
                            .then(|| snapshot.context.common_dir.parent().map(Path::to_path_buf))
                            .flatten()
                    })?;
                if main_path == snapshot.context.work_dir {
                    return None;
                }
                let wt_name = snapshot
                    .context
                    .work_dir
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| tab_ref.worktree_label());
                Some((main_path, wt_name))
            });
            let repo_name = snapshot
                .map(|snapshot| {
                    if let Some(root) = snapshot.context.parent_stack.first() {
                        root.clone()
                    } else if let Some(main_wt) = snapshot.worktrees.iter().find(|wt| wt.is_main) {
                        main_wt.path.clone()
                    } else if snapshot
                        .context
                        .common_dir
                        .file_name()
                        .is_some_and(|name| name == ".git")
                        && let Some(parent) = snapshot.context.common_dir.parent()
                    {
                        parent.to_path_buf()
                    } else {
                        snapshot.context.work_dir.clone()
                    }
                })
                .unwrap_or_else(|| tab_ref.path.clone())
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| tab_ref.repo_name());
            let branch_name = snapshot.map_or_else(
                || t!("common.loading").to_string(),
                |snapshot| snapshot.branch.clone(),
            );
            let current_worktree =
                snapshot.and_then(|snapshot| snapshot.worktrees.iter().find(|wt| wt.is_current));
            let is_linked_worktree = current_worktree.map_or_else(
                || {
                    snapshot.is_some_and(|snapshot| {
                        snapshot.context.git_dir != snapshot.context.common_dir
                            && snapshot.context.parent_stack.is_empty()
                    })
                },
                |wt| !wt.is_main,
            );
            let worktree_label = tab_ref.worktree_label();
            let worktree_tooltip = if is_linked_worktree {
                t!("worktree.breadcrumb_linked", name = worktree_label).to_string()
            } else {
                t!("worktree.breadcrumb_main").to_string()
            };
            (
                tab_id,
                current_root,
                chain,
                repo_name,
                linked_worktree_crumb,
                branch_name,
                is_linked_worktree,
                worktree_tooltip,
            )
        };

        let repo_switcher = self.repo_switcher_state(window, cx, &current_root);
        let branch_switcher = self.branch_switcher_state(window, cx, &tab);
        Some((
            tab_id,
            ToolbarBreadcrumbProps {
                tab_id,
                repo_name,
                repo_switcher,
                chain,
                linked_worktree_crumb,
                branch_name,
                is_linked_worktree,
                worktree_tooltip,
                branch_switcher,
            },
        ))
    }

    #[inline(never)]
    pub(crate) fn render_command_toolbar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (
            busy,
            busy_message,
            refreshing,
            manual_refreshing,
            active_op,
            pulling,
            pushing,
            refresh_tooltip,
            sync_error_summary,
        ) = self
            .active_tab()
            .map(|tab| {
                let tab = tab.read(cx);
                let in_root = tab.parent_stack.is_empty();
                let root_repo_id = in_root
                    .then(|| {
                        self.tab_state
                            .workspaces
                            .repo_id_for_origin_and_path_with(
                                &tab.origin,
                                &tab.root_repo_path,
                                |p| {
                                    if tab.origin.is_local() {
                                        self.host.normalize_path(p)
                                    } else {
                                        githunk_platform::normalize_lexical_path(p)
                                    }
                                },
                            )
                            .map(str::to_owned)
                    })
                    .flatten();
                let registry_manual_syncing = root_repo_id
                    .as_deref()
                    .is_some_and(|id| self.sync_registry.is_manual_syncing(id));
                let last_fetched_at = root_repo_id
                    .as_deref()
                    .and_then(|id| self.tab_state.workspaces.last_fetched_at(id));
                let sync_error = root_repo_id
                    .as_deref()
                    .and_then(|id| self.sync_registry.last_error(id))
                    .map(super::sync_registry::summarize_sync_error);
                let base_tooltip = if !in_root {
                    t!("common.refresh").to_string()
                } else if let Some(ts) = last_fetched_at {
                    let rel = super::sync_registry::format_relative_sync_time(
                        Some(ts),
                        super::sync_registry::now_unix_secs(),
                    );
                    t!("sync.refresh_tooltip_synced", time = rel).to_string()
                } else {
                    t!("sync.refresh_tooltip_never").to_string()
                };
                let refresh_tooltip = match sync_error.as_deref() {
                    Some(err) => format!(
                        "{base_tooltip}\n{}",
                        t!("sync.last_error_tooltip", error = err)
                    ),
                    None => base_tooltip,
                };
                (
                    tab.busy.is_some(),
                    tab.busy.clone(),
                    tab.refreshing || registry_manual_syncing,
                    tab.manual_refreshing || registry_manual_syncing,
                    tab.active_toolbar_op,
                    tab.is_pulling(),
                    tab.is_pushing(),
                    refresh_tooltip,
                    sync_error,
                )
            })
            .unwrap_or_else(|| {
                (
                    false,
                    None,
                    false,
                    false,
                    None,
                    false,
                    false,
                    t!("common.refresh").to_string(),
                    None,
                )
            });

        let has_active_tab = self.active_tab().is_some();
        let active_caps = self.active_tab_capabilities(cx);
        let can_mutate = active_caps.is_none_or(|c| !c.is_readonly);
        let can_oplog = active_caps.is_none_or(|c| !c.is_readonly && c.supports_oplog);
        let (can_stash, can_pop_stash) = self
            .active_tab()
            .map(|tab| {
                let tab = tab.read(cx);
                let has_changes = !tab.changes().is_empty();
                let has_stashes = tab
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| !snapshot.stashes.is_empty());
                (can_mutate && has_changes, can_mutate && has_stashes)
            })
            .unwrap_or((false, false));
        let (can_undo, undo_tooltip, can_redo, redo_tooltip) = self
            .active_tab()
            .map(|tab| {
                let tab = tab.read(cx);
                let undo_tip = tab
                    .peek_undo()
                    .map(|entry| t!("toolbar.undo_action", action = &entry.label).to_string())
                    .unwrap_or_else(|| t!("toolbar.undo_empty").to_string());
                let redo_tip = tab
                    .peek_redo()
                    .map(|entry| t!("toolbar.redo_action", action = &entry.label).to_string())
                    .unwrap_or_else(|| t!("toolbar.redo_empty").to_string());
                (
                    can_oplog && tab.has_undo(),
                    undo_tip,
                    can_oplog && tab.has_redo(),
                    redo_tip,
                )
            })
            .unwrap_or_else(|| {
                (
                    false,
                    t!("toolbar.undo_empty").to_string(),
                    false,
                    t!("toolbar.redo_empty").to_string(),
                )
            });

        let default_pull = self.settings_form.settings.pull_action;
        let pull_tooltip = if pulling {
            busy_message
                .clone()
                .unwrap_or_else(|| default_pull.busy_message())
        } else {
            default_pull.menu_label()
        };
        let push_tooltip = if pushing {
            busy_message
                .clone()
                .unwrap_or_else(|| t!("commit.pushing").to_string())
        } else {
            t!("toolbar.push_tooltip").to_string()
        };

        let breadcrumb_with_id = self.build_toolbar_breadcrumb_props(window, cx);
        let active_tab_id = breadcrumb_with_id.as_ref().map(|(id, _)| *id);
        let breadcrumb = breadcrumb_with_id.map(|(_, props)| props);

        let app = cx.weak_entity();
        let open_in = if self.host.capabilities().can_open_in_external_app
            && active_caps.is_some_and(|c| c.supports_local_filesystem)
        {
            let ext_snapshot = self
                .host
                .external_apps_snapshot(self.settings_form.settings.open_in_app.as_deref(), false);
            ext_snapshot.selected.map(|selected_open_in_app| {
                let selected_id = selected_open_in_app.id;
                let selected_label =
                    githunk_ui::ui::external_apps::display_label(&selected_open_in_app);
                let open_in_tooltip = t!("open_in.tooltip", app = selected_label).to_string();
                let open_in_icon = githunk_ui::ui::external_apps::render_app_icon(
                    &selected_open_in_app,
                    rems(1.0).to_pixels(window.rem_size()),
                );

                ToolbarOpenInProps {
                    icon: open_in_icon,
                    tooltip: open_in_tooltip,
                    disabled: false,
                    on_click: {
                        let app = app.clone();
                        Rc::new(move |_, cx| {
                            app.update(cx, |app, cx| app.open_active_repo_in_app(selected_id, cx))
                                .ok();
                        })
                    },
                    build_menu: {
                        let app = app.clone();
                        Rc::new(move |menu, menu_window, menu_cx| {
                            let snapshot = app
                                .update(menu_cx, |app, _| {
                                    app.host.external_apps_snapshot(
                                        app.settings_form.settings.open_in_app.as_deref(),
                                        true,
                                    )
                                })
                                .unwrap_or_default();
                            let current_id =
                                snapshot.selected.as_ref().map_or(selected_id, |s| s.id);
                            let menu_rem = menu_window.rem_size();
                            let mut menu = menu
                                .check_side(gpui_kit::component::Side::Right)
                                .min_w(rems(11.0).to_pixels(menu_rem));
                            for candidate in snapshot.installed {
                                let app = app.clone();
                                let candidate_id = candidate.id;
                                let label =
                                    githunk_ui::ui::external_apps::display_label(&candidate);
                                let is_selected = candidate_id == current_id;
                                let icon_app = candidate.clone();
                                let item_label = label.clone();
                                menu = menu.item(
                                    PopupMenuItem::element(move |window, _| {
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2p5()
                                            .pr_3()
                                            .py_0p5()
                                            .child(githunk_ui::ui::external_apps::render_app_icon(
                                                &icon_app,
                                                rems(1.125).to_pixels(window.rem_size()),
                                            ))
                                            .child(div().text_sm().child(item_label.clone()))
                                    })
                                    .accessibility_label(label)
                                    .checked(is_selected)
                                    .on_click(
                                        move |_, _, cx| {
                                            app.update(cx, |app, cx| {
                                                app.select_and_open_in_app(candidate_id, cx);
                                            })
                                            .ok();
                                        },
                                    ),
                                );
                            }
                            menu
                        })
                    },
                }
            })
        } else {
            None
        };

        let plugin_actions: Vec<AnyElement> = self
            .plugins
            .collect_ui_items(
                crate::plugin::UiSlot::RepoToolbar,
                &self.plugin_read_context(cx),
            )
            .into_iter()
            .map(|item| {
                let app = app.clone();
                let cmd_id = item.id.clone();
                let btn_id = ElementId::Name(SharedString::from(format!(
                    "toolbar-plugin-action:{}",
                    item.id
                )));
                let tooltip = item.tooltip.unwrap_or_else(|| item.label.clone());
                Button::new(btn_id)
                    .ghost()
                    .px_2()
                    .rounded_sm()
                    .icon(Icon::new(item.icon).size_3p5())
                    .label(item.label)
                    .tooltip(tooltip.clone())
                    .accessibility_label(tooltip)
                    .on_click(move |_, window, cx| {
                        app.update(cx, |app, cx| {
                            app.execute_plugin_command(&cmd_id, window, cx);
                        })
                        .ok();
                    })
                    .into_any_element()
            })
            .collect();

        let props = ToolbarProps {
            has_active_tab,
            busy,
            refreshing,
            manual_refreshing,
            sync_error_indicator: sync_error_summary.is_some(),
            refresh_tooltip,
            breadcrumb,
            can_undo,
            undo_loading: active_op == Some(state::ActiveToolbarOperation::Undo),
            undo_tooltip,
            can_redo,
            redo_loading: active_op == Some(state::ActiveToolbarOperation::Redo),
            redo_tooltip,
            pull_label: default_pull.toolbar_label(),
            pull_tooltip,
            pull_loading: pulling,
            pull_disabled: active_caps.is_some_and(|c| !c.supports_network_sync),
            push_tooltip,
            push_loading: pushing,
            push_disabled: active_caps.is_some_and(|c| !c.supports_network_sync),
            branch_loading: active_op == Some(state::ActiveToolbarOperation::Branch),
            branch_disabled: false,
            can_stash,
            stash_loading: active_op == Some(state::ActiveToolbarOperation::Stash),
            can_pop_stash,
            pop_loading: active_op == Some(state::ActiveToolbarOperation::Pop),
            extra_center_actions: Vec::new(),
            plugin_actions,
            open_in,
            unified_header: self.build_unified_toolbar_header(cx),
        };

        let callbacks = ToolbarCallbacks {
            breadcrumb: ToolbarBreadcrumbCallbacks {
                on_switch_view: active_tab_id.map(|tab_id| {
                    let app = app.clone();
                    Rc::new(
                        move |target: PathBuf,
                              ancestors: Vec<PathBuf>,
                              _: &mut Window,
                              cx: &mut App| {
                            app.update(cx, |app, cx| {
                                app.switch_view(tab_id, target, ancestors, cx);
                            })
                            .ok();
                        },
                    ) as _
                }),
                on_switch_worktree: active_tab_id.map(|tab_id| {
                    let app = app.clone();
                    Rc::new(move |target: PathBuf, _: &mut Window, cx: &mut App| {
                        app.update(cx, |app, cx| {
                            app.switch_worktree(tab_id, target, cx);
                        })
                        .ok();
                    }) as _
                }),
            },
            on_undo: {
                let app = app.clone();
                Rc::new(move |window, cx| {
                    app.update(cx, |app, cx| {
                        app.undo_active_with_window(Some(window), cx);
                    })
                    .ok();
                })
            },
            on_redo: {
                let app = app.clone();
                Rc::new(move |_, cx| {
                    app.update(cx, |app, cx| app.redo_active(cx)).ok();
                })
            },
            on_pull: {
                let app = app.clone();
                Rc::new(move |_, cx| {
                    app.update(cx, |app, cx| app.run_pull_action(default_pull, cx))
                        .ok();
                })
            },
            build_pull_menu: {
                let app = app.clone();
                Rc::new(move |menu, _, menu_cx| {
                    let current = app
                        .update(menu_cx, |app, _| app.settings_form.settings.pull_action)
                        .unwrap_or_default();
                    let app = app.clone();
                    build_pull_action_menu(
                        menu,
                        current,
                        Rc::new(move |action, _, cx| {
                            app.update(cx, |app, cx| {
                                app.select_and_run_pull_action(action, cx);
                            })
                            .ok();
                        }),
                    )
                })
            },
            on_push: {
                let app = app.clone();
                Rc::new(move |_, cx| {
                    app.update(cx, |app, cx| app.run_push_action(cx)).ok();
                })
            },
            on_branch_click: None,
            build_branch_menu: {
                let app = app.clone();
                Rc::new(move |mut menu, _, menu_cx| {
                    if let Some(tab) = app
                        .update(menu_cx, |app, _| app.active_tab())
                        .ok()
                        .flatten()
                        && let Some(snapshot) = tab.read(menu_cx).snapshot.clone()
                    {
                        for branch in snapshot.branches {
                            let app = app.clone();
                            let current = branch.as_ref() == snapshot.branch;
                            let label = branch.to_string();
                            menu = menu.item(PopupMenuItem::new(branch).checked(current).on_click(
                                move |_, _, cx| {
                                    app.update(cx, |app, cx| {
                                        app.switch_branch(label.clone(), cx);
                                    })
                                    .ok();
                                },
                            ));
                        }
                    }
                    menu
                })
            },
            on_stash: {
                let app = app.clone();
                Rc::new(move |_, cx| {
                    app.update(cx, |app, cx| app.stash_changes(false, cx)).ok();
                })
            },
            on_pop_stash: {
                let app = app.clone();
                Rc::new(move |_, cx| {
                    app.update(cx, |app, cx| app.stash_changes(true, cx)).ok();
                })
            },
            on_refresh: {
                let app = app.clone();
                Rc::new(move |_, cx| {
                    app.update(cx, |app, cx| {
                        if let Some(tab) = app.active_tab() {
                            app.refresh_tab_with_fetch(tab, cx);
                        }
                    })
                    .ok();
                })
            },
        };

        render_shared_toolbar(props, callbacks, window, cx)
    }

    fn build_unified_toolbar_header(
        &self,
        cx: &Context<Self>,
    ) -> Option<githunk_ui::ui::toolbar::UnifiedToolbarHeaderProps> {
        let dock = &self.settings_form.settings.dock;
        if !dock.tab_bar_placement.is_vertical() {
            return None;
        }
        let active = self.active_app_tab().map(|tab| tab.id);
        Some(githunk_ui::ui::toolbar::UnifiedToolbarHeaderProps {
            titlebar_leading_inset: self.platform_callbacks.resolved_titlebar_leading_inset(),
            window_chrome: self.platform_callbacks.window_chrome,
            leading_controls: Vec::new(),
            trailing_global_actions: self.render_header_global_actions(active, cx),
        })
    }
}
