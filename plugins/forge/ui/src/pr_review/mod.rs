use std::collections::HashMap;
use std::rc::Rc;

use githunk_diff::{
    DiffDocument, DiffDocumentFile, DiffFileStatus, DiffLineRange, DiffSide, parse_unified_patch,
};
use githunk_plugin_api::{ShellNavigator, WorkbenchDiffHost};
use githunk_plugin_forge_api::{
    ForgeProvider, ForgeRepoRef, PrChangedFile, PrDiffSide, PullRequestSummary,
};
use gpui_kit::prelude::*;
use gpui_kit::{App, Window};

mod commits;
mod inspector;
mod search;
mod state;
mod thread_card;
mod view;

#[cfg(test)]
mod tests;

pub(crate) use commits::render_pr_commit_card;
pub use inspector::{PrCommentFilter, PrReviewInspectorState, PrReviewInspectorView};
pub use state::{OnClosePrReviewFn, OnOpenAuthFn, OnPrReviewSubmittedFn, PrReviewWorkspaceView};

/// Locally staged inline comment waiting to be submitted in a single batch review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingInlineComment {
    pub id: String,
    pub path: String,
    pub side: PrDiffSide,
    pub line: u32,
    pub start_side: Option<PrDiffSide>,
    pub start_line: Option<u32>,
    pub body: String,
}

impl PendingInlineComment {
    pub fn display_range_label(&self) -> String {
        let start = self.start_line.unwrap_or(self.line).min(self.line);
        let end = self.start_line.unwrap_or(self.line).max(self.line);
        let side_tag = match self.side {
            PrDiffSide::Left => "OLD",
            PrDiffSide::Right => "NEW",
        };
        if start == end {
            format!("{side_tag} L{end}")
        } else {
            format!("{side_tag} L{start}–L{end}")
        }
    }

    pub fn to_diff_range(&self) -> DiffLineRange {
        let side = pr_side_to_diff_side(self.side);
        let start_side = self.start_side.map(pr_side_to_diff_side).unwrap_or(side);
        let start = self.start_line.unwrap_or(self.line) as usize;
        let end = self.line as usize;
        if start_side == side {
            DiffLineRange::new(self.path.clone(), side, start, end)
        } else {
            DiffLineRange::new_multi_side(self.path.clone(), start_side, start, side, end)
        }
    }
}

pub(crate) const fn pr_side_to_diff_side(side: PrDiffSide) -> DiffSide {
    match side {
        PrDiffSide::Left => DiffSide::Original,
        PrDiffSide::Right => DiffSide::Modified,
    }
}

pub(crate) const fn diff_side_to_pr_side(side: DiffSide) -> PrDiffSide {
    match side {
        DiffSide::Original => PrDiffSide::Left,
        DiffSide::Modified => PrDiffSide::Right,
    }
}

fn map_pr_file_status(status: &str) -> DiffFileStatus {
    match status.to_ascii_lowercase().as_str() {
        "added" | "new" => DiffFileStatus::Added,
        "removed" | "deleted" => DiffFileStatus::Deleted,
        "renamed" => DiffFileStatus::Renamed,
        "copied" => DiffFileStatus::Copied,
        _ => DiffFileStatus::Modified,
    }
}

/// Converts GitHub/GitLab changed file records into a multi-file [`DiffDocument`]
/// suitable for `NativeDiff` with sticky headers, collapsible files, and viewed state.
pub fn build_pr_diff_document(files: &[PrChangedFile]) -> DiffDocument {
    let mut doc_files = Vec::with_capacity(files.len());
    for file in files {
        let status = map_pr_file_status(&file.status);
        let mut parsed_file = if let Some(patch) = file.patch.as_deref()
            && !patch.trim().is_empty()
        {
            let synthetic_patch = if patch.trim_start().starts_with("diff --git")
                || patch.trim_start().starts_with("---")
            {
                patch.to_owned()
            } else {
                let old_name = file.previous_path.as_deref().unwrap_or(&file.path);
                let old_hdr = if status == DiffFileStatus::Added {
                    "/dev/null".to_owned()
                } else {
                    format!("a/{old_name}")
                };
                let new_hdr = if status == DiffFileStatus::Deleted {
                    "/dev/null".to_owned()
                } else {
                    format!("b/{}", file.path)
                };
                format!(
                    "diff --git a/{old_name} b/{}\n--- {old_hdr}\n+++ {new_hdr}\n{patch}\n",
                    file.path
                )
            };
            parse_unified_patch(&synthetic_patch)
                .into_iter()
                .next()
                .unwrap_or_else(|| empty_notice_file(file, status))
        } else {
            empty_notice_file(file, status)
        };

        parsed_file.path = file.path.clone();
        parsed_file.old_path = file.previous_path.clone();
        parsed_file.status = status;
        parsed_file.added = file.additions;
        parsed_file.removed = file.deletions;
        parsed_file.viewed = file.viewed;
        parsed_file.collapsed = file.viewed;
        doc_files.push(parsed_file);
    }
    DiffDocument::new(doc_files)
}

fn empty_notice_file(file: &PrChangedFile, status: DiffFileStatus) -> DiffDocumentFile {
    let is_binary = file.additions == 0 && file.deletions == 0 && file.patch.is_none();
    DiffDocumentFile {
        path: file.path.clone(),
        old_path: file.previous_path.clone(),
        status,
        added: file.additions,
        removed: file.deletions,
        is_binary,
        is_large: !is_binary && file.patch.is_none(),
        size_bytes: 0,
        hunks: Vec::new(),
        viewed: file.viewed,
        collapsed: file.viewed,
        full_old_lines: None,
        full_new_lines: None,
        expanded_gaps: HashMap::new(),
        expanded_hunk_folds: HashMap::new(),
        language: None,
    }
}

/// Opens the multi-file GitHub/GitLab PR Review workspace directly inside the
/// active repository's center pane alongside its companion right-side Inspector.
#[allow(clippy::too_many_arguments)]
pub fn open_pr_review_workspace(
    provider: Rc<dyn ForgeProvider>,
    repo: ForgeRepoRef,
    pr: PullRequestSummary,
    head_sha: Option<String>,
    pr_node_id: Option<String>,
    authenticated: bool,
    on_open_auth: OnOpenAuthFn,
    on_submitted: OnPrReviewSubmittedFn,
    navigator: Option<Rc<dyn ShellNavigator>>,
    diff_host: Option<Rc<dyn WorkbenchDiffHost>>,
    initial_finish_tab: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let view_id = format!("forge.pr_review:{}#{}", repo.full_name(), pr.number);
    let on_close: Option<OnClosePrReviewFn> = navigator.as_ref().map(|nav| {
        let nav = Rc::clone(nav);
        let id = view_id.clone();
        Rc::new(move |_: &mut Window, cx: &mut App| {
            nav.close_center_view(Some(&id), cx);
        }) as OnClosePrReviewFn
    });
    let workspace = cx.new(|cx| {
        let mut ws = PrReviewWorkspaceView::new(
            provider,
            repo,
            pr,
            head_sha,
            pr_node_id,
            authenticated,
            on_open_auth,
            on_submitted,
            on_close,
            diff_host,
            window,
            cx,
        );
        if initial_finish_tab {
            ws.focus_finish_tab(cx);
        }
        ws
    });
    let inspector_view = cx.new(|cx| PrReviewInspectorView::new(workspace.clone(), cx));
    if let Some(nav) = navigator {
        nav.open_center_view_with_inspector(
            view_id,
            Rc::new(move |_, _| workspace.clone().into_any_element()),
            Some(Rc::new(move |_, _| {
                inspector_view.clone().into_any_element()
            })),
            cx,
        );
    }
}
