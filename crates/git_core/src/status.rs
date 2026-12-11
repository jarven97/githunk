pub use crate::error::StatusError;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use gix::bstr::BString;
use gix::diff::index::Change;
use gix::status::plumbing::index_as_worktree::{Change as WorktreeChange, EntryStatus};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Deleted,
    Modified,
    TypeChanged,
    Conflict,
    Untracked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub path: PathBuf,
    pub old_path: Option<PathBuf>,
    pub staged: Option<ChangeKind>,
    pub unstaged: Option<ChangeKind>,
}

impl FileChange {
    pub fn is_untracked(&self) -> bool {
        self.staged == Some(ChangeKind::Untracked) || self.unstaged == Some(ChangeKind::Untracked)
    }

    pub fn is_staged(&self) -> bool {
        self.staged.is_some()
    }

    pub fn is_unstaged(&self) -> bool {
        self.unstaged.is_some()
    }

    pub fn is_conflict(&self) -> bool {
        self.staged == Some(ChangeKind::Conflict) || self.unstaged == Some(ChangeKind::Conflict)
    }
}

#[derive(Debug, Default)]
struct PendingChange {
    old_path: Option<PathBuf>,
    staged: Option<ChangeKind>,
    unstaged: Option<ChangeKind>,
}

pub fn list_changes(repo: &gix::Repository) -> Result<Vec<FileChange>, StatusError> {
    list_changes_with_untracked_files(repo, gix::status::UntrackedFiles::Files)
}

/// Lists changes without walking the worktree for untracked files.
///
/// The untracked walk is what makes a status scan expensive on a large
/// worktree — it has to descend every directory that is not ignored. The
/// sidebar does not need the list for the worktrees it only counts (it asks
/// git for the number of lines instead), but this remains the way to get the
/// changes themselves without that walk.
pub fn list_tracked_changes(repo: &gix::Repository) -> Result<Vec<FileChange>, StatusError> {
    list_changes_with_untracked_files(repo, gix::status::UntrackedFiles::None)
}

/// Fast in-process count of modified/staged tracked paths (equivalent to
/// `git status --porcelain=v1 -uno | wc -l`) without spawning a git subprocess
/// or walking untracked directories.
pub fn count_tracked_changes(repo: &gix::Repository) -> Result<usize, StatusError> {
    let mut seen = std::collections::HashSet::<BString>::new();
    let items = repo
        .status(gix::progress::Discard)?
        .untracked_files(gix::status::UntrackedFiles::None)
        .into_iter(Vec::<BString>::new())?;
    for item in items {
        match item? {
            gix::status::Item::TreeIndex(change) => {
                seen.insert(change.location().to_owned());
            }
            gix::status::Item::IndexWorktree(
                gix::status::index_worktree::Item::Modification { rela_path, .. },
            ) => {
                seen.insert(rela_path);
            }
            _ => {}
        }
    }
    Ok(seen.len())
}

/// O(1) short-circuiting dirty check for tracked files (used for submodule
/// dirty badges without spawning `git status --porcelain`).
pub fn is_dirty_tracked(repo: &gix::Repository) -> bool {
    let Ok(platform) = repo.status(gix::progress::Discard) else {
        return false;
    };
    let Ok(iter) = platform
        .untracked_files(gix::status::UntrackedFiles::None)
        .into_iter(Vec::<BString>::new())
    else {
        return false;
    };
    for item in iter.flatten() {
        match item {
            gix::status::Item::TreeIndex(_)
            | gix::status::Item::IndexWorktree(
                gix::status::index_worktree::Item::Modification { .. },
            ) => return true,
            _ => {}
        }
    }
    false
}

fn list_changes_with_untracked_files(
    repo: &gix::Repository,
    untracked_files: gix::status::UntrackedFiles,
) -> Result<Vec<FileChange>, StatusError> {
    let mut changes = BTreeMap::<PathBuf, PendingChange>::new();
    let items = repo
        .status(gix::progress::Discard)?
        .tree_index_track_renames(gix::status::tree_index::TrackRenames::Given(
            gix::diff::Rewrites::default(),
        ))
        .untracked_files(untracked_files)
        .into_iter(Vec::<BString>::new())?;

    for item in items {
        match item? {
            gix::status::Item::TreeIndex(change) => {
                let (kind, old_path) = match &change {
                    Change::Addition { .. } => (ChangeKind::Added, None),
                    Change::Deletion { .. } => (ChangeKind::Deleted, None),
                    Change::Rewrite {
                        source_location, ..
                    } => (
                        ChangeKind::Modified,
                        Some(source_location.as_ref().to_owned()),
                    ),
                    Change::Modification { .. } => (ChangeKind::Modified, None),
                };
                let path = path_from_bstring(change.location())?;
                let change = changes.entry(path).or_default();
                change.staged = Some(kind);
                if let Some(old_path) = old_path {
                    change.old_path = Some(path_from_bstring(old_path.as_ref())?);
                }
            }
            gix::status::Item::IndexWorktree(change) => match change {
                gix::status::index_worktree::Item::Modification {
                    rela_path, status, ..
                } => {
                    let kind = match status {
                        EntryStatus::Conflict { .. } => ChangeKind::Conflict,
                        EntryStatus::Change(WorktreeChange::Removed) => ChangeKind::Deleted,
                        EntryStatus::Change(WorktreeChange::Type { .. }) => ChangeKind::TypeChanged,
                        EntryStatus::Change(WorktreeChange::Modification { .. }) => {
                            ChangeKind::Modified
                        }
                        EntryStatus::Change(WorktreeChange::SubmoduleModification(_)) => {
                            ChangeKind::Modified
                        }
                        EntryStatus::IntentToAdd => ChangeKind::Added,
                        EntryStatus::NeedsUpdate(_) => ChangeKind::Modified,
                    };
                    let path = path_from_bstring(rela_path.as_ref())?;
                    changes.entry(path).or_default().unstaged = Some(kind);
                }
                gix::status::index_worktree::Item::DirectoryContents { entry, .. }
                    if entry.status == gix::dir::entry::Status::Untracked =>
                {
                    let path = path_from_bstring(entry.rela_path.as_ref())?;
                    changes.entry(path).or_default().unstaged = Some(ChangeKind::Untracked);
                }
                _ => {}
            },
        }
    }

    Ok(changes
        .into_iter()
        .map(|(path, change)| FileChange {
            path,
            old_path: change.old_path,
            staged: change.staged,
            unstaged: change.unstaged,
        })
        .collect())
}

fn path_from_bstring(path: &[u8]) -> Result<PathBuf, StatusError> {
    gix::path::from_byte_slice(path)
        .map(Path::to_path_buf)
        .map_err(|_| StatusError::InvalidPath(String::from_utf8_lossy(path).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static NEXT_REPO: AtomicU64 = AtomicU64::new(0);

    struct TestRepo(gix::Repository, PathBuf);

    impl TestRepo {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let id = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "githunk-status-{}-{nonce}-{id}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).unwrap();
            git(&path, &["init", "-q"]);
            git(&path, &["config", "user.name", "GitHunk Test"]);
            git(&path, &["config", "user.email", "test@example.com"]);
            std::fs::write(path.join("tracked.txt"), "one\n").unwrap();
            git(&path, &["add", "."]);
            git(&path, &["commit", "-qm", "initial"]);
            let repo = gix::open(&path).unwrap();
            Self(repo, path)
        }
    }

    impl Drop for TestRepo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.1);
        }
    }

    fn git(dir: &std::path::Path, args: &[&str]) {
        let status = Command::new("git")
            .current_dir(dir)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    }

    #[test]
    fn reports_staged_unstaged_and_untracked_together() {
        let repo = TestRepo::new();
        std::fs::write(repo.1.join("tracked.txt"), "two\n").unwrap();
        git(&repo.1, &["add", "tracked.txt"]);
        std::fs::write(repo.1.join("tracked.txt"), "three\n").unwrap();
        std::fs::write(repo.1.join("new.txt"), "new\n").unwrap();

        let changes = list_changes(&repo.0).unwrap();
        let tracked = changes
            .iter()
            .find(|change| change.path == *"tracked.txt")
            .unwrap();
        assert_eq!(tracked.staged, Some(ChangeKind::Modified));
        assert_eq!(tracked.unstaged, Some(ChangeKind::Modified));
        let new = changes
            .iter()
            .find(|change| change.path == *"new.txt")
            .unwrap();
        assert!(new.is_untracked());
    }

    #[test]
    fn clean_repository_has_no_changes() {
        let repo = TestRepo::new();
        assert!(list_changes(&repo.0).unwrap().is_empty());
    }

    #[test]
    fn reports_staged_addition_and_deletion() {
        let repo = TestRepo::new();
        std::fs::write(repo.1.join("added.txt"), "added\n").unwrap();
        git(&repo.1, &["add", "added.txt"]);
        git(&repo.1, &["rm", "-q", "tracked.txt"]);

        let changes = list_changes(&repo.0).unwrap();
        let added = changes
            .iter()
            .find(|change| change.path == *"added.txt")
            .unwrap();
        assert_eq!(added.staged, Some(ChangeKind::Added));
        let deleted = changes
            .iter()
            .find(|change| change.path == *"tracked.txt")
            .unwrap();
        assert_eq!(deleted.staged, Some(ChangeKind::Deleted));
    }

    #[test]
    fn reports_deletion() {
        let repo = TestRepo::new();
        std::fs::remove_file(repo.1.join("tracked.txt")).unwrap();
        let changes = list_changes(&repo.0).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].unstaged, Some(ChangeKind::Deleted));
    }

    #[test]
    fn reports_intent_to_add_as_an_unstaged_addition() {
        let repo = TestRepo::new();
        std::fs::write(repo.1.join("intent.txt"), "content\n").unwrap();
        git(&repo.1, &["add", "-N", "intent.txt"]);

        let changes = list_changes(&repo.0).unwrap();
        let intent = changes
            .iter()
            .find(|change| change.path == *"intent.txt")
            .unwrap();
        assert_eq!(intent.staged, None);
        assert_eq!(intent.unstaged, Some(ChangeKind::Added));
    }

    #[test]
    fn reports_staged_rename_with_its_old_path() {
        let repo = TestRepo::new();
        git(&repo.1, &["config", "diff.renames", "false"]);
        git(&repo.1, &["mv", "tracked.txt", "renamed.txt"]);

        let changes = list_changes(&repo.0).unwrap();
        let renamed = changes
            .iter()
            .find(|change| change.path == *"renamed.txt")
            .unwrap();
        assert_eq!(renamed.old_path, Some(PathBuf::from("tracked.txt")));
        assert_eq!(renamed.staged, Some(ChangeKind::Modified));
    }

    #[test]
    fn reports_merge_conflicts() {
        let repo = TestRepo::new();
        let branch = String::from_utf8(
            Command::new("git")
                .current_dir(&repo.1)
                .args(["branch", "--show-current"])
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap();
        let branch = branch.trim();
        git(&repo.1, &["checkout", "-qb", "other"]);
        std::fs::write(repo.1.join("tracked.txt"), "other\n").unwrap();
        git(&repo.1, &["commit", "-qam", "other"]);
        git(&repo.1, &["checkout", "-q", branch]);
        std::fs::write(repo.1.join("tracked.txt"), "main\n").unwrap();
        git(&repo.1, &["commit", "-qam", "main"]);
        assert!(
            !Command::new("git")
                .current_dir(&repo.1)
                .args(["merge", "other"])
                .status()
                .unwrap()
                .success()
        );

        let changes = list_changes(&repo.0).unwrap();
        let conflict = changes
            .iter()
            .find(|change| change.path == *"tracked.txt")
            .unwrap();
        assert_eq!(conflict.unstaged, Some(ChangeKind::Conflict));
    }

    #[cfg(unix)]
    #[test]
    fn reports_file_to_symlink_type_changes() {
        use std::os::unix::fs::symlink;

        let repo = TestRepo::new();
        std::fs::remove_file(repo.1.join("tracked.txt")).unwrap();
        symlink("missing-target", repo.1.join("tracked.txt")).unwrap();

        let changes = list_changes(&repo.0).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].unstaged, Some(ChangeKind::TypeChanged));
    }
}
