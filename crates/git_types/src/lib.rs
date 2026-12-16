pub mod activity;
pub mod context;
pub mod fuzzy;
pub mod ignore;
pub mod oid;
pub mod status;

pub use activity::{
    ActivityBranchScope, ActivityCommitDetail, ActivityCommitRecord, ActivityRepoEntry,
    ActivityRepoStatus, CommitLineStats, IncrementalHeaderScanOutcome, RangeAuthorInfo,
    RangeAuthorSummary, RawActivityAuthor, RepoActivityHeaderScan,
};
pub use context::{RepoContext, RepoTargetKind, ResolvedRepoTarget};
pub use fuzzy::{
    CompiledSearchQuery, ParsedFuzzyQuery, ParsedSubstringQuery, SearchOptions, SubstringToken,
    fuzzy_match_ranges, fuzzy_match_score_and_ranges, fuzzy_matches, oid_prefix_match_range,
    search_match_ranges, substring_match_ranges,
};
pub use ignore::{SubmoduleConflictResolution, ignore_patterns_for_path};
pub use oid::{oid_hex, parse_oid};
pub use status::{ChangeKind, FileChange};
