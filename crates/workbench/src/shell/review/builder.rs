use super::*;

pub(crate) enum ReviewTabCoverageInput {
    None,
    Pair {
        repo_context: RepoContext,
        base: [u8; 20],
        target: [u8; 20],
        total_files: u32,
        use_mailmap: bool,
    },
    Commit {
        repo_context: RepoContext,
        oid: [u8; 20],
        total_files: u32,
        author: Option<ReviewAuthorRef>,
    },
}

pub(crate) struct ReviewBuildRequest {
    pub(crate) repo_id: String,
    pub(crate) submodule_path: Option<String>,
    pub(crate) work_dir: Option<PathBuf>,
    pub(crate) target: ReviewTarget,
    pub(crate) draft: ReviewDraft,
    pub(crate) editing_id: Option<(String, i64)>,
    pub(crate) coverage: ReviewTabCoverageInput,
    pub(crate) reviewer_fallback: String,
    pub(crate) use_draft_timestamp: bool,
}

pub(crate) struct MultiRepoReviewCandidateInput {
    pub(crate) request: ReviewBuildRequest,
    pub(crate) bundle: std::rc::Rc<githunk_backend::RepoServiceBundle>,
    pub(crate) display_name: String,
    pub(crate) work_dir: Option<PathBuf>,
    pub(crate) workspace_id: Option<String>,
    pub(crate) workspace_name: Option<String>,
}

pub(crate) async fn resolve_configured_reviewer(
    bundle: &githunk_backend::RepoServiceBundle,
    repo_ctx: Option<RepoContext>,
    work_dir: Option<&Path>,
    fallback_name: String,
) -> ReviewAuthorRef {
    let ctx = match repo_ctx {
        Some(ctx) => Some(ctx),
        None => match work_dir {
            Some(dir) => bundle.read.open_repo_context(dir.to_path_buf()).await.ok(),
            None => None,
        },
    };
    let (name, email) = match ctx {
        Some(ctx) => bundle
            .read
            .read_git_user_identity(ctx)
            .await
            .unwrap_or((None, None)),
        None => (None, None),
    };
    ReviewAuthorRef {
        name: name.unwrap_or(fallback_name),
        email: email.unwrap_or_default(),
    }
}

pub(crate) async fn build_review_record_async(
    request: ReviewBuildRequest,
    bundle: &githunk_backend::RepoServiceBundle,
    store: &dyn githunk_plugin_review_api::AsyncReviewStore,
) -> ReviewRecord {
    build_review_record_with_cache(request, bundle, store, None).await
}

pub(crate) async fn build_review_record_with_cache(
    request: ReviewBuildRequest,
    bundle: &githunk_backend::RepoServiceBundle,
    store: &dyn githunk_plugin_review_api::AsyncReviewStore,
    reviewer_cache: Option<&mut HashMap<Option<PathBuf>, ReviewAuthorRef>>,
) -> ReviewRecord {
    let timestamp = if request.use_draft_timestamp {
        request.draft.updated_at.max(now_ts())
    } else {
        now_ts()
    };
    let (id, created_at) = if let Some(editing) = request.editing_id {
        editing
    } else {
        store
            .find_latest_record_for_target(
                request.repo_id.clone(),
                request.submodule_path.clone(),
                request.target.clone(),
            )
            .await
            .ok()
            .flatten()
            .map(|existing| (existing.id, existing.created_at))
            .unwrap_or_else(|| (new_ledger_id(), timestamp))
    };

    let (
        coverage_ctx,
        reviewees,
        covered_commits,
        covered_insertions,
        covered_deletions,
        total_files,
    ) = match request.coverage {
        ReviewTabCoverageInput::None => (
            None,
            if request.use_draft_timestamp {
                request.draft.selected_reviewees.clone()
            } else {
                Vec::new()
            },
            0,
            0,
            0,
            0,
        ),
        ReviewTabCoverageInput::Pair {
            repo_context,
            base,
            target,
            total_files,
            use_mailmap,
        } => {
            let coverage = match bundle
                .read
                .load_range_author_summary(repo_context.clone(), base, target, use_mailmap)
                .await
            {
                Ok(summary) => {
                    let reviewees = summary
                        .authors
                        .iter()
                        .map(|author| ReviewAuthorRef {
                            name: author.name.clone(),
                            email: author.email.clone(),
                        })
                        .collect();
                    (
                        reviewees,
                        summary.commit_count,
                        summary.insertions,
                        summary.deletions,
                        total_files,
                    )
                }
                Err(error) => {
                    githunk_logger::app_log::warn("review", "range-coverage", error.to_string());
                    (Vec::new(), 0, 0, 0, total_files)
                }
            };
            (
                Some(repo_context),
                coverage.0,
                coverage.1,
                coverage.2,
                coverage.3,
                coverage.4,
            )
        }
        ReviewTabCoverageInput::Commit {
            repo_context,
            oid,
            total_files,
            author,
        } => {
            let reviewees = author.into_iter().collect();
            let (insertions, deletions) = bundle
                .read
                .scan_repo_line_stats_for_oids(repo_context.clone(), vec![oid])
                .await
                .ok()
                .and_then(|mut stats| stats.remove(&oid))
                .map(|stats| (stats.insertions as u64, stats.deletions as u64))
                .unwrap_or((0, 0));
            (
                Some(repo_context),
                reviewees,
                1,
                insertions,
                deletions,
                total_files,
            )
        }
    };

    let reviewer_key = request.work_dir.clone();
    let reviewer = if let Some(cache) = reviewer_cache {
        if let Some(cached) = cache.get(&reviewer_key) {
            cached.clone()
        } else {
            let resolved = if request.work_dir.is_some() || coverage_ctx.is_some() {
                resolve_configured_reviewer(
                    bundle,
                    coverage_ctx,
                    request.work_dir.as_deref(),
                    request.reviewer_fallback,
                )
                .await
            } else {
                ReviewAuthorRef {
                    name: request.reviewer_fallback,
                    email: String::new(),
                }
            };
            cache.insert(reviewer_key, resolved.clone());
            resolved
        }
    } else if request.work_dir.is_some() || coverage_ctx.is_some() {
        resolve_configured_reviewer(
            bundle,
            coverage_ctx,
            request.work_dir.as_deref(),
            request.reviewer_fallback,
        )
        .await
    } else {
        ReviewAuthorRef {
            name: request.reviewer_fallback,
            email: String::new(),
        }
    };

    ReviewRecord {
        id,
        source: ReviewSource::Local,
        repo_id: request.repo_id,
        submodule_path: request.submodule_path,
        target: request.target,
        reviewer,
        reviewees,
        verdict: request
            .draft
            .verdict
            .unwrap_or_else(|| smart_default_verdict(&request.draft.comments)),
        summary: request.draft.summary,
        comments: request.draft.comments,
        total_files,
        covered_commits,
        covered_insertions,
        covered_deletions,
        created_at,
        updated_at: if request.use_draft_timestamp {
            request.draft.updated_at
        } else {
            timestamp
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BranchReviewMode {
    Incremental,
    Base,
}

pub fn smart_default_verdict(comments: &[ReviewComment]) -> ReviewVerdict {
    if comments
        .iter()
        .any(|comment| !comment.resolved && comment.severity == ReviewSeverity::Blocker)
    {
        ReviewVerdict::ChangesRequested
    } else if comments.is_empty() {
        ReviewVerdict::Approved
    } else {
        ReviewVerdict::Commented
    }
}

/// Extracts code excerpts for review comments directly from Git diffs on demand.
///
/// Falls back gracefully to an empty map (file path + line range only in
/// Markdown) if the repository directory, commit, or diff is unavailable.
pub async fn extract_excerpts_async(
    bundle: &githunk_backend::RepoServiceBundle,
    work_dir: Option<&Path>,
    target: &ReviewTarget,
    comments: &[ReviewComment],
) -> HashMap<String, String> {
    let mut excerpts = HashMap::new();
    if comments.is_empty() {
        return excerpts;
    }

    // Reuse persisted code excerpts first so exports still include snippets
    // even if the local or remote repository has been removed.
    for comment in comments {
        if let Some(saved) = comment
            .code_excerpt
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            excerpts.insert(comment.id.clone(), saved.to_owned());
        }
    }

    let Some(work_dir) = work_dir else {
        return excerpts;
    };

    let mut seen_paths = HashSet::new();
    let mut changes = Vec::new();
    for comment in comments {
        if !excerpts.contains_key(&comment.id)
            && comment.start_line.is_some()
            && seen_paths.insert(comment.path.clone())
        {
            changes.push(FileChange {
                path: PathBuf::from(&comment.path),
                old_path: None,
                staged: Some(ChangeKind::Modified),
                unstaged: None,
            });
        }
    }
    if changes.is_empty() {
        return excerpts;
    }

    let Ok(repo_ctx) = bundle.read.open_repo_context(work_dir.to_path_buf()).await else {
        return excerpts;
    };
    let diffs = match target {
        ReviewTarget::Commit { oid } => {
            let Some(oid) = parse_oid_hex(oid) else {
                return excerpts;
            };
            bundle
                .read
                .load_commit_file_diffs(repo_ctx, oid, changes)
                .await
        }
        ReviewTarget::CommitRange {
            base_oid,
            target_oid,
            ..
        } => {
            let (Some(base), Some(target)) = (parse_oid_hex(base_oid), parse_oid_hex(target_oid))
            else {
                return excerpts;
            };
            bundle
                .read
                .load_commit_pair_file_diffs(repo_ctx, CommitPair::new(base, target), changes)
                .await
        }
        ReviewTarget::PullRequest { head_oid, .. } => {
            let Some(oid) = parse_oid_hex(head_oid) else {
                return excerpts;
            };
            bundle
                .read
                .load_commit_file_diffs(repo_ctx, oid, changes)
                .await
        }
    };
    let Ok(diffs) = diffs else {
        return excerpts;
    };

    let diffs_by_path: HashMap<&Path, &[DiffRow]> = diffs
        .iter()
        .map(|diff| (diff.path.as_path(), diff.rows.as_slice()))
        .collect();

    for comment in comments {
        let Some(rows) = diffs_by_path.get(Path::new(&comment.path)) else {
            continue;
        };
        if let Some(excerpt) = extract_code_excerpt_from_rows(
            rows,
            comment.side.as_deref(),
            comment.start_line,
            comment.end_line,
        ) {
            excerpts.insert(comment.id.clone(), excerpt);
        }
    }

    excerpts
}

pub fn extract_code_excerpt_from_diff_files(
    files: &[gpui_kit::component::diff::DiffFile],
    path: &str,
    side: Option<&str>,
    start_line: Option<u32>,
    end_line: Option<u32>,
) -> Option<String> {
    const CONTEXT_PADDING: usize = 2;
    const MAX_EXCERPT_LINES: usize = 24;

    let start = start_line?;
    let end = end_line.unwrap_or(start).max(start);
    let start = start as usize;
    let end = end as usize;

    let file = files.iter().find(|f| f.path().as_str() == path)?;
    let source_lines: Vec<(DiffSide, usize, String)> = file
        .source_lines()
        .map(|(pos, text)| {
            (
                pos.side(),
                pos.line(),
                text.trim_end_matches(['\r', '\n']).to_owned(),
            )
        })
        .collect();
    if source_lines.is_empty() {
        return None;
    }

    let target_side = match side {
        Some("original") => Some(DiffSide::Original),
        Some("modified") => Some(DiffSide::Modified),
        _ => None,
    };

    let find_bounds = |filter_side: Option<DiffSide>| -> Option<(usize, usize)> {
        let mut first = None;
        let mut last = None;
        for (idx, (line_side, line_no, _)) in source_lines.iter().enumerate() {
            if filter_side.is_some_and(|expected| *line_side != expected) {
                continue;
            }
            if *line_no >= start && *line_no <= end {
                first.get_or_insert(idx);
                last = Some(idx);
            }
        }
        Some((first?, last?))
    };

    // `DiffFile::source_lines()` tags unchanged context lines as `Modified`
    // and removed lines as `Original`. If an `Original` selection lands on
    // unchanged lines, match by line number across `source_lines()`.
    let (first, last) = find_bounds(target_side).or_else(|| {
        (target_side == Some(DiffSide::Original))
            .then(|| find_bounds(None))
            .flatten()
    })?;

    let window_start = first.saturating_sub(CONTEXT_PADDING);
    let mut window_end = (last + CONTEXT_PADDING + 1).min(source_lines.len());
    if window_end.saturating_sub(window_start) > MAX_EXCERPT_LINES {
        window_end = (window_start + MAX_EXCERPT_LINES).min(source_lines.len());
    }

    let lines: Vec<&str> = source_lines[window_start..window_end]
        .iter()
        .map(|(_, _, content)| content.as_str())
        .collect();

    if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n"))
    }
}

pub fn extract_code_excerpt_from_rows(
    rows: &[DiffRow],
    side: Option<&str>,
    start_line: Option<u32>,
    end_line: Option<u32>,
) -> Option<String> {
    const CONTEXT_PADDING: usize = 2;
    const MAX_EXCERPT_LINES: usize = 24;

    let start = start_line?;
    let end = end_line.unwrap_or(start).max(start);

    let code_lines: Vec<(Option<u32>, Option<u32>, LineKind, &str)> = rows
        .iter()
        .filter_map(|row| match row {
            DiffRow::CodeLine {
                old_line,
                new_line,
                kind,
                content,
                ..
            } => Some((*old_line, *new_line, *kind, content.as_ref())),
            _ => None,
        })
        .collect();
    if code_lines.is_empty() {
        return None;
    }

    let mut first_match = None;
    let mut last_match = None;
    for (idx, (old_line, new_line, _, _)) in code_lines.iter().enumerate() {
        let matched = match side {
            Some("original") => old_line.is_some_and(|line| line >= start && line <= end),
            Some("modified") => new_line.is_some_and(|line| line >= start && line <= end),
            _ => {
                new_line.is_some_and(|line| line >= start && line <= end)
                    || old_line.is_some_and(|line| line >= start && line <= end)
            }
        };
        if matched {
            first_match.get_or_insert(idx);
            last_match = Some(idx);
        }
    }

    let first = first_match?;
    let last = last_match?;
    let window_start = first.saturating_sub(CONTEXT_PADDING);
    let mut window_end = (last + CONTEXT_PADDING + 1).min(code_lines.len());
    if window_end.saturating_sub(window_start) > MAX_EXCERPT_LINES {
        window_end = (window_start + MAX_EXCERPT_LINES).min(code_lines.len());
    }

    let slice = &code_lines[window_start..window_end];
    let lines: Vec<String> = slice
        .iter()
        .map(|(_, _, _, content)| content.trim_end_matches(['\r', '\n']).to_owned())
        .collect();

    if lines.is_empty() {
        None
    } else {
        Some(lines.join("\n"))
    }
}

pub(crate) fn export_file_bytes_with_host(
    log_scope: &'static str,
    filename: String,
    bytes: Vec<u8>,
    host: Arc<dyn githunk_platform::AppHost>,
    cx: &mut App,
) {
    if !host.capabilities().can_pick_local_paths {
        // Browser hosts trigger downloads via DOM APIs on the UI thread and do
        // not support native save-path pickers.
        let dest = PathBuf::from(&filename);
        match host.write_exported_file(&dest, &bytes) {
            Ok(()) => {
                githunk_logger::app_log::info(log_scope, "export", dest.display().to_string());
            }
            Err(error) => {
                githunk_logger::app_log::warn(
                    log_scope,
                    "export-failed",
                    format!("{}: {error}", dest.display()),
                );
            }
        }
        return;
    }

    let initial_dir = host
        .default_export_dir()
        .unwrap_or_else(|| PathBuf::from("."));
    let receiver = cx.prompt_for_new_path(&initial_dir, Some(&filename));
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(dest))) = receiver.await else {
            return;
        };
        let write_path = dest.clone();
        let result = cx
            .background_executor()
            .spawn(async move { host.write_exported_file(&write_path, &bytes) })
            .await;
        match result {
            Ok(()) => {
                githunk_logger::app_log::info(log_scope, "export", dest.display().to_string());
            }
            Err(error) => {
                githunk_logger::app_log::warn(
                    log_scope,
                    "export-failed",
                    format!("{}: {error}", dest.display()),
                );
            }
        }
    })
    .detach();
}

pub fn export_markdown_bytes_to_downloads(
    filename: String,
    bytes: Vec<u8>,
    host: Arc<dyn githunk_platform::AppHost>,
    cx: &mut App,
) {
    export_file_bytes_with_host("review", filename, bytes, host, cx);
}

pub fn open_markdown_preview_dialog(
    title: String,
    filename: String,
    markdown: String,
    host: Arc<dyn githunk_platform::AppHost>,
    window: &mut Window,
    cx: &mut App,
) {
    use gpui_kit::assets::IconName as AssetIconName;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::component::button::{Button, ButtonVariants as _};
    use gpui_kit::component::scroll::ScrollableElement as _;
    use gpui_kit::component::text::TextView;
    use gpui_kit::component::{ActiveTheme as _, Icon};
    use gpui_kit::{ClipboardItem, SharedString, div, px};

    let md_shared: SharedString = markdown.clone().into();
    let dialog_title = crate::t!("review.preview_title", name = title).to_string();
    let dialog_id = std::rc::Rc::new(std::cell::Cell::new(None));
    let dialog_id_for_close = dialog_id.clone();
    let opened_id = window.open_dialog(cx, move |dialog, _window, cx| {
        let dialog_id_for_close = dialog_id_for_close.clone();
        let colors = cx.theme().colors;
        let md_for_copy = markdown.clone();
        let md_for_export = markdown.clone();
        let file_for_export = filename.clone();
        let host_for_export = host.clone();
        dialog
            .title(dialog_title.clone())
            .w(px(760.0))
            .child(
                div()
                    .w_full()
                    .max_h(gpui_kit::rems(32.5))
                    .overflow_y_scrollbar()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.background)
                    .child(
                        TextView::markdown("review-markdown-preview-body", md_shared.clone())
                            .selectable(true),
                    ),
            )
            .footer(
                div()
                    .flex()
                    .flex_row()
                    .w_full()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("review-preview-copy")
                            .icon(Icon::new(AssetIconName::Copy))
                            .label(crate::t!("review.copy_markdown").to_string())
                            .ghost()
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    md_for_copy.clone(),
                                ));
                            }),
                    )
                    .child(
                        Button::new("review-preview-export")
                            .icon(Icon::new(AssetIconName::Download))
                            .label(crate::t!("review.export_markdown").to_string())
                            .secondary()
                            .on_click(move |_, _, cx| {
                                export_markdown_bytes_to_downloads(
                                    file_for_export.clone(),
                                    md_for_export.as_bytes().to_vec(),
                                    host_for_export.clone(),
                                    cx,
                                );
                            }),
                    )
                    .child(
                        Button::new("review-preview-close")
                            .label(crate::t!("common.dismiss").to_string())
                            .primary()
                            .on_click(move |_, window, cx| {
                                if let Some(id) = dialog_id_for_close.get() {
                                    window.close_dialog_by_id(id, cx);
                                } else {
                                    window.close_dialog(cx);
                                }
                            }),
                    ),
            )
    });
    dialog_id.set(Some(opened_id));
}

pub(crate) fn resolve_default_base<S: AsRef<str>>(
    branches: &[S],
    tips: &[(S, [u8; 20])],
    branch_name: &str,
) -> Option<([u8; 20], Option<String>)> {
    let candidates: Vec<&str> = branches
        .iter()
        .map(AsRef::as_ref)
        .filter(|branch| *branch != branch_name)
        .collect();
    let name = default_review_base_branch(&candidates)?;
    let oid = tips
        .iter()
        .find(|(branch, _)| branch.as_ref() == name)
        .map(|(_, oid)| *oid)?;
    Some((oid, Some(name)))
}

pub(crate) fn branch_ref_for<S: AsRef<str>>(
    branches: &[S],
    remote_branches: &[S],
    name: &str,
) -> Option<String> {
    if branches.iter().any(|branch| branch.as_ref() == name) {
        Some(format!("refs/heads/{name}"))
    } else if remote_branches.iter().any(|branch| branch.as_ref() == name) {
        Some(format!("refs/remotes/{name}"))
    } else {
        None
    }
}

pub(crate) fn parse_oid_hex(hex: &str) -> Option<[u8; 20]> {
    let trimmed = hex.trim();
    if trimmed.len() != 40 || !trimmed.is_ascii() {
        return None;
    }
    let mut oid = [0_u8; 20];
    for (index, chunk) in trimmed.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let pair = std::str::from_utf8(chunk).ok()?;
        oid[index] = u8::from_str_radix(pair, 16).ok()?;
    }
    Some(oid)
}

pub(crate) fn count_issues(comments: &[ReviewComment]) -> (usize, usize, usize, usize) {
    let mut blockers = 0;
    let mut majors = 0;
    let mut suggestions = 0;
    let mut notes = 0;
    for comment in comments {
        match comment.severity {
            ReviewSeverity::Blocker => blockers += 1,
            ReviewSeverity::Major => majors += 1,
            ReviewSeverity::Suggestion => suggestions += 1,
            ReviewSeverity::Note => notes += 1,
        }
    }
    (blockers, majors, suggestions, notes)
}

pub(crate) fn new_draft(context: &ReviewContext) -> ReviewDraft {
    ReviewDraft {
        key: context.key.clone(),
        repo_id: context.repo_id.clone(),
        submodule_path: context.submodule_path.clone(),
        target: context.target.clone(),
        comments: Vec::new(),
        summary: String::new(),
        selected_reviewees: Vec::new(),
        verdict: None,
        updated_at: now_ts(),
    }
}

pub(crate) fn now_ts() -> i64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or_default()
}

#[derive(Clone, Debug)]
pub(crate) struct MultiRepoReviewCandidate {
    pub(crate) record: ReviewRecord,
    pub(crate) excerpts: HashMap<String, String>,
    pub(crate) display_name: String,
    pub(crate) workspace_id: Option<String>,
    pub(crate) workspace_name: Option<String>,
    pub(crate) selected: bool,
}

pub(crate) fn review_target_dedup_key(target: &ReviewTarget) -> String {
    match target {
        ReviewTarget::Commit { oid } => format!("commit:{oid}"),
        ReviewTarget::CommitRange {
            base_oid,
            target_oid,
            ..
        } => format!("range:{base_oid}..{target_oid}"),
        ReviewTarget::PullRequest {
            number, head_oid, ..
        } => format!("pr:{number}:{head_oid}"),
    }
}

pub(crate) fn finalize_multi_repo_review_candidates(
    raw_candidates: Vec<MultiRepoReviewCandidate>,
    preferred_workspace_id: Option<&str>,
) -> Vec<MultiRepoReviewCandidate> {
    let mut deduped: HashMap<(String, Option<String>, String), MultiRepoReviewCandidate> =
        HashMap::new();

    for candidate in raw_candidates {
        let normalized_submodule = candidate
            .record
            .submodule_path
            .as_deref()
            .map(str::trim)
            .filter(|sub| !sub.is_empty())
            .map(str::to_owned);
        let key = (
            candidate.record.repo_id.clone(),
            normalized_submodule,
            review_target_dedup_key(&candidate.record.target),
        );
        match deduped.get(&key) {
            Some(existing) => {
                if (candidate.record.updated_at, &candidate.record.id)
                    > (existing.record.updated_at, &existing.record.id)
                {
                    deduped.insert(key, candidate);
                }
            }
            None => {
                deduped.insert(key, candidate);
            }
        }
    }

    let mut candidates: Vec<MultiRepoReviewCandidate> = deduped.into_values().collect();
    candidates.sort_by(|a, b| {
        b.record
            .updated_at
            .cmp(&a.record.updated_at)
            .then_with(|| a.display_name.cmp(&b.display_name))
            .then_with(|| a.record.id.cmp(&b.record.id))
    });

    if candidates.is_empty() {
        return candidates;
    }

    let has_preferred = preferred_workspace_id.is_some_and(|ws_id| {
        candidates
            .iter()
            .any(|c| c.workspace_id.as_deref() == Some(ws_id))
    });

    for candidate in &mut candidates {
        candidate.selected = if has_preferred {
            candidate.workspace_id.as_deref() == preferred_workspace_id
        } else {
            true
        };
    }

    candidates
}
