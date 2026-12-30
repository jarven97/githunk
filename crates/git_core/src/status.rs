pub use crate::error::StatusError;
pub use githunk_core::{ChangeKind, FileChange};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use gix::bstr::BString;
use gix::diff::index::Change;
use gix::status::plumbing::index_as_worktree::{Change as WorktreeChange, EntryStatus};

#[derive(Debug, Default)]
struct PendingChange {
    old_path: Option<PathBuf>,
    staged: Option<ChangeKind>,
    unstaged: Option<ChangeKind>,
}

/// Index entry threshold above which `core.untrackedCache` / `core.fsmonitor`
/// via Git CLI significantly outperforms a full `gix` worktree directory walk.
const HUGE_REPO_INDEX_THRESHOLD: usize = 50_000;

/// Maximum candidate pairs for in-process `gix` staged rename detection so
/// massive merges (thousands of added/deleted files) never trigger O(N²) stalls.
const GIX_RENAME_DETECTION_LIMIT: usize = 500;

pub fn list_changes(repo: &gix::Repository) -> Result<Vec<FileChange>, StatusError> {
    list_changes_with_untracked_files(repo, gix::status::UntrackedFiles::Files)
}

/// Adaptive working-tree status scanner for huge repositories.
///
/// Uses Git's native `core.fsmonitor` / `core.untrackedCache` via
/// `git status --porcelain=v2 -z` when configured on large repositories so
/// 100k+ file checkouts refresh in milliseconds instead of walking every
/// directory on disk; otherwise stays completely in-process via `gix`.
pub fn list_changes_smart(
    repo: &gix::Repository,
    cli: &crate::cli_runner::GitCli,
    work_dir: &Path,
) -> Result<Vec<FileChange>, StatusError> {
    if (should_use_git_status_fast_path(repo) || repo_uses_clean_smudge_filters(repo))
        && let Some(changes) = list_changes_porcelain_v2(cli, work_dir)
    {
        return Ok(changes);
    }
    match list_changes(repo) {
        Ok(changes) => Ok(changes),
        Err(err) => {
            if let Some(changes) = list_changes_porcelain_v2(cli, work_dir) {
                return Ok(changes);
            }
            Err(err)
        }
    }
}

/// Returns `true` when the repository configures custom `clean`/`smudge`/`process`
/// filters (such as Git LFS or `git-crypt`) via local `.git/config` or root/info
/// `.gitattributes`. In-process `gix` status does not execute external filter
/// drivers, so we route status through `git status --porcelain=v2 -z` to avoid
/// false-positive modifications or filter errors.
/// Cached result of `repo_uses_clean_smudge_filters`, invalidated when
/// `.git/config`, `.git/index`, or root `.gitattributes` changes on disk.
pub(crate) use crate::status_filter_cache::{evict_filter_cache, repo_uses_clean_smudge_filters};

pub(super) fn compute_repo_uses_clean_smudge_filters(repo: &gix::Repository) -> bool {
    let config = repo.config_snapshot();
    if let Some(sections) = config.sections_by_name("filter") {
        for section in sections {
            if section.meta().source != gix::config::Source::Local {
                continue;
            }
            let has_driver = ["clean", "smudge", "process"].iter().any(|key| {
                section
                    .value(*key)
                    .is_some_and(|val| !AsRef::<[u8]>::as_ref(&val).trim_ascii().is_empty())
            });
            if has_driver {
                return true;
            }
        }
    }

    let info_attrs = repo.common_dir().join("info").join("attributes");
    if attributes_file_declares_filter(&info_attrs) {
        return true;
    }
    if let Some(raw_attrs) = config.string("core.attributesfile") {
        let raw = String::from_utf8_lossy(raw_attrs.as_ref());
        let trimmed = raw.trim();
        let resolved = if let Some(rest) = trimmed
            .strip_prefix("~/")
            .or_else(|| trimmed.strip_prefix(r"~\"))
        {
            githunk_util::path::home_dir_from_env().map(|home| home.join(rest))
        } else if !trimmed.is_empty() {
            Some(PathBuf::from(trimmed))
        } else {
            None
        };
        if let Some(path) = resolved
            && attributes_file_declares_filter(&path)
        {
            return true;
        }
    }
    if let Some(workdir) = repo.workdir() {
        if attributes_file_declares_filter(&workdir.join(".gitattributes")) {
            return true;
        }
        if let Ok(index) = repo.index_or_empty() {
            for entry in index.entries() {
                let rela = entry.path(&index);
                if rela.ends_with(b"/.gitattributes")
                    && let Ok(rel_str) = std::str::from_utf8(rela.as_ref())
                    && attributes_file_declares_filter(&workdir.join(rel_str))
                {
                    return true;
                }
            }
        }
    }
    false
}

fn attributes_file_declares_filter(path: &Path) -> bool {
    let Ok(content) = std::fs::read_to_string(path) else {
        return false;
    };
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        // Skip the pattern token; inspect attribute tokens.
        for token in trimmed.split_whitespace().skip(1) {
            if let Some(val) = token.strip_prefix("filter=")
                && !val.is_empty()
            {
                return true;
            }
        }
    }
    false
}

fn should_use_git_status_fast_path(repo: &gix::Repository) -> bool {
    let config = repo.config_snapshot();
    let fsmonitor_enabled = config
        .string_by("core", None, "fsmonitor")
        .is_some_and(|val| {
            let s = String::from_utf8_lossy(val.as_ref())
                .trim()
                .to_ascii_lowercase();
            !s.is_empty() && s != "false" && s != "0" && s != "no"
        });
    if fsmonitor_enabled {
        return true;
    }
    let untracked_cache_enabled = config
        .string_by("core", None, "untrackedCache")
        .is_some_and(|val| {
            String::from_utf8_lossy(val.as_ref())
                .trim()
                .eq_ignore_ascii_case("true")
        });
    if !untracked_cache_enabled {
        return false;
    }
    repo.index_or_empty()
        .ok()
        .is_some_and(|idx| idx.entries().len() >= HUGE_REPO_INDEX_THRESHOLD)
}

fn list_changes_porcelain_v2(
    cli: &crate::cli_runner::GitCli,
    work_dir: &Path,
) -> Option<Vec<FileChange>> {
    list_changes_porcelain_v2_inner(cli, work_dir, "--untracked-files=all")
}

fn list_tracked_changes_porcelain_v2(
    cli: &crate::cli_runner::GitCli,
    work_dir: &Path,
) -> Option<Vec<FileChange>> {
    list_changes_porcelain_v2_inner(cli, work_dir, "--untracked-files=no")
}

fn list_changes_porcelain_v2_inner(
    cli: &crate::cli_runner::GitCli,
    work_dir: &Path,
    untracked_flag: &str,
) -> Option<Vec<FileChange>> {
    let output = cli
        .output(
            work_dir,
            &[
                "--no-optional-locks",
                "status",
                "--porcelain=v2",
                "-z",
                untracked_flag,
                "--renames",
            ],
            None,
        )
        .or_else(|_| {
            // If `git-lfs` is not installed while `filter.lfs.required=true`,
            // retry with LFS filters disabled so status still succeeds via Git
            // CLI instead of falling back to `gix` (which inherits stderr and
            // spams `sh: git-lfs: command not found`).
            cli.output(
                work_dir,
                &[
                    "--no-optional-locks",
                    "-c",
                    "filter.lfs.required=false",
                    "-c",
                    "filter.lfs.clean=",
                    "-c",
                    "filter.lfs.smudge=",
                    "-c",
                    "filter.lfs.process=",
                    "status",
                    "--porcelain=v2",
                    "-z",
                    untracked_flag,
                    "--renames",
                ],
                None,
            )
        })
        .ok()?;
    Some(parse_porcelain_v2_z(&output.stdout))
}

fn parse_porcelain_xy_kind(code: u8) -> Option<ChangeKind> {
    match code {
        b'A' => Some(ChangeKind::Added),
        b'D' => Some(ChangeKind::Deleted),
        b'M' | b'R' | b'C' => Some(ChangeKind::Modified),
        b'T' => Some(ChangeKind::TypeChanged),
        _ => None,
    }
}

fn parse_porcelain_v2_z(stdout: &[u8]) -> Vec<FileChange> {
    let mut changes = BTreeMap::<PathBuf, PendingChange>::new();
    let mut records = stdout.split(|&b| b == 0);
    while let Some(rec) = records.next() {
        if rec.len() < 3 {
            continue;
        }
        match rec[0] {
            b'1' => {
                let Some(path_bytes) = nth_space_tail(rec, 8) else {
                    continue;
                };
                let Ok(path) = path_from_bstring(path_bytes) else {
                    continue;
                };
                let entry = changes.entry(path).or_default();
                if let Some(kind) = parse_porcelain_xy_kind(rec[2]) {
                    entry.staged = Some(kind);
                }
                if rec.len() > 3
                    && let Some(kind) = parse_porcelain_xy_kind(rec[3])
                {
                    entry.unstaged = Some(kind);
                }
            }
            b'2' => {
                let orig_bytes = records.next();
                let Some(path_bytes) = nth_space_tail(rec, 9) else {
                    continue;
                };
                let Ok(path) = path_from_bstring(path_bytes) else {
                    continue;
                };
                let entry = changes.entry(path).or_default();
                if let Some(kind) = parse_porcelain_xy_kind(rec[2]) {
                    entry.staged = Some(kind);
                }
                if rec.len() > 3
                    && let Some(kind) = parse_porcelain_xy_kind(rec[3])
                {
                    entry.unstaged = Some(kind);
                }
                if let Some(orig) = orig_bytes
                    && !orig.is_empty()
                    && let Ok(old_path) = path_from_bstring(orig)
                {
                    entry.old_path = Some(old_path);
                }
            }
            b'u' => {
                let Some(path_bytes) = nth_space_tail(rec, 10) else {
                    continue;
                };
                let Ok(path) = path_from_bstring(path_bytes) else {
                    continue;
                };
                changes.entry(path).or_default().unstaged = Some(ChangeKind::Conflict);
            }
            b'?' => {
                let Some(path_bytes) = rec.get(2..) else {
                    continue;
                };
                let Ok(path) = path_from_bstring(path_bytes) else {
                    continue;
                };
                changes.entry(path).or_default().unstaged = Some(ChangeKind::Untracked);
            }
            _ => {}
        }
    }
    changes
        .into_iter()
        .map(|(path, change)| FileChange {
            path,
            old_path: change.old_path,
            staged: change.staged,
            unstaged: change.unstaged,
        })
        .collect()
}

fn nth_space_tail(bytes: &[u8], spaces: usize) -> Option<&[u8]> {
    let mut remaining = spaces;
    for (idx, &b) in bytes.iter().enumerate() {
        if b == b' ' {
            remaining -= 1;
            if remaining == 0 {
                return bytes.get(idx + 1..);
            }
        }
    }
    None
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
    count_tracked_changes_with_cli(repo, &crate::cli_runner::GitCli::default())
}

pub fn count_tracked_changes_with_cli(
    repo: &gix::Repository,
    cli: &crate::cli_runner::GitCli,
) -> Result<usize, StatusError> {
    if repo_uses_clean_smudge_filters(repo)
        && let Some(work_dir) = repo.workdir()
        && let Some(changes) = list_tracked_changes_porcelain_v2(cli, work_dir)
    {
        return Ok(changes
            .into_iter()
            .filter(|change| !change.is_untracked())
            .count());
    }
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
            gix::status::Item::IndexWorktree(gix::status::index_worktree::Item::Modification {
                rela_path,
                status,
                ..
            }) if !matches!(status, EntryStatus::NeedsUpdate(_)) => {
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
    is_dirty_tracked_with_cli(repo, &crate::cli_runner::GitCli::default())
}

pub fn is_dirty_tracked_with_cli(repo: &gix::Repository, cli: &crate::cli_runner::GitCli) -> bool {
    if repo_uses_clean_smudge_filters(repo)
        && let Some(work_dir) = repo.workdir()
        && let Some(changes) = list_tracked_changes_porcelain_v2(cli, work_dir)
    {
        return changes.iter().any(|change| !change.is_untracked());
    }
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
            gix::status::Item::TreeIndex(_) => return true,
            gix::status::Item::IndexWorktree(gix::status::index_worktree::Item::Modification {
                status,
                ..
            }) if !matches!(status, EntryStatus::NeedsUpdate(_)) => return true,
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
            gix::diff::Rewrites {
                limit: GIX_RENAME_DETECTION_LIMIT,
                ..Default::default()
            },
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
                        EntryStatus::NeedsUpdate(_) => continue,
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
            git(&path, &["init", "-q", "-b", "main"]);
            git(&path, &["config", "user.name", "GitHunk Test"]);
            git(&path, &["config", "user.email", "test@example.com"]);
            std::fs::write(path.join("tracked.txt"), "one\n").unwrap();
            git(&path, &["add", "."]);
            git(&path, &["commit", "-qm", "initial"]);
            let repo = gix::open_opts(&path, gix::open::Options::isolated()).unwrap();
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
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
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
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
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
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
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

        // Resolve and stage externally: the file must leave unstaged/conflicts and move to staged.
        std::fs::write(repo.1.join("tracked.txt"), "resolved\n").unwrap();
        git(&repo.1, &["add", "tracked.txt"]);

        let cached = crate::open_repo_cached(&repo.1).unwrap();
        let changes = list_changes(&cached).unwrap();
        let resolved = changes
            .iter()
            .find(|change| change.path == *"tracked.txt")
            .unwrap();
        assert_eq!(resolved.staged, Some(ChangeKind::Modified));
        assert_eq!(resolved.unstaged, None);
        assert!(!resolved.is_conflict());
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

    #[test]
    fn parses_porcelain_v2_z_records_including_renames_conflicts_and_spaces() {
        let payload = concat!(
            "1 MM N... 100644 100644 100644 aaa bbb src/my file.rs\0",
            "2 R. N... 100644 100644 100644 aaa bbb R100 new name.rs\0old name.rs\0",
            "u UU N... 100644 100644 100644 100644 aaa bbb ccc conflict.rs\0",
            "? untracked dir/file.txt\0"
        );
        let parsed = parse_porcelain_v2_z(payload.as_bytes());
        assert_eq!(parsed.len(), 4);

        let modified = parsed
            .iter()
            .find(|c| c.path == Path::new("src/my file.rs"))
            .unwrap();
        assert_eq!(modified.staged, Some(ChangeKind::Modified));
        assert_eq!(modified.unstaged, Some(ChangeKind::Modified));

        let renamed = parsed
            .iter()
            .find(|c| c.path == Path::new("new name.rs"))
            .unwrap();
        assert_eq!(renamed.old_path.as_deref(), Some(Path::new("old name.rs")));
        assert_eq!(renamed.staged, Some(ChangeKind::Modified));
        assert_eq!(renamed.unstaged, None);

        let conflict = parsed
            .iter()
            .find(|c| c.path == Path::new("conflict.rs"))
            .unwrap();
        assert_eq!(conflict.unstaged, Some(ChangeKind::Conflict));

        let untracked = parsed
            .iter()
            .find(|c| c.path == Path::new("untracked dir/file.txt"))
            .unwrap();
        assert_eq!(untracked.unstaged, Some(ChangeKind::Untracked));
    }

    #[cfg(unix)]
    #[test]
    fn list_changes_smart_falls_back_to_git_cli_for_clean_smudge_filters() {
        let repo = TestRepo::new();
        assert!(
            !repo_uses_clean_smudge_filters(&repo.0),
            "plain repo without filter config or .gitattributes must stay on gix fast path"
        );

        git(&repo.1, &["config", "filter.upper.clean", "tr a-z A-Z"]);
        git(&repo.1, &["config", "filter.upper.smudge", "tr A-Z a-z"]);
        std::fs::write(repo.1.join(".gitattributes"), "*.filtered filter=upper\n").unwrap();
        std::fs::write(repo.1.join("sample.filtered"), "hello\n").unwrap();
        git(&repo.1, &["add", ".gitattributes", "sample.filtered"]);
        git(&repo.1, &["commit", "-qm", "add filtered file"]);

        // Re-open so gix config snapshot sees the newly written local filter config.
        let reopened = gix::open(&repo.1).unwrap();
        assert!(
            repo_uses_clean_smudge_filters(&reopened),
            "repo with clean/smudge filter must trigger git status fallback"
        );

        let cli = isolated_test_cli();
        // Worktree has lowercase "hello\n" while index has cleaned "HELLO\n";
        // git status via clean filter must report clean (no false-positive Modified).
        let clean = list_changes_smart(&reopened, &cli, &repo.1).unwrap();
        assert!(
            clean.is_empty(),
            "clean/smudge filtered file should not appear dirty: {clean:?}"
        );
        assert_eq!(count_tracked_changes(&reopened).unwrap(), 0);
        assert!(!is_dirty_tracked(&reopened));
        let clean_badge = crate::inspect_repo_badge_status(&repo.1);
        assert_eq!(clean_badge.unstaged, 0);
        assert_eq!(clean_badge.staged, 0);

        // Actual content modification in worktree must be reported as unstaged Modified.
        std::fs::write(repo.1.join("sample.filtered"), "world\n").unwrap();
        let dirty = list_changes_smart(&reopened, &cli, &repo.1).unwrap();
        assert_eq!(dirty.len(), 1);
        assert_eq!(dirty[0].path, Path::new("sample.filtered"));
        assert_eq!(dirty[0].unstaged, Some(ChangeKind::Modified));
        assert_eq!(count_tracked_changes(&reopened).unwrap(), 1);
        assert!(is_dirty_tracked(&reopened));
        let dirty_badge = crate::inspect_repo_badge_status(&repo.1);
        assert_eq!(dirty_badge.unstaged, 1);
    }

    #[test]
    fn detects_nested_gitattributes_filter_and_tolerates_missing_git_lfs() {
        let repo = TestRepo::new();
        let sub = repo.1.join("assets");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join(".gitattributes"), "*.bin filter=lfs\n").unwrap();
        std::fs::write(sub.join("blob.bin"), "raw-bytes\n").unwrap();
        git(
            &repo.1,
            &["add", "assets/.gitattributes", "assets/blob.bin"],
        );
        git(&repo.1, &["commit", "-qm", "add nested lfs attrs"]);

        let reopened = gix::open(&repo.1).unwrap();
        assert!(
            repo_uses_clean_smudge_filters(&reopened),
            "nested tracked .gitattributes declaring filter= must be detected"
        );

        // Configure a required broken LFS filter simulating missing `git-lfs`,
        // overriding `process` as well so host `~/.gitconfig` cannot hijack it.
        git(&repo.1, &["config", "filter.lfs.required", "true"]);
        git(
            &repo.1,
            &["config", "filter.lfs.clean", "nonexistent-git-lfs-binary"],
        );
        git(
            &repo.1,
            &["config", "filter.lfs.smudge", "nonexistent-git-lfs-binary"],
        );
        git(
            &repo.1,
            &["config", "filter.lfs.process", "nonexistent-git-lfs-binary"],
        );
        let reopened = gix::open(&repo.1).unwrap();
        let cli = isolated_test_cli();
        let changes = list_changes_smart(&reopened, &cli, &repo.1).unwrap();
        assert!(
            changes.is_empty(),
            "missing git-lfs should fall back cleanly without failing status: {changes:?}"
        );
    }

    #[test]
    fn detects_racy_git_same_size_modification_in_same_second() {
        let repo = TestRepo::new();
        let file_path = repo.1.join("racy.txt");
        std::fs::write(&file_path, "aaaa\n").unwrap();
        git(&repo.1, &["add", "racy.txt"]);
        git(&repo.1, &["commit", "-qm", "add racy file"]);

        // Immediately overwrite with exact same byte length (5 bytes) inside the same second
        // so file size and coarse mtime can match `.git/index` (classic racy-git condition).
        std::fs::write(&file_path, "bbbb\n").unwrap();

        let changes = list_changes(&repo.0).unwrap();
        let racy = changes
            .iter()
            .find(|c| c.path == Path::new("racy.txt"))
            .expect("racy-git same-size modification must be detected");
        assert_eq!(racy.unstaged, Some(ChangeKind::Modified));
    }

    fn isolated_test_cli() -> crate::cli_runner::GitCli {
        let env = crate::cli_runner::ShellEnvironment(std::sync::Arc::new(
            std::collections::HashMap::from([
                ("GIT_CONFIG_NOSYSTEM".to_owned(), "1".to_owned()),
                ("GIT_CONFIG_GLOBAL".to_owned(), "/dev/null".to_owned()),
            ]),
        ));
        crate::cli_runner::GitCli::with_environment(env)
    }
}
