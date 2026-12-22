pub mod activity;
pub mod activity_cache;
pub mod commit;
pub mod compact;
pub mod context;
pub mod diff;
pub mod diff_document;
pub mod diff_engine;
pub mod diff_row;
pub mod diff_types;
pub mod fuzzy;
pub mod graph_layout;
pub mod hunk_patch;
pub mod ignore;
pub mod oid;
pub mod ops;
pub mod origin;
pub mod repo;
pub mod review_types;
pub mod status;
pub mod url_util;
pub mod visibility;
pub mod workbench;
pub mod workspace;

pub use activity::{
    ActivityBranchScope, ActivityCommitDetail, ActivityCommitRecord, ActivityRepoEntry,
    ActivityRepoStatus, CommitLineStats, IncrementalHeaderScanOutcome, RangeAuthorInfo,
    RangeAuthorSummary, RawActivityAuthor, RepoActivityHeaderScan,
};
pub use activity_cache::{
    LINE_STATS_CACHE_MAGIC, LINE_STATS_HEADER_BYTES, LINE_STATS_RECORD_BYTES,
    decode_line_stats_cache, encode_line_stats_cache,
};
pub use commit::{
    CommitHistory, CommitInfo, CommitPair, HISTORY_FIRST_PAGE_SIZE, HISTORY_INITIAL_WINDOW,
    HistoryLoadTimings, matching_commit_indexes, matching_commit_indexes_with_options,
    next_history_window,
};
pub use compact::{CommitRefs, CompactAuthor, CompactBody, CompactSubject, CompactTimestamp};
pub use context::{RepoContext, RepoTargetKind, ResolvedRepoTarget};
pub use diff::{
    ConflictStages, DiffImageFormat, FileDiff, ImageDiff, ImageDiffSide, RepoFilePreview,
    RepoFilePreviewContent, SubmoduleDiff,
};
pub use fuzzy::{
    CompiledSearchQuery, ParsedFuzzyQuery, ParsedSubstringQuery, SearchOptions, SubstringToken,
    fuzzy_match_ranges, fuzzy_match_score_and_ranges, fuzzy_matches, oid_prefix_match_range,
    search_match_ranges, substring_match_ranges,
};
pub use hunk_patch::{
    ParsedPatch, PartialPatchMode, PatchHunk, PatchLine, PatchLineKind, PatchSelectionSide,
    build_hunk_patch, build_line_selection_patch, has_line_selection_changes,
    parse_single_file_patch,
};
pub use ignore::{SubmoduleConflictResolution, ignore_patterns_for_path};
pub use oid::{oid_hex, parse_oid};
pub use ops::{
    BatchPullOutcome, BatchPullStrategy, BisectMark, BisectStatus, BlameLine, CloneOptions,
    CommitPatchKind, FileBlame, FileHistoryEntry, PullMode, RebaseAction, RebasePlanItem,
    ReflogEntry, ResetMode, Rewrite, ShallowHistoryLimit, WatchEvent, WatchScope,
    WorktreeRemovalBlocker, classify_worktree_removal_blocker_stderr, commit_branch_name,
    default_review_base_branch, error_mentions_git_lfs_stderr, infer_repo_name_from_url,
    is_git_auth_error_stderr, is_pull_no_tracking_information_stderr,
    is_push_no_upstream_branch_stderr, is_push_rejected_non_fast_forward_stderr,
    is_push_upstream_branch_mismatch_stderr, parse_clone_custom_flags, parse_sparse_checkout_paths,
};
pub use origin::RepoOrigin;
pub use repo::{
    LocalRefsSnapshot, RemoteAndTagRefsSnapshot, RemoteInfo, RepoBadgeStatus, RepoOperationBadge,
    RepoSnapshot, SnapshotRefreshTimings, StashInfo, WorktreeInfo as RepoWorktreeInfo,
    apply_local_refs, apply_remote_and_tag_refs, branch_url_from_remote, commit_url_from_remote,
    compute_snapshot_refs_fingerprint, compute_snapshot_refs_fingerprint_with_stash_log,
    merge_working_tree_into, remote_web_url, sidebar_fingerprint, tag_url_from_remote,
};
pub use status::{ChangeKind, FileChange};
pub use visibility::{HistoryVisibility, VisibilityTarget};
pub use workbench::{
    CommitSummary, FileDiffData, RefInfo, RefKind, RepoSummary, StashEntry, SubmoduleInfo,
    WorkbenchWorktreeEntry,
};
pub use workspace::{
    ACTIVITY_TAB_ID, GroupedRepositories, HUB_TAB_ID, RepositoryEntry, SETTINGS_TAB_ID, Workspace,
    WorkspaceColor, WorkspaceRepoGroup, WorkspaceStore, is_tool_tab_id, new_repo_id,
};

pub use diff_document::{
    DiffConflictBlock, DiffConflictResolution, DiffDocument, DiffDocumentFile, DiffFileStatus,
    DiffHunk, DiffSelection, DiffSourceLine, DiffTextAnchor, DisplayRow, DisplayRowKind,
    ExpandDirection, ExpandedGap, ProjectedDiff, ProjectionOptions, SplitCell, StyleLayer,
    extract_selected_text, merge_line_intervals, parse_conflict_blocks, parse_hunk_header,
    parse_unified_patch, project_document, resolve_conflict_text,
};
pub use diff_engine::{
    BlobDiff, MAX_DISPLAY_LINE_BYTES, diff_blobs, diff_blobs_with_presence, truncate_display_line,
};
pub use diff_row::{DiffRow, LineKind};
pub use diff_types::{
    DiffInlineSlotAnchor, DiffInlineSlotTarget, DiffInlineUnit, DiffLinePosition, DiffLineRange,
    DiffMode, DiffSide, DiffSpanHighlight, DiffTextPosition, extract_code_excerpt_from_full_patch,
    extract_code_excerpt_from_source_lines,
};
pub use graph_layout::{
    GraphLayout, GraphRow, LaneIndex, LaneList, head_has_stash_above, layout_graph,
    layout_graph_partial, layout_graph_with_head, layout_graph_with_head_and_colors,
    layout_graph_with_wip_and_colors,
};
pub use review_types::{
    ReviewAuthorRef, ReviewCategory, ReviewCodeSnippet, ReviewComment, ReviewSeverity,
    ReviewVerdict,
};

/// Format a byte count into a compact human-readable string (B, KB, MB, GB).
pub fn format_bytes_human(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

/// Format a normalized 1-based line or inclusive line range label (`L3` or `L2–L5`).
pub fn format_line_range_label(start: usize, end: usize) -> String {
    let lo = start.min(end).max(1);
    let hi = start.max(end).max(lo);
    if hi > lo {
        format!("L{lo}–L{hi}")
    } else {
        format!("L{lo}")
    }
}

/// Format an optional 1-based line range (`L3`, `L2–L5`, or empty string).
pub fn format_optional_line_range_label(start: Option<u32>, end: Option<u32>) -> String {
    match (start, end) {
        (Some(s), Some(e)) if e > s => format!("L{s}–L{e}"),
        (Some(s), _) => format!("L{s}"),
        (None, Some(e)) => format!("L{e}"),
        (None, None) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::format_bytes_human;

    #[test]
    fn format_bytes_human_scales_across_units() {
        assert_eq!(format_bytes_human(0), "0 B");
        assert_eq!(format_bytes_human(512), "512 B");
        assert_eq!(format_bytes_human(1024), "1.0 KB");
        assert_eq!(format_bytes_human(1536), "1.5 KB");
        assert_eq!(format_bytes_human(1024 * 1024), "1.00 MB");
        assert_eq!(format_bytes_human(2 * 1024 * 1024 * 1024), "2.00 GB");
    }
}
