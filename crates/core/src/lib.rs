pub mod activity;
pub mod commit;
pub mod compact;
pub mod compare_transform;
pub mod context;
pub mod diff;
pub mod diff_engine;
pub mod diff_row;
pub mod encoding;
pub mod fuzzy;
pub mod graph_layout;
pub mod hunk_patch;
pub mod ignore;
pub mod oid;
pub mod ops;
pub mod origin;
pub mod repo;
pub mod status;
pub use githunk_util::url as url_util;
pub mod visibility;
pub mod workbench;
pub mod workspace;

pub use activity::{
    ActivityBranchScope, ActivityCommitDetail, ActivityCommitRecord, ActivityRepoEntry,
    ActivityRepoStatus, CommitLineStats, IncrementalHeaderScanOutcome, RangeAuthorInfo,
    RangeAuthorSummary, RawActivityAuthor, RepoActivityHeaderScan,
};

pub use commit::{
    CommitHistory, CommitInfo, CommitPair, HISTORY_FIRST_PAGE_SIZE, HISTORY_INITIAL_WINDOW,
    HistoryLoadTimings, matching_commit_indexes, matching_commit_indexes_with_options,
    next_history_window,
};
pub use compact::{CommitRefs, CompactAuthor, CompactBody, CompactSubject, CompactTimestamp};
pub use compare_transform::{
    CompareTransformOptions, JsonErrorLocation, ScratchCompareResult, compute_scratch_diff,
    extract_before_after_from_full_patch, format_json_text, looks_like_json, normalize_whitespace,
    transform_full_patch,
};
pub use context::{RepoContext, RepoTargetKind, ResolvedRepoTarget};
pub use diff::{
    BinaryBlobLocator, BinaryDiffRef, BinarySideRef, ConflictStages, DiffImageFormat, FileDiff,
    ImageDiff, ImageDiffSide, RepoFilePreview, RepoFilePreviewContent, SubmoduleDiff,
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
    CommitPatchKind, EphemeralHttpAuth, FileBlame, FileHistoryEntry, PullMode, RebaseAction,
    RebasePlanItem, ReflogEntry, ResetMode, Rewrite, ShallowHistoryLimit, WatchEvent, WatchScope,
    WorktreeRemovalBlocker, classify_worktree_removal_blocker_stderr, commit_branch_name,
    default_review_base_branch, error_mentions_git_lfs_stderr, infer_repo_name_from_url,
    is_git_auth_error_stderr, is_http_auth_failure_stderr, is_https_remote_url,
    is_pull_no_tracking_information_stderr, is_push_no_upstream_branch_stderr,
    is_push_rejected_non_fast_forward_stderr, is_push_upstream_branch_mismatch_stderr,
    parse_clone_custom_flags, parse_sparse_checkout_paths,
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
    GroupedRepositories, HUB_TAB_ID, RepositoryEntry, SETTINGS_TAB_ID, Workspace, WorkspaceColor,
    WorkspaceRepoGroup, WorkspaceStore, is_tool_tab_id, new_repo_id,
};

pub use diff_engine::{
    BlobDiff, MAX_DISPLAY_LINE_BYTES, diff_blobs, diff_blobs_with_encoding,
    diff_blobs_with_presence, diff_contents, extract_code_excerpt_from_rows, is_markdown_path,
    normalize_quoted_patch_paths, truncate_display_line,
};
pub use encoding::{
    DecodedText, TextEncoding, decode_bytes, detect_encoding, encode_text, is_likely_binary,
};
pub use diff_row::{DiffRow, LineKind};
pub use graph_layout::{
    GraphLayout, GraphRow, LaneIndex, LaneList, head_has_stash_above, layout_graph,
    layout_graph_partial, layout_graph_with_head, layout_graph_with_head_and_colors,
    layout_graph_with_wip_and_colors,
};

pub use githunk_util::text::{
    format_bytes_human, format_line_range_label, format_optional_line_range_label,
};
