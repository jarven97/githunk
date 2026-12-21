use super::*;

impl AppShell {
    pub(crate) fn diff_center_redraw_callback(&self) -> std::rc::Rc<dyn Fn(&mut App)> {
        let view = self.file_tree_diff.diff_center_view.downgrade();
        std::rc::Rc::new(move |cx: &mut App| {
            let view = view.clone();
            cx.defer(move |cx| {
                view.update(cx, |_, cx| cx.notify()).ok();
            });
        })
    }

    pub(crate) fn review_diff_layer(&self, cx: &mut Context<Self>) -> Option<ui::ReviewDiffLayer> {
        let _diff_host_lease = self.lease_diff_host(cx);
        let runtime = self
            .plugins
            .services()
            .get::<githunk_plugin_review_api::ReviewRuntimeServiceKey>()?;
        let mut extra_annotations = Vec::new();
        if let Some(active_path) = self.active_code_file_path(cx) {
            for plugin_ann in self.collect_diff_gutter_annotations(Path::new(&active_path), cx) {
                let line = plugin_ann.line.max(1) as usize;
                let end_line = plugin_ann
                    .end_line
                    .map(|end| end.max(1) as usize)
                    .unwrap_or(line)
                    .max(line);
                let side = match plugin_ann.side {
                    Some(crate::plugin::DiffLineSide::Original) => DiffSide::Original,
                    _ => DiffSide::Modified,
                };
                let severity = match plugin_ann.severity {
                    crate::plugin::DiffAnnotationSeverity::Error => {
                        githunk_plugin_review_api::ReviewSeverity::Blocker
                    }
                    crate::plugin::DiffAnnotationSeverity::Warning => {
                        githunk_plugin_review_api::ReviewSeverity::Suggestion
                    }
                    crate::plugin::DiffAnnotationSeverity::Info
                    | crate::plugin::DiffAnnotationSeverity::Hint => {
                        githunk_plugin_review_api::ReviewSeverity::Note
                    }
                };
                let body = if plugin_ann.badge.is_empty() {
                    plugin_ann.tooltip.clone()
                } else {
                    format!("[{}] {}", plugin_ann.badge, plugin_ann.tooltip)
                };
                extra_annotations.push(ui::ReviewAnnotationData {
                    id: format!(
                        "plugin:{}:{}:{}",
                        plugin_ann.plugin_id, plugin_ann.file_path, line
                    ),
                    path: plugin_ann.file_path,
                    side,
                    line,
                    end_line,
                    severity,
                    category: githunk_plugin_review_api::ReviewCategory::General,
                    resolved: false,
                    body,
                });
            }
        }
        runtime.build_diff_layer(extra_annotations, cx)
    }

    pub(crate) fn render_review_bar_pane_parts(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<(AnyElement, AnyElement)> {
        let _diff_host_lease = self.lease_diff_host(cx);
        let runtime = self
            .plugins
            .services()
            .get::<githunk_plugin_review_api::ReviewRuntimeServiceKey>()?;
        runtime.render_inspector_pane_parts(cx)
    }

    pub(crate) fn render_working_tree_inspector(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let merge_banner = self.render_merge_status_banner(cx);
        let tab_ref = tab.read(cx);
        let id = tab_ref.id;
        let changes = tab_ref.changes();
        let busy = tab_ref.busy.is_some();
        let active_op = tab_ref.active_toolbar_op;
        let working_tree_loading = tab_ref.is_working_tree_loading();
        let can_commit = tab_ref.is_committable();
        let no_verify = tab_ref.no_verify();
        let amend = tab_ref.amend();
        let can_amend = tab_ref.is_amendable();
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
            busy,
            staging_all: active_op == Some(state::ActiveToolbarOperation::StageAll),
            unstaging_all: active_op == Some(state::ActiveToolbarOperation::UnstageAll),
            discarding_all: active_op == Some(state::ActiveToolbarOperation::DiscardAll),
            working_tree_loading,
            tree: Some(self.file_tree_diff.file_tree.clone()),
            view: self.file_tree_diff.file_tree_view,
            expanded_tree_items: &self.file_tree_diff.expanded_tree_items,
        };
        let callbacks = self.host_adapter.file_tree_callbacks();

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

        let unstaged_view = self.file_tree_diff.unstaged_section_view.clone();
        let staged_view = self.file_tree_diff.staged_section_view.clone();
        let unstaged_body = div().size_full().child(unstaged_view).into_any_element();
        let staged_body = div().size_full().child(staged_view).into_any_element();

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
                can_no_verify: true,
                amend,
                can_amend,
                push_after_commit,
                can_push_after_commit: true,
                staged,
                busy,
                committing: active_op == Some(state::ActiveToolbarOperation::Commit),
                aborting_merge: active_op == Some(state::ActiveToolbarOperation::AbortMerge),
                collapsed: !commit_expanded,
                merge_in_progress,
            },
            self.host_adapter.commit_box_callbacks(id),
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
}
