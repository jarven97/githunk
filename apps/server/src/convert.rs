use std::path::PathBuf;
use std::sync::Arc;

use githunk_git_types::{
    ActivityBranchScope, ActivityCommitDetail, ActivityCommitRecord, ActivityRepoEntry,
    ActivityRepoStatus, ChangeKind, CommitLineStats, FileChange, IncrementalHeaderScanOutcome,
    RawActivityAuthor, RepoActivityHeaderScan, RepoContext,
};
use githunk_remote_proto::{
    WireActivityBranchScope, WireActivityCommitDetail, WireActivityCommitRecord,
    WireActivityHeaderScan, WireActivityRepoEntry, WireActivityRepoStatus, WireChangeKind,
    WireCommitLineStats, WireFileChange, WireHeaderScanOutcome, WireRawActivityAuthor,
    WireRepoContext,
};

pub fn repo_context_to_wire(ctx: &RepoContext) -> WireRepoContext {
    WireRepoContext {
        work_dir: ctx.work_dir.to_string_lossy().into_owned(),
        git_dir: ctx.git_dir.to_string_lossy().into_owned(),
        common_dir: ctx.common_dir.to_string_lossy().into_owned(),
        parent_stack: ctx
            .parent_stack
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect(),
    }
}

pub fn repo_context_from_wire(wire: &WireRepoContext) -> RepoContext {
    RepoContext {
        work_dir: PathBuf::from(&wire.work_dir),
        git_dir: PathBuf::from(&wire.git_dir),
        common_dir: PathBuf::from(&wire.common_dir),
        parent_stack: wire.parent_stack.iter().map(PathBuf::from).collect(),
    }
}

pub fn change_kind_to_wire(kind: ChangeKind) -> WireChangeKind {
    match kind {
        ChangeKind::Added => WireChangeKind::Added,
        ChangeKind::Deleted => WireChangeKind::Deleted,
        ChangeKind::Modified => WireChangeKind::Modified,
        ChangeKind::TypeChanged => WireChangeKind::TypeChanged,
        ChangeKind::Conflict => WireChangeKind::Conflict,
        ChangeKind::Untracked => WireChangeKind::Untracked,
    }
}

pub fn file_change_to_wire(change: FileChange) -> WireFileChange {
    WireFileChange {
        path: change.path.to_string_lossy().into_owned(),
        old_path: change.old_path.map(|p| p.to_string_lossy().into_owned()),
        staged: change.staged.map(change_kind_to_wire),
        unstaged: change.unstaged.map(change_kind_to_wire),
    }
}

pub fn branch_scope_from_wire(wire: &WireActivityBranchScope) -> ActivityBranchScope {
    match wire {
        WireActivityBranchScope::LocalBranchesAndHead => ActivityBranchScope::LocalBranchesAndHead,
        WireActivityBranchScope::HeadOnly => ActivityBranchScope::HeadOnly,
        WireActivityBranchScope::AllRefs => ActivityBranchScope::AllRefs,
        WireActivityBranchScope::SingleRef(r) => ActivityBranchScope::SingleRef(r.clone()),
    }
}

pub fn activity_repo_entry_to_wire(entry: ActivityRepoEntry) -> WireActivityRepoEntry {
    let status = match entry.status {
        ActivityRepoStatus::Ready {
            context,
            display_name,
            local_branches,
        } => WireActivityRepoStatus::Ready {
            context: repo_context_to_wire(&context),
            display_name,
            local_branches,
        },
        ActivityRepoStatus::Missing => WireActivityRepoStatus::Missing,
        ActivityRepoStatus::Invalid(msg) => WireActivityRepoStatus::Invalid(msg),
    };
    WireActivityRepoEntry {
        input_path: entry.input_path.to_string_lossy().into_owned(),
        status,
    }
}

pub fn header_scan_outcome_to_wire(outcome: IncrementalHeaderScanOutcome) -> WireHeaderScanOutcome {
    match outcome {
        IncrementalHeaderScanOutcome::Unchanged => WireHeaderScanOutcome::Unchanged,
        IncrementalHeaderScanOutcome::Updated(scan) => {
            WireHeaderScanOutcome::Updated(WireActivityHeaderScan {
                common_dir: scan.common_dir.to_string_lossy().into_owned(),
                refs_fingerprint: scan.refs_fingerprint,
                tip_oids: scan.tip_oids,
                authors: scan
                    .authors
                    .into_iter()
                    .map(|a| WireRawActivityAuthor {
                        name: a.name.to_string(),
                        email: a.email.to_string(),
                    })
                    .collect(),
                commits: scan
                    .commits
                    .into_iter()
                    .map(|c| WireActivityCommitRecord {
                        oid: c.oid,
                        author_ix: c.author_ix,
                        authored_ts: c.authored_ts,
                        committed_ts: c.committed_ts,
                        is_merge: c.is_merge,
                    })
                    .collect(),
            })
        }
    }
}

pub fn line_stats_to_wire(stats: CommitLineStats) -> WireCommitLineStats {
    WireCommitLineStats {
        insertions: stats.insertions,
        deletions: stats.deletions,
        files_changed: stats.files_changed,
    }
}

pub fn commit_detail_to_wire(detail: ActivityCommitDetail) -> WireActivityCommitDetail {
    WireActivityCommitDetail {
        oid: detail.oid,
        author_name: detail.author_name,
        author_email: detail.author_email,
        authored_ts: detail.authored_ts,
        subject: detail.subject,
    }
}

#[allow(dead_code)]
pub fn dummy_cached_scan(common_dir: PathBuf, refs_fingerprint: u64) -> RepoActivityHeaderScan {
    RepoActivityHeaderScan {
        common_dir,
        refs_fingerprint,
        tip_oids: Vec::new(),
        authors: Vec::<RawActivityAuthor>::new(),
        commits: Vec::<ActivityCommitRecord>::new(),
    }
}

#[allow(dead_code)]
pub fn _arc_str(s: String) -> Arc<str> {
    Arc::from(s)
}
