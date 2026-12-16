use std::path::PathBuf;
use std::sync::Arc;

use githunk_git_types::{
    ActivityBranchScope, ActivityCommitDetail, ActivityCommitRecord, ActivityRepoEntry,
    ActivityRepoStatus, ChangeKind, CommitLineStats, FileChange, IncrementalHeaderScanOutcome,
    RawActivityAuthor, RepoActivityHeaderScan, RepoContext,
};
use githunk_remote_proto::{
    WireActivityBranchScope, WireActivityCommitDetail, WireActivityRepoEntry,
    WireActivityRepoStatus, WireChangeKind, WireCommitLineStats, WireFileChange,
    WireHeaderScanOutcome, WireRepoContext,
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

pub fn repo_context_from_wire(wire: WireRepoContext) -> RepoContext {
    RepoContext {
        work_dir: PathBuf::from(wire.work_dir),
        git_dir: PathBuf::from(wire.git_dir),
        common_dir: PathBuf::from(wire.common_dir),
        parent_stack: wire.parent_stack.into_iter().map(PathBuf::from).collect(),
    }
}

pub fn change_kind_from_wire(kind: WireChangeKind) -> ChangeKind {
    match kind {
        WireChangeKind::Added => ChangeKind::Added,
        WireChangeKind::Deleted => ChangeKind::Deleted,
        WireChangeKind::Modified => ChangeKind::Modified,
        WireChangeKind::TypeChanged => ChangeKind::TypeChanged,
        WireChangeKind::Conflict => ChangeKind::Conflict,
        WireChangeKind::Untracked => ChangeKind::Untracked,
    }
}

pub fn file_change_from_wire(change: WireFileChange) -> FileChange {
    FileChange {
        path: PathBuf::from(change.path),
        old_path: change.old_path.map(PathBuf::from),
        staged: change.staged.map(change_kind_from_wire),
        unstaged: change.unstaged.map(change_kind_from_wire),
    }
}

pub fn branch_scope_to_wire(scope: &ActivityBranchScope) -> WireActivityBranchScope {
    match scope {
        ActivityBranchScope::LocalBranchesAndHead => WireActivityBranchScope::LocalBranchesAndHead,
        ActivityBranchScope::HeadOnly => WireActivityBranchScope::HeadOnly,
        ActivityBranchScope::AllRefs => WireActivityBranchScope::AllRefs,
        ActivityBranchScope::SingleRef(r) => WireActivityBranchScope::SingleRef(r.clone()),
    }
}

pub fn activity_repo_entry_from_wire(entry: WireActivityRepoEntry) -> ActivityRepoEntry {
    let status = match entry.status {
        WireActivityRepoStatus::Ready {
            context,
            display_name,
            local_branches,
        } => ActivityRepoStatus::Ready {
            context: repo_context_from_wire(context),
            display_name,
            local_branches,
        },
        WireActivityRepoStatus::Missing => ActivityRepoStatus::Missing,
        WireActivityRepoStatus::Invalid(msg) => ActivityRepoStatus::Invalid(msg),
    };
    ActivityRepoEntry {
        input_path: PathBuf::from(entry.input_path),
        status,
    }
}

pub fn header_scan_outcome_from_wire(
    outcome: WireHeaderScanOutcome,
) -> IncrementalHeaderScanOutcome {
    match outcome {
        WireHeaderScanOutcome::Unchanged => IncrementalHeaderScanOutcome::Unchanged,
        WireHeaderScanOutcome::Updated(scan) => {
            IncrementalHeaderScanOutcome::Updated(RepoActivityHeaderScan {
                common_dir: PathBuf::from(scan.common_dir),
                refs_fingerprint: scan.refs_fingerprint,
                tip_oids: scan.tip_oids,
                authors: scan
                    .authors
                    .into_iter()
                    .map(|a| RawActivityAuthor {
                        name: Arc::from(a.name),
                        email: Arc::from(a.email),
                    })
                    .collect(),
                commits: scan
                    .commits
                    .into_iter()
                    .map(|c| ActivityCommitRecord {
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

pub fn line_stats_from_wire(stats: WireCommitLineStats) -> CommitLineStats {
    CommitLineStats {
        insertions: stats.insertions,
        deletions: stats.deletions,
        files_changed: stats.files_changed,
    }
}

pub fn commit_detail_from_wire(detail: WireActivityCommitDetail) -> ActivityCommitDetail {
    ActivityCommitDetail {
        oid: detail.oid,
        author_name: detail.author_name,
        author_email: detail.author_email,
        authored_ts: detail.authored_ts,
        subject: detail.subject,
    }
}
