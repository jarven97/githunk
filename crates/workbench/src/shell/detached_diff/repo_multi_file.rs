use std::path::Path;
use std::sync::Arc;

use githunk_core::FileChange;
use githunk_diff::DiffDocumentFile as DiffFile;
use githunk_file_tree::{normalize_tree_path_id, order_indices_for_file_tree_view};
use gpui_kit::Context;

use super::model::DetachedRepoContext;
use super::repo_window::DetachedRepoDiffWindowView;

impl DetachedRepoDiffWindowView {
    pub fn multi_file_gen(&self) -> u64 {
        self.multi_file_gen
    }

    pub fn multi_file_active(&self) -> bool {
        self.multi_file && self.can_toggle_multi_file()
    }

    pub fn can_toggle_multi_file(&self) -> bool {
        self.multi_file_scope_count() > 1
    }

    pub fn multi_file_scope_count(&self) -> usize {
        match self.snapshot.context {
            DetachedRepoContext::WorkingTree => self
                .snapshot
                .raw_changes
                .iter()
                .filter(|c| {
                    if self.snapshot.change_is_staged {
                        c.staged.is_some()
                    } else {
                        c.unstaged.is_some()
                    }
                })
                .count(),
            DetachedRepoContext::Commit { .. } | DetachedRepoContext::Comparison { .. } => {
                self.snapshot.raw_changes.len()
            }
        }
    }

    /// Returns the ordered list of `FileChange` items in this detached window's
    /// active multi-file scope, matching the left sidebar's Tree/List order.
    pub fn multi_file_scope_changes(&self) -> Vec<FileChange> {
        let filtered: Vec<&FileChange> = match self.snapshot.context {
            DetachedRepoContext::WorkingTree => self
                .snapshot
                .raw_changes
                .iter()
                .filter(|c| {
                    if self.snapshot.change_is_staged {
                        c.staged.is_some()
                    } else {
                        c.unstaged.is_some()
                    }
                })
                .collect(),
            DetachedRepoContext::Commit { .. } | DetachedRepoContext::Comparison { .. } => {
                self.snapshot.raw_changes.iter().collect()
            }
        };
        let path_refs: Vec<&Path> = filtered.iter().map(|c| c.path.as_path()).collect();
        let order = order_indices_for_file_tree_view(&path_refs, self.tree_view);
        order.into_iter().map(|idx| filtered[idx].clone()).collect()
    }

    pub fn multi_file_canonical_order(&self) -> Vec<String> {
        self.multi_file_scope_changes()
            .iter()
            .map(|c| normalize_tree_path_id(&c.path))
            .collect()
    }

    pub(super) fn active_search_patch(&self) -> Arc<String> {
        if self.multi_file_active() {
            Arc::clone(&self.multi_file_patch)
        } else {
            Arc::clone(&self.rendered_patch)
        }
    }

    pub fn toggle_multi_file(&mut self, cx: &mut Context<Self>) {
        if !self.can_toggle_multi_file() {
            return;
        }
        self.multi_file = !self.multi_file;
        if self.multi_file {
            self.json_format = false;
            self.json_sort_keys = false;
            self.json_error_before = None;
            self.json_error_after = None;
            self.start_multi_file_load(cx);
        } else {
            self.multi_file_gen = self.multi_file_gen.wrapping_add(1);
            self.multi_file_loading = None;
            self.multi_file_pending_scroll = None;
            self.last_content_key = None;
            if self.snapshot.preferred_patch().is_empty()
                && let Some(entry) = self.active_file_entry()
            {
                self.select_file_entry(entry, cx);
            } else {
                self.refresh_diff_state(false, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn start_multi_file_load(&mut self, cx: &mut Context<Self>) {
        self.multi_file_gen = self.multi_file_gen.wrapping_add(1);
        let req_gen = self.multi_file_gen;
        let total = self.multi_file_scope_count();
        self.multi_file_loading = Some((0, total));
        self.multi_file_pending_scroll = self.snapshot.path.as_deref().map(normalize_tree_path_id);
        self.multi_file_patch = Arc::new(String::new());
        self.multi_file_added = 0;
        self.multi_file_removed = 0;
        self.snapshot.error = None;

        let app = self.app.clone();
        let window_id = self.window_id;
        cx.defer(move |cx| {
            app.update(cx, |app, cx| {
                app.load_detached_repo_window_multi_file_diff(window_id, req_gen, cx);
            })
            .ok();
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn apply_multi_file_batch(
        &mut self,
        req_gen: u64,
        is_first_batch: bool,
        files: Vec<DiffFile>,
        canonical_order: &[String],
        combined_patch: Arc<String>,
        added: u32,
        removed: u32,
        loaded: usize,
        total: usize,
        cx: &mut Context<Self>,
    ) {
        if self.multi_file_gen != req_gen || !self.multi_file {
            return;
        }
        self.multi_file_patch = combined_patch;
        self.multi_file_added = added;
        self.multi_file_removed = removed;
        self.multi_file_loading = if loaded < total {
            Some((loaded, total))
        } else {
            None
        };

        if !files.is_empty() {
            let mode = self.diff_mode;
            let expand_all = self.full_context;
            let ctx_lines = if expand_all { None } else { Some(3) };
            let inline_unit = self.inline_mode.to_inline_unit();
            self.diff_state.update(cx, |state, cx| {
                if is_first_batch {
                    state.replace_files_with_options(
                        files,
                        mode,
                        inline_unit,
                        ctx_lines,
                        expand_all,
                        cx,
                    );
                    state.clear_syntax_highlighter(cx);
                } else {
                    state.append_files_ordered(files, canonical_order, cx);
                }
            });
            if let Some(pending) = self.multi_file_pending_scroll.clone()
                && self
                    .diff_state
                    .update(cx, |s, cx| s.scroll_to_file(&pending, cx))
            {
                self.multi_file_pending_scroll = None;
            }
        }
        if self.search.open {
            let patch = self.active_search_patch();
            self.search.recompute(&self.diff_state, &patch, cx);
        }
        cx.notify();
    }

    pub fn finish_multi_file_load(&mut self, req_gen: u64, cx: &mut Context<Self>) {
        if self.multi_file_gen != req_gen {
            return;
        }
        self.multi_file_loading = None;
        self.multi_file_pending_scroll = None;
        cx.notify();
    }

    pub fn fail_multi_file_load(&mut self, req_gen: u64, error: String, cx: &mut Context<Self>) {
        if self.multi_file_gen != req_gen {
            return;
        }
        self.multi_file_loading = None;
        self.multi_file_pending_scroll = None;
        self.snapshot.error = Some(error);
        cx.notify();
    }
}
