use std::path::PathBuf;
use std::rc::Rc;

use githunk_core::oid_hex;
use githunk_plugin_api::{ActionNotification, NotificationLevel, WorkbenchEvent};
use githunk_plugin_review_api::{
    BranchReviewBookmark, ReviewDraft, ReviewRecord, ReviewTarget, ReviewVerdict,
};
use gpui_kit::{Context, Window};

use super::{
    BranchReviewContext, BranchReviewMode, ReviewController, build_review_record_async, new_draft,
    now_ts, resolve_default_base,
};

impl ReviewController {
    pub fn restore_record(
        &mut self,
        record: &ReviewRecord,
        first_path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.diff_host.clone() else {
            return;
        };
        let common_dir = host
            .active_diff_context(cx)
            .map(|ctx| ctx.common_dir)
            .unwrap_or_default();

        let mut is_range = false;
        match &record.target {
            ReviewTarget::Commit { oid } => {
                self.branch_context = None;
                if let Some(parsed) = githunk_core::parse_oid(oid) {
                    host.open_commit_target(parsed, cx);
                }
            }
            ReviewTarget::CommitRange {
                base_oid,
                target_oid,
                branch_name,
            } => {
                if let (Some(base), Some(target)) = (
                    githunk_core::parse_oid(base_oid),
                    githunk_core::parse_oid(target_oid),
                ) {
                    is_range = true;
                    self.branch_context = branch_name.as_ref().map(|branch| BranchReviewContext {
                        common_dir: common_dir.clone(),
                        branch_ref: format!("refs/heads/{branch}"),
                        branch_name: branch.clone(),
                        base_branch: None,
                        base_oid: base,
                        target_oid: target,
                    });
                    host.open_commit_pair_target(base, target, cx);
                }
            }
            ReviewTarget::PullRequest { head_oid, .. } => {
                self.branch_context = None;
                if let Some(parsed) = githunk_core::parse_oid(head_oid) {
                    host.open_commit_target(parsed, cx);
                }
            }
        }

        let Some(context) = self.review_context(cx) else {
            return;
        };
        let restored_draft = ReviewDraft {
            key: context.key.clone(),
            repo_id: context.repo_id.clone(),
            submodule_path: context.submodule_path.clone(),
            target: context.target.clone(),
            comments: record.comments.clone(),
            summary: record.summary.clone(),
            selected_reviewees: record.reviewees.clone(),
            verdict: Some(record.verdict),
            updated_at: record.updated_at,
        };
        self.drafts.insert(context.key.clone(), restored_draft);
        self.dirty_draft_keys.remove(&context.key);
        self.saved_record_ids
            .insert(context.key.clone(), (record.id.clone(), record.created_at));
        self.editing_record_id = Some(record.id.clone());
        self.editing_record_created_at = Some(record.created_at);
        self.active_summary_key = None;
        self.pending = None;
        self.editing_comment_id = None;
        let active_win = cx.active_window().map(|w| w.window_id());
        self.window_ui_states
            .entry(active_win)
            .or_default()
            .panel_collapsed = false;

        let target_file = first_path.or_else(|| {
            record
                .comments
                .first()
                .map(|comment| PathBuf::from(&comment.path))
        });
        if let Some(path) = target_file {
            host.select_diff_file(path, is_range, cx);
        }

        githunk_logger::app_log::info(
            "review",
            "restore-record",
            format!("{} ({} comments)", record.id, record.comments.len()),
        );
        self.notify_all(cx);
    }

    pub fn save_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving_review {
            return;
        }
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let draft = self
            .drafts
            .get(&context.key)
            .cloned()
            .unwrap_or_else(|| new_draft(&context));
        let request = self.prepare_build_request(&context, &draft, true);
        let bookmark = if self.bookmark_advance
            && let Some(branch) = self.branch_context.clone()
            && branch.common_dir == context.common_dir
            && context.pair.is_some_and(|pair| {
                pair.target == branch.target_oid && pair.base == branch.base_oid
            }) {
            Some(branch)
        } else {
            None
        };

        let Some(bundle) = self.bundle_for_origin(&context.diff.origin) else {
            return;
        };
        self.saving_review = true;
        let review_store = Rc::clone(&self.store);
        let context_key = context.key;
        let origin = context.diff.origin;
        let work_dir = context.work_dir;
        let display_name = context.repo_name;
        let window_handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let record = build_review_record_async(request, &bundle, &*review_store).await;
            let save_result = review_store.save_record(record.clone()).await;
            let result = match save_result {
                Ok(()) => {
                    if let Some(branch) = bookmark {
                        let bookmark_entry = BranchReviewBookmark {
                            repo_common_dir: branch.common_dir,
                            branch_ref: branch.branch_ref,
                            last_reviewed_oid: oid_hex(&branch.target_oid),
                            base_branch: branch.base_branch,
                            last_review_id: record.id.clone(),
                            updated_at: now_ts(),
                        };
                        if let Err(error) = review_store.upsert_bookmark(bookmark_entry).await {
                            githunk_logger::app_log::warn(
                                "review",
                                "save-bookmark",
                                error.to_string(),
                            );
                        }
                    }
                    Ok((context_key, record))
                }
                Err(error) => Err(error),
            };

            let ctrl_weak = this;
            let updated = window_handle
                .update(cx, |_, window, cx| {
                    let _ = ctrl_weak.update(cx, |ctrl, cx| {
                        ctrl.saving_review = false;
                        match result {
                            Ok((key, saved)) => {
                                ctrl.finish_save_review(
                                    &key,
                                    &saved,
                                    origin.clone(),
                                    work_dir.clone(),
                                    &display_name,
                                    window,
                                    cx,
                                );
                            }
                            Err(error) => {
                                githunk_logger::app_log::warn(
                                    "review",
                                    "save-record",
                                    error.to_string(),
                                );
                                ctrl.notify_toast(
                                    rust_i18n::t!("runtime.save_failed", error = error.to_string())
                                        .into_owned(),
                                    cx,
                                );
                            }
                        }
                    });
                })
                .is_ok();
            if !updated {
                let _ = ctrl_weak.update(cx, |ctrl, _| {
                    ctrl.saving_review = false;
                });
            }
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finish_save_review(
        &mut self,
        context_key: &str,
        record: &ReviewRecord,
        _origin: githunk_core::RepoOrigin,
        _worktree_path: PathBuf,
        display_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(host) = self.diff_host.as_ref() {
            let (level, verdict_label) = match record.verdict {
                ReviewVerdict::Approved => (NotificationLevel::Success, "Approved"),
                ReviewVerdict::ChangesRequested => {
                    (NotificationLevel::Warning, "Changes requested")
                }
                ReviewVerdict::Commented => (NotificationLevel::Info, "Commented"),
            };
            let message = format!(
                "{verdict_label}: {} ({} comments)",
                display_name,
                record.comments.len()
            );
            host.emit_event(
                WorkbenchEvent::ActionNotified {
                    notification: ActionNotification {
                        level,
                        message,
                        category: Some("review".to_owned()),
                        silent: true,
                    },
                },
                cx,
            );
            host.emit_event(
                WorkbenchEvent::ActivityDataInvalidated {
                    scope: Some("review".to_owned()),
                },
                cx,
            );
        }
        githunk_logger::app_log::info(
            "review",
            "save-record",
            format!(
                "{} ({}, {} comments)",
                record.id,
                display_name,
                record.comments.len()
            ),
        );
        self.saved_record_ids.insert(
            context_key.to_owned(),
            (record.id.clone(), record.created_at),
        );
        self.dirty_draft_keys.remove(context_key);
        self.editing_record_id = Some(record.id.clone());
        self.editing_record_created_at = Some(record.created_at);
        let _ = window;
        self.notify_toast(rust_i18n::t!("runtime.saved").into_owned(), cx);
        self.notify_all(cx);
    }

    pub(crate) fn notify_toast(&self, message: String, cx: &mut Context<Self>) {
        if let Some(host) = self.diff_host.as_ref() {
            host.show_tab_notice(message, cx);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_branch_review_pair(
        &mut self,
        common_dir: PathBuf,
        branch_ref: String,
        branch_name: String,
        tip: [u8; 20],
        resolved: Option<([u8; 20], Option<String>)>,
        notice: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some((base_oid, base_branch)) = resolved else {
            self.notify_toast(rust_i18n::t!("runtime.no_base_branch").into_owned(), cx);
            return;
        };
        if base_oid == tip {
            self.notify_toast(rust_i18n::t!("runtime.nothing_to_review").into_owned(), cx);
            return;
        }

        self.editing_record_id = None;
        self.editing_record_created_at = None;
        self.active_popover = None;
        self.pending_jump_popover = None;
        self.branch_context = Some(BranchReviewContext {
            common_dir,
            branch_ref,
            branch_name,
            base_branch,
            base_oid,
            target_oid: tip,
        });
        if let Some(host) = self.diff_host.as_ref() {
            host.open_commit_pair_target(base_oid, tip, cx);
        }
        if let Some(notice) = notice {
            self.notify_toast(notice, cx);
        }
        self.notify_all(cx);
    }

    pub fn start_branch_review(
        &mut self,
        branch_name: String,
        mode: BranchReviewMode,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.diff_host.clone() else {
            return;
        };
        let Some(info) = host.branch_ref_info(&branch_name, cx) else {
            self.notify_toast(
                rust_i18n::t!("runtime.branch_missing", branch = branch_name.clone()).into_owned(),
                cx,
            );
            return;
        };
        let default_base = resolve_default_base(&info.branches, &info.branch_tips, &branch_name);
        if matches!(mode, BranchReviewMode::Base) {
            self.apply_branch_review_pair(
                info.repo_context.common_dir,
                info.branch_ref,
                branch_name,
                info.tip,
                default_base,
                None,
                cx,
            );
            return;
        }

        let origin = host
            .active_diff_context(cx)
            .map(|ctx| ctx.origin)
            .unwrap_or_else(|| host.router().default_origin());
        let Some(bundle) = self.bundle_for_origin(&origin) else {
            return;
        };
        let review_store = Rc::clone(&self.store);
        let tab_id = info.tab_id;
        let worktree = info.worktree;
        let generation = info.generation;
        let context = info.repo_context;
        let branch_ref = info.branch_ref;
        let tip = info.tip;
        cx.spawn(async move |this, cx| {
            let bookmark = review_store
                .bookmark_for(context.common_dir.clone(), branch_ref.clone())
                .await
                .ok()
                .flatten();
            let mut notice: Option<String> = None;
            let from_bookmark = if let Some(bookmark) = bookmark.as_ref()
                && let Some(last) = githunk_core::parse_oid(&bookmark.last_reviewed_oid)
            {
                match bundle
                    .read
                    .is_ancestor_oid(context.clone(), last, tip)
                    .await
                {
                    Ok(true) => Some((last, bookmark.base_branch.clone())),
                    Ok(false) => {
                        let fallback_base = bookmark
                            .base_branch
                            .clone()
                            .unwrap_or_else(|| "merge-base".to_string());
                        notice = Some(
                            rust_i18n::t!(
                                "runtime.bookmark_rebased_fallback",
                                base = fallback_base
                            )
                            .into_owned(),
                        );
                        bundle
                            .read
                            .merge_base_oid(context.clone(), oid_hex(&last), oid_hex(&tip))
                            .await
                            .ok()
                            .flatten()
                            .map(|base| (base, bookmark.base_branch.clone()))
                    }
                    Err(_) => None,
                }
            } else {
                None
            };
            let resolved = from_bookmark.or(default_base);
            let _ = this.update(cx, |ctrl, cx| {
                if !host.is_tab_current(tab_id, &worktree, generation, cx) {
                    return;
                }
                ctrl.apply_branch_review_pair(
                    context.common_dir,
                    branch_ref,
                    branch_name,
                    tip,
                    resolved,
                    notice,
                    cx,
                );
            });
        })
        .detach();
    }

    pub fn clear_branch_bookmark(&mut self, branch_name: String, cx: &mut Context<Self>) {
        let Some(host) = self.diff_host.as_ref() else {
            return;
        };
        let Some(info) = host.branch_ref_info(&branch_name, cx) else {
            self.notify_toast(
                rust_i18n::t!("runtime.branch_missing", branch = branch_name.clone()).into_owned(),
                cx,
            );
            return;
        };
        let common_dir = info.repo_context.common_dir;
        let branch_ref = info.branch_ref;
        let review_store = Rc::clone(&self.store);
        cx.spawn(async move |this, cx| {
            match review_store
                .remove_bookmark(common_dir, branch_ref.clone())
                .await
            {
                Ok(_) => {
                    let _ = this.update(cx, |ctrl, cx| {
                        if ctrl
                            .branch_context
                            .as_ref()
                            .is_some_and(|branch| branch.branch_ref == branch_ref)
                        {
                            ctrl.branch_context = None;
                        }
                        ctrl.notify_toast(
                            rust_i18n::t!("runtime.bookmark_cleared").into_owned(),
                            cx,
                        );
                        ctrl.notify_all(cx);
                    });
                }
                Err(error) => {
                    githunk_logger::app_log::warn("review", "clear-bookmark", error.to_string())
                }
            }
        })
        .detach();
    }
}
