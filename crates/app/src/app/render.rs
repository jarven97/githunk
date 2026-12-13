use super::*;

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

/// Cached central diff/conflict viewer isolated from unrelated `GitHunk` updates
/// (such as typing in the right-hand commit message box).
pub(crate) struct DiffCenterView {
    app: WeakEntity<GitHunk>,
    last_key: Option<u64>,
    diff_state_obs: Option<(gpui_kit::EntityId, Subscription)>,
    conflict_editor_obs: Option<(gpui_kit::EntityId, Subscription)>,
    search_left_obs: Option<(gpui_kit::EntityId, Subscription)>,
    search_right_obs: Option<(gpui_kit::EntityId, Subscription)>,
    review_comment_obs: Option<(gpui_kit::EntityId, Subscription)>,
}

impl DiffCenterView {
    pub(crate) fn new(app: WeakEntity<GitHunk>) -> Self {
        Self {
            app,
            last_key: None,
            diff_state_obs: None,
            conflict_editor_obs: None,
            search_left_obs: None,
            search_right_obs: None,
            review_comment_obs: None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync(
        &mut self,
        key: u64,
        diff_state: Entity<DiffState>,
        conflict_editor: Option<Entity<EditorState>>,
        search_left: Entity<InputState>,
        search_right: Entity<InputState>,
        review_comment: Option<Entity<TextareaState>>,
        cx: &mut Context<Self>,
    ) {
        let mut changed = self.last_key != Some(key);
        changed |= sync_cached_observer(&mut self.diff_state_obs, Some(diff_state), cx);
        changed |= sync_cached_observer(&mut self.conflict_editor_obs, conflict_editor, cx);
        changed |= sync_cached_observer(&mut self.search_left_obs, Some(search_left), cx);
        changed |= sync_cached_observer(&mut self.search_right_obs, Some(search_right), cx);
        changed |= sync_cached_observer(&mut self.review_comment_obs, review_comment, cx);
        if changed {
            self.last_key = Some(key);
            cx.notify();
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

/// Cached Unstaged/Staged file tree pane isolated from Commit box edits.
pub(crate) struct ChangedFilesSectionView {
    app: WeakEntity<GitHunk>,
    section: ui::ChangeSection,
    last_key: Option<u64>,
    _tree_observer: Subscription,
}

impl ChangedFilesSectionView {
    pub(crate) fn new(
        app: WeakEntity<GitHunk>,
        section: ui::ChangeSection,
        tree: Entity<TreeState>,
        cx: &mut Context<Self>,
    ) -> Self {
        let _tree_observer = cx.observe(&tree, |_, _, cx| cx.notify());
        Self {
            app,
            section,
            last_key: None,
            _tree_observer,
        }
    }

    pub(crate) fn sync(&mut self, key: u64, cx: &mut Context<Self>) {
        if self.last_key != Some(key) {
            self.last_key = Some(key);
            cx.notify();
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

/// Cached RepoLog / Reflog / AppLog body isolated from unrelated workspace updates.
pub(crate) struct LogPanelBodyView {
    app: WeakEntity<GitHunk>,
    last_key: Option<u64>,
}

impl LogPanelBodyView {
    pub(crate) fn new(app: WeakEntity<GitHunk>) -> Self {
        Self {
            app,
            last_key: None,
        }
    }

    pub(crate) fn sync(&mut self, key: u64, cx: &mut Context<Self>) {
        if self.last_key != Some(key) {
            self.last_key = Some(key);
            cx.notify();
        }
    }
}

impl Render for LogPanelBodyView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let app = self.app.clone();
        app.update(cx, |app, cx| app.render_log_panel_list_body(cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}

/// Cached Commit Detail / Comparison file tree body isolated from review and
/// unrelated workspace updates.
pub(crate) struct CommitDetailFilesView {
    app: WeakEntity<GitHunk>,
    last_key: Option<u64>,
    _commit_tree_observer: Subscription,
    _comparison_tree_observer: Subscription,
}

impl CommitDetailFilesView {
    pub(crate) fn new(
        app: WeakEntity<GitHunk>,
        commit_tree: Entity<TreeState>,
        comparison_tree: Entity<TreeState>,
        cx: &mut Context<Self>,
    ) -> Self {
        let _commit_tree_observer = cx.observe(&commit_tree, |_, _, cx| cx.notify());
        let _comparison_tree_observer = cx.observe(&comparison_tree, |_, _, cx| cx.notify());
        Self {
            app,
            last_key: None,
            _commit_tree_observer,
            _comparison_tree_observer,
        }
    }

    pub(crate) fn sync(&mut self, key: u64, cx: &mut Context<Self>) {
        if self.last_key != Some(key) {
            self.last_key = Some(key);
            cx.notify();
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

/// Cached window titlebar isolated from workspace diff, tree, and input updates.
pub(crate) struct TitlebarView {
    app: WeakEntity<GitHunk>,
    active: Option<AppTabId>,
    last_key: Option<u64>,
}

impl TitlebarView {
    pub(crate) fn new(app: WeakEntity<GitHunk>) -> Self {
        Self {
            app,
            active: None,
            last_key: None,
        }
    }

    pub(crate) fn sync(&mut self, active: Option<AppTabId>, key: u64, cx: &mut Context<Self>) {
        if self.active != active || self.last_key != Some(key) {
            self.active = active;
            self.last_key = Some(key);
            cx.notify();
        }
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

fn cached_file_tree_labels(total: usize, reviewed_count: usize) -> std::rc::Rc<ui::FileTreeLabels> {
    use std::cell::RefCell;
    type FileTreeLabelsCacheEntry = (String, usize, usize, std::rc::Rc<ui::FileTreeLabels>);
    thread_local! {
        static CACHE: RefCell<Option<FileTreeLabelsCacheEntry>> =
            const { RefCell::new(None) };
    }
    let locale = rust_i18n::locale();
    CACHE.with(|cache| {
        if let Some((cached_locale, cached_total, cached_reviewed, labels)) =
            cache.borrow().as_ref()
            && cached_locale.as_str() == &*locale
            && *cached_total == total
            && *cached_reviewed == reviewed_count
        {
            return std::rc::Rc::clone(labels);
        }
        let labels = std::rc::Rc::new(ui::FileTreeLabels {
            changed_count: t!("files.changed_count", count = total).to_string(),
            reviewed: t!("files.reviewed", reviewed = reviewed_count, total = total).to_string(),
            refresh: t!("common.refresh").to_string(),
            list_view: t!("files.list_view").to_string(),
            tree_view: t!("files.tree_view").to_string(),
            expand_all: t!("files.expand_all").to_string(),
            collapse_all: t!("files.collapse_all").to_string(),
            discard_all: t!("files.discard_all").to_string(),
            unstaged: t!("files.unstaged").to_string(),
            staged: t!("files.staged").to_string(),
            conflicted: t!("files.conflicted").to_string(),
            resolved: t!("files.resolved").to_string(),
            empty_unstaged: t!("files.empty_unstaged").to_string(),
            empty_staged: t!("files.empty_staged").to_string(),
            empty_conflicted: t!("files.empty_conflicted").to_string(),
            empty_resolved: t!("files.empty_resolved").to_string(),
            conflict_accept_current: t!("conflict.accept_current").to_string(),
            conflict_accept_incoming: t!("conflict.accept_incoming").to_string(),
            conflict_use_worktree: t!("conflict.submodule_use_worktree").to_string(),
            stage_all: t!("files.stage_all").to_string(),
            unstage_all: t!("files.unstage_all").to_string(),
            open_file: t!("files.open_file").to_string(),
            stage: t!("diff.stage").to_string(),
            unstage: t!("diff.unstage").to_string(),
            discard_changes: t!("files.discard_changes").to_string(),
            ignore: t!("files.ignore").to_string(),
            ignore_file: std::rc::Rc::new(|name| t!("files.ignore_file", name = name).to_string()),
            ignore_ext: std::rc::Rc::new(|ext| t!("files.ignore_ext", ext = ext).to_string()),
            ignore_dir: std::rc::Rc::new(|dir| t!("files.ignore_dir", dir = dir).to_string()),
            stash_file: t!("files.stash_file").to_string(),
            open_default: t!("files.open_default").to_string(),
            show_in_finder: t!("files.show_in_finder").to_string(),
            copy_path: t!("files.copy_path").to_string(),
            create_patch: t!("files.create_patch").to_string(),
            delete_file: t!("files.delete_file").to_string(),
            stage_file: std::rc::Rc::new(|path| t!("files.stage_file", path = path).to_string()),
            unstage_file: std::rc::Rc::new(|path| {
                t!("files.unstage_file", path = path).to_string()
            }),
        });
        *cache.borrow_mut() = Some((
            locale.to_string(),
            total,
            reviewed_count,
            std::rc::Rc::clone(&labels),
        ));
        labels
    })
}

fn cached_repo_files_labels() -> std::rc::Rc<githunk_file_tree::RepoFilesLabels> {
    use std::cell::RefCell;
    thread_local! {
        static CACHE: RefCell<Option<(String, std::rc::Rc<githunk_file_tree::RepoFilesLabels>)>> =
            const { RefCell::new(None) };
    }
    let locale = rust_i18n::locale();
    CACHE.with(|cache| {
        if let Some((cached_locale, labels)) = cache.borrow().as_ref()
            && cached_locale.as_str() == &*locale
        {
            return std::rc::Rc::clone(labels);
        }
        let labels = std::rc::Rc::new(githunk_file_tree::RepoFilesLabels {
            title: t!("sidebar.repo_files_title").to_string(),
            search_placeholder: t!("sidebar.repo_files_search").to_string(),
            search_match_case: t!("diff.search_match_case").to_string(),
            search_whole_word: t!("diff.search_whole_word").to_string(),
            search_regex: t!("diff.search_regex").to_string(),
            empty_message: t!("sidebar.repo_files_empty").to_string(),
            refresh: t!("common.refresh").to_string(),
            list_view: t!("files.list_view").to_string(),
            tree_view: t!("files.tree_view").to_string(),
            expand_all: t!("files.expand_all").to_string(),
            collapse_all: t!("files.collapse_all").to_string(),
            open_default: t!("files.open_default").to_string(),
            show_in_finder: t!("files.show_in_finder").to_string(),
            copy_path: t!("files.copy_path").to_string(),
        });
        *cache.borrow_mut() = Some((locale.to_string(), std::rc::Rc::clone(&labels)));
        labels
    })
}

impl GitHunk {
    pub(crate) fn commit_menu_host(app: WeakEntity<Self>) -> ui::CommitMenuHost {
        ui::CommitMenuHost {
            is_scope_active: std::rc::Rc::new({
                let app = app.clone();
                move |tab_id, worktree, cx| {
                    app.upgrade().is_some_and(|app| {
                        app.read(cx).active_tab().is_some_and(|tab| {
                            let tab = tab.read(cx);
                            tab.id == tab_id && tab.active_worktree == worktree
                        })
                    })
                }
            }),
            commit_action_is_current: std::rc::Rc::new({
                let app = app.clone();
                move |tab_id, worktree, oid, cx| {
                    app.update(cx, |app, cx| {
                        app.commit_action_is_current(tab_id, worktree, oid, cx)
                    })
                    .unwrap_or(false)
                }
            }),
            custom_menu_commands: std::rc::Rc::new({
                let app = app.clone();
                move |cx| {
                    app.upgrade()
                        .map(|app| app.read(cx).custom_menu_commands())
                        .unwrap_or_default()
                }
            }),
            run_commit_operation: std::rc::Rc::new({
                let app = app.clone();
                move |tab, oid, action, cx| {
                    app.update(cx, |app, cx| app.run_commit_operation(tab, oid, action, cx))
                        .unwrap_or(false)
                }
            }),
            abort_rebase: std::rc::Rc::new({
                let app = app.clone();
                move |tab, cx| {
                    app.update(cx, |app, cx| app.abort_rebase(tab, cx)).ok();
                }
            }),
            continue_rebase: std::rc::Rc::new({
                let app = app.clone();
                move |tab, cx| {
                    app.update(cx, |app, cx| app.continue_rebase_tab(tab, cx))
                        .ok();
                }
            }),
            skip_rebase: std::rc::Rc::new({
                let app = app.clone();
                move |tab, cx| {
                    app.update(cx, |app, cx| app.skip_rebase_tab(tab, cx)).ok();
                }
            }),
            open_interactive_rebase: std::rc::Rc::new({
                let app = app.clone();
                move |tab, base_oid, window, cx| {
                    app.update(cx, |app, cx| {
                        app.open_interactive_rebase(tab, base_oid, window, cx)
                    })
                    .ok();
                }
            }),
            start_bisect_good: std::rc::Rc::new({
                let app = app.clone();
                move |tab, good_oid, cx| {
                    app.update(cx, |app, cx| app.start_bisect_good(tab, good_oid, cx))
                        .ok();
                }
            }),
            delete_tag: std::rc::Rc::new({
                let app = app.clone();
                move |tab, tag, cx| {
                    app.update(cx, |app, cx| app.delete_local_tag_tab(tab, tag, cx))
                        .ok();
                }
            }),
            delete_remote_tag: std::rc::Rc::new({
                let app = app.clone();
                move |tab, remote, tag, cx| {
                    app.update(cx, |app, cx| {
                        app.delete_remote_tag_tab(tab, remote, tag, cx)
                    })
                    .ok();
                }
            }),
            delete_tag_everywhere: std::rc::Rc::new({
                let app = app.clone();
                move |tab, remote, tag, cx| {
                    app.update(cx, |app, cx| {
                        app.delete_tag_everywhere_tab(tab, remote, tag, cx)
                    })
                    .ok();
                }
            }),
            append_commit_context_menu: std::rc::Rc::new({
                let app = app.clone();
                move |tab, commit, menu, cx| {
                    let mut menu_slot = Some(menu);
                    if let Ok(updated) = app.update(cx, |app, cx| {
                        app.commit_context_menu(tab, commit, menu_slot.take().unwrap(), cx)
                    }) {
                        updated
                    } else {
                        menu_slot.take().unwrap()
                    }
                }
            }),
            run_custom_command: std::rc::Rc::new({
                let app = app.clone();
                move |tab, command, oid, cx| {
                    app.update(cx, |app, cx| app.run_custom_command(tab, command, oid, cx))
                        .ok();
                }
            }),
            add_solo_targets: std::rc::Rc::new({
                let app = app.clone();
                move |tab, targets, cx| {
                    app.update(cx, |app, cx| app.add_solo_targets(tab, targets, cx))
                        .ok();
                }
            }),
            clear_history_visibility: std::rc::Rc::new({
                let app = app.clone();
                move |tab, cx| {
                    app.update(cx, |app, cx| app.clear_history_visibility(tab, cx))
                        .ok();
                }
            }),
            toggle_solo: std::rc::Rc::new({
                let app = app.clone();
                move |tab, target, cx| {
                    app.update(cx, |app, cx| app.toggle_solo(tab, target, cx))
                        .ok();
                }
            }),
            toggle_hide: std::rc::Rc::new(move |tab, target, cx| {
                app.update(cx, |app, cx| app.toggle_hide(tab, target, cx))
                    .ok();
            }),
        }
    }

    pub(crate) fn sidebar_host(app: WeakEntity<Self>) -> ui::sidebar::SidebarHost {
        let commit_menu_host = Self::commit_menu_host(app.clone());
        ui::sidebar::SidebarHost {
            is_scope_active: std::rc::Rc::new({
                let app = app.clone();
                move |tab_id, worktree, cx| {
                    app.upgrade().is_some_and(|app| {
                        app.read(cx).active_tab().is_some_and(|tab| {
                            let tab = tab.read(cx);
                            tab.id == tab_id && tab.active_worktree == worktree
                        })
                    })
                }
            }),
            on_clear_search: std::rc::Rc::new({
                let app = app.clone();
                move |window, cx| {
                    app.update(cx, |app, cx| app.clear_sidebar_search(window, cx))
                        .ok();
                }
            }),
            on_set_search_options: std::rc::Rc::new({
                let app = app.clone();
                move |options, cx| {
                    app.update(cx, |app, cx| {
                        if let Some(tab) = app.active_tab() {
                            tab.update(cx, |tab, cx| {
                                tab.set_sidebar_search_options(options);
                                cx.notify();
                            });
                            app.sidebar_view.update(cx, |_, cx| cx.notify());
                            cx.notify();
                        }
                    })
                    .ok();
                }
            }),
            on_notify: std::rc::Rc::new({
                let app = app.clone();
                move |cx| {
                    app.update(cx, |_, cx| cx.notify()).ok();
                }
            }),
            on_run_git_action: std::rc::Rc::new({
                let app = app.clone();
                move |tab, action, worktree, window, cx| {
                    app.update(cx, |app, cx| {
                        app.run_sidebar_git_action(tab, action, worktree, window, cx);
                    })
                    .ok();
                }
            }),
            on_switch_worktree: std::rc::Rc::new({
                let app = app.clone();
                move |tab_id, path, cx| {
                    app.update(cx, |app, cx| app.switch_worktree(tab_id, path, cx))
                        .ok();
                }
            }),
            on_reveal_commit: std::rc::Rc::new({
                let app = app.clone();
                move |tab_id, oid, cx| {
                    app.update(cx, |app, cx| app.reveal_sidebar_commit(tab_id, oid, cx))
                        .ok();
                }
            }),
            on_toggle_commit: std::rc::Rc::new({
                let app = app.clone();
                move |tab_id, oid, window, cx| {
                    app.update(cx, |app, cx| {
                        app.toggle_sidebar_commit(tab_id, oid, window, cx);
                    })
                    .ok();
                }
            }),
            on_enter_submodule: std::rc::Rc::new({
                let app = app.clone();
                move |tab_id, path, cx| {
                    app.update(cx, |app, cx| app.enter_submodule(tab_id, path, cx))
                        .ok();
                }
            }),
            on_open_repository: std::rc::Rc::new({
                let app = app.clone();
                move |path, cx| {
                    app.update(cx, |app, cx| app.open_repository(path, cx)).ok();
                }
            }),
            on_add_remote: std::rc::Rc::new({
                let app = app.clone();
                move |tab, name, fetch_url, push_url, cx| {
                    app.update(cx, |app, cx| {
                        app.add_remote(tab, name, fetch_url, push_url, cx);
                    })
                    .ok();
                }
            }),
            on_edit_remote: std::rc::Rc::new({
                let app = app.clone();
                move |tab, current_name, name, fetch_url, push_url, cx| {
                    app.update(cx, |app, cx| {
                        app.edit_remote(tab, current_name, name, fetch_url, push_url, cx);
                    })
                    .ok();
                }
            }),
            on_remove_remote: std::rc::Rc::new({
                let app = app.clone();
                move |tab, name, cx| {
                    app.update(cx, |app, cx| app.remove_remote(tab, name, cx))
                        .ok();
                }
            }),
            on_fetch_remote: std::rc::Rc::new({
                let app = app.clone();
                move |tab, name, cx| {
                    app.update(cx, |app, cx| app.fetch_remote(tab, name, cx))
                        .ok();
                }
            }),
            on_toggle_hide: std::rc::Rc::new({
                let app = app.clone();
                move |tab, target, cx| {
                    app.update(cx, |app, cx| app.toggle_hide(tab, target, cx))
                        .ok();
                }
            }),
            on_toggle_solo: std::rc::Rc::new({
                let app = app.clone();
                move |tab, target, cx| {
                    app.update(cx, |app, cx| app.toggle_solo(tab, target, cx))
                        .ok();
                }
            }),
            on_start_branch_review: std::rc::Rc::new({
                let app = app.clone();
                move |branch, compare_base, cx| {
                    let mode = if compare_base {
                        crate::app::review::BranchReviewMode::Base
                    } else {
                        crate::app::review::BranchReviewMode::Incremental
                    };
                    app.update(cx, |app, cx| app.start_branch_review(branch, mode, cx))
                        .ok();
                }
            }),
            on_clear_branch_bookmark: std::rc::Rc::new({
                let app = app.clone();
                move |branch, cx| {
                    app.update(cx, |app, cx| app.clear_branch_bookmark(branch, cx))
                        .ok();
                }
            }),
            commit_menu_host,
        }
    }
    fn image_view_callbacks(app: WeakEntity<Self>) -> ui::ImageViewCallbacks {
        ui::ImageViewCallbacks {
            on_zoom_in: std::rc::Rc::new({
                let app = app.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.zoom_in();
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_zoom_out: std::rc::Rc::new({
                let app = app.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.zoom_out();
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_reset: std::rc::Rc::new({
                let app = app.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.reset();
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_wheel_zoom: std::rc::Rc::new({
                let app = app.clone();
                move |delta_y, _, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.zoom_by_wheel(delta_y);
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_pinch_zoom: std::rc::Rc::new({
                let app = app.clone();
                move |delta, _, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.zoom_by_pinch(delta);
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_drag_start: std::rc::Rc::new({
                let app = app.clone();
                move |x, y, _, cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.image_view.start_drag(x, y);
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_drag_move: std::rc::Rc::new({
                let app = app.clone();
                move |x, y, _, cx| {
                    app.update(cx, |app, cx| {
                        if app.file_tree_diff.image_view.update_drag(x, y) {
                            cx.notify();
                        }
                    })
                    .ok();
                }
            }),
            on_drag_end: std::rc::Rc::new(move |_, cx| {
                app.update(cx, |app, cx| {
                    if app.file_tree_diff.image_view.end_drag() {
                        cx.notify();
                    }
                })
                .ok();
            }),
        }
    }

    fn prepare_code_search(
        &mut self,
        diff_state: &Entity<DiffState>,
        active_patch: Option<&str>,
        colors: gpui_kit::component::ThemeColor,
        cx: &mut Context<Self>,
    ) -> (
        Vec<gpui_kit::component::diff::DiffSpanHighlight>,
        Vec<gpui_kit::component::diff::DiffDecoration>,
        Vec<AnyElement>,
        bool,
    ) {
        let (diff_mode, selected_text, selected_side_hint, fp) = {
            let state = diff_state.read(cx);
            let diff_mode = if self.file_tree_diff.diff_blame_enabled {
                DiffMode::Unified
            } else {
                state.mode()
            };
            let selected_text = state.selected_text(cx);
            let selected_side_hint = state.selected_lines().map(|r| r.side());
            let fp = ui::files_fingerprint_fast(state.files(), active_patch);
            (diff_mode, selected_text, selected_side_hint, fp)
        };
        if self.search_inputs.diff_search.needs_sync(
            fp,
            diff_mode,
            &selected_text,
            selected_side_hint,
        ) {
            let diff_files = diff_state.read(cx).files().to_vec();
            self.search_inputs
                .diff_search
                .sync_for_files(fp, diff_mode, active_patch, &diff_files);
            self.search_inputs.diff_search.sync_selection_text(
                &selected_text,
                selected_side_hint,
                diff_mode,
                &diff_files,
            );
        }
        self.build_code_search_overlays(diff_mode, colors, cx)
    }

    pub(crate) fn build_code_search_overlays(
        &mut self,
        diff_mode: DiffMode,
        colors: gpui_kit::component::ThemeColor,
        cx: &mut Context<Self>,
    ) -> (
        Vec<gpui_kit::component::diff::DiffSpanHighlight>,
        Vec<gpui_kit::component::diff::DiffDecoration>,
        Vec<AnyElement>,
        bool,
    ) {
        let (spans, decos) = self.search_inputs.diff_search.build_highlights(colors);
        let (has_left, has_right) = self.search_inputs.diff_search.available_sides();
        let app_weak = cx.weak_entity();
        let overlays = ui::render_diff_search_overlays(
            ui::DiffSearchOverlayProps {
                split_mode: diff_mode == DiffMode::Split,
                has_left,
                has_right,
                left: ui::DiffSearchPaneProps {
                    open: self.search_inputs.diff_search.left.open,
                    input: self.search_inputs.diff_search_left_input.clone(),
                    options: self.search_inputs.diff_search.left.options,
                    match_count: self.search_inputs.diff_search.left.matches.len(),
                    active_index: self.search_inputs.diff_search.left.active_index,
                    regex_error: self.search_inputs.diff_search.left.regex_error.clone(),
                },
                right: ui::DiffSearchPaneProps {
                    open: self.search_inputs.diff_search.right.open,
                    input: self.search_inputs.diff_search_right_input.clone(),
                    options: self.search_inputs.diff_search.right.options,
                    match_count: self.search_inputs.diff_search.right.matches.len(),
                    active_index: self.search_inputs.diff_search.right.active_index,
                    regex_error: self.search_inputs.diff_search.right.regex_error.clone(),
                },
            },
            ui::DiffSearchBarCallbacks {
                on_toggle_case_sensitive: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_search_case(side, cx))
                            .ok();
                    }
                }),
                on_toggle_whole_word: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_search_word(side, cx))
                            .ok();
                    }
                }),
                on_toggle_regex: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_search_regex(side, cx))
                            .ok();
                    }
                }),
                on_step: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, forward, _, cx| {
                        app.update(cx, |app, cx| app.step_diff_search_side(side, forward, cx))
                            .ok();
                    }
                }),
                on_close: std::rc::Rc::new(move |side, window, cx| {
                    app_weak
                        .update(cx, |app, cx| app.close_diff_search_side(side, window, cx))
                        .ok();
                }),
            },
            colors,
        );
        (
            spans,
            decos,
            overlays,
            self.search_inputs.diff_search.is_any_open(),
        )
    }

    fn code_pointer_callbacks(
        app_weak: gpui_kit::WeakEntity<Self>,
        on_context_menu: Option<ui::DiffCodeContextMenuCallback>,
    ) -> ui::CodePointerCallbacks {
        ui::CodePointerCallbacks {
            on_line_hover: std::rc::Rc::new({
                let app = app_weak.clone();
                move |pos, _, cx| {
                    let pos = pos.cloned();
                    app.update(cx, |app, _| app.record_diff_line_hover(pos.as_ref()))
                        .ok();
                }
            }),
            on_hover_exit: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    app.update(cx, |app, _| app.clear_hovered_code_line()).ok();
                }
            }),
            on_mouse_down: std::rc::Rc::new({
                let app = app_weak.clone();
                move |shift, _, cx| {
                    app.update(cx, |app, _| app.begin_code_text_drag(shift))
                        .ok();
                }
            }),
            on_mouse_up: std::rc::Rc::new(move |released_inside, window, cx| {
                app_weak
                    .update(cx, |app, cx| {
                        app.end_code_text_drag(released_inside, window, cx)
                    })
                    .ok();
            }),
            on_context_menu,
        }
    }

    pub(crate) fn render_workspace_center(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let center_view = self
            .active_tab()
            .map(|tab| tab.read(cx).center_view())
            .unwrap_or(CenterView::Graph);
        match center_view {
            CenterView::Graph => {
                let Some(tab) = self.active_tab() else {
                    return div().into_any_element();
                };
                let author_filter = ui::author_filter_control(
                    ui::AuthorFilterStore {
                        comboboxes: &mut self.search_inputs.commit_author_filter_comboboxes,
                        subscriptions: &mut self.search_inputs.commit_author_filter_subscriptions,
                        authors: &mut self.search_inputs.commit_author_filter_authors,
                    },
                    cx,
                    window,
                    tab.clone(),
                    |app, scope, values, cx| {
                        app.set_commit_author_filter_for_scope(scope, values, cx);
                    },
                );
                let app_weak = cx.weak_entity();
                let sidebar_host = self.sidebar_host.clone();
                let body_host = ui::CommitGraphBodyHost {
                    is_resizing: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |cx| {
                            cx.has_active_drag()
                                && app.upgrade().is_some_and(|app| {
                                    app.read(cx).graph_ui.commit_graph_resize_origin.is_some()
                                })
                        }
                    }),
                    on_select_working_tree: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |cx| {
                            app.update(cx, |app, cx| app.select_working_tree(cx)).ok();
                        }
                    }),
                    on_toggle_working_tree_selection: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |window, cx| {
                            app.update(cx, |app, cx| {
                                app.toggle_working_tree_selection(window, cx);
                            })
                            .ok();
                        }
                    }),
                    on_checkout_local_branch: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |branch, cx| {
                            app.update(cx, |app, cx| app.checkout_local_branch_ref(branch, cx))
                                .ok();
                        }
                    }),
                    on_checkout_remote_branch: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |remote_branch, window, cx| {
                            app.update(cx, |app, cx| {
                                app.checkout_remote_branch_ref(remote_branch, window, cx);
                            })
                            .ok();
                        }
                    }),
                    on_toggle_commit_selection: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |oid, window, cx| {
                            app.update(cx, |app, cx| {
                                app.toggle_commit_selection(oid, window, cx);
                            })
                            .ok();
                        }
                    }),
                    on_select_commit: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |oid, cx| {
                            app.update(cx, |app, cx| app.select_commit(oid, cx)).ok();
                        }
                    }),
                    on_scroll_offset_y: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |offset_y, cx| {
                            app.update(cx, |app, cx| {
                                app.on_commit_graph_scrolled(offset_y, cx);
                            })
                            .ok();
                        }
                    }),
                    on_stash_changes: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |cx| {
                            app.update(cx, |app, cx| app.stash_changes(false, cx)).ok();
                        }
                    }),
                    on_stage_all: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |cx| {
                            app.update(cx, |app, cx| app.stage_all(cx)).ok();
                        }
                    }),
                    on_unstage_all: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |cx| {
                            app.update(cx, |app, cx| app.unstage_all(cx)).ok();
                        }
                    }),
                    on_discard_all: std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |window, cx| {
                            app.update(cx, |app, cx| app.confirm_discard_all(window, cx))
                                .ok();
                        }
                    }),
                    sidebar_host,
                };
                let body_view = self.graph_ui.commit_graph_view.clone();
                let scroll_handle = self.graph_ui.commit_graph_scroll.clone();
                let horizontal_scroll = self.graph_ui.commit_graph_horizontal_scroll.clone();
                let column_widths = self.graph_ui.commit_graph_column_widths;
                let column_order = self.graph_ui.commit_graph_column_order;
                let hidden_columns = self.graph_ui.commit_graph_hidden_columns.clone();
                let column_drag_indicator = self.graph_ui.commit_graph_column_drag_indicator;
                let is_resizing =
                    self.graph_ui.commit_graph_resize_origin.is_some() && cx.has_active_drag();
                let commit_search_input = self.search_inputs.commit_search_input.clone();
                let commit_search_open = self.search_inputs.commit_search_open;
                let bisect_banner = self.render_bisect_banner(&tab, cx);
                let scroll_tab = tab.clone();
                let rendered = ui::render_commit_graph(
                    ui::CommitGraphProps {
                        tab,
                        body_view,
                        scroll_handle,
                        horizontal_scroll,
                        column_widths,
                        column_order,
                        hidden_columns: &hidden_columns,
                        column_drag_indicator,
                        is_resizing,
                        row_height: &mut self.graph_ui.commit_graph_row_height,
                        lane_step: &mut self.graph_ui.commit_graph_lane_step,
                        offset_y: &mut self.graph_ui.commit_graph_offset_y,
                        commit_search_input: &commit_search_input,
                        commit_search_open,
                        author_filter,
                        bisect_banner,
                    },
                    ui::CommitGraphCallbacks {
                        body_host,
                        on_start_resize: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |x, column, cx| {
                                app.update(cx, |app, cx| {
                                    app.graph_ui.commit_graph_resize_origin =
                                        Some((x, column, app.graph_ui.commit_graph_column_widths));
                                    cx.notify();
                                })
                                .ok();
                            }
                        }),
                        on_drag_resize: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |position_x, cx| {
                                app.update(cx, |app, cx| {
                                    let Some((start_x, column, start_widths)) =
                                        app.graph_ui.commit_graph_resize_origin
                                    else {
                                        return;
                                    };
                                    let visible = app.graph_ui.visible_columns();
                                    let available_width = ui::available_table_width_for(
                                        f32::from(
                                            app.graph_ui.commit_graph_scroll.bounds().size.width,
                                        ),
                                        visible.len(),
                                    );
                                    app.graph_ui.commit_graph_column_widths =
                                        ui::resize_column_widths_for(
                                            start_widths,
                                            &visible,
                                            column,
                                            f32::from(position_x - px(start_x)),
                                            available_width,
                                        );
                                    cx.notify();
                                })
                                .ok();
                            }
                        }),
                        on_end_resize: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |cx| {
                                app.update(cx, |app, cx| {
                                    if app.graph_ui.commit_graph_resize_origin.take().is_some() {
                                        app.settings_form.settings.commit_graph_column_widths =
                                            Some(app.graph_ui.commit_graph_column_widths);
                                        app.save_settings();
                                        cx.notify();
                                    }
                                })
                                .ok();
                            }
                        }),
                        on_reset_column_width: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |column, cx| {
                                app.update(cx, |app, cx| {
                                    let visible = app.graph_ui.visible_columns();
                                    let available_width = ui::available_table_width_for(
                                        f32::from(
                                            app.graph_ui.commit_graph_scroll.bounds().size.width,
                                        ),
                                        visible.len(),
                                    );
                                    app.graph_ui.commit_graph_column_widths =
                                        ui::reset_column_widths_for(
                                            app.graph_ui.commit_graph_column_widths,
                                            &visible,
                                            column,
                                            available_width,
                                        );
                                    app.settings_form.settings.commit_graph_column_widths =
                                        Some(app.graph_ui.commit_graph_column_widths);
                                    app.save_settings();
                                    cx.notify();
                                })
                                .ok();
                            }
                        }),
                        on_drag_column_move: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |indicator, cx| {
                                app.update(cx, |app, cx| {
                                    app.set_commit_graph_column_drag_indicator(indicator, cx);
                                })
                                .ok();
                            }
                        }),
                        on_drop_column: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |dragged, target, cx| {
                                app.update(cx, |app, cx| {
                                    app.drop_commit_graph_column(dragged, target, cx);
                                })
                                .ok();
                            }
                        }),
                        on_toggle_column_visibility: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |column, cx| {
                                app.update(cx, |app, cx| {
                                    app.toggle_commit_graph_column_visibility(column, cx);
                                })
                                .ok();
                            }
                        }),
                        on_reset_columns: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |cx| {
                                app.update(cx, |app, cx| {
                                    app.reset_commit_graph_columns(cx);
                                })
                                .ok();
                            }
                        }),
                        on_scroll_to_top: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |cx| {
                                app.update(cx, |app, cx| {
                                    app.handle_commit_graph_header_double_click(cx);
                                })
                                .ok();
                            }
                        }),
                        on_step_search: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |forward, cx| {
                                app.update(cx, |app, cx| app.step_commit_search(forward, cx))
                                    .ok();
                            }
                        }),
                        on_set_search_options: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |options, cx| {
                                app.update(cx, |app, cx| {
                                    app.set_commit_search_options(options, cx);
                                })
                                .ok();
                            }
                        }),
                        on_clear_search: std::rc::Rc::new({
                            let app = app_weak.clone();
                            move |window, cx| {
                                app.update(cx, |app, cx| app.clear_commit_search(window, cx))
                                    .ok();
                            }
                        }),
                        on_clear_visibility: std::rc::Rc::new(move |cx| {
                            app_weak
                                .update(cx, |app, cx| {
                                    if let Some(tab) = app.active_tab() {
                                        app.clear_history_visibility(&tab, cx);
                                    }
                                })
                                .ok();
                        }),
                    },
                    window,
                    cx,
                )
                .into_any_element();
                let should_defer_expand = self.graph_ui.commit_graph_offset_y > 0.0 && {
                    let tab_ref = scroll_tab.read(cx);
                    !tab_ref.history_loading()
                        && tab_ref.history_is_truncated()
                        && self.is_commit_graph_near_bottom(
                            tab_ref,
                            self.graph_ui.commit_graph_offset_y,
                        )
                };
                if should_defer_expand {
                    let app = cx.weak_entity();
                    cx.defer(move |cx| {
                        app.update(cx, |app, cx| {
                            app.maybe_expand_history_for_scroll(cx);
                        })
                        .ok();
                    });
                }
                rendered
            }
            CenterView::Diff => {
                let Some(tab) = self.active_tab() else {
                    return div().into_any_element();
                };
                let target = tab.read(cx).active_diff_target();
                let is_worktree = matches!(target, Some(ActiveDiff::Worktree { .. }));
                let change = match target.as_ref() {
                    Some(ActiveDiff::Worktree { .. }) => tab.read(cx).selected_change().cloned(),
                    _ => None,
                };
                let (tab_id, active_diff, worktree) = {
                    let tab_ref = tab.read(cx);
                    let active_diff = match target.as_ref() {
                        Some(ActiveDiff::Comparison { .. }) => tab_ref.comparison_diff().cloned(),
                        _ => tab_ref.diff().cloned(),
                    };
                    (tab_ref.id, active_diff, tab_ref.active_worktree.clone())
                };
                let diff_state = match target.as_ref() {
                    Some(ActiveDiff::Comparison { comparison, path }) => {
                        self.comparison_diff_state(&tab, *comparison, path, cx)
                    }
                    _ => self.diff_state(&tab, cx),
                };
                if let Some(img_diff) = active_diff.as_ref().and_then(|d| d.image.as_ref()) {
                    self.file_tree_diff
                        .image_view
                        .sync_key(ui::image_view_key_for_diff(img_diff));
                }
                let change_is_conflict = change.as_ref().is_some_and(|c| c.is_conflict());
                let is_submodule_diff = active_diff.as_ref().is_some_and(|d| d.submodule.is_some());
                let is_text_conflict = is_worktree && change_is_conflict && !is_submodule_diff;
                if is_text_conflict && let Some(diff) = active_diff.as_ref() {
                    self.sync_conflict_editor_state(tab_id, &worktree, diff, window, cx);
                }
                let conflict_result_textarea =
                    is_text_conflict.then(|| self.ensure_conflict_result_textarea(window, cx));
                let key = self.diff_center_cache_key(&tab, &diff_state, window, cx);
                let search_left = self.search_inputs.diff_search_left_input.clone();
                let search_right = self.search_inputs.diff_search_right_input.clone();
                let review_comment = self.review.comment_input.clone();
                let view = self.file_tree_diff.diff_center_view.clone();
                view.update(cx, |view, cx| {
                    view.sync(
                        key,
                        diff_state,
                        conflict_result_textarea,
                        search_left,
                        search_right,
                        review_comment,
                        cx,
                    );
                });
                view.cached(gpui_kit::StyleRefinement::default().size_full())
                    .into_any_element()
            }
            CenterView::FilePreview => {
                let Some(tab) = self.active_tab() else {
                    return div().into_any_element();
                };
                if let Some(githunk_git_core::RepoFilePreviewContent::Image(side)) =
                    tab.read(cx).file_preview().map(|p| &p.content)
                {
                    self.file_tree_diff
                        .image_view
                        .sync_key(ui::image_view_key_for_side(side));
                }
                let preview_editor = self.sync_file_preview_editor_state(window, cx);
                let diff_state = self.file_tree_diff.empty_diff_state.clone();
                let key =
                    self.file_preview_center_cache_key(&tab, preview_editor.as_ref(), window, cx);
                let search_left = self.search_inputs.diff_search_left_input.clone();
                let search_right = self.search_inputs.diff_search_right_input.clone();
                let view = self.file_tree_diff.diff_center_view.clone();
                view.update(cx, |view, cx| {
                    view.sync(
                        key,
                        diff_state,
                        preview_editor,
                        search_left,
                        search_right,
                        None,
                        cx,
                    );
                });
                view.cached(gpui_kit::StyleRefinement::default().size_full())
                    .into_any_element()
            }
        }
    }

    fn render_file_preview_center_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let (path, preview, error) = {
            let tab_ref = tab.read(cx);
            (
                tab_ref.file_preview_path().map(Path::to_path_buf),
                tab_ref.file_preview().cloned(),
                tab_ref.error.clone(),
            )
        };
        let markdown_rendered = self.file_tree_diff.diff_markdown_preview;
        let editor_state = self.file_tree_diff.file_preview_editor.clone();
        let empty_diff_state = self.file_tree_diff.empty_diff_state.clone();
        let colors = cx.theme().colors;
        let showing_text_source = preview.as_ref().is_some_and(|p| {
            matches!(
                p.content,
                githunk_git_core::RepoFilePreviewContent::Text { is_markdown, .. }
                    if !(is_markdown && markdown_rendered)
            )
        });
        let blame_enabled = self.file_tree_diff.diff_blame_enabled;
        if let Some(githunk_git_core::RepoFilePreviewContent::Image(side)) =
            preview.as_ref().map(|p| &p.content)
        {
            self.file_tree_diff
                .image_view
                .sync_key(ui::image_view_key_for_side(side));
        }
        let (span_highlights, mut decorations, search_overlays, search_open) =
            if showing_text_source && blame_enabled {
                self.prepare_code_search(&empty_diff_state, None, colors, cx)
            } else {
                (Vec::new(), Vec::new(), Vec::new(), false)
            };
        if showing_text_source
            && blame_enabled
            && let Some(cursor) = self.active_code_cursor(cx)
            && let Some(active_line_bg) = cx.theme().highlight_theme.style.editor_active_line
        {
            decorations.insert(
                0,
                DiffDecoration::new(DiffLineRange::new(
                    cursor.path().clone(),
                    cursor.side(),
                    cursor.line(),
                    cursor.line(),
                ))
                .with_background(active_line_bg),
            );
        }
        let selected_range = if showing_text_source {
            if blame_enabled {
                self.active_code_selection_range(cx)
            } else {
                path.as_ref().and_then(|p| {
                    self.file_preview_selected_line_range(&p.display().to_string(), cx)
                })
            }
        } else {
            None
        };
        let image_view = self.file_tree_diff.image_view.clone();
        let app_weak = cx.weak_entity();
        ui::render_file_preview(
            ui::FilePreviewProps {
                path: path.as_deref(),
                preview: preview.as_ref(),
                error: error.as_deref(),
                markdown_rendered,
                editor_state,
                search_open,
                span_highlights,
                decorations,
                selected_range,
                search_overlays,
                image_view: &image_view,
                blame: Some(self.blame_view_layer(cx)),
                file_history: Some(self.file_history_view_layer(cx)),
            },
            ui::FilePreviewCallbacks {
                on_toggle_markdown_rendered: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_markdown_preview(cx))
                            .ok();
                    }
                }),
                on_toggle_search: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, window, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_search(window, cx))
                            .ok();
                    }
                }),
                pointer: Self::code_pointer_callbacks(
                    app_weak.clone(),
                    Some(std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |menu, window, cx| {
                            let Some(app) = app.upgrade() else {
                                return menu;
                            };
                            app.update(cx, |app, cx| {
                                app.build_preview_context_menu(menu, window, cx)
                            })
                        }
                    })),
                ),
                on_copy_path: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |path, _, cx| {
                        app.update(cx, |app, cx| app.copy_worktree_path(path, cx))
                            .ok();
                    }
                }),
                on_open_default: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |path, _, cx| {
                        app.update(cx, |app, cx| {
                            app.open_worktree_path_default(path, false, cx)
                        })
                        .ok();
                    }
                }),
                on_close: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.show_graph(cx)).ok();
                    }
                }),
                image_view: Self::image_view_callbacks(app_weak),
                on_request_redraw: Some(self.diff_center_redraw_callback()),
            },
            cx,
        )
        .into_any_element()
    }

    fn commit_detail_callbacks(&self, cx: &Context<Self>) -> ui::CommitDetailCallbacks {
        let app_weak = cx.weak_entity();
        ui::CommitDetailCallbacks {
            on_select_commit_path: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, _, cx| {
                    app.update(cx, |app, cx| app.select_commit_path(path, cx))
                        .ok();
                }
            }),
            on_select_comparison_path: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, _, cx| {
                    app.update(cx, |app, cx| app.select_comparison_path(path, cx))
                        .ok();
                }
            }),
            on_open_default: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, cx| {
                    app.update(cx, |app, cx| {
                        app.open_worktree_path_default(path, false, cx)
                    })
                    .ok();
                }
            }),
            on_show_in_finder: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, cx| {
                    app.update(cx, |app, cx| app.open_worktree_path_default(path, true, cx))
                        .ok();
                }
            }),
            on_copy_path: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, cx| {
                    app.update(cx, |app, cx| app.copy_worktree_path(path, cx))
                        .ok();
                }
            }),
            on_swap_comparison: std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| app.swap_comparison(cx)).ok();
                }
            }),
            on_set_file_tree_view: std::rc::Rc::new({
                let app = app_weak.clone();
                move |view, cx| {
                    app.update(cx, |app, cx| app.set_commit_file_tree_view(view, cx))
                        .ok();
                }
            }),
            on_set_all_expanded: std::rc::Rc::new({
                let app = app_weak.clone();
                move |expanded, cx| {
                    app.update(cx, |app, cx| {
                        app.set_all_commit_file_items_expanded(expanded, cx)
                    })
                    .ok();
                }
            }),
            on_toggle_commits_collapsed: std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.cd_commits_collapsed =
                            !app.file_tree_diff.cd_commits_collapsed;
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_toggle_files_collapsed: std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.commit_files_collapsed =
                            !app.file_tree_diff.commit_files_collapsed;
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_close: std::rc::Rc::new(move |cx| {
                app_weak
                    .update(cx, |app, cx| app.select_working_tree(cx))
                    .ok();
            }),
        }
    }

    fn commit_detail_files_cache_key(&self, tab: &Entity<RepoTab>, cx: &App) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let tab_ref = tab.read(cx);
        tab_ref.id.hash(&mut h);
        tab_ref.active_worktree.hash(&mut h);
        if let Some(target) = tab_ref.comparison_target() {
            1u8.hash(&mut h);
            target.hash(&mut h);
            let files = tab_ref.comparison_files(target).unwrap_or_default();
            (files.as_ptr() as usize).hash(&mut h);
            files.len().hash(&mut h);
            tab_ref.comparison_files_loading(target).hash(&mut h);
        } else if let Some(oid) = tab_ref.selected_commit() {
            2u8.hash(&mut h);
            oid.hash(&mut h);
            let files = tab_ref.commit_files(oid).unwrap_or_default();
            (files.as_ptr() as usize).hash(&mut h);
            files.len().hash(&mut h);
            tab_ref.commit_files_loading(oid).hash(&mut h);
        } else {
            0u8.hash(&mut h);
        }
        std::mem::discriminant(&self.file_tree_diff.commit_file_tree_view).hash(&mut h);
        (Arc::as_ptr(&self.file_tree_diff.commit_files_statuses) as usize).hash(&mut h);
        self.file_tree_diff.commit_files_statuses.len().hash(&mut h);
        let theme = cx.theme();
        std::mem::discriminant(&theme.mode).hash(&mut h);
        theme.colors.primary.h.to_bits().hash(&mut h);
        theme.colors.primary.s.to_bits().hash(&mut h);
        theme.colors.primary.l.to_bits().hash(&mut h);
        theme.colors.sidebar.l.to_bits().hash(&mut h);
        crate::i18n::current().hash(&mut h);
        current_ui_zoom(cx).to_bits().hash(&mut h);
        h.finish()
    }

    pub(crate) fn render_commit_detail_files_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().size_full().into_any_element();
        };
        let callbacks = self.commit_detail_callbacks(cx);
        ui::render_commit_detail_files_body(
            &tab,
            self.file_tree_diff.commit_file_tree.clone(),
            self.file_tree_diff.comparison_file_tree.clone(),
            Arc::clone(&self.file_tree_diff.commit_files_statuses),
            &callbacks,
            cx,
        )
    }

    fn render_active_commit_detail(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let files_key = self.commit_detail_files_cache_key(&tab, cx);
        let files_view = self.file_tree_diff.commit_detail_files_view.clone();
        files_view.update(cx, |view, cx| view.sync(files_key, cx));
        let files_body = files_view
            .cached(gpui_kit::StyleRefinement::default().size_full())
            .into_any_element();
        let callbacks = self.commit_detail_callbacks(cx);
        ui::render_commit_detail(
            ui::CommitDetailProps {
                tab,
                commit_file_tree: self.file_tree_diff.commit_file_tree.clone(),
                comparison_file_tree: self.file_tree_diff.comparison_file_tree.clone(),
                file_tree_view: self.file_tree_diff.commit_file_tree_view,
                file_statuses: Arc::clone(&self.file_tree_diff.commit_files_statuses),
                all_expanded: self.file_tree_diff.commit_files_all_expanded,
                commits_collapsed: self.file_tree_diff.cd_commits_collapsed,
                files_collapsed: self.file_tree_diff.commit_files_collapsed,
                review_collapsed: self.commit_box_collapsed,
                pane_stack: self.file_tree_diff.cd_pane_stack.clone(),
                review_pane: self.render_review_bar_pane_parts(cx),
                files_body_override: Some(files_body),
            },
            callbacks,
            cx,
        )
        .into_any_element()
    }

    fn diff_center_cache_key(
        &self,
        tab: &Entity<RepoTab>,
        diff_state: &Entity<DiffState>,
        window: &Window,
        cx: &App,
    ) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        0u8.hash(&mut h);

        let tab_ref = tab.read(cx);
        tab_ref.id.hash(&mut h);
        tab_ref.active_worktree.hash(&mut h);
        let target = tab_ref.active_diff_target();
        target.hash(&mut h);
        tab_ref.diff().is_some().hash(&mut h);
        tab_ref.error.hash(&mut h);
        tab_ref.busy.is_some().hash(&mut h);
        tab_ref
            .active_toolbar_op
            .map(|op| std::mem::discriminant(&op))
            .hash(&mut h);
        if let Some(path) = target.as_ref().map(|t| t.path()) {
            tab_ref.is_viewed(path).hash(&mut h);
        }
        let active_diff = match target.as_ref() {
            Some(ActiveDiff::Comparison { .. }) => tab_ref.comparison_diff(),
            _ => tab_ref.diff(),
        };
        if let Some(diff) = active_diff {
            diff.path.hash(&mut h);
            diff.added.hash(&mut h);
            diff.removed.hash(&mut h);
            (Arc::as_ptr(&diff.patch) as usize).hash(&mut h);
            diff.patch.len().hash(&mut h);
            (Arc::as_ptr(&diff.full_patch) as usize).hash(&mut h);
            diff.full_patch.len().hash(&mut h);
            diff.submodule.is_some().hash(&mut h);
            if let Some(sub) = &diff.submodule {
                sub.before_oid.hash(&mut h);
                sub.after_oid.hash(&mut h);
                sub.dirty.hash(&mut h);
                tab_ref
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| s.submodules.iter().any(|p| p == &diff.path))
                    .hash(&mut h);
            }
            diff.image
                .as_ref()
                .map(ui::image_view_key_for_diff)
                .hash(&mut h);
            diff.markdown_preview
                .as_ref()
                .map(|m| (Arc::as_ptr(m) as usize, m.len()))
                .hash(&mut h);
            diff.markdown_before
                .as_ref()
                .map(|m| (Arc::as_ptr(m) as usize, m.len()))
                .hash(&mut h);
        } else {
            0u8.hash(&mut h);
        }
        if matches!(target, Some(ActiveDiff::Worktree { .. })) {
            if let Some(change) = tab_ref.selected_change() {
                change.path.hash(&mut h);
                change
                    .staged
                    .map(|k| std::mem::discriminant(&k))
                    .hash(&mut h);
                change
                    .unstaged
                    .map(|k| std::mem::discriminant(&k))
                    .hash(&mut h);
                change.is_conflict().hash(&mut h);
            }
            tab_ref
                .changes()
                .iter()
                .filter(|c| c.is_conflict())
                .count()
                .hash(&mut h);
        }
        let ds = diff_state.read(cx);
        diff_state.entity_id().hash(&mut h);
        ds.files().len().hash(&mut h);
        std::mem::discriminant(&ds.mode()).hash(&mut h);
        if let Some(sel) = ds.selected_lines() {
            sel.path().hash(&mut h);
            std::mem::discriminant(&sel.side()).hash(&mut h);
            sel.start().hash(&mut h);
            sel.end().hash(&mut h);
        }

        let ftd = &self.file_tree_diff;
        std::mem::discriminant(&ftd.diff_mode).hash(&mut h);
        ftd.active_hunk_index.hash(&mut h);
        ftd.diff_markdown_preview.hash(&mut h);
        ftd.diff_split_ratio.to_bits().hash(&mut h);
        ftd.diff_full_context.hash(&mut h);
        std::mem::discriminant(&ftd.diff_inline_mode).hash(&mut h);
        ftd.diff_blame_enabled.hash(&mut h);
        ftd.blame_expanded_line.hash(&mut h);
        ftd.blame_rev_override.hash(&mut h);
        ftd.blame_rev_stack.len().hash(&mut h);
        if ftd.diff_blame_enabled
            && let Some(key) = self.active_blame_key(cx)
        {
            match ftd.blame_cache.peek(&key) {
                None => 0u8.hash(&mut h),
                Some(BlameCacheEntry::Loading) => 1u8.hash(&mut h),
                Some(BlameCacheEntry::Loaded(b)) => {
                    2u8.hash(&mut h);
                    (Arc::as_ptr(b) as usize).hash(&mut h);
                }
                Some(BlameCacheEntry::Failed(err)) => {
                    3u8.hash(&mut h);
                    err.hash(&mut h);
                }
            }
        }
        ftd.file_history_open.hash(&mut h);
        ftd.file_history_range.hash(&mut h);
        ftd.file_history_expanded_oid.hash(&mut h);
        if ftd.file_history_open
            && let Some(key) = self.active_file_history_key(cx)
        {
            match ftd.file_history_cache.peek(&key) {
                None => 0u8.hash(&mut h),
                Some(FileHistoryCacheEntry::Loading) => 1u8.hash(&mut h),
                Some(FileHistoryCacheEntry::Loaded(list)) => {
                    2u8.hash(&mut h);
                    (Arc::as_ptr(list) as usize).hash(&mut h);
                }
                Some(FileHistoryCacheEntry::Failed(err)) => {
                    3u8.hash(&mut h);
                    err.hash(&mut h);
                }
            }
        }
        ftd.image_view.zoom.to_bits().hash(&mut h);
        ftd.image_view.pan_x.to_bits().hash(&mut h);
        ftd.image_view.pan_y.to_bits().hash(&mut h);
        ftd.image_view.is_dragging().hash(&mut h);
        ftd.image_view.key.hash(&mut h);

        std::mem::discriminant(&ftd.conflict_view_mode).hash(&mut h);
        ftd.conflict_show_base.hash(&mut h);
        ftd.conflict_inline_editing.hash(&mut h);
        ftd.conflict_model_key.hash(&mut h);
        if let Some(model) = ftd.conflict_model.as_ref() {
            model.id.hash(&mut h);
            model.active_hunk.hash(&mut h);
            model.is_ready_to_save().hash(&mut h);
            model.can_undo().hash(&mut h);
            model.can_redo().hash(&mut h);
            model
                .manual_override
                .as_ref()
                .map(|s| (s.len(), s.as_ptr() as usize))
                .hash(&mut h);
            for seg in &model.segments {
                if let ui::ConflictSegment::Conflict(hunk) = seg {
                    std::mem::discriminant(&hunk.choice).hash(&mut h);
                }
            }
        }
        ftd.conflict_result_textarea
            .as_ref()
            .map(Entity::entity_id)
            .hash(&mut h);
        self.active_code_cursor(cx).hash(&mut h);
        ftd.code_text_dragging.hash(&mut h);
        ftd.code_text_drag_anchor.hash(&mut h);
        ftd.code_text_drag_focus.hash(&mut h);

        let ds_search = &self.search_inputs.diff_search;
        for side in [&ds_search.left, &ds_search.right] {
            side.open.hash(&mut h);
            side.query.hash(&mut h);
            side.options.case_sensitive.hash(&mut h);
            side.options.whole_word.hash(&mut h);
            side.options.regex.hash(&mut h);
            side.matches.len().hash(&mut h);
            side.active_index.hash(&mut h);
            side.regex_error.hash(&mut h);
        }
        ds_search.selection_term.hash(&mut h);
        ds_search
            .selection_side
            .map(|s| std::mem::discriminant(&s))
            .hash(&mut h);
        ds_search.multi_selected.len().hash(&mut h);
        ds_search.multi_cursor.hash(&mut h);

        self.review.annotations_visible.hash(&mut h);
        if let Some(pop) = self.review.active_popover.as_ref() {
            pop.anchor.hash(&mut h);
            std::mem::discriminant(&pop.mode).hash(&mut h);
        }
        if let Some(pending) = self.review.pending.as_ref() {
            pending.path.hash(&mut h);
            pending.side.hash(&mut h);
            pending.start_line.hash(&mut h);
            pending.end_line.hash(&mut h);
        }
        std::mem::discriminant(&self.review.pending_severity).hash(&mut h);
        std::mem::discriminant(&self.review.pending_category).hash(&mut h);
        self.review.editing_comment_id.hash(&mut h);
        self.review
            .comment_input
            .as_ref()
            .map(Entity::entity_id)
            .hash(&mut h);
        if let Some(ctx) = self.review_context(cx) {
            ctx.key.hash(&mut h);
            if let Some(draft) = self.review.drafts.get(&ctx.key) {
                draft.comments.len().hash(&mut h);
                for c in &draft.comments {
                    c.id.hash(&mut h);
                    c.resolved.hash(&mut h);
                    std::mem::discriminant(&c.severity).hash(&mut h);
                    std::mem::discriminant(&c.category).hash(&mut h);
                    c.body.hash(&mut h);
                    c.start_line.hash(&mut h);
                    c.end_line.hash(&mut h);
                }
            }
        }

        let theme = cx.theme();
        std::mem::discriminant(&theme.mode).hash(&mut h);
        theme.colors.primary.h.to_bits().hash(&mut h);
        theme.colors.primary.s.to_bits().hash(&mut h);
        theme.colors.primary.l.to_bits().hash(&mut h);
        theme.colors.background.l.to_bits().hash(&mut h);
        crate::i18n::current().hash(&mut h);
        current_ui_zoom(cx).to_bits().hash(&mut h);
        f32::from(window.rem_size()).to_bits().hash(&mut h);

        h.finish()
    }

    fn file_preview_center_cache_key(
        &self,
        tab: &Entity<RepoTab>,
        preview_editor: Option<&Entity<EditorState>>,
        window: &Window,
        cx: &App,
    ) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        1u8.hash(&mut h);

        let tab_ref = tab.read(cx);
        tab_ref.id.hash(&mut h);
        tab_ref.active_worktree.hash(&mut h);
        tab_ref.file_preview_path().hash(&mut h);
        tab_ref.error.hash(&mut h);
        if let Some(preview) = tab_ref.file_preview() {
            1u8.hash(&mut h);
            preview.path.hash(&mut h);
            match &preview.content {
                githunk_git_core::RepoFilePreviewContent::Text {
                    text, is_markdown, ..
                } => {
                    1u8.hash(&mut h);
                    (text.as_ptr() as usize).hash(&mut h);
                    text.len().hash(&mut h);
                    is_markdown.hash(&mut h);
                }
                githunk_git_core::RepoFilePreviewContent::Image(side) => {
                    2u8.hash(&mut h);
                    ui::image_view_key_for_side(side).hash(&mut h);
                }
                githunk_git_core::RepoFilePreviewContent::Binary { size_bytes } => {
                    3u8.hash(&mut h);
                    size_bytes.hash(&mut h);
                }
                githunk_git_core::RepoFilePreviewContent::TooLarge { size_bytes } => {
                    4u8.hash(&mut h);
                    size_bytes.hash(&mut h);
                }
                githunk_git_core::RepoFilePreviewContent::Submodule { .. } => {
                    5u8.hash(&mut h);
                }
                githunk_git_core::RepoFilePreviewContent::Missing => {
                    6u8.hash(&mut h);
                }
            }
        } else {
            0u8.hash(&mut h);
        }

        if let Some(editor) = preview_editor {
            1u8.hash(&mut h);
            editor.entity_id().hash(&mut h);
            let sel = editor.read(cx).selected_range();
            sel.start.hash(&mut h);
            sel.end.hash(&mut h);
        } else {
            0u8.hash(&mut h);
        }

        let ftd = &self.file_tree_diff;
        ftd.diff_markdown_preview.hash(&mut h);
        ftd.diff_blame_enabled.hash(&mut h);
        ftd.blame_expanded_line.hash(&mut h);
        ftd.blame_rev_override.hash(&mut h);
        ftd.blame_rev_stack.len().hash(&mut h);
        if ftd.diff_blame_enabled
            && let Some(key) = self.active_blame_key(cx)
        {
            match ftd.blame_cache.peek(&key) {
                None => 0u8.hash(&mut h),
                Some(BlameCacheEntry::Loading) => 1u8.hash(&mut h),
                Some(BlameCacheEntry::Loaded(b)) => {
                    2u8.hash(&mut h);
                    (Arc::as_ptr(b) as usize).hash(&mut h);
                }
                Some(BlameCacheEntry::Failed(err)) => {
                    3u8.hash(&mut h);
                    err.hash(&mut h);
                }
            }
        }
        ftd.file_history_open.hash(&mut h);
        ftd.file_history_range.hash(&mut h);
        ftd.file_history_expanded_oid.hash(&mut h);
        if ftd.file_history_open
            && let Some(key) = self.active_file_history_key(cx)
        {
            match ftd.file_history_cache.peek(&key) {
                None => 0u8.hash(&mut h),
                Some(FileHistoryCacheEntry::Loading) => 1u8.hash(&mut h),
                Some(FileHistoryCacheEntry::Loaded(list)) => {
                    2u8.hash(&mut h);
                    (Arc::as_ptr(list) as usize).hash(&mut h);
                }
                Some(FileHistoryCacheEntry::Failed(err)) => {
                    3u8.hash(&mut h);
                    err.hash(&mut h);
                }
            }
        }
        ftd.image_view.zoom.to_bits().hash(&mut h);
        ftd.image_view.pan_x.to_bits().hash(&mut h);
        ftd.image_view.pan_y.to_bits().hash(&mut h);
        ftd.image_view.is_dragging().hash(&mut h);
        ftd.image_view.key.hash(&mut h);
        self.active_code_cursor(cx).hash(&mut h);
        ftd.code_text_dragging.hash(&mut h);
        ftd.code_text_drag_anchor.hash(&mut h);
        ftd.code_text_drag_focus.hash(&mut h);

        let ds_search = &self.search_inputs.diff_search;
        for side in [&ds_search.left, &ds_search.right] {
            side.open.hash(&mut h);
            side.query.hash(&mut h);
            side.options.case_sensitive.hash(&mut h);
            side.options.whole_word.hash(&mut h);
            side.options.regex.hash(&mut h);
            side.matches.len().hash(&mut h);
            side.active_index.hash(&mut h);
            side.regex_error.hash(&mut h);
        }
        ds_search.selection_term.hash(&mut h);
        ds_search
            .selection_side
            .map(|s| std::mem::discriminant(&s))
            .hash(&mut h);
        ds_search.multi_selected.len().hash(&mut h);
        ds_search.multi_cursor.hash(&mut h);

        let theme = cx.theme();
        std::mem::discriminant(&theme.mode).hash(&mut h);
        theme.colors.primary.h.to_bits().hash(&mut h);
        theme.colors.primary.s.to_bits().hash(&mut h);
        theme.colors.primary.l.to_bits().hash(&mut h);
        theme.colors.background.l.to_bits().hash(&mut h);
        crate::i18n::current().hash(&mut h);
        current_ui_zoom(cx).to_bits().hash(&mut h);
        f32::from(window.rem_size()).to_bits().hash(&mut h);

        h.finish()
    }

    pub(crate) fn render_diff_center_body(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        if tab.read(cx).center_view() == CenterView::FilePreview {
            return self.render_file_preview_center_body(cx);
        }
        let target = tab.read(cx).active_diff_target();
        let selected_path = target.as_ref().map(|target| target.path().to_path_buf());
        let has_diff = tab.read(cx).diff().is_some();
        let error = tab.read(cx).error.clone();
        let is_worktree = matches!(target, Some(ActiveDiff::Worktree { .. }));
        let change = match target.as_ref() {
            Some(ActiveDiff::Worktree { .. }) => tab.read(cx).selected_change().cloned(),
            _ => None,
        };
        let (tab_id, active_diff, submodule_exists, busy, active_op, viewed) = {
            let tab_ref = tab.read(cx);
            let active_diff = match target.as_ref() {
                Some(ActiveDiff::Comparison { .. }) => tab_ref.comparison_diff().cloned(),
                _ => tab_ref.diff().cloned(),
            };
            let submodule_exists = active_diff
                .as_ref()
                .and_then(|diff| diff.submodule.as_ref().map(|_| diff.path.as_path()))
                .is_some_and(|sub_path| {
                    tab_ref
                        .snapshot
                        .as_ref()
                        .is_some_and(|s| s.submodules.iter().any(|p| p == sub_path))
                });
            let busy = tab_ref.busy.is_some();
            let active_op = tab_ref.active_toolbar_op;
            let viewed = selected_path
                .as_ref()
                .is_some_and(|path| tab_ref.is_viewed(path));
            (
                tab_ref.id,
                active_diff,
                submodule_exists,
                busy,
                active_op,
                viewed,
            )
        };
        let (added, removed, diff_state) = match target.as_ref() {
            Some(ActiveDiff::Comparison { comparison, path }) => {
                let stats = active_diff
                    .as_ref()
                    .map(|diff| (diff.added, diff.removed))
                    .unwrap_or((0, 0));
                (
                    stats.0,
                    stats.1,
                    self.comparison_diff_state(&tab, *comparison, path, cx),
                )
            }
            _ => {
                let stats = active_diff
                    .as_ref()
                    .map(|diff| (diff.added, diff.removed))
                    .unwrap_or((0, 0));
                (stats.0, stats.1, self.diff_state(&tab, cx))
            }
        };
        let colors = cx.theme().colors;
        let active_patch_arc = active_diff.as_ref().map(|d| {
            if !d.full_patch.is_empty() {
                Arc::clone(&d.full_patch)
            } else {
                Arc::clone(&d.patch)
            }
        });
        let active_patch = active_patch_arc.as_deref().map(String::as_str);
        if let Some(img_diff) = active_diff.as_ref().and_then(|d| d.image.as_ref()) {
            self.file_tree_diff
                .image_view
                .sync_key(ui::image_view_key_for_diff(img_diff));
        }
        let change_is_conflict = change.as_ref().is_some_and(|c| c.is_conflict());
        let is_submodule_diff = active_diff.as_ref().is_some_and(|d| d.submodule.is_some());
        let is_text_conflict = is_worktree && change_is_conflict && !is_submodule_diff;
        let remaining_conflicted_files = tab
            .read(cx)
            .changes()
            .iter()
            .filter(|c| c.is_conflict())
            .count();
        if is_text_conflict && let Some(diff) = active_diff.as_ref() {
            let worktree = tab.read(cx).active_worktree.clone();
            self.sync_conflict_editor_state(tab_id, &worktree, diff, window, cx);
        }
        let showing_structured_conflict =
            is_text_conflict && self.file_tree_diff.conflict_model.is_some();
        let (span_highlights, mut decorations, search_overlays, search_open) =
            if showing_structured_conflict
                && let Some(model) = self.file_tree_diff.conflict_model.as_ref()
            {
                let conflict_path = selected_path
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                self.search_inputs
                    .diff_search
                    .sync_for_conflict_model(&conflict_path, model);
                self.build_code_search_overlays(DiffMode::Split, colors, cx)
            } else {
                self.prepare_code_search(&diff_state, active_patch, colors, cx)
            };
        if let Some(cursor) = self.active_code_cursor(cx)
            && let Some(active_line_bg) = cx.theme().highlight_theme.style.editor_active_line
        {
            decorations.insert(
                0,
                DiffDecoration::new(DiffLineRange::new(
                    cursor.path().clone(),
                    cursor.side(),
                    cursor.line(),
                    cursor.line(),
                ))
                .with_background(active_line_bg),
            );
        }
        let selected_range = self.active_code_selection_range(cx);
        let conflict_result_textarea =
            is_text_conflict.then(|| self.ensure_conflict_result_textarea(window, cx));
        let image_view = self.file_tree_diff.image_view.clone();
        let app_weak = cx.weak_entity();
        let conflict_cursor = self.active_code_cursor(cx).and_then(|pos| {
            let conflict_side = match pos.side() {
                DiffSide::Original => ui::ConflictSide::Current,
                DiffSide::Modified => ui::ConflictSide::Incoming,
            };
            (selected_path
                .as_ref()
                .map(|p| p.display().to_string())
                .as_deref()
                == Some(pos.path().as_str()))
            .then_some((conflict_side, pos.line()))
        });
        let conflict_focus_handle = self.file_tree_diff.conflict_focus_handle.clone();
        let conflict_layer = conflict_result_textarea.map(|result_textarea| {
            let diff_state_for_nav = diff_state.clone();
            ui::ConflictViewLayer {
                mode: self.file_tree_diff.conflict_view_mode,
                show_base: self.file_tree_diff.conflict_show_base,
                inline_editing: self.file_tree_diff.conflict_inline_editing,
                remaining_conflicted_files,
                model: self.file_tree_diff.conflict_model.clone(),
                result_textarea,
                cursor: conflict_cursor,
                focus_handle: Some(conflict_focus_handle.clone()),
                current_scroll: self.file_tree_diff.conflict_current_scroll.clone(),
                incoming_scroll: self.file_tree_diff.conflict_incoming_scroll.clone(),
                on_set_mode: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |mode, _, cx| {
                        app.update(cx, |app, cx| app.set_conflict_view_mode(mode, cx))
                            .ok();
                    }
                }),
                on_toggle_show_base: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.toggle_conflict_show_base(cx))
                            .ok();
                    }
                }),
                on_toggle_inline_editing: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, window, cx| {
                        app.update(cx, |app, cx| app.toggle_conflict_inline_editing(window, cx))
                            .ok();
                    }
                }),
                on_undo: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, window, cx| {
                        app.update(cx, |app, cx| {
                            app.conflict_undo(window, cx);
                        })
                        .ok();
                    }
                }),
                on_redo: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, window, cx| {
                        app.update(cx, |app, cx| {
                            app.conflict_redo(window, cx);
                        })
                        .ok();
                    }
                }),
                on_step_unresolved: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |forward, _, cx| {
                        app.update(cx, |app, cx| {
                            app.conflict_step_unresolved(&diff_state_for_nav, forward, cx)
                        })
                        .ok();
                    }
                }),
                on_toggle_side: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |hunk_ix, side, window, cx| {
                        app.update(cx, |app, cx| {
                            app.conflict_toggle_hunk_side(hunk_ix, side, window, cx)
                        })
                        .ok();
                    }
                }),
                on_set_choice: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |hunk_ix, choice, window, cx| {
                        app.update(cx, |app, cx| {
                            app.conflict_set_hunk_choice(hunk_ix, choice, window, cx)
                        })
                        .ok();
                    }
                }),
                on_apply_all: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |choice, window, cx| {
                        app.update(cx, |app, cx| {
                            app.conflict_apply_all_choice(choice, window, cx)
                        })
                        .ok();
                    }
                }),
                on_sync_result_from_choices: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, window, cx| {
                        app.update(cx, |app, cx| {
                            app.conflict_sync_result_from_choices(window, cx)
                        })
                        .ok();
                    }
                }),
                on_click_line: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, line, window, cx| {
                        app.update(cx, |app, cx| {
                            app.conflict_click_line(side, line, window, cx)
                        })
                        .ok();
                    }
                }),
                on_select_word: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |side, line, byte_offset, word, _, cx| {
                        app.update(cx, |app, cx| {
                            app.conflict_select_word(side, line, byte_offset, word, cx)
                        })
                        .ok();
                    }
                }),
                on_line_context_menu: Some(std::rc::Rc::new({
                    let app = app_weak.clone();
                    let diff_state = diff_state.clone();
                    move |side, line, line_text, hunk_index, menu, window, cx| {
                        let Some(app) = app.upgrade() else {
                            return menu;
                        };
                        let ds = diff_state.clone();
                        app.update(cx, |app, cx| {
                            app.build_conflict_context_menu(
                                ds,
                                super::code_context_menu::ConflictLineMenuTarget {
                                    side,
                                    line_no: line,
                                    line_text,
                                    hunk_index,
                                },
                                menu,
                                window,
                                cx,
                            )
                        })
                    }
                })),
            }
        });
        ui::render_diff(
            ui::DiffViewerProps {
                selected_path,
                has_diff,
                error,
                is_worktree,
                has_change: change.is_some(),
                change_is_staged: change.as_ref().is_some_and(|c| c.is_staged()),
                change_is_conflict,
                added,
                removed,
                diff_state,
                busy,
                staging_selected: active_op == Some(state::ActiveToolbarOperation::StageSelected),
                saving_resolved: active_op == Some(state::ActiveToolbarOperation::SaveResolved),
                viewed,
                submodule: active_diff.as_ref().and_then(|d| d.submodule.clone()),
                submodule_exists,
                image: active_diff.as_ref().and_then(|d| d.image.clone()),
                markdown_preview: active_diff
                    .as_ref()
                    .and_then(|d| d.markdown_preview.clone()),
                markdown_before: active_diff.as_ref().and_then(|d| d.markdown_before.clone()),
                patch: active_diff.as_ref().map(|d| Arc::clone(&d.patch)),
                overview_patch: active_patch_arc,
                active_hunk_index: self.file_tree_diff.active_hunk_index,
                markdown_preview_active: self.file_tree_diff.diff_markdown_preview,
                split_ratio: self.file_tree_diff.diff_split_ratio,
                full_context: self.file_tree_diff.diff_full_context,
                inline_mode: self.file_tree_diff.diff_inline_mode,
                search_open,
                span_highlights,
                decorations,
                selected_range,
                search_overlays,
                image_view,
                review: self.review_diff_layer(cx),
                blame: Some(self.blame_view_layer(cx)),
                file_history: Some(self.file_history_view_layer(cx)),
                conflict: conflict_layer,
            },
            ui::DiffViewerCallbacks {
                on_set_mode: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |state, mode, _, cx| {
                        app.update(cx, |app, cx| app.set_diff_mode(&state, mode, cx))
                            .ok();
                    }
                }),
                on_set_split_ratio: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |ratio, persist, _, cx| {
                        app.update(cx, |app, cx| app.set_diff_split_ratio(ratio, persist, cx))
                            .ok();
                    }
                }),
                on_toggle_markdown_preview: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_markdown_preview(cx))
                            .ok();
                    }
                }),
                on_toggle_full_context: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |state, _, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_full_context(&state, cx))
                            .ok();
                    }
                }),
                on_set_inline_mode: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |state, mode, _, cx| {
                        app.update(cx, |app, cx| app.set_diff_inline_mode(&state, mode, cx))
                            .ok();
                    }
                }),
                on_toggle_search: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, window, cx| {
                        app.update(cx, |app, cx| app.toggle_diff_search(window, cx))
                            .ok();
                    }
                }),
                on_text_hover: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |pos, _, cx| {
                        app.update(cx, |app, _| app.record_diff_text_hover(pos))
                            .ok();
                    }
                }),
                on_line_click: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |pos, window, cx| {
                        app.update(cx, |app, cx| app.record_diff_line_click(pos, window, cx))
                            .ok();
                    }
                }),
                pointer: Self::code_pointer_callbacks(
                    app_weak.clone(),
                    Some(std::rc::Rc::new({
                        let app = app_weak.clone();
                        move |menu, window, cx| {
                            let Some(app) = app.upgrade() else {
                                return menu;
                            };
                            app.update(cx, |app, cx| app.build_diff_context_menu(menu, window, cx))
                        }
                    })),
                ),
                on_copy_patch: std::rc::Rc::new(move |patch, _, cx| {
                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(patch));
                }),
                on_enter_submodule: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |path, _, cx| {
                        app.update(cx, |app, cx| app.enter_submodule(tab_id, path, cx))
                            .ok();
                    }
                }),
                on_resolve_submodule_conflict: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |path, resolution, _, cx| {
                        app.update(cx, |app, cx| {
                            app.resolve_submodule_conflict(path, resolution, cx);
                        })
                        .ok();
                    }
                }),
                on_toggle_viewed: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.toggle_viewed(cx)).ok();
                    }
                }),
                on_stage_selected: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.stage_selected(cx)).ok();
                    }
                }),
                on_select_hunk: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |index, _, cx| {
                        app.update(cx, |app, cx| app.set_active_hunk_index(index, cx))
                            .ok();
                    }
                }),
                on_stage_patch: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |patch, _, cx| {
                        app.update(cx, |app, cx| {
                            app.apply_partial_patch(patch, PartialPatchKind::Stage, cx)
                        })
                        .ok();
                    }
                }),
                on_unstage_patch: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |patch, _, cx| {
                        app.update(cx, |app, cx| {
                            app.apply_partial_patch(patch, PartialPatchKind::Unstage, cx)
                        })
                        .ok();
                    }
                }),
                on_discard_patch: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |patch, window, cx| {
                        app.update(cx, |app, cx| app.confirm_discard_patch(patch, window, cx))
                            .ok();
                    }
                }),
                on_save_resolved: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |path, content, _, cx| {
                        app.update(cx, |app, cx| {
                            app.save_and_stage_resolved_conflict(path, content, cx);
                        })
                        .ok();
                    }
                }),
                on_close: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |_, _, cx| {
                        app.update(cx, |app, cx| app.show_graph(cx)).ok();
                    }
                }),
                image_view: Self::image_view_callbacks(app_weak),
                on_request_redraw: Some(self.diff_center_redraw_callback()),
            },
            cx,
        )
        .into_any_element()
    }

    fn diff_center_redraw_callback(&self) -> std::rc::Rc<dyn Fn(&mut App)> {
        let view = self.file_tree_diff.diff_center_view.downgrade();
        std::rc::Rc::new(move |cx: &mut App| {
            let view = view.clone();
            cx.defer(move |cx| {
                view.update(cx, |_, cx| cx.notify()).ok();
            });
        })
    }

    fn review_diff_layer(&self, cx: &mut Context<Self>) -> Option<ui::ReviewDiffLayer> {
        let context = self.review_context(cx)?;
        let comments = self
            .review
            .drafts
            .get(&context.key)
            .map(|draft| draft.comments.clone())
            .unwrap_or_default();
        let app_weak = cx.weak_entity();
        let annotations = comments
            .iter()
            .filter_map(|comment| {
                let line = comment.start_line? as usize;
                let end_line = comment
                    .end_line
                    .map(|end| end as usize)
                    .unwrap_or(line)
                    .max(line);
                let side = match comment.side.as_deref() {
                    Some("original") => DiffSide::Original,
                    _ => DiffSide::Modified,
                };
                Some(ui::ReviewAnnotationData {
                    id: comment.id.clone(),
                    path: comment.path.clone(),
                    side,
                    line,
                    end_line,
                    severity: comment.severity,
                    category: comment.category,
                    resolved: comment.resolved,
                    body: comment.body.clone(),
                })
            })
            .collect();
        let composer = self
            .review
            .active_popover
            .as_ref()
            .filter(|active| active.mode == review::ReviewPopoverMode::Compose)
            .and_then(|_| {
                let comment_input = self.review.comment_input.clone()?;
                let pending = self.review.pending.as_ref()?;
                let target_label = match (pending.start_line, pending.end_line) {
                    (Some(start), Some(end)) if end > start => format!("L{start}–L{end}"),
                    (Some(start), _) => format!("L{start}"),
                    _ => crate::t!("review.comment_file_level").to_string(),
                };
                let pending_range = pending.start_line.map(|start| {
                    let side = match pending.side.as_deref() {
                        Some("original") => DiffSide::Original,
                        _ => DiffSide::Modified,
                    };
                    let end = pending.end_line.unwrap_or(start).max(start);
                    DiffLineRange::new(
                        pending.path.clone(),
                        side,
                        start.max(1) as usize,
                        end.max(1) as usize,
                    )
                });
                Some(ui::ReviewPopoverComposerData {
                    target_label: format!("{} · {target_label}", pending.path),
                    comment_input,
                    severity: self.review.pending_severity,
                    category: self.review.pending_category,
                    is_editing: self.review.editing_comment_id.is_some(),
                    pending_range,
                })
            });
        let on_toggle_popover: ui::ToggleReviewPopoverCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |pos, open, window, cx| {
                app.update(cx, |app, cx| {
                    app.toggle_review_gutter_popover(pos, open, window, cx);
                })
                .ok();
            }
        });
        let on_begin_line_comment: ui::BeginLineCommentCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |pos, window, cx| {
                let side = match pos.side() {
                    DiffSide::Original => "original",
                    DiffSide::Modified => "modified",
                };
                let line = pos.line() as u32;
                let selection = crate::app::review::CommentSelection {
                    path: pos.path().to_string(),
                    side: Some(side.to_string()),
                    start_line: Some(line),
                    end_line: Some(line),
                };
                app.update(cx, |app, cx| {
                    app.begin_review_comment(selection, window, cx)
                })
                .ok();
            }
        });
        let on_edit: ui::EditAnnotationCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |id, window, cx| {
                app.update(cx, |app, cx| app.begin_edit_review_comment(id, window, cx))
                    .ok();
            }
        });
        let on_toggle_resolved: ui::ToggleResolvedAnnotationCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |id, _window, cx| {
                app.update(cx, |app, cx| app.toggle_review_comment_resolved(id, cx))
                    .ok();
            }
        });
        let on_delete: ui::DeleteAnnotationCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |id, _window, cx| {
                app.update(cx, |app, cx| app.delete_review_comment(id, cx))
                    .ok();
            }
        });
        let on_set_severity: ui::SetReviewSeverityCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |severity, _window, cx| {
                app.update(cx, |app, cx| app.set_pending_severity(severity, cx))
                    .ok();
            }
        });
        let on_set_category: ui::SetReviewCategoryCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |category, _window, cx| {
                app.update(cx, |app, cx| app.set_pending_category(category, cx))
                    .ok();
            }
        });
        let on_save_comment: ui::SaveReviewCommentCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |window, cx| {
                app.update(cx, |app, cx| app.save_review_comment(window, cx))
                    .ok();
            }
        });
        let on_cancel_comment: ui::CancelReviewCommentCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |_window, cx| {
                app.update(cx, |app, cx| app.cancel_review_comment(cx)).ok();
            }
        });
        Some(ui::ReviewDiffLayer {
            annotations,
            annotations_visible: self.review.annotations_visible,
            active_popover: self.review.active_popover.clone(),
            composer,
            on_toggle_popover,
            on_begin_line_comment,
            on_edit,
            on_toggle_resolved,
            on_delete,
            on_set_severity,
            on_set_category,
            on_save_comment,
            on_cancel_comment,
        })
    }

    fn render_review_bar_pane_parts(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<(AnyElement, AnyElement)> {
        let state = self.review_panel_state(cx)?;
        let app_weak = cx.weak_entity();
        let on_set_finish_tab: ui::ReviewBoolCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |open, cx| {
                app.update(cx, |app, cx| app.set_finish_popover_open(open, cx))
                    .ok();
            }
        });
        let on_set_filter: ui::ReviewFilterCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |filter, cx| {
                app.update(cx, |app, cx| app.set_comment_filter(filter, cx))
                    .ok();
            }
        });
        let on_set_verdict: ui::ReviewVerdictCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |verdict, cx| {
                app.update(cx, |app, cx| app.set_review_verdict(verdict, cx))
                    .ok();
            }
        });
        let on_jump_comment: ui::ReviewStringWindowCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |id, window, cx| {
                app.update(cx, |app, cx| app.jump_to_review_comment(id, window, cx))
                    .ok();
            }
        });
        let on_edit_comment: ui::ReviewStringWindowCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |id, window, cx| {
                app.update(cx, |app, cx| app.begin_edit_review_comment(id, window, cx))
                    .ok();
            }
        });
        let on_toggle_resolved: ui::ReviewStringCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |id, cx| {
                app.update(cx, |app, cx| app.toggle_review_comment_resolved(id, cx))
                    .ok();
            }
        });
        let on_delete_comment: ui::ReviewStringCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |id, cx| {
                app.update(cx, |app, cx| app.delete_review_comment(id, cx))
                    .ok();
            }
        });
        let on_toggle_bookmark: ui::ReviewActionCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |cx| {
                app.update(cx, |app, cx| app.toggle_bookmark_advance(cx))
                    .ok();
            }
        });
        let on_toggle_update_existing: ui::ReviewActionCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |cx| {
                app.update(cx, |app, cx| app.toggle_update_existing_record(cx))
                    .ok();
            }
        });
        let on_preview_markdown: ui::ReviewWindowActionCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |window, cx| {
                app.update(cx, |app, cx| app.preview_review_markdown(window, cx))
                    .ok();
            }
        });
        let on_copy: ui::ReviewActionCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |cx| {
                app.update(cx, |app, cx| app.copy_review_markdown(cx)).ok();
            }
        });
        let on_export_markdown: ui::ReviewActionCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |cx| {
                app.update(cx, |app, cx| app.export_review_markdown_file(cx))
                    .ok();
            }
        });
        let on_save: ui::ReviewWindowActionCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |window, cx| {
                app.update(cx, |app, cx| app.save_review(window, cx)).ok();
            }
        });
        let on_toggle_collapsed: ui::ReviewActionCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |cx| {
                app.update(cx, |app, cx| app.toggle_commit_box_collapsed(cx))
                    .ok();
            }
        });
        let on_toggle_annotations_visible: ui::ReviewActionCallback = std::rc::Rc::new({
            let app = app_weak.clone();
            move |cx| {
                app.update(cx, |app, cx| app.toggle_annotations_visible(cx))
                    .ok();
            }
        });
        let props = ui::ReviewBarProps {
            collapsed: self.commit_box_collapsed,
            verdict: state.verdict,
            summary_input: state.summary_input,
            blockers: state.blockers,
            majors: state.majors,
            suggestions: state.suggestions,
            notes: state.notes,
            reviewed_files: state.reviewed_files,
            total_files: state.total_files,
            can_advance_bookmark: state.can_advance_bookmark,
            bookmark_advance: state.bookmark_advance,
            bookmark_label: state.bookmark_label,
            context_label: state.context_label,
            has_content: state.has_content,
            is_editing_record: state.is_editing_record,
            update_existing_record: state.update_existing_record,
            finish_tab_active: state.finish_popover_open,
            comment_filter: state.comment_filter,
            annotations_visible: state.annotations_visible,
            comments: state.comments,
        };
        Some(ui::render_review_bar_pane_parts(
            props,
            ui::ReviewBarCallbacks {
                on_toggle_collapsed,
                on_set_finish_tab,
                on_set_filter,
                on_set_verdict,
                on_jump_comment,
                on_edit_comment,
                on_toggle_resolved,
                on_delete_comment,
                on_toggle_bookmark,
                on_toggle_update_existing,
                on_preview_markdown,
                on_copy,
                on_export_markdown,
                on_save,
                on_toggle_annotations_visible,
            },
            cx,
        ))
    }

    fn render_working_tree_inspector(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let merge_banner = self.render_merge_status_banner(cx);
        let tab_ref = tab.read(cx);
        let id = tab_ref.id;
        let changes = tab_ref.changes();
        let reviewed_count = tab_ref.reviewed_count();
        let reviewed_paths = tab_ref.viewed_paths();
        let total = changes.len();
        let busy = tab_ref.busy.is_some();
        let active_op = tab_ref.active_toolbar_op;
        let working_tree_loading = tab_ref.is_working_tree_loading();
        let can_commit = tab_ref.can_commit();
        let no_verify = tab_ref.no_verify();
        let amend = tab_ref.amend();
        let can_amend = tab_ref.can_amend();
        let push_after_commit = tab_ref.push_after_commit();
        let index = Arc::clone(&self.file_tree_diff.changed_files_index);
        let staged = index.staged_count;
        let submodules = tab_ref
            .snapshot
            .as_ref()
            .map(|s| s.submodules.as_slice())
            .unwrap_or(&[]);
        let in_conflict = tab_ref.merge_head().is_some()
            || tab_ref
                .snapshot
                .as_ref()
                .is_some_and(|s| s.rebase_in_progress)
            || changes.iter().any(|c| c.is_conflict());
        let app_weak = cx.weak_entity();

        let props = ui::FileTreeProps {
            changes,
            submodules,
            in_conflict,
            index,
            reviewed_paths: Arc::clone(reviewed_paths),
            reviewed_count,
            busy,
            staging_all: active_op == Some(state::ActiveToolbarOperation::StageAll),
            unstaging_all: active_op == Some(state::ActiveToolbarOperation::UnstageAll),
            discarding_all: active_op == Some(state::ActiveToolbarOperation::DiscardAll),
            working_tree_loading,
            tree: self.file_tree_diff.file_tree.clone(),
            view: self.file_tree_diff.file_tree_view,
            expanded_tree_items: &self.file_tree_diff.expanded_tree_items,
            labels: cached_file_tree_labels(total, reviewed_count),
        };
        let callbacks = Self::build_changed_files_callbacks(app_weak.clone());

        let toolbar = ui::render_changed_files_toolbar(&props, &callbacks, cx);

        let unstaged_expanded = !self.file_tree_diff.wt_unstaged_collapsed;
        let staged_expanded = !self.file_tree_diff.wt_staged_collapsed;
        let commit_expanded = !self.commit_box_collapsed;

        let unstaged_header = ui::render_change_section_header(
            ui::ChangeSection::Unstaged,
            unstaged_expanded,
            std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.wt_unstaged_collapsed =
                            !app.file_tree_diff.wt_unstaged_collapsed;
                        cx.notify();
                    })
                    .ok();
                }
            }),
            &props,
            &callbacks,
            cx,
        );

        let staged_header = ui::render_change_section_header(
            ui::ChangeSection::Staged,
            staged_expanded,
            std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| {
                        app.file_tree_diff.wt_staged_collapsed =
                            !app.file_tree_diff.wt_staged_collapsed;
                        cx.notify();
                    })
                    .ok();
                }
            }),
            &props,
            &callbacks,
            cx,
        );

        let section_key = self.changed_files_section_cache_key(&tab, in_conflict, cx);
        let unstaged_view = self.file_tree_diff.unstaged_section_view.clone();
        let staged_view = self.file_tree_diff.staged_section_view.clone();
        unstaged_view.update(cx, |view, cx| view.sync(section_key, cx));
        staged_view.update(cx, |view, cx| view.sync(section_key, cx));
        let unstaged_body = unstaged_view
            .cached(gpui_kit::StyleRefinement::default().size_full())
            .into_any_element();
        let staged_body = staged_view
            .cached(gpui_kit::StyleRefinement::default().size_full())
            .into_any_element();

        let merge_in_progress = tab.read(cx).merge_head().is_some();
        let commit_summary_input = self.search_inputs.commit_summary_input.clone();
        let commit_summary_counter = self.search_inputs.commit_summary_counter_view.clone();
        let commit_input = self.search_inputs.commit_input.clone();
        let (commit_header, commit_body) = ui::commit_box::render_pane_parts(
            ui::CommitBoxProps {
                tab_id: id,
                commit_summary_input: &commit_summary_input,
                commit_summary_counter: &commit_summary_counter,
                commit_input: &commit_input,
                can_commit,
                no_verify,
                amend,
                can_amend,
                push_after_commit,
                staged,
                busy,
                committing: active_op == Some(state::ActiveToolbarOperation::Commit),
                aborting_merge: active_op == Some(state::ActiveToolbarOperation::AbortMerge),
                collapsed: !commit_expanded,
                merge_in_progress,
            },
            cx.listener(|app, _: &ClickEvent, _, cx| {
                app.toggle_commit_box_collapsed(cx);
            }),
            cx.listener(move |app, checked: &bool, _, cx| {
                app.update_tab(
                    id,
                    |tab, cx| {
                        tab.set_no_verify(*checked);
                        cx.notify();
                    },
                    cx,
                );
            }),
            cx.listener(move |app, checked: &bool, _, cx| {
                app.set_amend(id, *checked, cx);
                cx.notify();
            }),
            cx.listener(move |app, checked: &bool, _, cx| {
                app.update_tab(
                    id,
                    |tab, cx| {
                        tab.set_push_after_commit(*checked);
                        cx.notify();
                    },
                    cx,
                );
            }),
            {
                let app_weak = app_weak.clone();
                std::rc::Rc::new(move |kind, _window, cx| {
                    app_weak
                        .update(cx, |app, cx| app.apply_conventional_commit_preset(kind, cx))
                        .ok();
                })
            },
            cx.listener(|app, _: &ClickEvent, _, cx| app.load_commit_template_into_box(cx)),
            cx.listener(|app, _: &ClickEvent, _, cx| app.commit_active(cx)),
            cx.listener(|app, _: &ClickEvent, _, cx| app.abort_merge(cx)),
            cx,
        );

        let panes = vec![
            ui::AccordionPane {
                id: "wt-unstaged",
                header: unstaged_header,
                body: Some(unstaged_body),
                expanded: unstaged_expanded,
                min_height: 80.0,
                max_height: None,
            },
            ui::AccordionPane {
                id: "wt-staged",
                header: staged_header,
                body: Some(staged_body),
                expanded: staged_expanded,
                min_height: 80.0,
                max_height: None,
            },
            ui::AccordionPane {
                id: "wt-commit",
                header: commit_header,
                body: Some(commit_body),
                expanded: commit_expanded,
                min_height: 220.0,
                max_height: None,
            },
        ];

        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(toolbar)
            .children(merge_banner)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(ui::render_accordion_pane_stack(
                        "working-tree-pane-stack",
                        self.file_tree_diff.wt_pane_stack.clone(),
                        panes,
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn changed_files_section_cache_key(
        &self,
        tab: &Entity<RepoTab>,
        in_conflict: bool,
        cx: &App,
    ) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let tab_ref = tab.read(cx);
        tab_ref.id.hash(&mut h);
        tab_ref.active_worktree.hash(&mut h);
        let changes = tab_ref.changes();
        changes.len().hash(&mut h);
        (changes.as_ptr() as usize).hash(&mut h);
        tab_ref.reviewed_count().hash(&mut h);
        let viewed = tab_ref.viewed_paths();
        (Arc::as_ptr(viewed) as usize).hash(&mut h);
        viewed.len().hash(&mut h);
        tab_ref.busy.is_some().hash(&mut h);
        tab_ref.is_working_tree_loading().hash(&mut h);
        in_conflict.hash(&mut h);
        tab_ref
            .snapshot
            .as_ref()
            .map(|s| s.submodules.len())
            .hash(&mut h);
        let ftd = &self.file_tree_diff;
        (Arc::as_ptr(&ftd.changed_files_index) as usize).hash(&mut h);
        ftd.changed_files_index.unstaged_count.hash(&mut h);
        ftd.changed_files_index.staged_count.hash(&mut h);
        ftd.changed_files_index.all_expanded.hash(&mut h);
        std::mem::discriminant(&ftd.file_tree_view).hash(&mut h);
        ftd.tree_expansion_generation.hash(&mut h);
        ftd.expanded_tree_items.len().hash(&mut h);
        let theme = cx.theme();
        std::mem::discriminant(&theme.mode).hash(&mut h);
        theme.colors.primary.h.to_bits().hash(&mut h);
        theme.colors.primary.l.to_bits().hash(&mut h);
        theme.colors.sidebar.l.to_bits().hash(&mut h);
        crate::i18n::current().hash(&mut h);
        current_ui_zoom(cx).to_bits().hash(&mut h);
        h.finish()
    }

    pub(crate) fn render_changed_files_section_body(
        &self,
        section: ui::ChangeSection,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let tab_ref = tab.read(cx);
        let changes = tab_ref.changes();
        let reviewed_count = tab_ref.reviewed_count();
        let reviewed_paths = tab_ref.viewed_paths();
        let total = changes.len();
        let busy = tab_ref.busy.is_some();
        let active_op = tab_ref.active_toolbar_op;
        let working_tree_loading = tab_ref.is_working_tree_loading();
        let index = Arc::clone(&self.file_tree_diff.changed_files_index);
        let submodules = tab_ref
            .snapshot
            .as_ref()
            .map(|s| s.submodules.as_slice())
            .unwrap_or(&[]);
        let in_conflict = tab_ref.merge_head().is_some()
            || tab_ref
                .snapshot
                .as_ref()
                .is_some_and(|s| s.rebase_in_progress)
            || changes.iter().any(|c| c.is_conflict());
        let app_weak = cx.weak_entity();
        let props = ui::FileTreeProps {
            changes,
            submodules,
            in_conflict,
            index,
            reviewed_paths: Arc::clone(reviewed_paths),
            reviewed_count,
            busy,
            staging_all: active_op == Some(state::ActiveToolbarOperation::StageAll),
            unstaging_all: active_op == Some(state::ActiveToolbarOperation::UnstageAll),
            discarding_all: active_op == Some(state::ActiveToolbarOperation::DiscardAll),
            working_tree_loading,
            tree: self.file_tree_diff.file_tree.clone(),
            view: self.file_tree_diff.file_tree_view,
            expanded_tree_items: &self.file_tree_diff.expanded_tree_items,
            labels: cached_file_tree_labels(total, reviewed_count),
        };
        let callbacks = Self::build_changed_files_callbacks(app_weak);
        let tree_state = match section {
            ui::ChangeSection::Unstaged => self.file_tree_diff.unstaged_file_tree.clone(),
            ui::ChangeSection::Staged => self.file_tree_diff.staged_file_tree.clone(),
        };
        ui::render_change_section_body(section, &props, tree_state, &callbacks, cx)
    }

    fn build_changed_files_callbacks(app_weak: WeakEntity<GitHunk>) -> ui::FileTreeCallbacks {
        ui::FileTreeCallbacks {
            on_refresh: std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| {
                        if let Some(tab) = app.active_tab() {
                            app.refresh_tab_manual(tab, cx);
                        }
                    })
                    .ok();
                }
            }),
            on_set_view: std::rc::Rc::new({
                let app = app_weak.clone();
                move |view, cx| {
                    app.update(cx, |app, cx| app.set_file_tree_view(view, cx))
                        .ok();
                }
            }),
            on_set_all_expanded: std::rc::Rc::new({
                let app = app_weak.clone();
                move |expanded, cx| {
                    app.update(cx, |app, cx| app.set_all_file_items_expanded(expanded, cx))
                        .ok();
                }
            }),
            on_stage_all: std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| app.stage_all(cx)).ok();
                }
            }),
            on_unstage_all: std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| app.unstage_all(cx)).ok();
                }
            }),
            on_discard_all: std::rc::Rc::new({
                let app = app_weak.clone();
                move |window, cx| {
                    app.update(cx, |app, cx| app.confirm_discard_all(window, cx))
                        .ok();
                }
            }),
            on_stage_path: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, unstage, cx| {
                    app.update(cx, |app, cx| app.stage_path(path, unstage, cx))
                        .ok();
                }
            }),
            on_select_path: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, staged, cx| {
                    app.update(cx, |app, cx| app.select_path(path, staged, cx))
                        .ok();
                }
            }),
            on_discard_path: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, window, cx| {
                    app.update(cx, |app, cx| app.confirm_discard_path(path, window, cx))
                        .ok();
                }
            }),
            on_stash_path: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, cx| {
                    app.update(cx, |app, cx| app.stash_path(path, cx)).ok();
                }
            }),
            on_ignore_pattern: std::rc::Rc::new({
                let app = app_weak.clone();
                move |pattern, cx| {
                    app.update(cx, |app, cx| app.ignore_path_pattern(pattern, cx))
                        .ok();
                }
            }),
            on_open_default: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, cx| {
                    app.update(cx, |app, cx| {
                        app.open_worktree_path_default(path, false, cx)
                    })
                    .ok();
                }
            }),
            on_show_in_finder: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, cx| {
                    app.update(cx, |app, cx| app.open_worktree_path_default(path, true, cx))
                        .ok();
                }
            }),
            on_copy_path: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, cx| {
                    app.update(cx, |app, cx| app.copy_worktree_path(path, cx))
                        .ok();
                }
            }),
            on_create_patch: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, staged, cx| {
                    app.update(cx, |app, cx| app.create_patch_for_path(path, staged, cx))
                        .ok();
                }
            }),
            on_delete_path: std::rc::Rc::new({
                let app = app_weak.clone();
                move |path, window, cx| {
                    app.update(cx, |app, cx| app.confirm_delete_path(path, window, cx))
                        .ok();
                }
            }),
            on_resolve_submodule_conflict: std::rc::Rc::new({
                let app = app_weak;
                move |path, resolution, cx| {
                    app.update(cx, |app, cx| {
                        app.resolve_submodule_conflict(path, resolution, cx);
                    })
                    .ok();
                }
            }),
        }
    }

    fn render_merge_status_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tab = self.active_tab()?;
        let tab_ref = tab.read(cx);
        let merge_in_progress = tab_ref.merge_head().is_some();
        let rebase_in_progress = tab_ref
            .snapshot
            .as_ref()
            .is_some_and(|s| s.rebase_in_progress);
        let conflict_count = tab_ref.changes().iter().filter(|c| c.is_conflict()).count();
        if !rebase_in_progress || merge_in_progress {
            return None;
        }
        let busy = tab_ref.busy.is_some();
        let active_op = tab_ref.active_toolbar_op;
        let colors = cx.theme().colors;
        let accent = if conflict_count > 0 {
            colors.warning
        } else {
            colors.success
        };
        let title = if conflict_count > 0 {
            t!("conflict.rebase_banner_conflicts", count = conflict_count).to_string()
        } else {
            t!("conflict.rebase_banner_ready").to_string()
        };
        let rebase_tab_abort = tab.clone();
        let rebase_tab_skip = tab.clone();
        let rebase_tab_continue = tab.clone();
        Some(
            div()
                .debug_selector(|| "inspector-merge-banner".into())
                .flex_shrink_0()
                .px_3()
                .py_2()
                .flex()
                .flex_col()
                .gap_1p5()
                .bg(accent.opacity(0.08))
                .border_b_1()
                .border_color(colors.border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(accent)
                        .child(
                            Icon::new(AssetIconName::GitMerge)
                                .size_3p5()
                                .text_color(accent),
                        )
                        .child(title),
                )
                .when(rebase_in_progress, |banner| {
                    banner.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Button::new("rebase-banner-abort")
                                    .label(t!("commit_menu.abort_rebase").to_string())
                                    .danger()
                                    .compact()
                                    .loading(
                                        active_op
                                            == Some(state::ActiveToolbarOperation::AbortRebase),
                                    )
                                    .disabled(busy)
                                    .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                                        app.abort_rebase(&rebase_tab_abort, cx);
                                    })),
                            )
                            .child(
                                Button::new("rebase-banner-skip")
                                    .label(t!("rebase.skip_action").to_string())
                                    .ghost()
                                    .compact()
                                    .loading(
                                        active_op
                                            == Some(state::ActiveToolbarOperation::SkipRebase),
                                    )
                                    .disabled(busy)
                                    .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                                        app.skip_rebase_tab(&rebase_tab_skip, cx);
                                    })),
                            )
                            .child(
                                Button::new("rebase-banner-continue")
                                    .label(t!("rebase.continue_action").to_string())
                                    .primary()
                                    .compact()
                                    .loading(
                                        active_op
                                            == Some(state::ActiveToolbarOperation::ContinueRebase),
                                    )
                                    .disabled(busy || conflict_count > 0)
                                    .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                                        app.continue_rebase_tab(&rebase_tab_continue, cx);
                                    })),
                            ),
                    )
                })
                .into_any_element(),
        )
    }

    pub(crate) fn render_workspace_inspector(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_diff = self
            .active_tab()
            .and_then(|tab| tab.read(cx).active_diff_target());
        match active_diff {
            None if self
                .active_tab()
                .is_some_and(|tab| tab.read(cx).selected_commit().is_some()) =>
            {
                self.render_active_commit_detail(cx)
            }
            Some(ActiveDiff::Worktree { .. }) | None => self.render_working_tree_inspector(cx),
            Some(ActiveDiff::Commit { .. } | ActiveDiff::Comparison { .. }) => {
                self.render_active_commit_detail(cx)
            }
        }
    }

    fn log_panel_list_cache_key(
        &self,
        active_tab: BottomPanelTab,
        repo_log_directories: &[PathBuf],
        cx: &App,
    ) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        std::mem::discriminant(&active_tab).hash(&mut h);
        self.active_tab().is_some().hash(&mut h);
        let bp = &self.bottom_panel;
        match active_tab {
            BottomPanelTab::RepoLog => {
                repo_log_directories.hash(&mut h);
                bp.log_panel_errors_only.hash(&mut h);
                bp.log_panel_expanded_entry.hash(&mut h);
                if let Some(cache) = bp.log_panel_cache.as_ref() {
                    1u8.hash(&mut h);
                    cache.revision.hash(&mut h);
                    cache.has_any_entries.hash(&mut h);
                    cache.filtered.len().hash(&mut h);
                    (Arc::as_ptr(&cache.filtered) as usize).hash(&mut h);
                } else {
                    0u8.hash(&mut h);
                }
            }
            BottomPanelTab::Reflog => {
                bp.reflog_loading.hash(&mut h);
                bp.reflog_error.hash(&mut h);
                bp.reflog_entries.len().hash(&mut h);
                (bp.reflog_entries.as_ptr() as usize).hash(&mut h);
                bp.reflog_loaded_scope.hash(&mut h);
            }
            BottomPanelTab::AppLog => {
                std::mem::discriminant(&bp.app_log_filter).hash(&mut h);
                if let Some(cache) = bp.app_log_cache.as_ref() {
                    1u8.hash(&mut h);
                    cache.revision.hash(&mut h);
                    cache.has_any_entries.hash(&mut h);
                    cache.filtered.len().hash(&mut h);
                    (Arc::as_ptr(&cache.filtered) as usize).hash(&mut h);
                } else {
                    0u8.hash(&mut h);
                }
            }
            BottomPanelTab::Terminal => {}
        }
        let theme = cx.theme();
        std::mem::discriminant(&theme.mode).hash(&mut h);
        theme.colors.primary.h.to_bits().hash(&mut h);
        theme.colors.primary.l.to_bits().hash(&mut h);
        theme.colors.background.l.to_bits().hash(&mut h);
        theme.colors.sidebar.l.to_bits().hash(&mut h);
        crate::i18n::current().hash(&mut h);
        current_ui_zoom(cx).to_bits().hash(&mut h);
        h.finish()
    }

    fn build_log_panel_callbacks(app_weak: WeakEntity<GitHunk>) -> ui::LogPanelCallbacks {
        ui::LogPanelCallbacks {
            on_select_tab: std::rc::Rc::new({
                let app = app_weak.clone();
                move |next, window, cx| {
                    app.update(cx, |app, cx| app.set_bottom_panel_tab(next, window, cx))
                        .ok();
                }
            }),
            on_toggle_minimize: std::rc::Rc::new({
                let app = app_weak.clone();
                move |window, cx| {
                    app.update(cx, |app, cx| app.toggle_log_panel_minimized(window, cx))
                        .ok();
                }
            }),
            on_close: std::rc::Rc::new({
                let app = app_weak.clone();
                move |window, cx| {
                    app.update(cx, |app, cx| app.set_log_panel_open(false, window, cx))
                        .ok();
                }
            }),
            on_new_terminal: std::rc::Rc::new({
                let app = app_weak.clone();
                move |window, cx| {
                    app.update(cx, |app, cx| app.add_terminal_session(window, cx))
                        .ok();
                }
            }),
            on_select_terminal: std::rc::Rc::new({
                let app = app_weak.clone();
                move |index, window, cx| {
                    app.update(cx, |app, cx| app.select_terminal_session(index, window, cx))
                        .ok();
                }
            }),
            on_close_terminal: std::rc::Rc::new({
                let app = app_weak.clone();
                move |index, window, cx| {
                    app.update(cx, |app, cx| app.close_terminal_session(index, window, cx))
                        .ok();
                }
            }),
            on_terminal_drag_indicator: std::rc::Rc::new({
                let app = app_weak.clone();
                move |indicator, cx| {
                    app.update(cx, |app, cx| {
                        app.set_terminal_tab_drag_indicator(indicator, cx)
                    })
                    .ok();
                }
            }),
            on_terminal_drag_auto_scroll: std::rc::Rc::new({
                let app = app_weak.clone();
                move |cursor, bounds, cx| {
                    app.update(cx, |app, cx| {
                        app.update_terminal_tab_drag_auto_scroll(cursor, bounds, cx)
                    })
                    .ok();
                }
            }),
            on_terminal_drop: std::rc::Rc::new({
                let app = app_weak.clone();
                move |dragged_id, target_id, cx| {
                    app.update(cx, |app, cx| {
                        app.drop_terminal_session(dragged_id, target_id, cx)
                    })
                    .ok();
                }
            }),
            on_terminal_drop_indicator: std::rc::Rc::new({
                let app = app_weak.clone();
                move |dragged_id, cx| {
                    app.update(cx, |app, cx| {
                        app.drop_terminal_session_at_indicator(dragged_id, cx)
                    })
                    .ok();
                }
            }),
            on_set_repo_log_errors_only: std::rc::Rc::new({
                let app = app_weak.clone();
                move |errors_only, cx| {
                    app.update(cx, |app, cx| {
                        app.bottom_panel.log_panel_errors_only = errors_only;
                        app.ensure_repo_log_loaded(cx);
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_toggle_repo_log_entry: std::rc::Rc::new({
                let app = app_weak.clone();
                move |entry_id, cx| {
                    app.update(cx, |app, cx| {
                        if app.bottom_panel.log_panel_expanded_entry == Some(entry_id) {
                            app.bottom_panel.log_panel_expanded_entry = None;
                        } else {
                            app.bottom_panel.log_panel_expanded_entry = Some(entry_id);
                        }
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_clear_repo_log: std::rc::Rc::new({
                let app = app_weak.clone();
                move |_, cx| {
                    app.update(cx, |app, cx| {
                        app.bottom_panel.log_panel_expanded_entry = None;
                        app.bottom_panel.log_panel_cache = None;
                        app.ensure_repo_log_loaded(cx);
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_refresh_reflog: std::rc::Rc::new({
                let app = app_weak.clone();
                move |cx| {
                    app.update(cx, |app, cx| app.ensure_reflog_loaded(true, cx))
                        .ok();
                }
            }),
            on_reflog_action: std::rc::Rc::new({
                let app = app_weak.clone();
                move |oid, action, cx| {
                    app.update(cx, |app, cx| app.recover_reflog_entry(oid, action, cx))
                        .ok();
                }
            }),
            on_set_app_log_filter: std::rc::Rc::new({
                let app = app_weak.clone();
                move |filter, cx| {
                    app.update(cx, |app, cx| {
                        app.bottom_panel.app_log_filter = filter;
                        app.ensure_app_log_loaded(cx);
                        cx.notify();
                    })
                    .ok();
                }
            }),
            on_clear_app_log: std::rc::Rc::new(move |cx| {
                crate::app_log::clear();
                app_weak
                    .update(cx, |app, cx| {
                        app.bottom_panel.app_log_last_revision = crate::app_log::revision();
                        app.bottom_panel.app_log_cache = None;
                        app.ensure_app_log_loaded(cx);
                        cx.notify();
                    })
                    .ok();
            }),
        }
    }

    pub(crate) fn render_log_panel_list_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let active_tab = self.bottom_panel.bottom_panel_tab;
        let repo_tab = self.active_tab();
        let repo_log_directories = if active_tab == BottomPanelTab::RepoLog {
            self.active_tab_log_directories(cx)
        } else {
            Vec::new()
        };
        let terminal_tabs_scroll = self.bottom_panel.terminal_tabs_scroll.clone();
        let repo_log_scroll = self.bottom_panel.log_panel_scroll.clone();
        let reflog_scroll = self.bottom_panel.reflog_scroll.clone();
        let app_log_scroll = self.bottom_panel.app_log_scroll.clone();
        let callbacks = Self::build_log_panel_callbacks(cx.weak_entity());
        ui::render_log_panel_list_body(
            ui::LogPanelProps {
                active_tab,
                minimized: false,
                repo_tab,
                terminal: None,
                terminal_tabs: Vec::new(),
                active_terminal_index: 0,
                terminal_tabs_scroll,
                terminal_tab_drag_indicator: None,
                repo_log_directories,
                repo_log_errors_only: self.bottom_panel.log_panel_errors_only,
                repo_log_expanded_entry: self.bottom_panel.log_panel_expanded_entry,
                repo_log_scroll,
                repo_log_last_revision: &mut self.bottom_panel.log_panel_last_revision,
                repo_log_cache: &mut self.bottom_panel.log_panel_cache,
                reflog_entries: &self.bottom_panel.reflog_entries,
                reflog_loading: self.bottom_panel.reflog_loading,
                reflog_error: self.bottom_panel.reflog_error.as_deref(),
                reflog_scroll,
                app_log_filter: self.bottom_panel.app_log_filter,
                app_log_scroll,
                app_log_last_revision: &mut self.bottom_panel.app_log_last_revision,
                app_log_cache: &mut self.bottom_panel.app_log_cache,
                cached_list_body: None,
            },
            callbacks,
            cx,
        )
    }

    pub(crate) fn render_workspace_log_panel(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_tab = self.bottom_panel.bottom_panel_tab;
        let repo_tab = self.active_tab();
        let minimized = self.bottom_panel.log_panel_minimized;
        if !minimized {
            match active_tab {
                BottomPanelTab::Reflog => self.ensure_reflog_loaded(false, cx),
                BottomPanelTab::RepoLog => self.ensure_repo_log_loaded(cx),
                BottomPanelTab::AppLog => self.ensure_app_log_loaded(cx),
                BottomPanelTab::Terminal => {}
            }
        }
        let (terminal_tabs, active_terminal_index, terminal) =
            if !minimized && active_tab == BottomPanelTab::Terminal {
                let (tabs, active_index, view) = self.active_terminal_tabs(cx);
                (tabs, active_index, Some(view))
            } else {
                (Vec::new(), 0, None)
            };
        let repo_log_directories = if !minimized && active_tab == BottomPanelTab::RepoLog {
            self.active_tab_log_directories(cx)
        } else {
            Vec::new()
        };
        let cached_list_body = if !minimized && active_tab != BottomPanelTab::Terminal {
            self.bottom_panel.log_body_view.clone().map(|view| {
                let key = self.log_panel_list_cache_key(active_tab, &repo_log_directories, cx);
                view.update(cx, |view, cx| view.sync(key, cx));
                view.cached(gpui_kit::StyleRefinement::default().size_full())
                    .into_any_element()
            })
        } else {
            None
        };
        let terminal_tabs_scroll = self.bottom_panel.terminal_tabs_scroll.clone();
        let terminal_tab_drag_indicator = self.bottom_panel.terminal_tab_drag_indicator;
        let repo_log_scroll = self.bottom_panel.log_panel_scroll.clone();
        let reflog_scroll = self.bottom_panel.reflog_scroll.clone();
        let app_log_scroll = self.bottom_panel.app_log_scroll.clone();
        let callbacks = Self::build_log_panel_callbacks(cx.weak_entity());
        ui::render_log_panel(
            ui::LogPanelProps {
                active_tab,
                minimized,
                repo_tab,
                terminal,
                terminal_tabs,
                active_terminal_index,
                terminal_tabs_scroll,
                terminal_tab_drag_indicator,
                repo_log_directories,
                repo_log_errors_only: self.bottom_panel.log_panel_errors_only,
                repo_log_expanded_entry: self.bottom_panel.log_panel_expanded_entry,
                repo_log_scroll,
                repo_log_last_revision: &mut self.bottom_panel.log_panel_last_revision,
                repo_log_cache: &mut self.bottom_panel.log_panel_cache,
                reflog_entries: &self.bottom_panel.reflog_entries,
                reflog_loading: self.bottom_panel.reflog_loading,
                reflog_error: self.bottom_panel.reflog_error.as_deref(),
                reflog_scroll,
                app_log_filter: self.bottom_panel.app_log_filter,
                app_log_scroll,
                app_log_last_revision: &mut self.bottom_panel.app_log_last_revision,
                app_log_cache: &mut self.bottom_panel.app_log_cache,
                cached_list_body,
            },
            callbacks,
            cx,
        )
        .into_any_element()
    }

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
}

impl Render for GitHunk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(pending) = self.pending_push_rejected.take() {
            self.open_push_rejected_dialog(pending, window, cx);
        }
        if let Some(pending) = self.pending_remote_branch_prompt.take() {
            self.open_remote_branch_tracking_dialog(pending, window, cx);
        }
        if !cx.has_active_drag() {
            self.tab_state.tab_drag_indicator = None;
            self.tab_state.tab_drag_cursor_x = None;
            self.tab_state.tab_drag_auto_scroll_task = None;
            self.bottom_panel.terminal_tab_drag_indicator = None;
            self.bottom_panel.terminal_tab_drag_cursor_x = None;
            self.bottom_panel.terminal_tab_drag_auto_scroll_task = None;
            self.graph_ui.commit_graph_column_drag_indicator = None;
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

        let titlebar = self.render_titlebar(active, window, cx);
        let command_toolbar = has_repository_tab.then(|| self.render_command_toolbar(window, cx));
        let main_body = if !has_repository_tab {
            let page = match active {
                Some(AppTabId::Activity) => self
                    .ensure_activity_view(window, cx)
                    .cached(gpui_kit::StyleRefinement::default().size_full())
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

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.background)
            .text_color(colors.foreground)
            .track_focus(&self.focus_handle)
            .key_context("GitHunk")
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
            .on_action(cx.listener(|app, _: &Refresh, _, cx| {
                if let Some(tab) = app.active_tab() {
                    app.refresh_tab_with_fetch(tab, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &CommitActive, _, cx| app.commit_active(cx)))
            .on_action(cx.listener(|app, _: &CloseDiff, window, cx| {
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
            .child(titlebar)
            .when_some(command_toolbar, |this, bar| this.child(bar))
            .child(main_body)
            .child(status_bar)
    }
}

impl GitHunk {
    #[inline(never)]
    fn render_settings_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.ensure_settings_form_initialized(window, cx);
        let app_entity = cx.weak_entity();
        let branch_grouping_rules = self
            .settings_form
            .branch_grouping_rule_inputs
            .iter()
            .map(|rule| ui::BranchGroupingRuleRowProps {
                id: rule.id().to_owned(),
                pattern: rule.pattern().clone(),
                error: self
                    .settings_form
                    .settings
                    .branch_grouping_separator
                    .error(rule.id())
                    .map(str::to_owned),
            })
            .collect();
        let custom_commands = self
            .settings_form
            .custom_command_inputs
            .iter()
            .map(|row| ui::CustomCommandRowProps {
                id: row.id().to_owned(),
                name: row.name().clone(),
                program: row.program().clone(),
                args: row.args().clone(),
            })
            .collect();
        let alias_configs: Vec<githunk_activity::AuthorAliasGroupConfig> = self
            .settings_form
            .settings
            .activity
            .author_alias_groups
            .iter()
            .map(|group| githunk_activity::AuthorAliasGroupConfig {
                id: group.id.clone(),
                display_name: group.display_name.clone(),
                emails: group.emails.clone(),
            })
            .collect();
        let alias_conflicts = githunk_activity::validate_alias_groups(&alias_configs);
        let author_alias_groups = self
            .settings_form
            .author_alias_group_inputs
            .iter()
            .enumerate()
            .map(|(ix, row)| {
                let parsed_emails = alias_configs
                    .get(ix)
                    .map(|cfg| cfg.emails.clone())
                    .unwrap_or_default();
                let conflicts = alias_conflicts
                    .iter()
                    .filter(|conflict| conflict.group_id == row.id())
                    .map(|conflict| {
                        t!(
                            "settings.activity.alias_conflict",
                            email = conflict.email,
                            group = conflict.winning_group_name
                        )
                        .to_string()
                    })
                    .collect();
                ui::AuthorAliasGroupRowProps {
                    id: row.id().to_owned(),
                    display_name: row.display_name().clone(),
                    emails: row.emails().clone(),
                    parsed_emails,
                    conflicts,
                }
            })
            .collect();
        if !self.settings_form.storage_summary_loaded {
            self.refresh_settings_storage_summaries(cx);
        }
        let cache_summary = self.settings_form.activity_cache_summary;
        let log_storage_summary = self.settings_form.log_storage_summary;
        let has_log_directory = githunk_git_core::oplog::log_directory().is_some();
        ui::render_settings(
            ui::SettingsProps {
                settings_state: self
                    .settings_form
                    .settings_view_state
                    .as_ref()
                    .expect("settings_view_state initialized"),
                current_theme: self.settings_form.settings.theme,
                pet_settings: &self.settings_form.settings.pet,
                pet_growth: &self.pet_growth,
                pet_nickname_input: self.settings_form.pet_nickname_input.clone(),
                pet_preview_stage: self.pet_preview_stage_view.clone(),
                current_language: self.settings_form.settings.language,
                branch_grouping_rules,
                custom_commands,
                activity_settings: &self.settings_form.settings.activity,
                author_alias_groups,
                cache_summary,
                auto_refresh_interval_secs: self.settings_form.settings.auto_refresh_interval_secs,
                log_retention_days: self.settings_form.settings.log_retention_days,
                log_storage_summary,
                has_log_directory,
            },
            ui::SettingsCallbacks {
                on_set_section: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |section, cx| {
                        app.update(cx, |app, cx| app.set_settings_section(section, cx))
                            .ok();
                    }
                }),
                on_set_theme: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |pref, cx| {
                        app.update(cx, |app, cx| app.set_theme(pref, cx)).ok();
                    }
                }),
                on_set_pet_species: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |species, cx| {
                        app.update(cx, |app, cx| app.set_pet_species(species, cx))
                            .ok();
                    }
                }),
                on_set_pet_habitat: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |mode, cx| {
                        app.update(cx, |app, cx| app.set_pet_habitat(mode, cx)).ok();
                    }
                }),
                on_set_pet_allow_wander: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |allow, cx| {
                        app.update(cx, |app, cx| app.set_pet_allow_wander(allow, cx))
                            .ok();
                    }
                }),
                on_set_pet_wander_zone: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |zone, cx| {
                        app.update(cx, |app, cx| app.set_pet_wander_zone(zone, cx))
                            .ok();
                    }
                }),
                on_set_pet_activity_scope: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |scope, cx| {
                        app.update(cx, |app, cx| app.set_pet_activity_scope(scope, cx))
                            .ok();
                    }
                }),
                on_set_pet_weekend_freeze: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |freeze, cx| {
                        app.update(cx, |app, cx| app.set_pet_weekend_freeze(freeze, cx))
                            .ok();
                    }
                }),
                on_set_pet_typing_accompaniment: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |enabled, cx| {
                        app.update(cx, |app, cx| app.set_pet_typing_accompaniment(enabled, cx))
                            .ok();
                    }
                }),
                on_set_pet_workspace_awareness: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |enabled, cx| {
                        app.update(cx, |app, cx| app.set_pet_workspace_awareness(enabled, cx))
                            .ok();
                    }
                }),
                on_set_pet_reduced_motion: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |enabled, cx| {
                        app.update(cx, |app, cx| app.set_pet_reduced_motion(enabled, cx))
                            .ok();
                    }
                }),
                on_set_language: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |pref, window, cx| {
                        app.update(cx, |app, cx| app.set_language(pref, window, cx))
                            .ok();
                    }
                }),
                on_add_branch_rule: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |window, cx| {
                        app.update(cx, |app, cx| app.add_branch_grouping_rule(window, cx))
                            .ok();
                    }
                }),
                on_remove_branch_rule: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |id, cx| {
                        app.update(cx, |app, cx| app.remove_branch_grouping_rule(&id, cx))
                            .ok();
                    }
                }),
                on_add_custom_command: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |window, cx| {
                        app.update(cx, |app, cx| app.add_custom_command(window, cx))
                            .ok();
                    }
                }),
                on_remove_custom_command: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |id, cx| {
                        app.update(cx, |app, cx| app.remove_custom_command(&id, cx))
                            .ok();
                    }
                }),
                on_set_activity_branch_scope: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |scope, cx| {
                        app.update(cx, |app, cx| app.set_activity_branch_scope(scope, cx))
                            .ok();
                    }
                }),
                on_set_activity_include_merges: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |include, cx| {
                        app.update(cx, |app, cx| app.set_activity_include_merges(include, cx))
                            .ok();
                    }
                }),
                on_set_activity_use_mailmap: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |use_mailmap, cx| {
                        app.update(cx, |app, cx| app.set_activity_use_mailmap(use_mailmap, cx))
                            .ok();
                    }
                }),
                on_set_activity_week_start: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |week_start, cx| {
                        app.update(cx, |app, cx| app.set_activity_week_start(week_start, cx))
                            .ok();
                    }
                }),
                on_set_activity_date_basis: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |basis, cx| {
                        app.update(cx, |app, cx| app.set_activity_date_basis(basis, cx))
                            .ok();
                    }
                }),
                on_set_activity_threshold: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |threshold, cx| {
                        app.update(cx, |app, cx| {
                            app.set_activity_large_commit_threshold(threshold, cx)
                        })
                        .ok();
                    }
                }),
                on_add_alias_group: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |window, cx| {
                        app.update(cx, |app, cx| app.add_author_alias_group(window, cx))
                            .ok();
                    }
                }),
                on_remove_alias_group: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |id, cx| {
                        app.update(cx, |app, cx| app.remove_author_alias_group(&id, cx))
                            .ok();
                    }
                }),
                on_clear_activity_cache: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |cx| {
                        app.update(cx, |app, cx| app.clear_activity_cache(cx)).ok();
                    }
                }),
                on_set_auto_refresh_interval: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |secs, cx| {
                        app.update(cx, |app, cx| app.set_auto_refresh_interval_secs(secs, cx))
                            .ok();
                    }
                }),
                on_set_log_retention_days: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |days, cx| {
                        app.update(cx, |app, cx| app.set_log_retention_days(days, cx))
                            .ok();
                    }
                }),
                on_clear_disk_logs: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |cx| {
                        app.update(cx, |app, cx| app.clear_disk_logs(cx)).ok();
                    }
                }),
                on_open_log_directory: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |cx| {
                        app.update(cx, |app, _| app.open_log_directory()).ok();
                    }
                }),
                on_reset_defaults: std::rc::Rc::new(move |window, cx| {
                    app_entity
                        .update(cx, |app, cx| app.reset_settings_to_defaults(window, cx))
                        .ok();
                }),
            },
            window,
            cx,
        )
        .into_any_element()
    }

    #[inline(never)]
    fn render_status_bar(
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

    fn titlebar_cache_key(&self, active: Option<AppTabId>, window: &Window, cx: &App) -> u64 {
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
    fn render_titlebar(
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
    fn render_command_toolbar(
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

    #[inline(never)]
    fn render_hub_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let recent = self.tab_state.workspaces.repository_paths();
        let workspaces_list = self.tab_state.workspaces.workspaces().to_vec();
        let should_group = self.tab_state.workspaces.should_group();
        let grouped = self.tab_state.workspaces.group_repositories(&recent);
        let open_error = self.tab_state.open_error.clone();
        let open_busy = self.tab_state.open_busy.clone();
        if self.tab_state.hub_section == HubSection::Activity {
            self.ensure_activity_view(window, cx)
                .cached(gpui_kit::StyleRefinement::default().size_full())
                .into_any_element()
        } else {
            let app_handle = cx.weak_entity();
            let app_nav_activity = app_handle.clone();
            let activity_labels = Self::activity_labels();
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
            let app_clone_repo = app_handle.clone();
            let app_init_repo = app_handle.clone();
            let app_open_workspace = app_handle.clone();
            let app_create_workspace = app_handle.clone();
            let app_open_repo = app_handle.clone();
            let app_toggle_ws = app_handle.clone();
            let app_open_ws_all = app_handle.clone();
            let app_edit_ws = app_handle.clone();
            let app_delete_ws = app_handle.clone();
            let app_assign_repo = app_handle.clone();
            let app_remove_repo = app_handle.clone();
            let app_open_in_app = app_handle.clone();
            let open_in_app_pref = self.settings_form.settings.open_in_app.as_deref();
            ui::render_hub(
                ui::HubProps {
                    navigation_rail,
                    recent,
                    workspaces: workspaces_list,
                    should_group,
                    grouped,
                    open_error: open_error.as_deref(),
                    busy_message: open_busy.as_deref(),
                    open_in_app: open_in_app_pref,
                },
                ui::HubCallbacks {
                    on_open_picker: std::rc::Rc::new(move |_, window, cx| {
                        app_open_picker
                            .update(cx, |app, cx| app.open_picker(window, cx))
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
                    on_open_workspace: std::rc::Rc::new(move |_, window, cx| {
                        app_open_workspace
                            .update(cx, |app, cx| app.open_workspace_picker(window, cx))
                            .ok();
                    }),
                    on_create_workspace: std::rc::Rc::new(move |_, window, cx| {
                        app_create_workspace
                            .update(cx, |app, cx| app.open_create_workspace_dialog(window, cx))
                            .ok();
                    }),
                    on_open_repo: std::rc::Rc::new(move |path, _, cx| {
                        app_open_repo
                            .update(cx, |app, cx| app.open_repository(path, cx))
                            .ok();
                    }),
                    on_open_in_app: std::rc::Rc::new(move |path, app_id, cx| {
                        app_open_in_app
                            .update(cx, |app, _| {
                                app.open_path_in_app(&path, app_id);
                            })
                            .ok();
                    }),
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
                    on_remove_repo: std::rc::Rc::new(move |path, cx| {
                        app_remove_repo
                            .update(cx, |app, cx| app.remove_repository_from_hub(&path, cx))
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
        dock.render(
            ui::WorkspaceDockRenderProps {
                sidebar_collapsed,
                sidebar_expanded_width: self.sidebar_expanded_width,
                sidebar_panel: active_panel,
                activity_tooltips: [
                    t!("sidebar.branches").to_string(),
                    t!("sidebar.stashes").to_string(),
                    t!("sidebar.tags").to_string(),
                    t!("sidebar.worktrees").to_string(),
                    t!("sidebar.submodules").to_string(),
                    t!("sidebar.activity_file_tree").to_string(),
                ],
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
                on_select_sidebar_panel: std::rc::Rc::new({
                    let app = app_weak.clone();
                    move |panel, window, cx| {
                        app.update(cx, |app, cx| {
                            app.select_sidebar_panel(panel, window, cx);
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
                            labels: cached_repo_files_labels(),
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
                            on_open_default: std::rc::Rc::new({
                                let app = repo_app.clone();
                                move |path, cx| {
                                    app.update(cx, |app, cx| {
                                        app.open_worktree_path_default(path, false, cx)
                                    })
                                    .ok();
                                }
                            }),
                            on_show_in_finder: std::rc::Rc::new({
                                let app = repo_app.clone();
                                move |path, cx| {
                                    app.update(cx, |app, cx| {
                                        app.open_worktree_path_default(path, true, cx)
                                    })
                                    .ok();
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
