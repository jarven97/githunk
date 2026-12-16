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

    pub(crate) fn render_toolbar_breadcrumb(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let colors = cx.theme().colors;
        let (tab_id, current_root, chain, repo_name, linked_worktree_crumb) = {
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
            let linked_worktree_crumb = tab.snapshot.as_ref().and_then(|snapshot| {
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
                    .unwrap_or_else(|| tab.worktree_label());
                Some((main_path, wt_name))
            });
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
            (
                tab_id,
                current_root,
                chain,
                repo_name,
                linked_worktree_crumb,
            )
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
        } else if let Some((main_path, _)) = &linked_worktree_crumb {
            let app = cx.weak_entity();
            let target = main_path.clone();
            let back_tooltip = t!("worktree.back_to_main", name = repo_name.clone()).to_string();
            Button::new(("repo-crumb", tab_id))
                .ghost()
                .px_1p5()
                .rounded_sm()
                .tooltip(back_tooltip)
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
                        app.switch_worktree(tab_id, target.clone(), cx)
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
        if let Some((_, wt_name)) = linked_worktree_crumb {
            let wt_chip = div()
                .id(gpui_kit::ElementId::Name(
                    format!("worktree-crumb:{wt_name}").into(),
                ))
                .debug_selector(|| "worktree-breadcrumb".into())
                .flex_shrink_0()
                .max_w(rems(10.).to_pixels(window.rem_size()))
                .overflow_hidden()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .child(wt_name),
                );
            breadcrumb = breadcrumb.child(separator()).child(wt_chip);
        }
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
    pub(super) fn render_command_toolbar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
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
                            .repo_id_for_path(&tab.root_repo_path)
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
                            .on_click(cx.listener(|app, _: &ClickEvent, window, cx| {
                                app.undo_active_with_window(Some(window), cx);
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
                            div()
                                .relative()
                                .child(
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
                                        .tooltip(refresh_tooltip)
                                        .accessibility_label(t!("common.refresh").to_string())
                                        .disabled(busy || refreshing || !has_active_tab)
                                        .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                                            if let Some(tab) = app.active_tab() {
                                                app.refresh_tab_with_fetch(tab, cx);
                                            }
                                        })),
                                )
                                .when(
                                    sync_error_summary.is_some() && !manual_refreshing,
                                    |wrapper| {
                                        wrapper.child(
                                            div()
                                                .size(px(6.0))
                                                .rounded_full()
                                                .bg(colors.warning)
                                                .border_1()
                                                .border_color(colors.sidebar)
                                                .absolute()
                                                .top(px(2.0))
                                                .right(px(2.0)),
                                        )
                                    },
                                ),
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
