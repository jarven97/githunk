use std::path::Path;

use gix::bstr::ByteSlice as _;

use crate::cli_runner::GitCli;
use crate::context::{RepoContext, RepoContextExt};
use crate::status::list_changes_smart;

/// Active multi-step Git operation state detected from `.git/` sentinel files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RepoOperationBadge {
    Merging,
    Rebasing,
    CherryPicking,
    Reverting,
    Bisecting,
}

/// Lightweight, read-only status summary for a repository card in the Workbench (Hub).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepoBadgeStatus {
    /// True when the path does not exist on disk or is no longer a valid Git repository.
    pub missing: bool,
    /// Current branch name when HEAD is symbolic (including unborn branches).
    pub branch: Option<String>,
    /// Short commit OID when HEAD is detached.
    pub detached_short_oid: Option<String>,
    /// True when the repository has no commits yet (`HEAD` points to an unborn branch).
    pub is_unborn: bool,
    /// True when this checkout is a linked worktree (`git_dir != common_dir`).
    pub is_linked_worktree: bool,
    /// Active merge / rebase / cherry-pick / revert / bisect operation, if any.
    pub operation: Option<RepoOperationBadge>,
    /// True when the current branch has a configured upstream tracking ref that resolves.
    pub has_upstream: bool,
    /// Commits reachable from `HEAD` but not from its upstream tracking branch.
    pub ahead: usize,
    /// Commits reachable from upstream tracking branch but not from `HEAD`.
    pub behind: usize,
    /// Number of files with staged changes (excluding conflicted files).
    pub staged: usize,
    /// Number of tracked files with unstaged working-tree changes (excluding conflicted files).
    pub unstaged: usize,
    /// Number of untracked files.
    pub untracked: usize,
    /// Number of unmerged/conflicted files.
    pub conflicted: usize,
}

impl RepoBadgeStatus {
    pub fn is_clean(&self) -> bool {
        !self.missing
            && self.staged == 0
            && self.unstaged == 0
            && self.untracked == 0
            && self.conflicted == 0
    }

    pub fn total_changes(&self) -> usize {
        self.staged + self.unstaged + self.untracked + self.conflicted
    }
}

/// Inspects a repository's current branch, operation state, upstream ahead/behind
/// counts, and working-tree change counts purely in-process via `gix`.
///
/// Uses [`crate::open_repo_uncached`] so scanning many Workbench repositories
/// never evicts active repository tabs from the shared MRU packfile cache.
pub fn inspect_repo_badge_status(path: impl AsRef<Path>) -> RepoBadgeStatus {
    let path = path.as_ref();
    if !path.exists() {
        return RepoBadgeStatus {
            missing: true,
            ..Default::default()
        };
    }

    let Ok(context) = RepoContext::open(path) else {
        return RepoBadgeStatus {
            missing: true,
            ..Default::default()
        };
    };

    let Ok(repo) = crate::open_repo_uncached(&context.work_dir) else {
        return RepoBadgeStatus {
            missing: true,
            ..Default::default()
        };
    };

    let mut status = RepoBadgeStatus {
        is_linked_worktree: context.git_dir != context.common_dir,
        operation: detect_operation(&context),
        ..Default::default()
    };

    if let Ok(head) = repo.head() {
        if head.is_detached() {
            status.detached_short_oid = head.id().map(|id| {
                id.shorten()
                    .map(|prefix| prefix.to_string())
                    .unwrap_or_else(|_| {
                        let hex = id.to_hex().to_string();
                        hex.chars().take(7).collect()
                    })
            });
        } else {
            status.is_unborn = head.is_unborn();
            status.branch = head
                .referent_name()
                .map(|name| name.shorten().to_str_lossy().into_owned());
        }
    }

    if !status.is_unborn
        && status.branch.is_some()
        && let Some((ahead, behind)) = compute_head_ahead_behind(&repo)
    {
        status.has_upstream = true;
        status.ahead = ahead;
        status.behind = behind;
    }

    let cli = GitCli::default();
    if let Ok(changes) = list_changes_smart(&repo, &cli, &context.work_dir) {
        for change in changes {
            if change.is_conflict() {
                status.conflicted += 1;
            } else if change.is_untracked() {
                status.untracked += 1;
            } else {
                if change.is_staged() {
                    status.staged += 1;
                }
                if change.is_unstaged() {
                    status.unstaged += 1;
                }
            }
        }
    }

    status
}

fn detect_operation(context: &RepoContext) -> Option<RepoOperationBadge> {
    if super::read_merge_head(&context.git_dir).is_some() {
        return Some(RepoOperationBadge::Merging);
    }
    if crate::rewrite::rebase_in_progress(context) {
        return Some(RepoOperationBadge::Rebasing);
    }
    if context.git_dir.join("CHERRY_PICK_HEAD").is_file() {
        return Some(RepoOperationBadge::CherryPicking);
    }
    if context.git_dir.join("REVERT_HEAD").is_file() {
        return Some(RepoOperationBadge::Reverting);
    }
    if super::is_bisect_in_progress(&context.git_dir) {
        return Some(RepoOperationBadge::Bisecting);
    }
    None
}

fn compute_head_ahead_behind(repo: &gix::Repository) -> Option<(usize, usize)> {
    let head_ref = repo.head_ref().ok().flatten()?;
    let local_id = head_ref.id().detach();
    let tracking_name = head_ref
        .remote_tracking_ref_name(gix::remote::Direction::Fetch)?
        .ok()?;
    let mut upstream_ref = repo.find_reference(tracking_name.as_ref()).ok()?;
    let upstream_id = upstream_ref.peel_to_id().ok()?.detach();
    if local_id == upstream_id {
        return Some((0, 0));
    }
    let ahead = repo
        .rev_walk([local_id])
        .with_hidden([upstream_id])
        .all()
        .map(|walk| walk.filter(Result::is_ok).count())
        .unwrap_or(0);
    let behind = repo
        .rev_walk([upstream_id])
        .with_hidden([local_id])
        .all()
        .map(|walk| walk.filter(Result::is_ok).count())
        .unwrap_or(0);
    Some((ahead, behind))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TestTempDir(PathBuf);

    impl TestTempDir {
        fn new(label: &str) -> Self {
            static COUNTER: AtomicU64 = AtomicU64::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "githunk-badge-test-{}-{}-{}",
                std::process::id(),
                label,
                id
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestTempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn run_git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .expect("run git");
        assert!(
            output.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    fn init_repo(dir: &Path) {
        fs::create_dir_all(dir).expect("create repo dir");
        run_git(dir, &["init", "-b", "main"]);
        run_git(dir, &["config", "user.name", "Tester"]);
        run_git(dir, &["config", "user.email", "tester@example.com"]);
        fs::write(dir.join("README.md"), "hello\n").expect("write readme");
        run_git(dir, &["add", "README.md"]);
        run_git(dir, &["commit", "-m", "initial"]);
    }

    #[test]
    fn missing_path_reports_missing_badge() {
        let temp = TestTempDir::new("missing");
        let missing = temp.path().join("does-not-exist");
        let status = inspect_repo_badge_status(&missing);
        assert!(status.missing);
        assert!(!status.is_clean());
    }

    #[test]
    fn inspects_branch_changes_and_unborn_state() {
        let temp = TestTempDir::new("changes");
        let unborn_dir = temp.path().join("unborn");
        fs::create_dir_all(&unborn_dir).expect("create unborn dir");
        run_git(&unborn_dir, &["init", "-b", "main"]);
        let unborn = inspect_repo_badge_status(&unborn_dir);
        assert!(!unborn.missing);
        assert!(unborn.is_unborn);
        assert_eq!(unborn.branch.as_deref(), Some("main"));
        assert!(!unborn.has_upstream);

        let repo_dir = temp.path().join("repo");
        init_repo(&repo_dir);
        let clean = inspect_repo_badge_status(&repo_dir);
        assert!(!clean.missing);
        assert_eq!(clean.branch.as_deref(), Some("main"));
        assert!(!clean.has_upstream);
        assert!(clean.is_clean());

        // Stage one new file, modify a tracked file unstaged, and add an untracked file.
        fs::write(repo_dir.join("staged.txt"), "staged\n").expect("write staged");
        run_git(&repo_dir, &["add", "staged.txt"]);
        fs::write(repo_dir.join("README.md"), "modified\n").expect("modify readme");
        fs::write(repo_dir.join("untracked.txt"), "untracked\n").expect("write untracked");

        let dirty = inspect_repo_badge_status(&repo_dir);
        assert_eq!(dirty.staged, 1);
        assert_eq!(dirty.unstaged, 1);
        assert_eq!(dirty.untracked, 1);
        assert_eq!(dirty.conflicted, 0);
        assert!(!dirty.is_clean());
    }

    #[test]
    fn inspects_ahead_behind_detached_worktree_and_operations() {
        let temp = TestTempDir::new("ops");
        let origin = temp.path().join("origin.git");
        fs::create_dir_all(&origin).expect("create bare dir");
        run_git(&origin, &["init", "--bare", "-b", "main"]);

        let repo_dir = temp.path().join("local");
        init_repo(&repo_dir);
        run_git(
            &repo_dir,
            &["remote", "add", "origin", origin.to_str().expect("utf8")],
        );
        run_git(&repo_dir, &["push", "-u", "origin", "main"]);

        // Advance origin via a second clone so local is behind by 1, and commit locally so local is ahead by 2.
        let peer_dir = temp.path().join("peer");
        run_git(
            temp.path(),
            &[
                "clone",
                origin.to_str().expect("utf8"),
                peer_dir.to_str().expect("utf8"),
            ],
        );
        run_git(&peer_dir, &["config", "user.name", "Peer"]);
        run_git(&peer_dir, &["config", "user.email", "peer@example.com"]);
        fs::write(peer_dir.join("peer.txt"), "peer\n").expect("write peer");
        run_git(&peer_dir, &["add", "peer.txt"]);
        run_git(&peer_dir, &["commit", "-m", "peer commit"]);
        run_git(&peer_dir, &["push", "origin", "main"]);

        run_git(&repo_dir, &["fetch", "origin"]);
        for idx in 1..=2 {
            fs::write(repo_dir.join(format!("local_{idx}.txt")), "x\n").expect("write local");
            run_git(&repo_dir, &["add", "."]);
            run_git(&repo_dir, &["commit", "-m", &format!("local {idx}")]);
        }

        let diverged = inspect_repo_badge_status(&repo_dir);
        assert!(diverged.has_upstream);
        assert_eq!(diverged.ahead, 2);
        assert_eq!(diverged.behind, 1);
        assert!(!diverged.is_linked_worktree);

        // Linked worktree detection
        let wt_dir = temp.path().join("wt-feature");
        run_git(
            &repo_dir,
            &[
                "worktree",
                "add",
                "-b",
                "feature",
                wt_dir.to_str().expect("utf8"),
            ],
        );
        let wt_status = inspect_repo_badge_status(&wt_dir);
        assert!(wt_status.is_linked_worktree);
        assert_eq!(wt_status.branch.as_deref(), Some("feature"));

        // Detached HEAD detection
        let head_oid = run_git(&wt_dir, &["rev-parse", "HEAD"]);
        run_git(&wt_dir, &["checkout", "--detach", &head_oid]);
        let detached = inspect_repo_badge_status(&wt_dir);
        assert!(detached.branch.is_none());
        assert!(detached.detached_short_oid.is_some());

        // Operation sentinel detection (CHERRY_PICK_HEAD, REVERT_HEAD, MERGE_HEAD)
        let git_dir = RepoContext::open(&repo_dir).expect("context").git_dir;
        fs::write(git_dir.join("CHERRY_PICK_HEAD"), format!("{head_oid}\n"))
            .expect("write cherry pick head");
        assert_eq!(
            inspect_repo_badge_status(&repo_dir).operation,
            Some(RepoOperationBadge::CherryPicking)
        );
        fs::remove_file(git_dir.join("CHERRY_PICK_HEAD")).expect("rm cherry pick head");

        fs::write(git_dir.join("REVERT_HEAD"), format!("{head_oid}\n")).expect("write revert head");
        assert_eq!(
            inspect_repo_badge_status(&repo_dir).operation,
            Some(RepoOperationBadge::Reverting)
        );
        fs::remove_file(git_dir.join("REVERT_HEAD")).expect("rm revert head");

        fs::write(git_dir.join("MERGE_HEAD"), format!("{head_oid}\n")).expect("write merge head");
        assert_eq!(
            inspect_repo_badge_status(&repo_dir).operation,
            Some(RepoOperationBadge::Merging)
        );
        fs::remove_file(git_dir.join("MERGE_HEAD")).expect("rm merge head");
    }
}
