use super::*;

impl GitHunk {
    pub(crate) fn branch_switcher_state(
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

    pub(crate) fn render_branch_switcher(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let colors = cx.theme().colors;
        let tab_ref = tab.read(cx);
        let tab_id = tab_ref.id;
        let snapshot = tab_ref.snapshot.as_ref();
        let branch = snapshot.map_or_else(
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
        let worktree_icon = if is_linked_worktree {
            AssetIconName::FolderGit2
        } else {
            AssetIconName::House
        };
        let worktree_icon_color = if is_linked_worktree {
            colors.primary
        } else {
            colors.muted_foreground
        };
        let worktree_selector = if is_linked_worktree {
            "branch-breadcrumb-worktree-linked"
        } else {
            "branch-breadcrumb-worktree-main"
        };
        let state = self.branch_switcher_state(window, cx, &tab);
        let trigger_id = format!("branch-label:{tab_id}");
        div()
            .id("branch-breadcrumb")
            .debug_selector(|| "branch-breadcrumb".into())
            .max_w(rems(16.).to_pixels(window.rem_size()))
            .child(
                Combobox::new(&state)
                    .appearance(false)
                    .menu_width(rems(20.).to_pixels(window.rem_size()))
                    .menu_max_h(rems(22.5).to_pixels(window.rem_size()))
                    .search_placeholder(t!("navigation.search_branch").to_string())
                    .render_trigger(move |_, _, _| {
                        Button::new(trigger_id.clone())
                            .ghost()
                            .px_1p5()
                            .rounded_sm()
                            .dropdown_caret(true)
                            .tooltip(worktree_tooltip.clone())
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .debug_selector(move || worktree_selector.into())
                                    .child(
                                        Icon::new(worktree_icon)
                                            .size_3()
                                            .text_color(worktree_icon_color),
                                    ),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(branch.clone()),
                            )
                            .on_click(|_, _, _| {})
                            .into_any_element()
                    }),
            )
            .into_any_element()
    }

    fn repo_switcher_candidates(&self, cx: &App) -> Vec<RepoSwitcherItem> {
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from);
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

    fn repo_switcher_fingerprint(&self, cx: &App) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        crate::i18n::current().hash(&mut hasher);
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

    pub(crate) fn repo_switcher_state(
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
                        let (tab_id, tab_root, in_submodule) = {
                            let tab_ref = tab.read(cx);
                            (
                                tab_ref.id,
                                Self::persisted_tab_path(tab_ref),
                                !tab_ref.parent_stack.is_empty(),
                            )
                        };
                        if &tab_root == target {
                            if in_submodule {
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

    pub(crate) fn render_toolbar_breadcrumb(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let colors = cx.theme().colors;
        let (tab_id, current_root, chain, repo_name) = {
            let tab = tab.read(cx);
            let tab_id = tab.id;
            let current_root = Self::persisted_tab_path_fast(tab);
            let chain = tab.snapshot.as_ref().map_or_else(
                || vec![tab.path.clone()],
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
            let repo_name = tab
                .snapshot
                .as_ref()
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
                .unwrap_or_else(|| tab.path.clone())
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| tab.repo_name());
            (tab_id, current_root, chain, repo_name)
        };
        let separator = || {
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .px_0p5()
                .text_xs()
                .text_color(colors.muted_foreground.opacity(0.65))
                .child("/")
                .into_any_element()
        };
        let root_chip = if chain.len() > 1 {
            let app = cx.weak_entity();
            let target = chain[0].clone();
            Button::new(("repo-crumb", tab_id))
                .ghost()
                .px_1p5()
                .rounded_sm()
                .child(
                    Icon::new(AssetIconName::FolderGit2)
                        .size_3p5()
                        .flex_shrink_0()
                        .text_color(colors.muted_foreground),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .child(repo_name),
                )
                .on_click(move |_, _, cx| {
                    app.update(cx, |app, cx| {
                        app.switch_view(tab_id, target.clone(), Vec::new(), cx)
                    })
                    .ok();
                })
                .into_any_element()
        } else {
            let repo_state = self.repo_switcher_state(window, cx, &current_root);
            Combobox::new(&repo_state)
                .appearance(false)
                .menu_width(rems(20.).to_pixels(window.rem_size()))
                .menu_max_h(rems(22.5).to_pixels(window.rem_size()))
                .search_placeholder(t!("navigation.search_repository").to_string())
                .render_trigger(move |_, _, _| {
                    Button::new(("repo-crumb", tab_id))
                        .ghost()
                        .px_1p5()
                        .rounded_sm()
                        .dropdown_caret(true)
                        .child(
                            Icon::new(AssetIconName::FolderGit2)
                                .size_3p5()
                                .flex_shrink_0()
                                .text_color(colors.muted_foreground),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(colors.foreground)
                                .child(repo_name.clone()),
                        )
                        .on_click(|_, _, _| {})
                        .into_any_element()
                })
                .into_any_element()
        };
        let mut breadcrumb = div()
            .flex_shrink_0()
            .min_w_0()
            .flex()
            .items_center()
            .gap_1()
            .child(
                div()
                    .id("repo-breadcrumb")
                    .debug_selector(|| "repo-breadcrumb".into())
                    .flex_shrink_0()
                    .max_w(rems(14.).to_pixels(window.rem_size()))
                    .child(root_chip),
            );
        for (index, path) in chain.iter().enumerate().skip(1) {
            let label = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let is_last = index + 1 == chain.len();
            let crumb_id =
                gpui_kit::ElementId::Name(format!("submodule-crumb:{}", path.display()).into());
            let mut chip = div().id(crumb_id).flex_shrink_0();
            if is_last {
                chip = chip
                    .debug_selector(|| "submodule-breadcrumb".into())
                    .max_w(rems(10.).to_pixels(window.rem_size()))
                    .overflow_hidden()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.foreground)
                            .child(label),
                    );
            } else {
                let app = cx.weak_entity();
                let target = path.clone();
                let ancestors = chain[..index].to_vec();
                chip = chip.child(
                    Button::new(gpui_kit::ElementId::Name(
                        format!("submodule-crumb-button:{}", path.display()).into(),
                    ))
                    .label(label)
                    .ghost()
                    .on_click(move |_, _, cx| {
                        app.update(cx, |app, cx| {
                            app.switch_view(tab_id, target.clone(), ancestors.clone(), cx)
                        })
                        .ok();
                    }),
                );
            }
            breadcrumb = breadcrumb.child(separator()).child(chip);
        }
        breadcrumb
            .child(separator())
            .child(self.render_branch_switcher(window, cx))
            .into_any_element()
    }

    #[inline(never)]
    pub(super) fn render_status_bar(
        &mut self,
        active: Option<AppTabId>,
        has_repository_tab: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let is_activity_tab = active == Some(AppTabId::Activity);
        div()
            .debug_selector(|| "app-status-bar".into())
            .py_0p5()
            .flex_shrink_0()
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .border_t_1()
            .border_color(colors.border)
            .bg(colors.sidebar)
            .child(
                div()
                    .when(has_repository_tab, |left| {
                        let collapsed = self
                            .active_tab()
                            .is_some_and(|tab| tab.read(cx).is_sidebar_collapsed());
                        let label = if collapsed {
                            t!("sidebar.expand").to_string()
                        } else {
                            t!("sidebar.collapse").to_string()
                        };
                        left.debug_selector(|| "status-bar-sidebar-toggle".into())
                            .child(
                                Button::new("status-bar-sidebar-toggle")
                                    .icon(
                                        Icon::new(if collapsed {
                                            AssetIconName::PanelLeftOpen
                                        } else {
                                            AssetIconName::PanelLeftClose
                                        })
                                        .size_3p5(),
                                    )
                                    .small()
                                    .when(collapsed, |button| button.ghost())
                                    .when(!collapsed, |button| button.secondary())
                                    .selected(!collapsed)
                                    .toggled(!collapsed)
                                    .tooltip(label.clone())
                                    .accessibility_label(label)
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        let collapsed = app
                                            .active_tab()
                                            .is_some_and(|tab| tab.read(cx).is_sidebar_collapsed());
                                        app.set_sidebar_collapsed(!collapsed, window, cx);
                                    })),
                            )
                    })
                    .when(is_activity_tab, |left| {
                        let collapsed = self
                            .activity_view
                            .as_ref()
                            .map(|view| view.read(cx).is_sidebar_collapsed())
                            .unwrap_or(self.settings_form.settings.activity.sidebar_collapsed);
                        let label = if collapsed {
                            t!("sidebar.expand").to_string()
                        } else {
                            t!("sidebar.collapse").to_string()
                        };
                        left.debug_selector(|| "status-bar-sidebar-toggle".into())
                            .child(
                                Button::new("status-bar-sidebar-toggle")
                                    .icon(
                                        Icon::new(if collapsed {
                                            AssetIconName::PanelLeftOpen
                                        } else {
                                            AssetIconName::PanelLeftClose
                                        })
                                        .size_3p5(),
                                    )
                                    .small()
                                    .when(collapsed, |button| button.ghost())
                                    .when(!collapsed, |button| button.secondary())
                                    .selected(!collapsed)
                                    .toggled(!collapsed)
                                    .tooltip(label.clone())
                                    .accessibility_label(label)
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        let view = app.ensure_activity_view(window, cx);
                                        let collapsed = view.read(cx).is_sidebar_collapsed();
                                        view.update(cx, |view, cx| {
                                            view.set_sidebar_collapsed(!collapsed, window, cx);
                                        });
                                        cx.notify();
                                    })),
                            )
                    }),
            )
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(self.pet_status_bar_view.clone())
                    .child({
                        let zoom = self.ui_zoom();
                        let zoom_percent = settings::ui_zoom_percent(zoom);
                        let can_zoom_out = zoom > settings::UI_ZOOM_MIN + 0.005;
                        let can_zoom_in = zoom < settings::UI_ZOOM_MAX - 0.005;
                        let is_default = (zoom - settings::UI_ZOOM_DEFAULT).abs() < 0.005;
                        div()
                            .debug_selector(|| "status-bar-zoom-control".into())
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .when(has_repository_tab, |el| {
                                el.pr_1().border_r_1().border_color(colors.border)
                            })
                            .child(
                                Button::new("status-bar-zoom-out")
                                    .debug_selector(|| "status-bar-zoom-out".into())
                                    .icon(Icon::new(AssetIconName::Minus).size_3())
                                    .small()
                                    .ghost()
                                    .disabled(!can_zoom_out)
                                    .tooltip(t!("zoom.out").to_string())
                                    .accessibility_label(t!("zoom.out").to_string())
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.zoom_out(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("status-bar-zoom-reset")
                                    .debug_selector(|| "status-bar-zoom-reset".into())
                                    .label(format!("{zoom_percent}%"))
                                    .small()
                                    .when(is_default, |btn| btn.ghost())
                                    .when(!is_default, |btn| btn.secondary())
                                    .tooltip(t!("zoom.reset").to_string())
                                    .accessibility_label(
                                        t!("zoom.label", percent = zoom_percent).to_string(),
                                    )
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.zoom_reset(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("status-bar-zoom-in")
                                    .debug_selector(|| "status-bar-zoom-in".into())
                                    .icon(Icon::new(AssetIconName::Plus).size_3())
                                    .small()
                                    .ghost()
                                    .disabled(!can_zoom_in)
                                    .tooltip(t!("zoom.in").to_string())
                                    .accessibility_label(t!("zoom.in").to_string())
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.zoom_in(window, cx);
                                    })),
                            )
                    })
                    .when(has_repository_tab, |right| {
                        let open = self.bottom_panel.log_panel_open;
                        right.child(
                            div()
                                .debug_selector(|| "status-bar-log-toggle".into())
                                .child(
                                    Button::new("status-bar-log-toggle")
                                        .icon(Icon::new(AssetIconName::Terminal).size_3p5())
                                        .small()
                                        .when(open, |button| button.secondary())
                                        .when(!open, |button| button.ghost())
                                        .selected(open)
                                        .toggled(open)
                                        .tooltip(t!("log_panel.tooltip").to_string())
                                        .accessibility_label(t!("log_panel.tooltip").to_string())
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            app.toggle_log_panel(window, cx)
                                        })),
                                ),
                        )
                    })
                    .when(has_repository_tab, |right| {
                        right.child(
                            div()
                                .debug_selector(|| "status-bar-inspector-toggle".into())
                                .child({
                                    let collapsed = self.inspector_collapsed;
                                    let label = if collapsed {
                                        t!("inspector.expand").to_string()
                                    } else {
                                        t!("inspector.collapse").to_string()
                                    };
                                    Button::new("status-bar-inspector-toggle")
                                        .icon(
                                            Icon::new(if collapsed {
                                                AssetIconName::PanelRightOpen
                                            } else {
                                                AssetIconName::PanelRightClose
                                            })
                                            .size_3p5(),
                                        )
                                        .small()
                                        .when(collapsed, |button| button.ghost())
                                        .when(!collapsed, |button| button.secondary())
                                        .selected(!collapsed)
                                        .toggled(!collapsed)
                                        .tooltip(label.clone())
                                        .accessibility_label(label)
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            let collapsed = app.inspector_collapsed;
                                            app.set_inspector_collapsed(!collapsed, window, cx);
                                        }))
                                }),
                        )
                    }),
            )
            .into_any_element()
    }

    pub(super) fn titlebar_cache_key(
        &self,
        active: Option<AppTabId>,
        window: &Window,
        cx: &App,
    ) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        active.hash(&mut h);
        window.is_fullscreen().hash(&mut h);
        f32::from(window.rem_size()).to_bits().hash(&mut h);
        window.scale_factor().to_bits().hash(&mut h);
        current_ui_zoom(cx).to_bits().hash(&mut h);
        crate::i18n::current().hash(&mut h);

        let theme = cx.theme();
        std::mem::discriminant(&theme.mode).hash(&mut h);
        theme.colors.primary.h.to_bits().hash(&mut h);
        theme.colors.primary.s.to_bits().hash(&mut h);
        theme.colors.primary.l.to_bits().hash(&mut h);
        theme.colors.background.l.to_bits().hash(&mut h);
        theme.colors.title_bar.l.to_bits().hash(&mut h);

        self.tab_state.tabs.len().hash(&mut h);
        for tab in &self.tab_state.tabs {
            tab.id.hash(&mut h);
            if let Some(repo) = &tab.repository {
                let repo = repo.read(cx);
                repo.repo_name().hash(&mut h);
                repo.active_worktree.hash(&mut h);
                repo.snapshot
                    .as_ref()
                    .map(|s| &s.context.work_dir)
                    .hash(&mut h);
            }
        }
        self.tab_state.workspaces.should_group().hash(&mut h);
        for ws in self.tab_state.workspaces.workspaces() {
            ws.id.hash(&mut h);
            ws.name.hash(&mut h);
            ws.color.hash(&mut h);
            ws.repositories.hash(&mut h);
        }
        std::mem::discriminant(&self.settings_form.settings.tab_bar_display_mode).hash(&mut h);
        self.settings_form.settings.open_in_app.hash(&mut h);
        if let Some((tab_id, side)) = self.tab_state.tab_drag_indicator {
            1u8.hash(&mut h);
            tab_id.hash(&mut h);
            std::mem::discriminant(&side).hash(&mut h);
        } else {
            0u8.hash(&mut h);
        }
        self.tab_state.pending_tab_bar_scroll.hash(&mut h);
        let scroll_offset = self.tab_state.tab_bar_scroll.offset();
        f32::from(scroll_offset.x).to_bits().hash(&mut h);

        h.finish()
    }

    #[inline(never)]
    pub(super) fn render_titlebar(
        &mut self,
        active: Option<AppTabId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = self.titlebar_cache_key(active, window, cx);
        let view = self.titlebar_view.clone();
        view.update(cx, |view, cx| view.sync(active, key, cx));
        view.cached(
            gpui_kit::StyleRefinement::default()
                .w_full()
                .h_10()
                .flex_shrink_0(),
        )
        .into_any_element()
    }

    #[inline(never)]
    pub(crate) fn render_titlebar_body(
        &mut self,
        active: Option<AppTabId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let repo_tab_count = self
            .tab_state
            .tabs
            .iter()
            .filter(|tab| tab.repository.is_some())
            .count();
        let duplicate_repository_names = if repo_tab_count <= 1 {
            HashSet::new()
        } else {
            let mut seen = HashSet::with_capacity(repo_tab_count);
            let mut duplicates = HashSet::new();
            for tab in &self.tab_state.tabs {
                if let Some(repository) = &tab.repository {
                    let name = repository.read(cx).repo_name();
                    if !seen.insert(name.clone()) {
                        duplicates.insert(name);
                    }
                }
            }
            duplicates
        };
        let tab_names: Vec<_> = self
            .tab_state
            .tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| {
                let name = tab.repository.as_ref().map_or_else(
                    || match tab.id {
                        AppTabId::Hub => t!("hub.tab").to_string(),
                        AppTabId::Settings => t!("settings.title").to_string(),
                        AppTabId::Activity => t!("activity.tab").to_string(),
                        AppTabId::Repository(_) => unreachable!(),
                    },
                    |repository| {
                        repository_tab_label(repository.read(cx), &duplicate_repository_names)
                    },
                );
                let path = tab
                    .repository
                    .as_ref()
                    .map(|repository| Self::persisted_tab_path_fast(repository.read(cx)));
                (index, tab.id, name, path)
            })
            .collect();
        let hover_background = if cx.theme().mode.is_dark() {
            colors.accent.opacity(0.5)
        } else {
            colors.accent
        };
        let tab_button_variant = ButtonCustomVariant::new(cx)
            .hover(cx.theme().transparent)
            .active(cx.theme().transparent);
        let tab_bar_scroll = self.tab_state.tab_bar_scroll.clone();
        let tab_bar_app = cx.weak_entity();
        let is_dark = cx.theme().is_dark();
        let hub_selected = active == Some(AppTabId::Hub);
        let workspaces_slice = self.tab_state.workspaces.workspaces();
        let should_group_tabs = self.tab_state.workspaces.should_group()
            && self.settings_form.settings.tab_bar_display_mode
                == TabBarDisplayMode::WorkspaceGroups;
        let scrollable_tabs: Vec<(usize, AppTabId, String, Option<PathBuf>)> = tab_names
            .into_iter()
            .filter(|(_, id, _, _)| !matches!(id, AppTabId::Hub | AppTabId::Activity))
            .collect();
        let last_app_tab_id = scrollable_tabs.last().map(|(_, id, _, _)| *id);
        let pinned_hub_tab = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .h_full()
            .pr_1()
            .child(
                Button::new("titlebar-add-repository")
                    .icon(Icon::new(AssetIconName::LayoutDashboard).size_4())
                    .custom(tab_button_variant)
                    .self_end()
                    .h_9()
                    .w_9()
                    .rounded_t_md()
                    .when(hub_selected, |btn| {
                        btn.bg(colors.accent).text_color(colors.accent_foreground)
                    })
                    .when(!hub_selected, |btn| btn.text_color(colors.muted_foreground))
                    .tooltip(t!("hub.tab").to_string())
                    .accessibility_label(t!("hub.tab").to_string())
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.open_hub(cx))),
            )
            .child(div().h_4().w_px().ml_1().flex_shrink_0().bg(colors.border));
        let selected_open_in_app = open_in::resolve_selected_app_nonblocking(
            self.settings_form.settings.open_in_app.as_deref(),
        );
        let tab_bar = div()
            .debug_selector(|| "app-tab-bar".into())
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(pinned_hub_tab)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("app-tabs-viewport")
                            .absolute()
                            .inset_0()
                            .flex()
                            .flex_row()
                            .items_end()
                            .gap_1()
                            .overflow_x_scroll()
                            .lock_scroll_axis()
                            .track_scroll(&self.tab_state.tab_bar_scroll)
                            .on_drag_move::<AppTabId>(cx.listener(
                                |app, event: &DragMoveEvent<AppTabId>, _, cx| {
                                    app.update_app_tab_drag_auto_scroll(
                                        event.event.position,
                                        event.bounds,
                                        cx,
                                    );
                                },
                            ))
                            .on_scroll(move |event, window, cx| {
                                let gpui_kit::ScrollDelta::Lines(lines) = event.delta else {
                                    return;
                                };
                                if lines.x != 0.0 || lines.y == 0.0 {
                                    return;
                                }
                                let delta = lines.y * window.line_height();
                                let content =
                                    gpui_kit::base::ScrollbarHandle::content_size(&tab_bar_scroll);
                                let viewport = gpui_kit::base::ScrollbarHandle::viewport_bounds(
                                    &tab_bar_scroll,
                                );
                                let max_offset =
                                    (content.width - viewport.size.width).max(gpui_kit::px(0.0));
                                let current = tab_bar_scroll
                                    .offset()
                                    .x
                                    .clamp(-max_offset, gpui_kit::px(0.0));
                                let next = (current + delta).clamp(-max_offset, gpui_kit::px(0.0));
                                if next != current {
                                    tab_bar_scroll
                                        .set_offset(gpui_kit::point(next, gpui_kit::px(0.0)));
                                    tab_bar_app.update(cx, |_, cx| cx.notify()).ok();
                                    window.prevent_default();
                                    cx.stop_propagation();
                                }
                            })
                            .children({
                                let total_tabs = scrollable_tabs.len();
                                let tab_drag_indicator = self.tab_state.tab_drag_indicator;
                                let tab_min_w = rems(8.).to_pixels(window.rem_size());
                                let tab_max_w = rems(16.).to_pixels(window.rem_size());
                                let open_in_app_id = selected_open_in_app.id;
                                let open_in_app_label =
                                    open_in::display_label(&selected_open_in_app);
                                let menu_app = cx.weak_entity();
                                let ws_list_for_tabs: std::rc::Rc<[(String, String)]> =
                                    if workspaces_slice.is_empty() {
                                        std::rc::Rc::from([])
                                    } else {
                                        std::rc::Rc::from(
                                            workspaces_slice
                                                .iter()
                                                .map(|ws| (ws.id.clone(), ws.name.clone()))
                                                .collect::<Vec<_>>(),
                                        )
                                    };

                                type WorkspaceTabGroupEntry = (
                                    Option<crate::workspaces::Workspace>,
                                    Vec<(usize, AppTabId, String, Option<PathBuf>)>,
                                );
                                let mut ordered_entries: Vec<WorkspaceTabGroupEntry> = Vec::new();
                                if should_group_tabs {
                                    let mut remaining = scrollable_tabs;
                                    for ws in workspaces_slice {
                                        let mut grouped_for_ws = Vec::new();
                                        let mut next_remaining = Vec::new();
                                        for entry in remaining {
                                            let belongs = entry.3.as_deref().is_some_and(|p| {
                                                self.tab_state
                                                    .workspaces
                                                    .workspace_for_repo(p)
                                                    .is_some_and(|found| found.id == ws.id)
                                            });
                                            if belongs {
                                                grouped_for_ws.push(entry);
                                            } else {
                                                next_remaining.push(entry);
                                            }
                                        }
                                        remaining = next_remaining;
                                        if !grouped_for_ws.is_empty() {
                                            ordered_entries
                                                .push((Some(ws.clone()), grouped_for_ws));
                                        }
                                    }
                                    if !remaining.is_empty() {
                                        ordered_entries.push((None, remaining));
                                    }
                                } else {
                                    ordered_entries.push((None, scrollable_tabs));
                                }

                                let pending_scroll_target =
                                    self.tab_state.pending_tab_bar_scroll.take();
                                let tab_bar_scroll_for_reveal =
                                    self.tab_state.tab_bar_scroll.clone();
                                let make_reveal_probe = move || {
                                    let scroll = tab_bar_scroll_for_reveal.clone();
                                    gpui_kit::canvas(
                                        |_, _, _| (),
                                        move |tab_bounds, _, window, _| {
                                            let viewport =
                                                gpui_kit::base::ScrollbarHandle::viewport_bounds(
                                                    &scroll,
                                                );
                                            if viewport.size.width <= px(0.0)
                                                || tab_bounds.size.width <= px(0.0)
                                            {
                                                return;
                                            }
                                            let pad = px(8.0);
                                            let delta = if tab_bounds.left() < viewport.left() {
                                                viewport.left() - tab_bounds.left() + pad
                                            } else if tab_bounds.right() > viewport.right() {
                                                viewport.right() - tab_bounds.right() - pad
                                            } else {
                                                return;
                                            };
                                            let content =
                                                gpui_kit::base::ScrollbarHandle::content_size(
                                                    &scroll,
                                                );
                                            let max_offset =
                                                (content.width - viewport.size.width).max(px(0.0));
                                            let current_x =
                                                scroll.offset().x.clamp(-max_offset, px(0.0));
                                            let next_x =
                                                (current_x + delta).clamp(-max_offset, px(0.0));
                                            if (next_x - current_x).abs() > px(0.5) {
                                                scroll.set_offset(gpui_kit::point(next_x, px(0.0)));
                                                window.refresh();
                                            }
                                        },
                                    )
                                    .absolute()
                                    .inset_0()
                                    .size_full()
                                };
                                let mut rendered_elements: Vec<AnyElement> = Vec::new();
                                for (group_ws, entries) in ordered_entries {
                                    let group_accent =
                                        group_ws.as_ref().map(|ws| ws.color.accent(is_dark));
                                    let mut group_elements: Vec<AnyElement> = Vec::new();
                                    if let Some(ws) = &group_ws {
                                        let ws_id = ws.id.clone();
                                        let ws_name = ws.name.clone();
                                        let ws_color = ws.color;
                                        let collapsed = ws.collapsed_in_tabbar;
                                        let member_count = entries.len();
                                        let accent = ws_color.accent(is_dark);
                                        let pill_fg = ws_color.pill_fg(is_dark);
                                        let toggle_id = ws_id.clone();
                                        let menu_ws_id = ws_id.clone();
                                        let pill_menu_app = menu_app.clone();
                                        let pill_label = if collapsed {
                                            format!("{ws_name} ({member_count})")
                                        } else {
                                            ws_name.clone()
                                        };
                                        let pill = div()
                                            .id(SharedString::from(format!(
                                                "tabbar-ws-group:{ws_id}"
                                            )))
                                            .debug_selector(|| "tabbar-ws-group-pill".into())
                                            .flex()
                                            .flex_shrink_0()
                                            .items_center()
                                            .gap_1()
                                            .h_6()
                                            .px_2()
                                            .rounded_md()
                                            .bg(accent)
                                            .text_color(pill_fg)
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .cursor_pointer()
                                            .child(pill_label)
                                            .on_mouse_down(
                                                gpui_kit::MouseButton::Left,
                                                cx.listener(move |app, _, _, cx| {
                                                    app.toggle_workspace_tabbar_collapsed(
                                                        &toggle_id, cx,
                                                    );
                                                }),
                                            )
                                            .context_menu(move |mut menu, _window, _cx| {
                                                let app_edit = pill_menu_app.clone();
                                                let id_edit = menu_ws_id.clone();
                                                let app_toggle = pill_menu_app.clone();
                                                let id_toggle = menu_ws_id.clone();
                                                let app_close = pill_menu_app.clone();
                                                let id_close = menu_ws_id.clone();
                                                let app_delete = pill_menu_app.clone();
                                                let id_delete = menu_ws_id.clone();
                                                menu = menu.item(
                                                    PopupMenuItem::new(
                                                        t!("workspace.edit").to_string(),
                                                    )
                                                    .icon(AssetIconName::Settings)
                                                    .on_click(move |_, window, cx| {
                                                        app_edit
                                                            .update(cx, |app, cx| {
                                                                app.open_edit_workspace_dialog(
                                                                    id_edit.clone(),
                                                                    window,
                                                                    cx,
                                                                );
                                                            })
                                                            .ok();
                                                    }),
                                                );
                                                menu = menu.separator();
                                                for color in WorkspaceColor::ALL {
                                                    let app_color = pill_menu_app.clone();
                                                    let id_color = menu_ws_id.clone();
                                                    menu = menu.item(
                                                        PopupMenuItem::new(color.label())
                                                            .checked(color == ws_color)
                                                            .on_click(move |_, _, cx| {
                                                                app_color
                                                                    .update(cx, |app, cx| {
                                                                        app.set_workspace_color(
                                                                            &id_color, color, cx,
                                                                        );
                                                                    })
                                                                    .ok();
                                                            }),
                                                    );
                                                }
                                                menu = menu
                                                    .separator()
                                                    .item(
                                                        PopupMenuItem::new(
                                                            if collapsed {
                                                                t!("workspace.expand_group")
                                                            } else {
                                                                t!("workspace.collapse_group")
                                                            }
                                                            .to_string(),
                                                        )
                                                        .on_click(move |_, _, cx| {
                                                            app_toggle
                                                        .update(cx, |app, cx| {
                                                            app.toggle_workspace_tabbar_collapsed(
                                                                &id_toggle,
                                                                cx,
                                                            );
                                                        })
                                                        .ok();
                                                        }),
                                                    )
                                                    .item(
                                                        PopupMenuItem::new(
                                                            t!("workspace.close_group_tabs")
                                                                .to_string(),
                                                        )
                                                        .on_click(move |_, _, cx| {
                                                            app_close
                                                                .update(cx, |app, cx| {
                                                                    app.close_workspace_tabs(
                                                                        &id_close, cx,
                                                                    );
                                                                })
                                                                .ok();
                                                        }),
                                                    )
                                                    .item(
                                                        PopupMenuItem::new(
                                                            t!("workspace.delete").to_string(),
                                                        )
                                                        .on_click(move |_, _, cx| {
                                                            app_delete
                                                                .update(cx, |app, cx| {
                                                                    app.delete_workspace(
                                                                        &id_delete, cx,
                                                                    );
                                                                })
                                                                .ok();
                                                        }),
                                                    );
                                                menu
                                            })
                                            .occlude(true);
                                        let group_has_pending_target = pending_scroll_target
                                            .is_some_and(|target| {
                                                entries.iter().any(|(_, id, _, _)| *id == target)
                                            });
                                        if collapsed {
                                            let pill_el = div()
                                                .relative()
                                                .flex()
                                                .flex_shrink_0()
                                                .h_9()
                                                .items_center()
                                                .child(pill)
                                                .when(group_has_pending_target, |el| {
                                                    el.child(make_reveal_probe())
                                                })
                                                .into_any_element();
                                            rendered_elements.push(pill_el);
                                            continue;
                                        }
                                        group_elements.push(pill.into_any_element());
                                    }
                                    for (index, id, name, path) in entries {
                                        let selected = active == Some(id);
                                        let key = id.key();
                                        let element_kind = match id {
                                            AppTabId::Repository(_) => "repo-tab",
                                            _ => "tool-tab",
                                        };
                                        let container_kind = match id {
                                            AppTabId::Repository(_) => "repo-tab-container",
                                            _ => "tool-tab-container",
                                        };
                                        let hover_group =
                                            gpui_kit::SharedString::from(format!("app-tab-{key}"));
                                        let drag_label = name.clone();
                                        let indicator_side = tab_drag_indicator
                                            .filter(|&(target, _)| target == id)
                                            .map(|(_, side)| side);
                                        let menu_app = menu_app.clone();
                                        let menu_path = path.clone();
                                        let menu_open_in_label = open_in_app_label.clone();
                                        let menu_ws_list = std::rc::Rc::clone(&ws_list_for_tabs);
                                        let current_repo_ws_id = path.as_deref().and_then(|p| {
                                            self.tab_state
                                                .workspaces
                                                .workspace_for_repo(p)
                                                .map(|ws| ws.id.clone())
                                        });
                                        let only_hub_tab = total_tabs == 1 && id == AppTabId::Hub;
                                        let tab_el = div()
                                    .id((container_kind, key))
                                    .group(hover_group.clone())
                                    .relative()
                                    .flex()
                                    .flex_row()
                                    .flex_shrink_0()
                                    .h_9()
                                    .min_w(tab_min_w)
                                    .max_w(tab_max_w)
                                    .items_center()
                                    .rounded_t_md()
                                    .when(selected, |tab| tab.bg(colors.accent))
                                    .when(!selected, |tab| {
                                        tab.group_hover(hover_group.clone(), |tab| {
                                            tab.bg(hover_background)
                                        })
                                    })

                                    .on_drag(id, move |_, _, _, cx| {
                                        cx.new(|_| DraggedAppTabLabel(drag_label.clone()))
                                    })
                                    .on_drag_move::<AppTabId>(cx.listener(
                                        move |app, event: &DragMoveEvent<AppTabId>, _, cx| {
                                            let pos = event.event.position;
                                            let hit = pos.y >= event.bounds.top() - px(4.0)
                                                && pos.y <= event.bounds.bottom() + px(4.0)
                                                && pos.x >= event.bounds.left() - px(2.0)
                                                && pos.x <= event.bounds.right() + px(2.0);
                                            if !hit {
                                                let handing_to_trailing = index + 1 == total_tabs
                                                    && app.tab_state.tab_drag_indicator
                                                        == Some((id, DragInsertSide::After))
                                                    && pos.x >= event.bounds.right()
                                                    && pos.y >= event.bounds.top() - px(8.0)
                                                    && pos.y <= event.bounds.bottom() + px(8.0);
                                                if !handing_to_trailing
                                                    && app
                                                        .tab_state
                                                        .tab_drag_indicator
                                                        .is_some_and(|(target, _)| target == id)
                                                {
                                                    app.tab_state.tab_drag_indicator = None;
                                                    cx.notify();
                                                }
                                                return;
                                            }
                                            let dragged = *event.drag(cx);
                                            let next = if dragged == id {
                                                None
                                            } else {
                                                let dragged_index = app.app_tab_index(dragged);
                                                let side = if dragged_index
                                                    .is_some_and(|from| from + 1 == index)
                                                {
                                                    DragInsertSide::After
                                                } else if dragged_index
                                                    .is_some_and(|from| index + 1 == from)
                                                    || pos.x < event.bounds.center().x
                                                {
                                                    DragInsertSide::Before
                                                } else {
                                                    DragInsertSide::After
                                                };
                                                Some((id, side))
                                            };
                                            if app.tab_state.tab_drag_indicator != next {
                                                app.tab_state.tab_drag_indicator = next;
                                                cx.notify();
                                            }
                                        },
                                    ))
                                    .on_drop(cx.listener(move |app, dragged: &AppTabId, _, cx| {
                                        app.drop_app_tab(*dragged, id, cx);
                                    }))
                                    .when_some(indicator_side, |tab, side| {
                                        let bar = div()
                                            .absolute()
                                            .top_1()
                                            .bottom_1()
                                            .w(px(2.0))
                                            .rounded_full()
                                            .bg(colors.primary);
                                        let bar = match side {
                                            DragInsertSide::Before => bar.left(px(-2.0)),
                                            DragInsertSide::After => bar.right(px(-2.0)),
                                        };
                                        tab.child(bar)
                                    })
                                    .context_menu(move |menu, _, _| {
                                        let app_close = menu_app.clone();
                                        let app_others = menu_app.clone();
                                        let app_right = menu_app.clone();
                                        let app_left = menu_app.clone();
                                        let app_all = menu_app.clone();
                                        let mut menu = menu;
                                        if !only_hub_tab {
                                            menu = menu.item(
                                                PopupMenuItem::new(t!("tabs.close").to_string())
                                                    .on_click(move |_, _, cx| {
                                                        app_close
                                                            .update(cx, |app, cx| {
                                                                if let Some(i) =
                                                                    app.app_tab_index(id)
                                                                {
                                                                    app.close_tab(i, cx);
                                                                }
                                                            })
                                                            .ok();
                                                    }),
                                            );
                                        }
                                        menu = menu
                                            .item(
                                                PopupMenuItem::new(
                                                    t!("tabs.close_others").to_string(),
                                                )
                                                .disabled(total_tabs <= 1)
                                                .on_click(move |_, _, cx| {
                                                    app_others
                                                        .update(cx, |app, cx| {
                                                            app.close_other_tabs(id, cx);
                                                        })
                                                        .ok();
                                                }),
                                            )
                                            .item(
                                                PopupMenuItem::new(
                                                    t!("tabs.close_to_right").to_string(),
                                                )
                                                .disabled(index + 1 >= total_tabs)
                                                .on_click(move |_, _, cx| {
                                                    app_right
                                                        .update(cx, |app, cx| {
                                                            app.close_tabs_to_right(id, cx);
                                                        })
                                                        .ok();
                                                }),
                                            )
                                            .item(
                                                PopupMenuItem::new(
                                                    t!("tabs.close_to_left").to_string(),
                                                )
                                                .disabled(index == 0)
                                                .on_click(move |_, _, cx| {
                                                    app_left
                                                        .update(cx, |app, cx| {
                                                            app.close_tabs_to_left(id, cx);
                                                        })
                                                        .ok();
                                                }),
                                            );
                                        if !only_hub_tab {
                                            menu = menu.item(
                                                PopupMenuItem::new(
                                                    t!("tabs.close_all").to_string(),
                                                )
                                                .on_click(move |_, _, cx| {
                                                    app_all
                                                        .update(cx, |app, cx| {
                                                            app.close_all_tabs(cx);
                                                        })
                                                        .ok();
                                                }),
                                            );
                                        }
                                        if let Some(repo_path) = menu_path.clone() {
                                            let copy_path = repo_path.clone();
                                            let reveal_path = repo_path.clone();
                                            let open_path = repo_path;
                                            let app_reveal = menu_app.clone();
                                            let app_open = menu_app.clone();
                                            menu = menu
                                                .separator()
                                                .item(
                                                    PopupMenuItem::new(
                                                        t!("files.copy_path").to_string(),
                                                    )
                                                    .icon(AssetIconName::Copy)
                                                    .on_click(move |_, _, cx| {
                                                        cx.write_to_clipboard(
                                                            gpui_kit::ClipboardItem::new_string(
                                                                copy_path.display().to_string(),
                                                            ),
                                                        );
                                                    }),
                                                )
                                                .item(
                                                    PopupMenuItem::new(
                                                        t!("files.show_in_finder").to_string(),
                                                    )
                                                    .icon(AssetIconName::FolderOpen)
                                                    .on_click(move |_, _, cx| {
                                                        app_reveal
                                                            .update(cx, |app, _| {
                                                                app.reveal_path_in_file_manager(
                                                                    &reveal_path,
                                                                );
                                                            })
                                                            .ok();
                                                    }),
                                                )
                                                .item(
                                                    PopupMenuItem::new(
                                                        t!(
                                                            "open_in.tooltip",
                                                            app = menu_open_in_label
                                                        )
                                                        .to_string(),
                                                    )
                                                    .icon(AssetIconName::ExternalLink)
                                                    .on_click(move |_, _, cx| {
                                                        app_open
                                                            .update(cx, |app, _| {
                                                                app.open_path_in_app(
                                                                    &open_path,
                                                                    open_in_app_id,
                                                                );
                                                            })
                                                            .ok();
                                                    }),
                                                );
                                            if !menu_ws_list.is_empty()
                                                && let Some(ws_repo_path) = menu_path.clone()
                                            {
                                                menu = menu.separator();
                                                for (ws_id, ws_name) in menu_ws_list.iter() {
                                                    let app_assign = menu_app.clone();
                                                    let assign_path = ws_repo_path.clone();
                                                    let target_ws_id = ws_id.clone();
                                                    let is_member = current_repo_ws_id.as_deref()
                                                        == Some(ws_id.as_str());
                                                    menu = menu.item(
                                                        PopupMenuItem::new(format!(
                                                            "{}: {}",
                                                            t!("workspace.move_to"),
                                                            ws_name
                                                        ))
                                                        .checked(is_member)
                                                        .on_click(move |_, _, cx| {
                                                            app_assign
                                                                .update(cx, |app, cx| {
                                                                    app.assign_repo_to_workspace(
                                                                        &assign_path,
                                                                        Some(&target_ws_id),
                                                                        cx,
                                                                    );
                                                                })
                                                                .ok();
                                                        }),
                                                    );
                                                }
                                                if current_repo_ws_id.is_some() {
                                                    let app_unassign = menu_app.clone();
                                                    let unassign_path = ws_repo_path;
                                                    menu = menu.item(
                                                        PopupMenuItem::new(
                                                            t!("workspace.remove_from_group")
                                                                .to_string(),
                                                        )
                                                        .on_click(move |_, _, cx| {
                                                            app_unassign
                                                                .update(cx, |app, cx| {
                                                                    app.assign_repo_to_workspace(
                                                                        &unassign_path,
                                                                        None,
                                                                        cx,
                                                                    );
                                                                })
                                                                .ok();
                                                        }),
                                                    );
                                                }
                                            }
                                        }
                                        menu
                                    })
                                    .occlude(true)
                                    .child(
                                        Button::new((element_kind, key))
                                            .label(name.clone())
                                            .custom(tab_button_variant)
                                            .large()
                                            .h_full()
                                            .when(only_hub_tab, |button| button.px_3())
                                            .when(!only_hub_tab, |button| button.pl_3().pr_1())
                                            .flex_1()
                                            .min_w_0()
                                            .when_some(path, |button, path| {
                                                button
                                                    .tooltip(path.display().to_string())
                                                    .accessibility_label(format!(
                                                        "{name}: {}",
                                                        path.display()
                                                    ))
                                            })
                                            .when(selected, |tab| {
                                                tab.text_color(colors.accent_foreground)
                                            })
                                            .when(!selected, |tab| {
                                                tab.text_color(colors.muted_foreground)
                                            })
                                            .on_click(cx.listener(
                                                move |app, _: &ClickEvent, _, cx| {
                                                    app.activate_app_tab(index, cx);
                                                },
                                            )),
                                    )
                                    .when(!only_hub_tab, |tab| {
                                        tab.child(
                                            div()
                                                .flex_shrink_0()
                                                .when(id == AppTabId::Hub, |close| {
                                                    close.debug_selector(|| {
                                                        "close-hub-tab".into()
                                                    })
                                                })
                                                .when(!selected, |close| {
                                                    close
                                                        .opacity(0.)
                                                        .group_hover(hover_group, |close| {
                                                            close.opacity(1.)
                                                        })
                                                })
                                                .child(
                                                    Button::new(("close-app-tab", key))
                                                        .icon(Icon::new(AssetIconName::X))
                                                        .custom(tab_button_variant)
                                                        .small()
                                                        .mr_1p5()
                                                        .flex_shrink_0()
                                                        .accessibility_label(
                                                            t!("titlebar.close_tab", name = name)
                                                                .to_string(),
                                                        )
                                                        .when(selected, |tab| {
                                                            tab.text_color(colors.accent_foreground)
                                                        })
                                                        .when(!selected, |tab| {
                                                            tab.text_color(colors.muted_foreground)
                                                        })
                                                        .on_click(cx.listener(
                                                            move |app, _: &ClickEvent, _, cx| {
                                                                app.close_tab(index, cx);
                                                            },
                                                        )),
                                                ),
                                        )
                                    });
                                        let tab_el = if pending_scroll_target == Some(id) {
                                            div()
                                                .relative()
                                                .flex_shrink_0()
                                                .child(tab_el)
                                                .child(make_reveal_probe())
                                                .into_any_element()
                                        } else {
                                            tab_el.into_any_element()
                                        };
                                        if group_ws.is_some() {
                                            group_elements.push(tab_el);
                                        } else {
                                            rendered_elements.push(tab_el);
                                        }
                                    }
                                    if let Some(accent) = group_accent {
                                        rendered_elements.push(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .flex_shrink_0()
                                                .h_9()
                                                .items_center()
                                                .relative()
                                                .gap_1()
                                                .children(group_elements)
                                                .child(
                                                    div()
                                                        .debug_selector(|| {
                                                            "tabbar-ws-group-underline".into()
                                                        })
                                                        .absolute()
                                                        .left_0()
                                                        .right_0()
                                                        .bottom_0()
                                                        .h(px(2.0))
                                                        .bg(accent),
                                                )
                                                .into_any_element(),
                                        );
                                    }
                                }
                                rendered_elements
                            })
                            .when_some(last_app_tab_id, |viewport, last_id| {
                                viewport.child(
                                    div()
                                        .id("app-tabs-trailing-drop")
                                        .flex_1()
                                        .min_w(px(24.0))
                                        .h_full()
                                        .on_drag_move::<AppTabId>(cx.listener(
                                            move |app, event: &DragMoveEvent<AppTabId>, _, cx| {
                                                let pos = event.event.position;
                                                let in_y = pos.y >= event.bounds.top() - px(8.0)
                                                    && pos.y <= event.bounds.bottom() + px(8.0);
                                                let in_trailing = in_y
                                                    && pos.x >= event.bounds.left() - px(4.0)
                                                    && pos.x <= event.bounds.right() + px(64.0);
                                                if in_trailing {
                                                    let dragged = *event.drag(cx);
                                                    let next = (dragged != last_id).then_some((
                                                        last_id,
                                                        DragInsertSide::After,
                                                    ));
                                                    if app.tab_state.tab_drag_indicator != next {
                                                        app.tab_state.tab_drag_indicator = next;
                                                        cx.notify();
                                                    }
                                                } else if (!in_y
                                                    || pos.x > event.bounds.right() + px(64.0))
                                                    && app.tab_state.tab_drag_indicator
                                                        == Some((last_id, DragInsertSide::After))
                                                {
                                                    app.tab_state.tab_drag_indicator = None;
                                                    cx.notify();
                                                }
                                            },
                                        ))
                                        .on_drop(cx.listener(|app, dragged: &AppTabId, _, cx| {
                                            app.drop_app_tab_at_indicator(*dragged, cx);
                                        })),
                                )
                            }),
                    ),
            );
        let show_tab_mode_toggle = self.tab_state.workspaces.should_group();
        let tab_mode_grouped =
            self.settings_form.settings.tab_bar_display_mode == TabBarDisplayMode::WorkspaceGroups;
        let titlebar_actions = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap_2()
            .pl_2()
            .when(!cfg!(target_os = "windows"), |actions| actions.pr_2())
            .when(cfg!(target_os = "windows"), |actions| {
                actions.pr(rems(10.5).to_pixels(window.rem_size()))
            })
            .when(show_tab_mode_toggle, |actions| {
                actions
                    .child(
                        Button::new("titlebar-tab-bar-mode")
                            .icon(Icon::new(if tab_mode_grouped {
                                AssetIconName::Layers
                            } else {
                                AssetIconName::PanelTop
                            }))
                            .ghost()
                            .p_0()
                            .tooltip(
                                if tab_mode_grouped {
                                    t!("workspace.tab_mode_grouped")
                                } else {
                                    t!("workspace.tab_mode_flat")
                                }
                                .to_string(),
                            )
                            .accessibility_label(
                                if tab_mode_grouped {
                                    t!("workspace.tab_mode_grouped")
                                } else {
                                    t!("workspace.tab_mode_flat")
                                }
                                .to_string(),
                            )
                            .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                                app.toggle_tab_bar_display_mode(cx);
                            })),
                    )
                    .child(div().h_3p5().w_px().flex_shrink_0().bg(colors.border))
            })
            .child(
                Button::new("titlebar-command-palette")
                    .icon(Icon::new(AssetIconName::Search))
                    .ghost()
                    .p_0()
                    .tooltip(t!("command_palette.tooltip").to_string())
                    .accessibility_label(t!("command_palette.title").to_string())
                    .on_click(cx.listener(|app, _: &ClickEvent, window, cx| {
                        app.open_command_palette(window, cx);
                    })),
            )
            .child(div().h_3p5().w_px().flex_shrink_0().bg(colors.border))
            .child(
                Button::new("titlebar-settings")
                    .ghost()
                    .size_8()
                    .p_0()
                    .icon(Icon::new(AssetIconName::Settings))
                    .tooltip(t!("settings.title").to_string())
                    .accessibility_label(t!("settings.title").to_string())
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.open_settings(cx))),
            );

        let titlebar = div()
            .debug_selector(|| "app-titlebar".into())
            .size_full()
            .relative()
            .flex_shrink_0()
            .on_drop(cx.listener(|app, dragged: &AppTabId, _, cx| {
                app.drop_app_tab_at_indicator(*dragged, cx);
            }))
            .child(
                TitleBar::new()
                    .h_10()
                    .when(cfg!(target_os = "macos") && window.is_fullscreen(), |bar| {
                        bar.pl_0()
                    })
                    .child(tab_bar)
                    .child(titlebar_actions),
            );
        titlebar.into_any_element()
    }

    #[inline(never)]
    pub(super) fn render_command_toolbar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let (busy, busy_message, refreshing, manual_refreshing, active_op, pulling, pushing) = self
            .active_tab()
            .map(|tab| {
                let tab = tab.read(cx);
                (
                    tab.busy.is_some(),
                    tab.busy.clone(),
                    tab.refreshing,
                    tab.manual_refreshing,
                    tab.active_toolbar_op,
                    tab.is_pulling(),
                    tab.is_pushing(),
                )
            })
            .unwrap_or((false, None, false, false, None, false, false));
        let pill_divider = || {
            div()
                .h_3p5()
                .w_px()
                .mx_0p5()
                .flex_shrink_0()
                .bg(colors.border.opacity(0.75))
        };
        let pill_group = || div().flex().items_center().gap_0p5().flex_shrink_0();
        let has_active_tab = self.active_tab().is_some();
        let (can_stash, can_pop_stash) = self
            .active_tab()
            .map(|tab| {
                let tab = tab.read(cx);
                let has_changes = !tab.changes().is_empty();
                let has_stashes = tab
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| !snapshot.stashes.is_empty());
                (has_changes, has_stashes)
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
                (tab.can_undo(), undo_tip, tab.can_redo(), redo_tip)
            })
            .unwrap_or_else(|| {
                (
                    false,
                    t!("toolbar.undo_empty").to_string(),
                    false,
                    t!("toolbar.redo_empty").to_string(),
                )
            });
        let toolbar = Toolbar::new("app-toolbar")
            .size_full()
            .min_h_0()
            .h_full()
            .p_0()
            .px_3()
            .gap_2()
            .when(has_active_tab, |toolbar| {
                toolbar.content(
                    div()
                        .max_w(rems(30.).to_pixels(window.rem_size()))
                        .min_w_0()
                        .overflow_hidden()
                        .child(self.render_toolbar_breadcrumb(window, cx)),
                )
            })
            .content(div().flex_1().min_w_2())
            .content(
                pill_group()
                    .child(
                        Button::new("toolbar-undo")
                            .ghost()
                            .px_2()
                            .rounded_sm()
                            .icon(Icon::new(AssetIconName::Undo2).size_3p5())
                            .label(t!("toolbar.undo").to_string())
                            .tooltip(undo_tooltip)
                            .loading(active_op == Some(state::ActiveToolbarOperation::Undo))
                            .disabled(busy || !has_active_tab || !can_undo)
                            .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                                app.undo_active(cx);
                            })),
                    )
                    .child(
                        Button::new("toolbar-redo")
                            .ghost()
                            .px_2()
                            .rounded_sm()
                            .icon(Icon::new(AssetIconName::Redo2).size_3p5())
                            .label(t!("toolbar.redo").to_string())
                            .tooltip(redo_tooltip)
                            .loading(active_op == Some(state::ActiveToolbarOperation::Redo))
                            .disabled(busy || !has_active_tab || !can_redo)
                            .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                                app.redo_active(cx);
                            })),
                    )
                    .child(pill_divider())
                    .child({
                        let default_pull = self.settings_form.settings.pull_action;
                        let pull_tooltip = if pulling {
                            busy_message
                                .clone()
                                .unwrap_or_else(|| default_pull.busy_message())
                        } else {
                            default_pull.menu_label()
                        };
                        DropdownButton::new("toolbar-pull")
                            .ghost()
                            .button(
                                Button::new("pull")
                                    .ghost()
                                    .px_2()
                                    .rounded_sm()
                                    .icon(Icon::new(AssetIconName::ArrowDownToLine).size_3p5())
                                    .label(default_pull.toolbar_label())
                                    .tooltip(pull_tooltip)
                                    .loading(pulling)
                                    .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                                        app.run_pull_action(default_pull, cx);
                                    })),
                            )
                            .menu_accessibility_label(t!("toolbar.pull_options").to_string())
                            .dropdown_menu({
                                let app = cx.weak_entity();
                                move |menu, _, menu_cx| {
                                    let current = app
                                        .update(menu_cx, |app, _| {
                                            app.settings_form.settings.pull_action
                                        })
                                        .unwrap_or_default();
                                    let mut menu = menu;
                                    for action in settings::PullAction::ALL {
                                        let app = app.clone();
                                        menu = menu.item(
                                            PopupMenuItem::new(action.menu_label())
                                                .checked(action == current)
                                                .on_click(move |_, _, cx| {
                                                    app.update(cx, |app, cx| {
                                                        app.select_and_run_pull_action(action, cx)
                                                    })
                                                    .ok();
                                                }),
                                        );
                                    }
                                    menu
                                }
                            })
                            .disabled(busy || !has_active_tab)
                    })
                    .child(pill_divider())
                    .child({
                        let push_tooltip = if pushing {
                            busy_message
                                .clone()
                                .unwrap_or_else(|| t!("commit.pushing").to_string())
                        } else {
                            t!("toolbar.push_tooltip").to_string()
                        };
                        Button::new("push")
                            .ghost()
                            .px_2()
                            .rounded_sm()
                            .icon(Icon::new(AssetIconName::ArrowUpFromLine).size_3p5())
                            .label(t!("toolbar.push").to_string())
                            .tooltip(push_tooltip)
                            .loading(pushing)
                            .disabled(busy || !has_active_tab)
                            .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                                app.run_push_action(cx);
                            }))
                    })
                    .child(pill_divider())
                    .child(
                        DropdownButton::new("toolbar-branch")
                            .ghost()
                            .button(
                                Button::new("branch")
                                    .ghost()
                                    .px_2()
                                    .rounded_sm()
                                    .icon(Icon::new(AssetIconName::GitBranch).size_3p5())
                                    .label(t!("toolbar.branch").to_string())
                                    .loading(
                                        active_op == Some(state::ActiveToolbarOperation::Branch),
                                    ),
                            )
                            .menu_accessibility_label(t!("navigation.switch_branch").to_string())
                            .dropdown_menu({
                                let app = cx.weak_entity();
                                move |menu, _, menu_cx| {
                                    let mut menu = menu;
                                    if let Some(tab) = app
                                        .update(menu_cx, |app, _| app.active_tab())
                                        .ok()
                                        .flatten()
                                    {
                                        let snapshot = tab.read(menu_cx).snapshot.clone();
                                        if let Some(snapshot) = snapshot {
                                            for branch in snapshot.branches {
                                                let app = app.clone();
                                                let current = branch.as_ref() == snapshot.branch;
                                                let label = branch.to_string();
                                                menu = menu.item(
                                                    PopupMenuItem::new(branch)
                                                        .checked(current)
                                                        .on_click(move |_, _, cx| {
                                                            app.update(cx, |app, cx| {
                                                                app.switch_branch(label.clone(), cx)
                                                            })
                                                            .ok();
                                                        }),
                                                );
                                            }
                                        }
                                    }
                                    menu
                                }
                            })
                            .disabled(busy || !has_active_tab),
                    )
                    .child(pill_divider())
                    .child(
                        Button::new("stash")
                            .ghost()
                            .px_2()
                            .rounded_sm()
                            .icon(Icon::new(AssetIconName::Archive).size_3p5())
                            .label(t!("toolbar.stash").to_string())
                            .tooltip(t!("toolbar.stash_tooltip").to_string())
                            .loading(active_op == Some(state::ActiveToolbarOperation::Stash))
                            .disabled(busy || !has_active_tab || !can_stash)
                            .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                                app.stash_changes(false, cx);
                            })),
                    )
                    .child(pill_divider())
                    .child(
                        Button::new("pop")
                            .ghost()
                            .px_2()
                            .rounded_sm()
                            .icon(Icon::new(AssetIconName::ArchiveRestore).size_3p5())
                            .label(t!("toolbar.pop").to_string())
                            .tooltip(t!("toolbar.pop_tooltip").to_string())
                            .loading(active_op == Some(state::ActiveToolbarOperation::Pop))
                            .disabled(busy || !has_active_tab || !can_pop_stash)
                            .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                                app.stash_changes(true, cx);
                            })),
                    ),
            )
            .content(div().flex_1().min_w_2())
            .content(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .flex_shrink_0()
                    .child(
                        pill_group().child(
                            Button::new("header-refresh")
                                .ghost()
                                .w_6()
                                .p_0()
                                .rounded_sm()
                                .when(!manual_refreshing, |b| {
                                    b.icon(Icon::new(AssetIconName::RefreshCw).size_3p5())
                                })
                                .when(manual_refreshing, |b| {
                                    b.loading(true).loading_icon(
                                        Icon::new(AssetIconName::RefreshCw).size_3p5(),
                                    )
                                })
                                .tooltip(t!("common.refresh").to_string())
                                .accessibility_label(t!("common.refresh").to_string())
                                .disabled(busy || refreshing || !has_active_tab)
                                .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                                    if let Some(tab) = app.active_tab() {
                                        app.refresh_tab_with_fetch(tab, cx);
                                    }
                                })),
                        ),
                    )
                    .child(pill_group().child({
                        let selected_open_in_app = open_in::resolve_selected_app_nonblocking(
                            self.settings_form.settings.open_in_app.as_deref(),
                        );
                        let selected_app = &selected_open_in_app;
                        let selected_id = selected_app.id;
                        let selected_label = open_in::display_label(selected_app);
                        let tooltip = t!("open_in.tooltip", app = selected_label).to_string();
                        DropdownButton::new("toolbar-open-in")
                            .ghost()
                            .button(
                                Button::new("open")
                                    .ghost()
                                    .px_1p5()
                                    .rounded_sm()
                                    .tooltip(tooltip.clone())
                                    .accessibility_label(tooltip)
                                    .child(open_in::render_app_icon(
                                        selected_app,
                                        rems(1.0).to_pixels(window.rem_size()),
                                    ))
                                    .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                                        app.open_active_repo_in_app(selected_id, cx);
                                    })),
                            )
                            .menu_accessibility_label(t!("open_in.menu_label").to_string())
                            .dropdown_menu({
                                let app = cx.weak_entity();
                                move |menu, menu_window, menu_cx| {
                                    let current_id = app
                                        .update(menu_cx, |app, _| {
                                            open_in::resolve_selected_app(
                                                app.settings_form.settings.open_in_app.as_deref(),
                                            )
                                            .id
                                        })
                                        .unwrap_or(selected_id);
                                    let menu_rem = menu_window.rem_size();
                                    let mut menu = menu
                                        .check_side(gpui_kit::component::Side::Right)
                                        .min_w(rems(11.0).to_pixels(menu_rem));
                                    for candidate in open_in::installed_apps() {
                                        let app = app.clone();
                                        let candidate_id = candidate.id;
                                        let label = open_in::display_label(candidate);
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
                                                    .child(open_in::render_app_icon(
                                                        &icon_app,
                                                        rems(1.125).to_pixels(window.rem_size()),
                                                    ))
                                                    .child(
                                                        div().text_sm().child(item_label.clone()),
                                                    )
                                            })
                                            .accessibility_label(label)
                                            .checked(is_selected)
                                            .on_click(move |_, _, cx| {
                                                app.update(cx, |app, cx| {
                                                    app.select_and_open_in_app(candidate_id, cx);
                                                })
                                                .ok();
                                            }),
                                        );
                                    }
                                    menu
                                }
                            })
                            .disabled(!has_active_tab)
                    })),
            );
        div()
            .debug_selector(|| "app-command-toolbar".into())
            .h_10()
            .flex_shrink_0()
            .bg(colors.sidebar)
            .border_b_1()
            .border_color(colors.border)
            .child(toolbar)
            .into_any_element()
    }
}
