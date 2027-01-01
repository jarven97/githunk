use super::*;

impl FileTreeDiffState {
    pub(crate) fn new(settings: &AppSettings, cx: &mut Context<AppShell>) -> Self {
        let diff_mode = settings.diff_mode;
        let file_tree = cx.new(|cx| TreeState::new(cx));
        let _tree_subscription = cx.subscribe(&file_tree, |app, _, event, cx| {
            match event {
                TreeEvent::Expanded(id) => {
                    app.file_tree_diff.expanded_tree_items.insert(id.clone());
                    app.file_tree_diff.tree_expansion_generation += 1;
                }
                TreeEvent::Collapsed(id) => {
                    app.file_tree_diff.expanded_tree_items.remove(id);
                    app.file_tree_diff.tree_expansion_generation += 1;
                }
            }
            app.schedule_save_file_tree_expanded_items(cx);
            cx.notify();
        });
        cx.on_release(|app: &mut AppShell, cx: &mut App| {
            app.unmount_plugins(cx);
        })
        .detach();
        let app_weak = cx.weak_entity();
        let _tree_observer = cx.observe(&file_tree, move |app, tree, cx| {
            let Some(id) = tree.read(cx).selected_item().map(|item| item.id.clone()) else {
                return;
            };
            let Some((path, staged)) = ui::file_selection_from_item_id(&id) else {
                return;
            };
            let already_selected = app.active_tab().is_some_and(|tab| {
                let tab = tab.read(cx);
                tab.selected_path() == Some(path.as_path())
                    && tab.selected_change_is_staged() == staged
            });
            if !already_selected {
                let app_weak = app_weak.clone();
                cx.defer(move |cx| {
                    app_weak
                        .update(cx, |app, cx| {
                            app.select_path(path, staged, cx);
                        })
                        .ok();
                });
            }
        });
        let unstaged_file_tree = cx.new(|cx| TreeState::new(cx));
        let _unstaged_tree_subscription = cx.subscribe(&unstaged_file_tree, |app, _, event, cx| {
            match event {
                TreeEvent::Expanded(id) => {
                    app.file_tree_diff.expanded_tree_items.insert(id.clone());
                }
                TreeEvent::Collapsed(id) => {
                    app.file_tree_diff.expanded_tree_items.remove(id);
                }
            }
            let prev = app.file_tree_diff.changed_files_index.all_expanded;
            app.refresh_changed_files_all_expanded(cx);
            app.schedule_save_file_tree_expanded_items(cx);
            if app.file_tree_diff.changed_files_index.all_expanded != prev {
                cx.notify();
            }
        });
        let _unstaged_tree_observer = cx.observe(&unstaged_file_tree, |app, tree, cx| {
            let Some(id) = tree.read(cx).selected_item().map(|item| item.id.clone()) else {
                return;
            };
            let Some((path, staged)) = ui::file_selection_from_item_id(&id) else {
                return;
            };
            let already_selected = app.active_tab().is_some_and(|tab| {
                let tab = tab.read(cx);
                tab.selected_path() == Some(path.as_path())
                    && tab.selected_change_is_staged() == staged
            });
            if !already_selected {
                let app_weak = cx.weak_entity();
                cx.defer(move |cx| {
                    app_weak
                        .update(cx, |app, cx| app.select_path(path, staged, cx))
                        .ok();
                });
            }
        });
        let staged_file_tree = cx.new(|cx| TreeState::new(cx));
        let _staged_tree_subscription = cx.subscribe(&staged_file_tree, |app, _, event, cx| {
            match event {
                TreeEvent::Expanded(id) => {
                    app.file_tree_diff.expanded_tree_items.insert(id.clone());
                }
                TreeEvent::Collapsed(id) => {
                    app.file_tree_diff.expanded_tree_items.remove(id);
                }
            }
            let prev = app.file_tree_diff.changed_files_index.all_expanded;
            app.refresh_changed_files_all_expanded(cx);
            app.schedule_save_file_tree_expanded_items(cx);
            if app.file_tree_diff.changed_files_index.all_expanded != prev {
                cx.notify();
            }
        });
        let _staged_tree_observer = cx.observe(&staged_file_tree, |app, tree, cx| {
            let Some(id) = tree.read(cx).selected_item().map(|item| item.id.clone()) else {
                return;
            };
            let Some((path, staged)) = ui::file_selection_from_item_id(&id) else {
                return;
            };
            let already_selected = app.active_tab().is_some_and(|tab| {
                let tab = tab.read(cx);
                tab.selected_path() == Some(path.as_path())
                    && tab.selected_change_is_staged() == staged
            });
            if !already_selected {
                let app_weak = cx.weak_entity();
                cx.defer(move |cx| {
                    app_weak
                        .update(cx, |app, cx| app.select_path(path, staged, cx))
                        .ok();
                });
            }
        });
        let commit_file_tree = cx.new(|cx| TreeState::new(cx));
        let _commit_tree_subscription = cx.subscribe(&commit_file_tree, |app, _, event, cx| {
            match event {
                TreeEvent::Expanded(id) => {
                    app.file_tree_diff.expanded_tree_items.insert(id.clone());
                }
                TreeEvent::Collapsed(id) => {
                    app.file_tree_diff.expanded_tree_items.remove(id);
                }
            }
            let prev = app.file_tree_diff.commit_files_all_expanded;
            app.refresh_commit_files_all_expanded(cx);
            app.schedule_save_file_tree_expanded_items(cx);
            if app.file_tree_diff.commit_files_all_expanded != prev {
                cx.notify();
            }
        });
        let _commit_tree_observer = cx.observe(&commit_file_tree, |app, tree, cx| {
            let Some(id) = tree.read(cx).selected_item().map(|item| item.id.clone()) else {
                return;
            };
            let Some(path) = ui::file_path_from_tree_id(&id) else {
                return;
            };
            let already_selected = app.active_tab().is_some_and(|tab| {
                let tab = tab.read(cx);
                tab.selected_commit_path() == Some(path.as_path())
            });
            if !already_selected {
                let app_weak = cx.weak_entity();
                cx.defer(move |cx| {
                    app_weak
                        .update(cx, |app, cx| app.select_commit_path(path, cx))
                        .ok();
                });
            }
        });
        let comparison_file_tree = cx.new(|cx| TreeState::new(cx));
        let _comparison_tree_subscription =
            cx.subscribe(&comparison_file_tree, |app, _, event, cx| {
                match event {
                    TreeEvent::Expanded(id) => {
                        app.file_tree_diff.expanded_tree_items.insert(id.clone());
                    }
                    TreeEvent::Collapsed(id) => {
                        app.file_tree_diff.expanded_tree_items.remove(id);
                    }
                }
                let prev = app.file_tree_diff.commit_files_all_expanded;
                app.refresh_commit_files_all_expanded(cx);
                app.schedule_save_file_tree_expanded_items(cx);
                if app.file_tree_diff.commit_files_all_expanded != prev {
                    cx.notify();
                }
            });
        let _comparison_tree_observer = cx.observe(&comparison_file_tree, |app, tree, cx| {
            let Some(id) = tree.read(cx).selected_item().map(|item| item.id.clone()) else {
                return;
            };
            let Some(path) = ui::file_path_from_tree_id(&id) else {
                return;
            };
            let already_selected = app.active_tab().is_some_and(|tab| {
                let tab = tab.read(cx);
                tab.comparison_target().is_some()
                    && tab.comparison_selected_path() == Some(path.as_path())
            });
            if !already_selected {
                let app_weak = cx.weak_entity();
                cx.defer(move |cx| {
                    app_weak
                        .update(cx, |app, cx| app.select_comparison_path(path, cx))
                        .ok();
                });
            }
        });
        let repo_file_tree = cx.new(|cx| TreeState::new(cx));
        let _repo_tree_subscription = cx.subscribe(&repo_file_tree, |app, _, event, cx| {
            match event {
                TreeEvent::Expanded(id) => {
                    app.file_tree_diff
                        .repo_file_expanded_items
                        .insert(id.clone());
                }
                TreeEvent::Collapsed(id) => {
                    app.file_tree_diff.repo_file_expanded_items.remove(id);
                    app.file_tree_diff.repo_files_all_expanded = false;
                    return;
                }
            }
            if let Some(tab) = app.active_tab() {
                app.file_tree_diff.repo_files_all_expanded = ui::repo_items_all_expanded(
                    tab.read(cx).repo_files(),
                    &app.file_tree_diff.repo_file_expanded_items,
                );
            }
        });
        let wt_pane_stack = cx.new(|_| ui::AccordionPaneStackState::default());
        cx.observe(&wt_pane_stack, |_, _, cx| cx.notify()).detach();
        let cd_pane_stack = cx.new(|_| ui::AccordionPaneStackState::default());
        cx.observe(&cd_pane_stack, |_, _, cx| cx.notify()).detach();
        let app_weak = cx.weak_entity();
        let diff_center_view = cx.new(|_| render::DiffCenterView::new(app_weak.clone()));
        let unstaged_section_view = cx.new(|cx| {
            render::ChangedFilesSectionView::new(
                app_weak.clone(),
                ui::ChangeSection::Unstaged,
                unstaged_file_tree.clone(),
                cx,
            )
        });
        let staged_section_view = cx.new(|cx| {
            render::ChangedFilesSectionView::new(
                app_weak.clone(),
                ui::ChangeSection::Staged,
                staged_file_tree.clone(),
                cx,
            )
        });
        let commit_detail_files_view = cx.new(|cx| {
            render::CommitDetailFilesView::new(
                app_weak,
                commit_file_tree.clone(),
                comparison_file_tree.clone(),
                cx,
            )
        });
        Self {
            file_tree,
            unstaged_file_tree,
            staged_file_tree,
            commit_file_tree,
            comparison_file_tree,
            repo_file_tree,
            diff_states: bounded_cache(DIFF_STATE_CACHE_CAPACITY),
            code_cursors: bounded_cache(64),
            diff_line_drag_active: false,
            hovered_code_line: None,
            code_text_dragging: false,
            code_text_drag_anchor: None,
            code_text_drag_focus: None,
            blame_focus_handle: cx.focus_handle(),
            conflict_focus_handle: cx.focus_handle(),
            diff_mode,
            conflict_view_mode: settings.conflict_view_mode,
            conflict_show_base: settings.conflict_show_base,
            conflict_inline_editing: false,
            conflict_model_key: None,
            conflict_model: None,
            conflict_result_textarea: None,
            conflict_result_last_synced: String::new(),
            conflict_current_scroll: ui::ConflictPaneScroll::new(),
            conflict_incoming_scroll: ui::ConflictPaneScroll::new(),
            conflict_advance_after_resolve: false,
            _conflict_result_subscription: None,
            diff_split_ratio: settings
                .diff_split_ratio
                .unwrap_or(settings::DEFAULT_DIFF_SPLIT_RATIO),
            diff_markdown_preview: settings.diff_markdown_preview,
            diff_full_context: settings.diff_full_context,
            diff_multi_file: settings.diff_multi_file,
            multi_file_diff_states: bounded_cache(4),
            multi_file_diffs: bounded_cache(4),
            multi_file_loading: None,
            multi_file_pending_scroll: None,
            pending_single_file_viewport_anchor: None,
            multi_file_diff_generation: 0,
            multi_file_scroll_sync_last: None,
            multi_file_scroll_sync_gen: 0,
            multi_file_scroll_sync_task: None,
            active_plugin_center_view: None,
            diff_inline_mode: settings.diff_inline_mode,
            active_hunk_index: 0,
            parsed_single_file_patch_cache: None,
            diff_blame_enabled: false,
            blame_cache: bounded_cache(BLAME_CACHE_CAPACITY),
            inline_blame_detail_cache: bounded_cache(INLINE_BLAME_DETAIL_CACHE_CAPACITY),
            inline_blame_revealed_pos: None,
            inline_blame_delay_gen: 0,
            inline_blame_delay_task: None,
            blame_expanded_line: None,
            blame_rev_override: None,
            blame_rev_stack: Vec::new(),
            blame_scroll: gpui_kit::UniformListScrollHandle::new(),
            last_blame_scroll_key: None,
            file_history_open: false,
            file_history_range: None,
            file_history_cache: bounded_cache(FILE_HISTORY_CACHE_CAPACITY),
            file_history_expanded_oid: None,
            empty_diff_state: cx.new(|cx| DiffState::new(Vec::new(), cx).with_mode(diff_mode)),
            file_preview_editor: None,
            file_preview_editor_key: None,
            file_preview_editing: false,
            file_preview_dirty: false,
            file_preview_saving: false,
            file_preview_original_text: String::new(),
            _file_preview_editor_subscription: None,
            _file_preview_editor_change_subscription: None,
            custom_diff_view: githunk_diff::DiffRendererViewSlot::new(),
            custom_preview_view: githunk_diff::DiffRendererViewSlot::new(),
            comparison_diff_states: bounded_cache(COMPARISON_DIFF_CACHE_CAPACITY),
            comparison_diffs: bounded_cache(COMPARISON_DIFF_CACHE_CAPACITY),
            comparison_file_requests: HashSet::new(),
            file_tree_view: ui::FileTreeView::default(),
            commit_file_tree_view: ui::FileTreeView::default(),
            repo_file_tree_view: ui::FileTreeView::default(),
            file_tree_revision: None,
            file_tree_last_revealed: None,
            changed_files_index: Arc::default(),
            commit_file_tree_revision: None,
            commit_file_tree_last_revealed: None,
            commit_files_statuses: Arc::default(),
            commit_files_statuses_revision: 0,
            commit_files_all_expanded: false,
            repo_file_tree_revision: None,
            repo_files_status_maps: Arc::default(),
            repo_files_status_revision: None,
            repo_files_all_expanded: false,
            tree_expansion_generation: 0,
            tree_expansion_save_gen: 0,
            expanded_tree_items: match &settings.dock.file_tree_expanded_items {
                Some(items) => items.iter().cloned().map(SharedString::from).collect(),
                None => ui::change_expansion_ids(&[]),
            },
            repo_file_expanded_items: HashSet::new(),
            commit_files_collapsed: false,
            wt_unstaged_collapsed: false,
            wt_staged_collapsed: false,
            cd_commits_collapsed: false,
            wt_pane_stack,
            cd_pane_stack,
            commit_detail_decorations_cache: std::cell::RefCell::new(None),
            diff_center_view,
            unstaged_section_view,
            staged_section_view,
            commit_detail_files_view,
            _tree_subscription,
            _tree_observer,
            _unstaged_tree_subscription,
            _unstaged_tree_observer,
            _staged_tree_subscription,
            _staged_tree_observer,
            _commit_tree_subscription,
            _commit_tree_observer,
            _comparison_tree_subscription,
            _comparison_tree_observer,
            _repo_tree_subscription,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditorSearchTarget {
    #[default]
    None,
    ConflictResult,
    FilePreview,
}

pub struct SearchInputState {
    pub commit_summary_input: Entity<InputState>,
    pub commit_summary_counter_view: Entity<ui::CommitSummaryCounterView>,
    pub commit_input: Entity<TextareaState>,
    pub commit_input_scope: Option<(u64, PathBuf)>,
    pub commit_input_last_synced_message: String,
    pub commit_search_input: Entity<InputState>,
    pub commit_search_open: bool,
    pub commit_search_input_scope: Option<(u64, PathBuf)>,
    pub commit_search_last_synced_query: String,
    pub commit_search_reveal_generation: u64,
    pub pending_commit_search_reveal: Option<(u64, PathBuf, String)>,
    pub commit_search_debounce_gen: u64,
    pub sidebar_search_input: Entity<InputState>,
    pub sidebar_search_input_scope: Option<(u64, PathBuf, SidebarGroup)>,
    pub sidebar_search_last_synced_query: String,
    pub sidebar_search_debounce_gen: u64,
    pub repo_files_search_input: Entity<InputState>,
    pub repo_files_search_query: String,
    pub repo_files_search_options: githunk_core::SearchOptions,
    pub repo_files_search_error: Option<String>,
    pub repo_files_search_debounce_gen: u64,
    pub diff_search_left_input: Entity<InputState>,
    pub diff_search_right_input: Entity<InputState>,
    pub diff_search_debounce_gen: [u64; 2],
    pub diff_search_pending: [bool; 2],
    pub diff_search: ui::DiffSearchState,
    pub editor_search_input: Entity<InputState>,
    pub editor_search_open: bool,
    pub editor_search_case_sensitive: bool,
    pub editor_search_whole_word: bool,
    pub editor_search_target: EditorSearchTarget,
    pub editor_search_debounce_gen: u64,
    pub pointer_in_left_sidebar: bool,
    pub commit_author_filter_comboboxes:
        HashMap<(u64, PathBuf), Entity<ui::AuthorFilterComboboxState>>,
    pub commit_author_filter_subscriptions: HashMap<(u64, PathBuf), Subscription>,
    pub commit_author_filter_authors: HashMap<(u64, PathBuf), Arc<Vec<CommitAuthor>>>,
    pub branch_switcher_comboboxes: HashMap<(u64, PathBuf), Entity<BranchSwitcherComboboxState>>,
    pub branch_switcher_subscriptions: HashMap<(u64, PathBuf), Subscription>,
    pub branch_switcher_revisions: HashMap<(u64, PathBuf), (Option<u64>, String)>,
    pub repo_switcher_combobox: Option<Entity<RepoSwitcherComboboxState>>,
    pub repo_switcher_subscription: Option<Subscription>,
    pub repo_switcher_items: Vec<RepoSwitcherItem>,
    pub repo_switcher_fingerprint: Option<u64>,
    pub pending_blur_commit_inputs: bool,
    pub _commit_summary_subscription: Subscription,
    pub _commit_subscription: Subscription,
    pub _commit_search_subscription: Subscription,
    pub _sidebar_search_subscription: Subscription,
    pub _repo_files_search_subscription: Subscription,
    pub _diff_search_left_subscription: Subscription,
    pub _diff_search_right_subscription: Subscription,
    pub _editor_search_subscription: Subscription,
}

impl SearchInputState {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<AppShell>) -> Self {
        let commit_summary_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("commit.summary_placeholder").to_string())
        });
        let commit_summary_counter_view =
            cx.new(|cx| ui::CommitSummaryCounterView::new(commit_summary_input.clone(), cx));
        let commit_input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t!("commit.description_placeholder").to_string())
                .soft_wrap(true)
        });
        let sync_from_inputs = |app: &mut AppShell, cx: &mut Context<AppShell>| {
            let summary = app
                .search_inputs
                .commit_summary_input
                .read(cx)
                .value()
                .to_string();
            let description = app.search_inputs.commit_input.read(cx).value().to_string();
            let message = ui::join_commit_message(&summary, &description);
            if let Some(tab) = app.active_tab() {
                let (id, active_worktree) = {
                    let tab = tab.read(cx);
                    (tab.id, tab.active_worktree.clone())
                };
                if app.search_inputs.commit_input_scope == Some((id, active_worktree.clone())) {
                    let user_typed = message != app.search_inputs.commit_input_last_synced_message;
                    let target_tab = app.repository_tabs().find(|tab| tab.read(cx).id == id);
                    if let Some(tab) = target_tab {
                        app.search_inputs.commit_input_last_synced_message = message.clone();
                        tab.update(cx, |tab, cx| {
                            if tab.active_worktree == active_worktree {
                                let prev_can_commit = tab.is_committable();
                                tab.set_commit_message(message);
                                if tab.is_committable() != prev_can_commit {
                                    cx.notify();
                                }
                            }
                        });
                    }
                    if user_typed {
                        app.notify_typing_pulse(cx);
                    }
                }
            }
        };
        let _commit_summary_subscription = cx.subscribe_in(
            &commit_summary_input,
            window,
            move |app, _, event, window, cx| match event {
                InputEvent::PressEnter {
                    secondary: false, ..
                } => {
                    let body_focus = app.search_inputs.commit_input.read(cx).focus_handle(cx);
                    body_focus.focus(window, cx);
                }
                InputEvent::Change => {
                    let summary = app
                        .search_inputs
                        .commit_summary_input
                        .read(cx)
                        .value()
                        .to_string();
                    let description = app.search_inputs.commit_input.read(cx).value().to_string();
                    if let Some((first_line, merged_description)) =
                        ui::split_pasted_summary(&summary, &description)
                    {
                        app.search_inputs
                            .commit_summary_input
                            .update(cx, |input, cx| {
                                input.set_value(first_line, window, cx);
                            });
                        app.search_inputs.commit_input.update(cx, |input, cx| {
                            input.set_value(merged_description, window, cx);
                        });
                        let body_focus = app.search_inputs.commit_input.read(cx).focus_handle(cx);
                        body_focus.focus(window, cx);
                    }
                    sync_from_inputs(app, cx);
                }
                _ => {}
            },
        );
        let _commit_subscription = cx.subscribe(&commit_input, move |app, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                sync_from_inputs(app, cx);
            }
        });
        let commit_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("graph.search_commits").to_string())
        });
        let _commit_search_subscription =
            cx.subscribe(&commit_search_input, |app, input, event, cx| {
                if let InputEvent::Change = event {
                    let query = input.read(cx).value().to_string();
                    app.set_commit_search_query(query, cx);
                }
            });
        let sidebar_search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(t!("sidebar.search_placeholder_branches").to_string())
        });
        let _sidebar_search_subscription =
            cx.subscribe(&sidebar_search_input, |app, input, event, cx| {
                if let InputEvent::Change = event {
                    let query = input.read(cx).value().to_string();
                    app.set_sidebar_search_query(query, cx);
                }
            });
        let repo_files_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("sidebar.repo_files_search").to_string())
        });
        let _repo_files_search_subscription =
            cx.subscribe(&repo_files_search_input, |app, input, event, cx| {
                if let InputEvent::Change = event {
                    let query = input.read(cx).value().to_string();
                    app.set_repo_files_search_query(query, cx);
                }
            });
        let diff_search_left_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("diff.search_placeholder").to_string())
        });
        let _diff_search_left_subscription =
            cx.subscribe(&diff_search_left_input, |app, input, event, cx| {
                if let InputEvent::Change = event {
                    let query = input.read(cx).value().to_string();
                    app.set_diff_search_query(DiffSide::Original, query, cx);
                }
            });
        let diff_search_right_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("diff.search_placeholder").to_string())
        });
        let _diff_search_right_subscription =
            cx.subscribe(&diff_search_right_input, |app, input, event, cx| {
                if let InputEvent::Change = event {
                    let query = input.read(cx).value().to_string();
                    app.set_diff_search_query(DiffSide::Modified, query, cx);
                }
            });
        let editor_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("diff.search_placeholder").to_string())
        });
        let _editor_search_subscription =
            cx.subscribe(&editor_search_input, |app, input, event, cx| {
                if let InputEvent::Change = event {
                    let query = input.read(cx).value().to_string();
                    app.set_editor_search_query(query, cx);
                }
            });
        Self {
            commit_summary_input,
            commit_summary_counter_view,
            commit_input,
            commit_input_scope: None,
            commit_input_last_synced_message: String::new(),
            commit_search_input,
            commit_search_open: false,
            commit_search_input_scope: None,
            commit_search_last_synced_query: String::new(),
            commit_search_reveal_generation: 0,
            pending_commit_search_reveal: None,
            commit_search_debounce_gen: 0,
            sidebar_search_input,
            sidebar_search_input_scope: None,
            sidebar_search_last_synced_query: String::new(),
            sidebar_search_debounce_gen: 0,
            repo_files_search_input,
            repo_files_search_query: String::new(),
            repo_files_search_options: githunk_core::SearchOptions::default(),
            repo_files_search_error: None,
            repo_files_search_debounce_gen: 0,
            diff_search_left_input,
            diff_search_right_input,
            diff_search_debounce_gen: [0, 0],
            diff_search_pending: [false, false],
            diff_search: ui::DiffSearchState::default(),
            editor_search_input,
            editor_search_open: false,
            editor_search_case_sensitive: false,
            editor_search_whole_word: false,
            editor_search_target: EditorSearchTarget::None,
            editor_search_debounce_gen: 0,
            pointer_in_left_sidebar: false,
            commit_author_filter_comboboxes: HashMap::new(),
            commit_author_filter_subscriptions: HashMap::new(),
            commit_author_filter_authors: HashMap::new(),
            branch_switcher_comboboxes: HashMap::new(),
            branch_switcher_subscriptions: HashMap::new(),
            branch_switcher_revisions: HashMap::new(),
            repo_switcher_combobox: None,
            repo_switcher_subscription: None,
            repo_switcher_items: Vec::new(),
            repo_switcher_fingerprint: None,
            pending_blur_commit_inputs: false,
            _commit_summary_subscription,
            _commit_subscription,
            _commit_search_subscription,
            _sidebar_search_subscription,
            _repo_files_search_subscription,
            _diff_search_left_subscription,
            _diff_search_right_subscription,
            _editor_search_subscription,
        }
    }
}
