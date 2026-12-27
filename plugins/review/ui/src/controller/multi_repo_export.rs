use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_review_api::{
    ReviewAuthorRef, ReviewDraft, ReviewMarkdownInput, ReviewRecord, ReviewTarget,
    format_multi_repo_review_markdown_with_options, suggested_multi_repo_review_markdown_filename,
};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Focusable, WeakEntity, Window, rems};

use super::{
    MultiRepoReviewCandidate, MultiRepoReviewCandidateInput, ReviewBuildRequest, ReviewContext,
    ReviewController, ReviewTabCoverageInput, build_review_record_with_cache,
    extract_excerpts_async, finalize_multi_repo_review_candidates, now_ts,
    open_markdown_preview_dialog,
};

impl ReviewController {
    pub(crate) fn prepare_build_request(
        &self,
        context: &ReviewContext,
        draft: &ReviewDraft,
        is_active_tab: bool,
    ) -> ReviewBuildRequest {
        let reviewer_fallback = rust_i18n::t!("runtime.reviewer_me").into_owned();
        let editing_id = self
            .saved_record_ids
            .get(&context.key)
            .cloned()
            .or_else(|| {
                if is_active_tab && let Some(existing_id) = self.editing_record_id.clone() {
                    let timestamp = now_ts();
                    Some((
                        existing_id,
                        self.editing_record_created_at.unwrap_or(timestamp),
                    ))
                } else {
                    None
                }
            });
        let coverage = if let Some(repo_context) = context.diff.repo_context.clone() {
            if let Some(pair) = context.pair {
                ReviewTabCoverageInput::Pair {
                    repo_context,
                    base: pair.base,
                    target: pair.target,
                    total_files: context.diff.total_files,
                    use_mailmap: context.diff.use_mailmap,
                }
            } else if let Some(oid) = context.commit_oid {
                let author =
                    context
                        .diff
                        .target_author
                        .as_ref()
                        .map(|(name, email)| ReviewAuthorRef {
                            name: name.clone(),
                            email: email.clone(),
                        });
                ReviewTabCoverageInput::Commit {
                    repo_context,
                    oid,
                    total_files: context.diff.total_files,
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

    pub(crate) fn collect_multi_repo_candidate_inputs(
        &self,
        cx: &App,
    ) -> Vec<MultiRepoReviewCandidateInput> {
        let Some(host) = self.diff_host.as_ref() else {
            return Vec::new();
        };
        let mut active_by_key: HashMap<String, ReviewContext> = HashMap::new();
        for diff in host.open_diff_contexts(cx) {
            if let Some(context) = self.review_context_from_diff(diff) {
                active_by_key.insert(context.key.clone(), context);
            }
        }
        let active_key = self.review_context(cx).map(|ctx| ctx.key);
        let reviewer_fallback = rust_i18n::t!("runtime.reviewer_me").into_owned();
        let mut inputs = Vec::new();

        for draft in self.drafts.values() {
            let has_content = !draft.comments.is_empty()
                || !draft.summary.trim().is_empty()
                || draft.verdict.is_some();
            if !has_content {
                continue;
            }
            let repo_info =
                host.resolve_repo_info(&draft.repo_id, draft.submodule_path.as_deref(), cx);
            let (request, display_name, work_dir, bundle) =
                if let Some(context) = active_by_key.get(&draft.key) {
                    let Some(bundle) = self.bundle_for_origin(&context.diff.origin) else {
                        continue;
                    };
                    let is_active = active_key.as_deref() == Some(context.key.as_str());
                    let request = self.prepare_build_request(context, draft, is_active);
                    (
                        request,
                        context.repo_name.clone(),
                        Some(context.work_dir.clone()),
                        bundle,
                    )
                } else {
                    let Some(bundle) = self.bundle_for_origin(&repo_info.origin) else {
                        continue;
                    };
                    let request = ReviewBuildRequest {
                        repo_id: draft.repo_id.clone(),
                        submodule_path: draft.submodule_path.clone(),
                        work_dir: repo_info.work_dir.clone(),
                        target: draft.target.clone(),
                        draft: draft.clone(),
                        editing_id: None,
                        coverage: ReviewTabCoverageInput::None,
                        reviewer_fallback: reviewer_fallback.clone(),
                        use_draft_timestamp: true,
                    };
                    (request, repo_info.display_name, repo_info.work_dir, bundle)
                };
            inputs.push(MultiRepoReviewCandidateInput {
                request,
                bundle,
                display_name,
                work_dir,
                workspace_id: repo_info.workspace_id,
                workspace_name: repo_info.workspace_name,
            });
        }

        inputs
    }

    pub fn open_multi_repo_export_dialog(
        &mut self,
        preferred_workspace_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(diff_host) = self.diff_host.as_ref() else {
            return;
        };
        let inputs = self.collect_multi_repo_candidate_inputs(cx);
        if inputs.is_empty() {
            self.notify_toast(rust_i18n::t!("runtime.multi_export_empty").into_owned(), cx);
            return;
        }

        let default_title = preferred_workspace_id
            .as_deref()
            .and_then(|id| diff_host.workspace_name(id, cx))
            .unwrap_or_default();
        let review_store = Rc::clone(&self.store);
        let host = diff_host.host();
        let window_handle = window.window_handle();
        let ctrl_weak = cx.weak_entity();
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
                open_multi_repo_export_dialog_window(
                    candidates,
                    default_title,
                    ctrl_weak,
                    host,
                    window,
                    cx,
                );
            });
        })
        .detach();
    }
}

fn open_multi_repo_export_dialog_window(
    candidates: Vec<MultiRepoReviewCandidate>,
    default_title: String,
    ctrl_weak: WeakEntity<ReviewController>,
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
    use gpui_kit::{ClipboardItem, SharedString, div};

    let initial_selected: HashSet<usize> = candidates
        .iter()
        .enumerate()
        .filter_map(|(idx, candidate)| candidate.selected.then_some(idx))
        .collect();
    let selected_indices = cx.new(|_| initial_selected);
    let title_input = cx.new(|cx| {
        let mut input = InputState::new(window, cx)
            .placeholder(rust_i18n::t!("runtime.multi_export_title_placeholder").into_owned());
        if !default_title.is_empty() {
            input.set_value(default_title, window, cx);
        }
        input
    });
    let records_rc: Rc<Vec<MultiRepoReviewCandidate>> = Rc::new(candidates);
    let dialog_title = rust_i18n::t!("runtime.multi_export_dialog_title").into_owned();
    let subtitle = rust_i18n::t!("runtime.multi_export_description").into_owned();
    let title_label = rust_i18n::t!("runtime.multi_export_title_label").into_owned();
    let cancel_label = rust_i18n::t!("runtime.cancel").into_owned();
    let preview_label = rust_i18n::t!("inspector.preview_markdown").into_owned();
    let copy_label = rust_i18n::t!("runtime.copy_markdown").into_owned();
    let export_label = rust_i18n::t!("runtime.export_markdown").into_owned();
    let copied_toast = rust_i18n::t!("runtime.copied").into_owned();
    let select_all_label = rust_i18n::t!("runtime.multi_export_select_all").into_owned();
    let clear_selection_label = rust_i18n::t!("runtime.multi_export_clear_selection").into_owned();

    window.defer(cx, move |window, cx| {
        let focus_target = title_input.clone();
        window.defer(cx, move |window, cx| {
            focus_target.read(cx).focus_handle(cx).focus(window, cx);
        });
        let dialog_id = Rc::new(std::cell::Cell::new(None));
        let dialog_id_for_actions = dialog_id.clone();
        let opened_id = window.open_dialog(cx, move |dialog, window, cx| {
            let colors = cx.theme().colors;
            let selected_set = selected_indices.read(cx).clone();
            let selected_count = selected_set.len();
            let total_count = records_rc.len();
            let mut rows = Vec::with_capacity(total_count);

            for (idx, candidate) in records_rc.iter().enumerate() {
                let record = &candidate.record;
                let checked = selected_set.contains(&idx);
                let counts = record.comment_counts();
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
                let summary_counts = rust_i18n::t!(
                    "runtime.multi_export_item_counts",
                    total = counts.total,
                    unresolved = counts.unresolved
                )
                .into_owned();
                let label = format!(
                    "{}{ws_suffix}  —  {target_text}  ({summary_counts})",
                    candidate.display_name
                );
                let selected_entity = selected_indices.clone();
                let item_key = format!(
                    "multi-repo-review:{}:{target_text}",
                    candidate.record.repo_id
                );
                rows.push(
                    Checkbox::new(SharedString::from(item_key))
                        .checked(checked)
                        .label(label)
                        .on_click(move |is_checked, _, cx| {
                            selected_entity.update(cx, |set, cx| {
                                if *is_checked {
                                    set.insert(idx);
                                } else {
                                    set.remove(&idx);
                                }
                                cx.notify();
                            });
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
                    div().text_xs().text_color(colors.muted_foreground).child(
                        rust_i18n::t!(
                            "runtime.multi_export_selected_summary",
                            selected = selected_count,
                            total = total_count
                        )
                        .into_owned(),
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
                let records_rc = Rc::clone(&records_rc);
                let selected_indices = selected_indices.clone();
                let title_input = title_input.clone();
                let ctrl_weak = ctrl_weak.clone();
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
                    let export_options = ctrl_weak
                        .upgrade()
                        .map(|ctrl| ctrl.read(cx).markdown_export_options())
                        .unwrap_or_default();
                    let md = format_multi_repo_review_markdown_with_options(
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
            let ctrl_for_copy = ctrl_weak.clone();
            let ctrl_for_export = ctrl_weak.clone();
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
                                rust_i18n::t!("runtime.multi_export_preview_name").into_owned(),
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
                            ctrl_for_copy
                                .update(cx, |ctrl, cx| ctrl.notify_toast(msg, cx))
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
                                let preferred_dir = ctrl_for_export
                                    .upgrade()
                                    .and_then(|ctrl| ctrl.read(cx).preferred_export_dir());
                                githunk_plugin_api::export_file_bytes_to_dir_or_prompt(
                                    "review",
                                    preferred_dir,
                                    filename,
                                    markdown.into_bytes(),
                                    host_for_export.clone(),
                                    None,
                                    cx,
                                );
                            }),
                    ),
                );

            let body = div()
                .flex()
                .flex_col()
                .gap_2p5()
                .child(
                    div()
                        .text_xs()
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
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(title_label.clone()),
                        )
                        .child(Input::new(&title_input)),
                )
                .child(selection_toolbar)
                .child(
                    div()
                        .w_full()
                        .max_h(rems(17.5))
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
                .width(window.rem_size() * 38.75)
                .title(dialog_title.clone())
                .child(body)
                .footer(footer)
        });
        dialog_id.set(Some(opened_id));
    });
}
