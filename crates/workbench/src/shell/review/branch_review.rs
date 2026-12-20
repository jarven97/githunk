use super::*;

impl AppShell {
    pub fn restore_review_record(
        &mut self,
        record: &ReviewRecord,
        first_path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let common_dir = tab
            .read(cx)
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.context.common_dir.clone())
            .unwrap_or_default();

        tab.update(cx, |tab, cx| {
            tab.clear_commit_selection();
            cx.notify();
        });

        let mut is_range = false;
        match &record.target {
            ReviewTarget::Commit { oid } => {
                self.review.branch_context = None;
                if let Some(parsed) = parse_oid_hex(oid) {
                    self.select_commit(parsed, cx);
                }
            }
            ReviewTarget::CommitRange {
                base_oid,
                target_oid,
                branch_name,
            } => {
                if let (Some(base), Some(target)) =
                    (parse_oid_hex(base_oid), parse_oid_hex(target_oid))
                {
                    is_range = true;
                    self.review.branch_context =
                        branch_name.as_ref().map(|branch| BranchReviewContext {
                            common_dir: common_dir.clone(),
                            branch_ref: format!("refs/heads/{branch}"),
                            branch_name: branch.clone(),
                            base_branch: None,
                            base_oid: base,
                            target_oid: target,
                        });
                    self.select_commit_pair_exact(base, target, cx);
                }
            }
            ReviewTarget::PullRequest { head_oid, .. } => {
                self.review.branch_context = None;
                if let Some(parsed) = parse_oid_hex(head_oid) {
                    self.select_commit(parsed, cx);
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
        self.review
            .drafts
            .insert(context.key.clone(), restored_draft);
        self.review.editing_record_id = Some(record.id.clone());
        self.review.editing_record_created_at = Some(record.created_at);
        self.review.active_summary_key = None;
        self.review.pending = None;
        self.review.editing_comment_id = None;
        self.review_panel_collapsed = false;

        let target_file = first_path.or_else(|| {
            record
                .comments
                .first()
                .map(|comment| PathBuf::from(&comment.path))
        });
        if let Some(path) = target_file {
            if is_range {
                self.select_comparison_path(path, cx);
            } else {
                self.select_commit_path(path, cx);
            }
        }

        githunk_logger::app_log::info(
            "review",
            "restore-record",
            format!("{} ({} comments)", record.id, record.comments.len()),
        );
        cx.notify();
    }

    pub fn save_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.review.saving_review {
            return;
        }
        let Some(context) = self.review_context(cx) else {
            return;
        };
        let draft = self
            .review
            .drafts
            .get(&context.key)
            .cloned()
            .unwrap_or_else(|| new_draft(&context));
        let request = self.prepare_review_build_request(&context, &draft, cx);
        let bookmark = if self.review.bookmark_advance
            && let Some(branch) = self.review.branch_context.clone()
            && branch.common_dir == context.common_dir
            && context.pair.is_some_and(|pair| {
                pair.target == branch.target_oid && pair.base == branch.base_oid
            }) {
            Some(branch)
        } else {
            None
        };

        let Some(bundle) = self
            .active_tab()
            .and_then(|tab| self.bundle_for_tab(&tab, cx))
            .or_else(|| self.bundle_for_origin(&self.services.router.default_origin()))
        else {
            return;
        };
        self.review.saving_review = true;
        let review_store = self.review_store();
        let context_key = context.key;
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

            let app_weak = this;
            let updated = window_handle
                .update(cx, |_, window, cx| {
                    let _ = app_weak.update(cx, |app, cx| {
                        app.review.saving_review = false;
                        match result {
                            Ok((key, saved)) => {
                                app.finish_save_review(&key, &saved, window, cx);
                            }
                            Err(error) => {
                                githunk_logger::app_log::warn(
                                    "review",
                                    "save-record",
                                    error.to_string(),
                                );
                                app.notify_review_toast(
                                    crate::t!("review.save_failed", error = error.to_string())
                                        .to_string(),
                                    cx,
                                );
                            }
                        }
                    });
                })
                .is_ok();
            if !updated {
                let _ = app_weak.update(cx, |app, _| {
                    app.review.saving_review = false;
                });
            }
        })
        .detach();
    }

    pub(crate) fn finish_save_review(
        &mut self,
        context_key: &str,
        record: &ReviewRecord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pet_verdict = match record.verdict {
            ReviewVerdict::Approved => githunk_pet::PetReviewVerdict::Approved,
            ReviewVerdict::ChangesRequested => githunk_pet::PetReviewVerdict::ChangesRequested,
            ReviewVerdict::Commented => githunk_pet::PetReviewVerdict::Commented,
        };
        self.pet_git_event(githunk_pet::PetGitEvent::ReviewSubmitted(pet_verdict), cx);
        if let Some(repo) = self.active_repo_info(cx) {
            let verdict = match record.verdict {
                ReviewVerdict::Approved => crate::plugin::ReviewVerdictKind::Approved,
                ReviewVerdict::ChangesRequested => {
                    crate::plugin::ReviewVerdictKind::ChangesRequested
                }
                ReviewVerdict::Commented => crate::plugin::ReviewVerdictKind::Commented,
            };
            self.emit_plugin_event(
                crate::plugin::WorkbenchEvent::ReviewSubmitted {
                    origin: repo.origin,
                    worktree_path: repo.worktree_path,
                    record_id: record.id.clone(),
                    verdict,
                    comment_count: record.comments.len(),
                },
                cx,
            );
        }
        let display_name = self.resolve_review_repo_display_name(
            &record.repo_id,
            record.submodule_path.as_deref(),
            cx,
        );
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
        self.review.drafts.remove(context_key);
        self.review.editing_record_id = None;
        self.review.editing_record_created_at = None;
        self.review.finish_popover_open = false;
        if self.review.active_summary_key.as_deref() == Some(context_key)
            && let Some(input) = self.review.summary_input.clone()
        {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        if let Some(view) = self.activity_view.clone() {
            view.update(cx, |view, cx| view.notify_review_saved(cx));
        }
        self.notify_review_toast(crate::t!("review.saved").to_string(), cx);
        cx.notify();
    }

    pub(crate) fn notify_review_toast(&mut self, message: String, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab() {
            tab.update(cx, |tab, cx| {
                tab.notice = Some(message);
                cx.notify();
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_branch_review_pair(
        &mut self,
        tab: Entity<RepoTab>,
        common_dir: PathBuf,
        branch_ref: String,
        branch_name: String,
        tip: [u8; 20],
        resolved: Option<([u8; 20], Option<String>)>,
        notice: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some((base_oid, base_branch)) = resolved else {
            self.notify_review_toast(crate::t!("review.no_base_branch").to_string(), cx);
            return;
        };
        if base_oid == tip {
            self.notify_review_toast(crate::t!("review.nothing_to_review").to_string(), cx);
            return;
        }

        tab.update(cx, |tab, cx| {
            tab.clear_commit_selection();
            cx.notify();
        });
        self.review.editing_record_id = None;
        self.review.editing_record_created_at = None;
        self.review.branch_context = Some(BranchReviewContext {
            common_dir,
            branch_ref,
            branch_name,
            base_branch,
            base_oid,
            target_oid: tip,
        });
        self.select_commit_pair_exact(base_oid, tip, cx);
        if let Some(notice) = notice {
            self.notify_review_toast(notice, cx);
        }
        cx.notify();
    }

    pub fn start_branch_review(
        &mut self,
        branch_name: String,
        mode: BranchReviewMode,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let Some((tab_id, worktree, generation, context, branches, tips, tip, branch_ref)) = ({
            let tab_ref = tab.read(cx);
            tab_ref.snapshot.as_ref().and_then(|snapshot| {
                let tip = snapshot.ref_tip(&branch_name)?;
                let branch_ref = branch_ref_for(
                    snapshot.branches.as_slice(),
                    &snapshot.remote_branches,
                    &branch_name,
                )?;
                Some((
                    tab_ref.id,
                    tab_ref.active_worktree.clone(),
                    tab_ref.generation,
                    snapshot.context.clone(),
                    snapshot.branches.clone(),
                    snapshot.branch_tips.clone(),
                    tip,
                    branch_ref,
                ))
            })
        }) else {
            self.notify_review_toast(
                crate::t!("review.branch_missing", branch = branch_name.clone()).to_string(),
                cx,
            );
            return;
        };
        let default_base = resolve_default_base(&branches, &tips, &branch_name);
        if matches!(mode, BranchReviewMode::Base) {
            self.apply_branch_review_pair(
                tab,
                context.common_dir,
                branch_ref,
                branch_name,
                tip,
                default_base,
                None,
                cx,
            );
            return;
        }

        let Some(bundle) = self.bundle_for_tab(&tab, cx) else {
            return;
        };
        let review_store = self.review_store();
        cx.spawn(async move |this, cx| {
            let bookmark = review_store
                .bookmark_for(context.common_dir.clone(), branch_ref.clone())
                .await
                .ok()
                .flatten();
            let mut notice: Option<String> = None;
            let from_bookmark = if let Some(bookmark) = bookmark.as_ref()
                && let Some(last) = parse_oid_hex(&bookmark.last_reviewed_oid)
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
                            crate::t!("review.bookmark.rebased_fallback", base = fallback_base)
                                .to_string(),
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
            let _ = this.update(cx, |app, cx| {
                let is_current = app.repository_tab(tab_id, cx).is_some_and(|current| {
                    let tab_ref = current.read(cx);
                    tab_ref.active_worktree == worktree && tab_ref.generation == generation
                });
                if !is_current {
                    return;
                }
                app.apply_branch_review_pair(
                    tab,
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

    pub(crate) fn select_commit_pair_exact(
        &mut self,
        base: [u8; 20],
        target: [u8; 20],
        cx: &mut Context<Self>,
    ) {
        self.review.active_popover = None;
        self.review.pending_jump_popover = None;
        let Some(tab) = self.active_tab() else {
            return;
        };
        tab.update(cx, |tab, cx| {
            tab.compare_commit_pair(base, target);
            cx.notify();
        });
        if let Some((index, _, _)) = self.commit_row_position(target, cx) {
            self.reveal_commit_lane(index, cx);
        }
        self.sync_commit_file_tree(cx);
        let comparison = Comparison::Commits(CommitPair::new(base, target));
        self.load_comparison_files(tab.clone(), comparison, cx);
        self.load_comparison_diff(tab, cx);
        cx.notify();
    }

    pub fn clear_branch_bookmark(&mut self, branch_name: String, cx: &mut Context<Self>) {
        let Some(tab) = self.active_tab() else {
            return;
        };
        let snapshot = tab.read(cx).snapshot.clone();
        let Some(snapshot) = snapshot else {
            return;
        };
        let common_dir = snapshot.context.common_dir.clone();
        let Some(branch_ref) =
            branch_ref_for(&snapshot.branches, &snapshot.remote_branches, &branch_name)
        else {
            self.notify_review_toast(
                crate::t!("review.branch_missing", branch = branch_name.clone()).to_string(),
                cx,
            );
            return;
        };
        let review_store = self.review_store();
        cx.spawn(async move |this, cx| {
            match review_store
                .remove_bookmark(common_dir, branch_ref.clone())
                .await
            {
                Ok(_) => {
                    let _ = this.update(cx, |app, cx| {
                        if app
                            .review
                            .branch_context
                            .as_ref()
                            .is_some_and(|branch| branch.branch_ref == branch_ref)
                        {
                            app.review.branch_context = None;
                        }
                        app.notify_review_toast(
                            crate::t!("review.bookmark.cleared").to_string(),
                            cx,
                        );
                        cx.notify();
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
