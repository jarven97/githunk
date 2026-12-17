use std::path::PathBuf;
use std::sync::Arc;

use githunk_git_types::{
    ActivityBranchScope, ActivityCommitDetail, ActivityCommitRecord, ActivityRepoEntry,
    ActivityRepoStatus, ChangeKind, CommitLineStats, CommitSummary, ConflictStages, FileChange,
    FileDiffData, IncrementalHeaderScanOutcome, PullMode, RawActivityAuthor, RefInfo, RefKind,
    RepoActivityHeaderScan, RepoContext, RepoSummary, ResetMode, StashEntry, SubmoduleInfo,
    WorktreeInfo,
};

use crate::messages::{
    WireActivityBranchScope, WireActivityCommitDetail, WireActivityCommitRecord,
    WireActivityHeaderScan, WireActivityRepoEntry, WireActivityRepoStatus, WireChangeKind,
    WireCommitLineStats, WireCommitSummary, WireConflictStages, WireFileChange, WireFileDiffData,
    WireHeaderScanOutcome, WirePullMode, WireRawActivityAuthor, WireRefInfo, WireRefKind,
    WireRepoContext, WireRepoSummary, WireResetMode, WireStashEntry, WireSubmoduleInfo,
    WireWorktreeInfo,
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

pub fn file_change_to_wire(change: FileChange) -> WireFileChange {
    WireFileChange {
        path: change.path.to_string_lossy().into_owned(),
        old_path: change.old_path.map(|p| p.to_string_lossy().into_owned()),
        staged: change.staged.map(change_kind_to_wire),
        unstaged: change.unstaged.map(change_kind_to_wire),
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

pub fn ref_kind_to_wire(kind: RefKind) -> WireRefKind {
    match kind {
        RefKind::LocalBranch => WireRefKind::LocalBranch,
        RefKind::RemoteBranch => WireRefKind::RemoteBranch,
        RefKind::Tag => WireRefKind::Tag,
    }
}

pub fn ref_kind_from_wire(kind: WireRefKind) -> RefKind {
    match kind {
        WireRefKind::LocalBranch => RefKind::LocalBranch,
        WireRefKind::RemoteBranch => RefKind::RemoteBranch,
        WireRefKind::Tag => RefKind::Tag,
    }
}

pub fn ref_info_to_wire(info: RefInfo) -> WireRefInfo {
    WireRefInfo {
        name: info.name,
        full_name: info.full_name,
        kind: ref_kind_to_wire(info.kind),
        target_oid: info.target_oid,
        is_head: info.is_head,
        upstream: info.upstream,
        ahead: info.ahead,
        behind: info.behind,
    }
}

pub fn ref_info_from_wire(info: WireRefInfo) -> RefInfo {
    RefInfo {
        name: info.name,
        full_name: info.full_name,
        kind: ref_kind_from_wire(info.kind),
        target_oid: info.target_oid,
        is_head: info.is_head,
        upstream: info.upstream,
        ahead: info.ahead,
        behind: info.behind,
    }
}

pub fn stash_entry_to_wire(entry: StashEntry) -> WireStashEntry {
    WireStashEntry {
        index: entry.index,
        oid: entry.oid,
        message: entry.message,
    }
}

pub fn stash_entry_from_wire(entry: WireStashEntry) -> StashEntry {
    StashEntry {
        index: entry.index,
        oid: entry.oid,
        message: entry.message,
    }
}

pub fn worktree_info_to_wire(info: WorktreeInfo) -> WireWorktreeInfo {
    WireWorktreeInfo {
        path: info.path,
        branch: info.branch,
        head_oid: info.head_oid,
        is_main: info.is_main,
    }
}

pub fn worktree_info_from_wire(info: WireWorktreeInfo) -> WorktreeInfo {
    WorktreeInfo {
        path: info.path,
        branch: info.branch,
        head_oid: info.head_oid,
        is_main: info.is_main,
    }
}

pub fn submodule_info_to_wire(info: SubmoduleInfo) -> WireSubmoduleInfo {
    WireSubmoduleInfo {
        name: info.name,
        path: info.path,
        head_oid: info.head_oid,
        status: info.status,
    }
}

pub fn submodule_info_from_wire(info: WireSubmoduleInfo) -> SubmoduleInfo {
    SubmoduleInfo {
        name: info.name,
        path: info.path,
        head_oid: info.head_oid,
        status: info.status,
    }
}

pub fn commit_summary_to_wire(summary: CommitSummary) -> WireCommitSummary {
    WireCommitSummary {
        oid: summary.oid,
        parents: summary.parents,
        author_name: summary.author_name,
        author_email: summary.author_email,
        timestamp: summary.timestamp,
        subject: summary.subject,
        body: summary.body,
    }
}

pub fn commit_summary_from_wire(summary: WireCommitSummary) -> CommitSummary {
    CommitSummary {
        oid: summary.oid,
        parents: summary.parents,
        author_name: summary.author_name,
        author_email: summary.author_email,
        timestamp: summary.timestamp,
        subject: summary.subject,
        body: summary.body,
    }
}

pub fn file_diff_data_to_wire(diff: FileDiffData) -> WireFileDiffData {
    WireFileDiffData {
        path: diff.path,
        old_content: diff.old_content,
        new_content: diff.new_content,
        is_binary: diff.is_binary,
    }
}

pub fn file_diff_data_from_wire(diff: WireFileDiffData) -> FileDiffData {
    FileDiffData {
        path: diff.path,
        old_content: diff.old_content,
        new_content: diff.new_content,
        is_binary: diff.is_binary,
    }
}

pub fn repo_summary_to_wire(summary: RepoSummary) -> WireRepoSummary {
    WireRepoSummary {
        path: summary.path,
        name: summary.name,
        head_branch: summary.head_branch,
    }
}

pub fn repo_summary_from_wire(summary: WireRepoSummary) -> RepoSummary {
    RepoSummary {
        path: summary.path,
        name: summary.name,
        head_branch: summary.head_branch,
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

pub fn activity_repo_entry_from_wire(entry: WireActivityRepoEntry) -> ActivityRepoEntry {
    let status = match entry.status {
        WireActivityRepoStatus::Ready {
            context,
            display_name,
            local_branches,
        } => ActivityRepoStatus::Ready {
            context: repo_context_from_wire(&context),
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

pub fn line_stats_to_wire(stats: CommitLineStats) -> WireCommitLineStats {
    WireCommitLineStats {
        insertions: stats.insertions,
        deletions: stats.deletions,
        files_changed: stats.files_changed,
    }
}

pub fn line_stats_from_wire(stats: WireCommitLineStats) -> CommitLineStats {
    CommitLineStats {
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

pub fn commit_detail_from_wire(detail: WireActivityCommitDetail) -> ActivityCommitDetail {
    ActivityCommitDetail {
        oid: detail.oid,
        author_name: detail.author_name,
        author_email: detail.author_email,
        authored_ts: detail.authored_ts,
        subject: detail.subject,
    }
}

pub fn cached_scan_from_fingerprint(
    common_dir: PathBuf,
    refs_fingerprint: u64,
) -> RepoActivityHeaderScan {
    RepoActivityHeaderScan {
        common_dir,
        refs_fingerprint,
        tip_oids: Vec::new(),
        authors: Vec::<RawActivityAuthor>::new(),
        commits: Vec::<ActivityCommitRecord>::new(),
    }
}

pub fn pull_mode_to_wire(mode: PullMode) -> WirePullMode {
    match mode {
        PullMode::FetchAll => WirePullMode::FetchAll,
        PullMode::FastForwardIfPossible => WirePullMode::FastForwardIfPossible,
        PullMode::FastForwardOnly => WirePullMode::FastForwardOnly,
        PullMode::Rebase => WirePullMode::Rebase,
    }
}

pub fn pull_mode_from_wire(mode: WirePullMode) -> PullMode {
    match mode {
        WirePullMode::FetchAll => PullMode::FetchAll,
        WirePullMode::FastForwardIfPossible => PullMode::FastForwardIfPossible,
        WirePullMode::FastForwardOnly => PullMode::FastForwardOnly,
        WirePullMode::Rebase => PullMode::Rebase,
    }
}

pub fn reset_mode_to_wire(mode: ResetMode) -> WireResetMode {
    match mode {
        ResetMode::Soft => WireResetMode::Soft,
        ResetMode::Mixed => WireResetMode::Mixed,
        ResetMode::Hard => WireResetMode::Hard,
    }
}

pub fn reset_mode_from_wire(mode: WireResetMode) -> ResetMode {
    match mode {
        WireResetMode::Soft => ResetMode::Soft,
        WireResetMode::Mixed => ResetMode::Mixed,
        WireResetMode::Hard => ResetMode::Hard,
    }
}

pub fn conflict_stages_to_wire(stages: ConflictStages) -> WireConflictStages {
    WireConflictStages {
        base: stages.base.map(|s| (*s).clone()),
        current: stages.current.map(|s| (*s).clone()),
        incoming: stages.incoming.map(|s| (*s).clone()),
        working: (*stages.working).clone(),
    }
}

pub fn conflict_stages_from_wire(stages: WireConflictStages) -> ConflictStages {
    ConflictStages {
        base: stages.base.map(Arc::new),
        current: stages.current.map(Arc::new),
        incoming: stages.incoming.map(Arc::new),
        working: Arc::new(stages.working),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_conversions_round_trip_losslessly() {
        let ctx = RepoContext {
            work_dir: PathBuf::from("/workspace/repo"),
            git_dir: PathBuf::from("/workspace/repo/.git"),
            common_dir: PathBuf::from("/workspace/repo/.git"),
            parent_stack: vec![PathBuf::from("/workspace")],
        };
        let wire_ctx = repo_context_to_wire(&ctx);
        assert_eq!(repo_context_from_wire(&wire_ctx), ctx);

        let change = FileChange {
            path: PathBuf::from("src/main.rs"),
            old_path: Some(PathBuf::from("src/old.rs")),
            staged: Some(ChangeKind::Added),
            unstaged: Some(ChangeKind::Modified),
        };
        assert_eq!(
            file_change_from_wire(file_change_to_wire(change.clone())),
            change
        );

        let ref_info = RefInfo {
            name: "main".to_owned(),
            full_name: "refs/heads/main".to_owned(),
            kind: RefKind::LocalBranch,
            target_oid: "0".repeat(40),
            is_head: true,
            upstream: Some("origin/main".to_owned()),
            ahead: 1,
            behind: 2,
        };
        assert_eq!(
            ref_info_from_wire(ref_info_to_wire(ref_info.clone())),
            ref_info
        );

        let commit = CommitSummary {
            oid: "a".repeat(40),
            parents: vec!["b".repeat(40)],
            author_name: "Dev".to_owned(),
            author_email: "dev@example.com".to_owned(),
            timestamp: 1_700_000_000,
            subject: "feat: test".to_owned(),
            body: "details".to_owned(),
        };
        assert_eq!(
            commit_summary_from_wire(commit_summary_to_wire(commit.clone())),
            commit
        );

        let diff = FileDiffData {
            path: "src/lib.rs".to_owned(),
            old_content: Some("a\n".to_owned()),
            new_content: Some("b\n".to_owned()),
            is_binary: false,
        };
        assert_eq!(
            file_diff_data_from_wire(file_diff_data_to_wire(diff.clone())),
            diff
        );

        let scope = ActivityBranchScope::SingleRef("refs/heads/main".to_owned());
        assert_eq!(branch_scope_from_wire(&branch_scope_to_wire(&scope)), scope);

        let stats = CommitLineStats {
            insertions: 42,
            deletions: 7,
            files_changed: 3,
        };
        assert_eq!(line_stats_from_wire(line_stats_to_wire(stats)), stats);
    }
}
