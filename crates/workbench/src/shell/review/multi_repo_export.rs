use super::*;

impl AppShell {
    pub(crate) fn prepare_review_build_request(
        &self,
        context: &ReviewContext,
        draft: &ReviewDraft,
        cx: &App,
    ) -> ReviewBuildRequest {
        let reviewer_fallback = crate::t!("review.reviewer_me").to_string();
        let Some(tab) = self.active_tab() else {
            return ReviewBuildRequest {
                repo_id: context.repo_id.clone(),
                submodule_path: context.submodule_path.clone(),
                work_dir: Some(context.work_dir.clone()),
                target: context.target.clone(),
                draft: draft.clone(),
                editing_id: None,
                coverage: ReviewTabCoverageInput::None,
                reviewer_fallback,
                use_draft_timestamp: false,
            };
        };
        self.prepare_review_build_request_for_tab(&tab, context, draft, cx)
    }

    pub(crate) fn prepare_review_build_request_for_tab(
        &self,
        tab: &Entity<RepoTab>,
        context: &ReviewContext,
        draft: &ReviewDraft,
        cx: &App,
    ) -> ReviewBuildRequest {
        let reviewer_fallback = crate::t!("review.reviewer_me").to_string();
        let editing_id = if self.active_tab().is_some_and(|active| active == *tab)
            && let Some(existing_id) = self.review.editing_record_id.clone()
        {
            let timestamp = now_ts();
            Some((
                existing_id,
                self.review.editing_record_created_at.unwrap_or(timestamp),
            ))
        } else {
            None
        };
        let tab_ref = tab.read(cx);
        let coverage = if let Some(snapshot) = tab_ref.snapshot.as_ref() {
            let repo_context = snapshot.context.clone();
            if let Some(pair) = context.pair {
                let total_files = tab_ref
                    .comparison_files(Comparison::Commits(pair))
                    .map(|files| files.len() as u32)
                    .unwrap_or_default();
                ReviewTabCoverageInput::Pair {
                    repo_context,
                    base: pair.base,
                    target: pair.target,
                    total_files,
                    use_mailmap: self.settings_form.settings.activity.use_mailmap,
                }
            } else if let Some(oid) = context.commit_oid {
                let total_files = tab_ref
                    .commit_files(oid)
                    .map(|files| files.len() as u32)
                    .unwrap_or_default();
                let author = tab_ref.commit_by_oid(oid).map(|commit| ReviewAuthorRef {
                    name: commit.author_name().to_owned(),
                    email: commit.author_email().to_owned(),
                });
                ReviewTabCoverageInput::Commit {
                    repo_context,
                    oid,
                    total_files,
                    author,
                }
            } else {
                ReviewTabCoverageInput::None
            }
        } else {
            ReviewTabCoverageInput::None
        };
        ReviewBuildRequest {
            repo_id: context.repo_id.clone(),
            submodule_path: context.submodule_path.clone(),
            work_dir: Some(context.work_dir.clone()),
            target: context.target.clone(),
            draft: draft.clone(),
            editing_id,
            coverage,
            reviewer_fallback,
            use_draft_timestamp: false,
        }
    }

    pub(crate) fn workspace_info_for_review_repo(
        &self,
        repo_id: &str,
        cx: &App,
    ) -> (Option<String>, Option<String>) {
        let ws = self
            .tab_state
            .workspaces
            .workspace_for_repo_id(repo_id)
            .or_else(|| {
                self.resolve_review_root_path(repo_id, cx).and_then(|path| {
                    let normalized = self.host.normalize_path(&path);
                    self.tab_state.workspaces.workspace_for_repo(&normalized)
                })
            });
        (ws.map(|ws| ws.id.clone()), ws.map(|ws| ws.name.clone()))
    }

    pub(crate) fn collect_multi_repo_review_candidate_inputs(
        &self,
        cx: &App,
    ) -> Vec<MultiRepoReviewCandidateInput> {
        // Index active tab contexts by draft key so drafts matching an open
        // tab's active target get full commit/diff coverage metadata.
        let mut active_tab_by_key: HashMap<String, (Entity<RepoTab>, ReviewContext)> =
            HashMap::new();
        for tab in self.repository_tabs() {
            if let Some(context) =
                self.review_context_for_tab(&tab, self.review.branch_context.as_ref(), cx)
            {
                active_tab_by_key.insert(context.key.clone(), (tab, context));
            }
        }

        let reviewer_fallback = crate::t!("review.reviewer_me").to_string();
        let mut inputs = Vec::new();

        // Collect all non-empty in-memory drafts (across all open/closed tabs,
        // parent repos, submodules, and previously visited commits).
        for draft in self.review.drafts.values() {
            let has_content = !draft.comments.is_empty()
                || !draft.summary.trim().is_empty()
                || draft.verdict.is_some();
            if !has_content {
                continue;
            }
            let (request, display_name, work_dir, bundle) = if let Some((tab, context)) =
                active_tab_by_key.get(&draft.key)
            {
                let Some(bundle) = self.bundle_for_tab(tab, cx) else {
                    continue;
                };
                let request = self.prepare_review_build_request_for_tab(tab, context, draft, cx);
                (
                    request,
                    context.repo_name.clone(),
                    Some(context.work_dir.clone()),
                    bundle,
                )
            } else {
                let origin = self
                    .tab_state
                    .workspaces
                    .repo_entry(&draft.repo_id)
                    .map(|entry| entry.origin.clone())
                    .unwrap_or_else(|| self.services.router.default_origin());
                let Some(bundle) = self.bundle_for_origin(&origin) else {
                    continue;
                };
                let work_dir = self.resolve_review_work_dir(
                    &draft.repo_id,
                    draft.submodule_path.as_deref(),
                    cx,
                );
                let display_name = self.resolve_review_repo_display_name(
                    &draft.repo_id,
                    draft.submodule_path.as_deref(),
                    cx,
                );
                let request = ReviewBuildRequest {
                    repo_id: draft.repo_id.clone(),
                    submodule_path: draft.submodule_path.clone(),
                    work_dir: work_dir.clone(),
                    target: draft.target.clone(),
                    draft: draft.clone(),
                    editing_id: None,
                    coverage: ReviewTabCoverageInput::None,
                    reviewer_fallback: reviewer_fallback.clone(),
                    use_draft_timestamp: true,
                };
                (request, display_name, work_dir, bundle)
            };
            let (workspace_id, workspace_name) =
                self.workspace_info_for_review_repo(&draft.repo_id, cx);
            inputs.push(MultiRepoReviewCandidateInput {
                request,
                bundle,
                display_name,
                work_dir,
                workspace_id,
                workspace_name,
            });
        }

        inputs
    }

    pub fn open_multi_repo_review_export_dialog(
        &mut self,
        preferred_workspace_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let inputs = self.collect_multi_repo_review_candidate_inputs(cx);
        if inputs.is_empty() {
            self.notify_review_toast(crate::t!("review.multi_export.empty").to_string(), cx);
            return;
        }

        let default_title = preferred_workspace_id
            .as_deref()
            .and_then(|id| self.tab_state.workspaces.get(id))
            .map(|ws| ws.name.clone())
            .unwrap_or_default();
        let review_store = self.review_store();
        let host = self.host.clone();
        let window_handle = window.window_handle();
        let app_weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let mut reviewer_cache: HashMap<Option<PathBuf>, ReviewAuthorRef> = HashMap::new();
            let mut raw_candidates = Vec::with_capacity(inputs.len());
            for input in inputs {
                let record = build_review_record_with_cache(
                    input.request,
                    &input.bundle,
                    &*review_store,
                    Some(&mut reviewer_cache),
                )
                .await;
                let excerpts = extract_excerpts_async(
                    &input.bundle,
                    input.work_dir.as_deref(),
                    &record.target,
                    &record.comments,
                )
                .await;
                raw_candidates.push(MultiRepoReviewCandidate {
                    record,
                    excerpts,
                    display_name: input.display_name,
                    workspace_id: input.workspace_id,
                    workspace_name: input.workspace_name,
                    selected: false,
                });
            }
            let candidates = finalize_multi_repo_review_candidates(
                raw_candidates,
                preferred_workspace_id.as_deref(),
            );
            let _ = window_handle.update(cx, |_, window, cx| {
                open_multi_repo_review_export_dialog_window(
                    candidates,
                    default_title,
                    app_weak,
                    host,
                    window,
                    cx,
                );
            });
        })
        .detach();
    }
}

fn open_multi_repo_review_export_dialog_window(
    candidates: Vec<MultiRepoReviewCandidate>,
    default_title: String,
    app_weak: gpui_kit::WeakEntity<AppShell>,
    host: Arc<dyn githunk_platform::AppHost>,
    window: &mut Window,
    cx: &mut App,
) {
    use gpui_kit::base::Disableable as _;
    use gpui_kit::component::ActiveTheme as _;
    use gpui_kit::component::Sizable as _;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    use gpui_kit::component::checkbox::Checkbox;
    use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
    use gpui_kit::component::input::{Input, InputState};
    use gpui_kit::component::scroll::ScrollableElement as _;
    use gpui_kit::{ClipboardItem, SharedString, div, px};

    let initial_selected: HashSet<usize> = candidates
        .iter()
        .enumerate()
        .filter_map(|(idx, candidate)| candidate.selected.then_some(idx))
        .collect();
    let selected_indices = cx.new(|_| initial_selected);
    let title_input = cx.new(|cx| {
        let mut input = InputState::new(window, cx)
            .placeholder(crate::t!("review.multi_export.title_placeholder").to_string());
        if !default_title.is_empty() {
            input.set_value(default_title, window, cx);
        }
        input
    });
    let records_rc: std::rc::Rc<Vec<MultiRepoReviewCandidate>> = std::rc::Rc::new(candidates);
    let dialog_title = crate::t!("review.multi_export.dialog_title").to_string();
    let subtitle = crate::t!("review.multi_export.description").to_string();
    let title_label = crate::t!("review.multi_export.title_label").to_string();
    let cancel_label = crate::t!("common.cancel").to_string();
    let preview_label = crate::t!("review.preview_markdown").to_string();
    let copy_label = crate::t!("review.copy_markdown").to_string();
    let export_label = crate::t!("review.export_markdown").to_string();
    let copied_toast = crate::t!("review.copied").to_string();
    let select_all_label = crate::t!("review.multi_export.select_all").to_string();
    let clear_selection_label = crate::t!("review.multi_export.clear_selection").to_string();

    window.defer(cx, move |window, cx| {
        let focus_target = title_input.clone();
        window.defer(cx, move |window, cx| {
            focus_target.read(cx).focus_handle(cx).focus(window, cx);
        });
        let dialog_id = std::rc::Rc::new(std::cell::Cell::new(None));
        let dialog_id_for_actions = dialog_id.clone();
        let opened_id = window.open_dialog(cx, move |dialog, _window, cx| {
            let colors = cx.theme().colors;
            let selected_set = selected_indices.read(cx).clone();
            let selected_count = selected_set.len();
            let total_count = records_rc.len();
            let mut rows = Vec::with_capacity(total_count);

            for (idx, candidate) in records_rc.iter().enumerate() {
                let record = &candidate.record;
                let checked = selected_set.contains(&idx);
                let counts = record.issue_counts();
                let target_text = match &record.target {
                    ReviewTarget::Commit { oid } => oid.chars().take(7).collect::<String>(),
                    ReviewTarget::CommitRange {
                        base_oid,
                        target_oid,
                        branch_name,
                    } => match branch_name {
                        Some(branch) => format!(
                            "{branch} ({}..{})",
                            base_oid.chars().take(7).collect::<String>(),
                            target_oid.chars().take(7).collect::<String>(),
                        ),
                        None => format!(
                            "{}..{}",
                            base_oid.chars().take(7).collect::<String>(),
                            target_oid.chars().take(7).collect::<String>(),
                        ),
                    },
                    ReviewTarget::PullRequest { number, .. } => format!("PR #{number}"),
                };
                let ws_suffix = candidate
                    .workspace_name
                    .as_deref()
                    .map(|name| format!(" · [{name}]"))
                    .unwrap_or_default();
                let summary_counts = crate::t!(
                    "review.multi_export.item_counts",
                    blockers = counts.blockers,
                    majors = counts.majors,
                    suggestions = counts.suggestions,
                    notes = counts.notes
                )
                .to_string();
                let label = format!(
                    "{}{ws_suffix}  —  {target_text}  ({summary_counts})",
                    candidate.display_name
                );
                let selected_entity = selected_indices.clone();
                rows.push(
                    Checkbox::new(SharedString::from(format!("multi-repo-review:{idx}")))
                        .checked(checked)
                        .label(label)
                        .on_click(move |is_checked, window, cx| {
                            selected_entity.update(cx, |set, cx| {
                                if *is_checked {
                                    set.insert(idx);
                                } else {
                                    set.remove(&idx);
                                }
                                cx.notify();
                            });
                            window.refresh();
                        })
                        .into_any_element(),
                );
            }

            let selected_for_all = selected_indices.clone();
            let selected_for_clear = selected_indices.clone();
            let selection_toolbar = div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(colors.muted_foreground)
                        .child(
                            crate::t!(
                                "review.multi_export.selected_summary",
                                selected = selected_count,
                                total = total_count
                            )
                            .to_string(),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(
                            Button::new("multi-repo-review-select-all")
                                .ghost()
                                .xsmall()
                                .label(select_all_label.clone())
                                .disabled(selected_count == total_count)
                                .on_click(move |_, window, cx| {
                                    selected_for_all.update(cx, |set, cx| {
                                        set.clear();
                                        set.extend(0..total_count);
                                        cx.notify();
                                    });
                                    window.refresh();
                                }),
                        )
                        .child(
                            Button::new("multi-repo-review-clear-selection")
                                .ghost()
                                .xsmall()
                                .label(clear_selection_label.clone())
                                .disabled(selected_count == 0)
                                .on_click(move |_, window, cx| {
                                    selected_for_clear.update(cx, |set, cx| {
                                        set.clear();
                                        cx.notify();
                                    });
                                    window.refresh();
                                }),
                        ),
                );

            let build_combined = {
                let records_rc = std::rc::Rc::clone(&records_rc);
                let selected_indices = selected_indices.clone();
                let title_input = title_input.clone();
                let app_weak = app_weak.clone();
                move |cx: &App| -> (String, String) {
                    let selected = selected_indices.read(cx);
                    let chosen: Vec<&MultiRepoReviewCandidate> = records_rc
                        .iter()
                        .enumerate()
                        .filter(|&(idx, _)| selected.contains(&idx))
                        .map(|(_, candidate)| candidate)
                        .collect();
                    let raw_title = title_input.read(cx).value().trim().to_string();
                    let title_opt = (!raw_title.is_empty()).then_some(raw_title.as_str());
                    let inputs: Vec<ReviewMarkdownInput<'_>> = chosen
                        .iter()
                        .map(|candidate| ReviewMarkdownInput {
                            record: &candidate.record,
                            repo_display_name: &candidate.display_name,
                            excerpts: &candidate.excerpts,
                        })
                        .collect();
                    let export_options = app_weak
                        .upgrade()
                        .map(|app| app.read(cx).review_markdown_export_options())
                        .unwrap_or_default();
                    let md =
                        githunk_plugin_review_api::format_multi_repo_review_markdown_with_options(
                            &inputs,
                            title_opt,
                            &export_options,
                        );
                    let records_only: Vec<ReviewRecord> =
                        chosen.iter().map(|c| c.record.clone()).collect();
                    let filename =
                        suggested_multi_repo_review_markdown_filename(&records_only, title_opt);
                    (md, filename)
                }
            };

            let build_for_preview = build_combined.clone();
            let build_for_copy = build_combined.clone();
            let build_for_export = build_combined;
            let id_for_preview = dialog_id_for_actions.clone();
            let id_for_copy = dialog_id_for_actions.clone();
            let id_for_export = dialog_id_for_actions.clone();
            let app_for_copy = app_weak.clone();
            let host_for_preview = host.clone();
            let host_for_export = host.clone();
            let copied_toast = copied_toast.clone();

            let footer = DialogFooter::new()
                .child(DialogClose::new().trigger({
                    let cancel_label = cancel_label.clone();
                    move |button| button.label(cancel_label.clone())
                }))
                .child(
                    Button::new("multi-repo-review-preview")
                        .secondary()
                        .label(preview_label.clone())
                        .disabled(selected_count == 0)
                        .on_click(move |_, window, cx| {
                            let (markdown, filename) = build_for_preview(cx);
                            if let Some(id) = id_for_preview.get() {
                                window.close_dialog_by_id(id, cx);
                            } else {
                                window.close_dialog(cx);
                            }
                            open_markdown_preview_dialog(
                                crate::t!("review.multi_export.preview_name").to_string(),
                                filename,
                                markdown,
                                host_for_preview.clone(),
                                window,
                                cx,
                            );
                        }),
                )
                .child(
                    Button::new("multi-repo-review-copy")
                        .secondary()
                        .label(copy_label.clone())
                        .disabled(selected_count == 0)
                        .on_click(move |_, window, cx| {
                            let (markdown, _) = build_for_copy(cx);
                            cx.write_to_clipboard(ClipboardItem::new_string(markdown));
                            let msg = copied_toast.clone();
                            app_for_copy
                                .update(cx, |app, cx| app.notify_review_toast(msg, cx))
                                .ok();
                            if let Some(id) = id_for_copy.get() {
                                window.close_dialog_by_id(id, cx);
                            } else {
                                window.close_dialog(cx);
                            }
                        }),
                )
                .child(
                    DialogAction::new().child(
                        Button::new("multi-repo-review-export")
                            .primary()
                            .label(export_label.clone())
                            .disabled(selected_count == 0)
                            .on_click(move |_, window, cx| {
                                let (markdown, filename) = build_for_export(cx);
                                if let Some(id) = id_for_export.get() {
                                    window.close_dialog_by_id(id, cx);
                                } else {
                                    window.close_dialog(cx);
                                }
                                export_markdown_bytes_to_downloads(
                                    filename,
                                    markdown.into_bytes(),
                                    host_for_export.clone(),
                                    cx,
                                );
                            }),
                    ),
                );

            let body = div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(colors.muted_foreground)
                        .child(subtitle.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(colors.muted_foreground)
                                .child(title_label.clone()),
                        )
                        .child(Input::new(&title_input).small()),
                )
                .child(selection_toolbar)
                .child(
                    div()
                        .w_full()
                        .max_h(px(280.0))
                        .overflow_y_scrollbar()
                        .p_2()
                        .rounded_md()
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.background)
                        .flex()
                        .flex_col()
                        .gap_2()
                        .children(rows),
                );

            dialog
                .width(px(620.0))
                .title(dialog_title.clone())
                .child(body)
                .footer(footer)
        });
        dialog_id.set(Some(opened_id));
    });
}
