use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gix::Repository;
use review_model::DiffRow;
use review_model::diff_engine::{MAX_DIFF_BYTES, skipped_file_diff};
use thiserror::Error;

use crate::context::RepoContext;
use crate::status::{ChangeKind, FileChange};

#[derive(Debug, Error)]
pub enum DiffError {
    #[error(transparent)]
    Git(#[from] gix::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("merge conflicts require a dedicated conflict view")]
    Conflict,
    #[error("submodule diffs require a dedicated view")]
    Submodule,
}

#[derive(Clone, Debug)]
pub struct FileDiff {
    pub path: PathBuf,
    pub rows: Arc<Vec<DiffRow>>,
    pub patch: String,
    pub added: u32,
    pub removed: u32,
    pub fingerprint: u64,
}

enum BlobSource {
    Missing,
    Content { content: Vec<u8>, mode: u32 },
    TooLarge { size: u64, identity: u64, mode: u32 },
}

impl BlobSource {
    fn large_size(&self) -> Option<u64> {
        match self {
            Self::TooLarge { size, .. } => Some(*size),
            Self::Missing | Self::Content { .. } => None,
        }
    }

    fn mode(&self) -> Option<u32> {
        match self {
            Self::Content { mode, .. } | Self::TooLarge { mode, .. } => Some(*mode),
            Self::Missing => None,
        }
    }

    fn is_missing(&self) -> bool {
        matches!(self, Self::Missing)
    }

    fn as_deref(&self) -> Option<&[u8]> {
        match self {
            Self::Missing => None,
            Self::Content { content, .. } => Some(content),
            Self::TooLarge { .. } => None,
        }
    }
}

pub fn load_file_diff(context: &RepoContext, change: &FileChange) -> Result<FileDiff, DiffError> {
    load_worktree_file_diff(context, change, false)
}

pub fn load_staged_file_diff(
    context: &RepoContext,
    change: &FileChange,
) -> Result<FileDiff, DiffError> {
    load_worktree_file_diff(context, change, true)
}

fn load_worktree_file_diff(
    context: &RepoContext,
    change: &FileChange,
    staged: bool,
) -> Result<FileDiff, DiffError> {
    if change.unstaged == Some(ChangeKind::Conflict) || change.staged == Some(ChangeKind::Conflict)
    {
        return Err(DiffError::Conflict);
    }
    let repo = gix::open(&context.work_dir)?;
    let path = &change.path;
    let before_path = change.old_path.as_deref().unwrap_or(path);
    let (before, after) = if staged {
        (
            read_head_blob(&repo, before_path)?,
            read_index_blob(&repo, path)?,
        )
    } else if change.is_untracked() {
        (BlobSource::Missing, read_worktree(&context.work_dir, path)?)
    } else if change.unstaged.is_some() {
        (
            read_index_blob(&repo, path)?,
            read_worktree(&context.work_dir, path)?,
        )
    } else {
        (
            read_head_blob(&repo, before_path)?,
            read_index_blob(&repo, path)?,
        )
    };
    if let Some(size) = before.large_size().or_else(|| after.large_size()) {
        return Ok(skipped_diff(path, size, &before, &after));
    }
    diff_sources(path, &before, &after)
}

pub fn load_commit_file_diff(
    context: &RepoContext,
    oid: &[u8; 20],
    change: &FileChange,
) -> Result<FileDiff, DiffError> {
    let repo = gix::open(&context.work_dir)?;
    let commit = repo.find_object(*oid)?.try_into_commit()?;
    let path = &change.path;
    let after = read_tree_blob(&repo, commit.tree()?.id, path)?;
    let before = commit
        .parent_ids()
        .next()
        .map(|parent| {
            read_tree_blob(
                &repo,
                parent.object()?.into_commit().tree()?.id,
                change.old_path.as_deref().unwrap_or(path),
            )
        })
        .transpose()?
        .unwrap_or(BlobSource::Missing);
    if let Some(size) = before.large_size().or_else(|| after.large_size()) {
        return Ok(skipped_diff(path, size, &before, &after));
    }
    diff_sources(path, &before, &after)
}

pub fn load_commit_pair_file_diff(
    context: &RepoContext,
    pair: crate::commit_store::CommitPair,
    change: &FileChange,
) -> Result<FileDiff, DiffError> {
    let repo = gix::open(&context.work_dir)?;
    let base = repo.find_object(pair.base)?.try_into_commit()?;
    let target = repo.find_object(pair.target)?.try_into_commit()?;
    let path = &change.path;
    let before = read_tree_blob(
        &repo,
        base.tree()?.id,
        change.old_path.as_deref().unwrap_or(path),
    )?;
    let after = read_tree_blob(&repo, target.tree()?.id, path)?;
    if let Some(size) = before.large_size().or_else(|| after.large_size()) {
        return Ok(skipped_diff(path, size, &before, &after));
    }
    diff_sources(path, &before, &after)
}

pub fn load_commit_worktree_file_diff(
    context: &RepoContext,
    oid: &[u8; 20],
    change: &FileChange,
) -> Result<FileDiff, DiffError> {
    if change.unstaged == Some(ChangeKind::Conflict) || change.staged == Some(ChangeKind::Conflict)
    {
        return Err(DiffError::Conflict);
    }
    let repo = gix::open(&context.work_dir)?;
    let commit = repo.find_object(*oid)?.try_into_commit()?;
    let path = &change.path;
    let before = read_tree_blob(
        &repo,
        commit.tree()?.id,
        change.old_path.as_deref().unwrap_or(path),
    )?;
    let after = read_worktree(&context.work_dir, path)?;
    if let Some(size) = before.large_size().or_else(|| after.large_size()) {
        return Ok(skipped_diff(path, size, &before, &after));
    }
    diff_sources(path, &before, &after)
}

fn read_tree_blob(
    repo: &Repository,
    tree: gix::ObjectId,
    path: &Path,
) -> Result<BlobSource, DiffError> {
    let tree = repo.find_object(tree)?.try_into_tree()?;
    let Some(entry) = tree.lookup_entry_by_path(path)? else {
        return Ok(BlobSource::Missing);
    };
    read_blob(repo, entry.id().detach(), u32::from(entry.mode().value()))
}

pub fn diff_contents(path: &Path, before: &[u8], after: &[u8]) -> Result<FileDiff, DiffError> {
    let diff = review_model::diff_blobs_with_presence(path, Some(before), Some(after))?;
    Ok(FileDiff {
        path: path.to_path_buf(),
        rows: diff.rows,
        patch: normalize_quoted_patch_paths(diff.patch),
        added: diff.added,
        removed: diff.removed,
        fingerprint: content_fingerprint(before, after),
    })
}

fn diff_sources(
    path: &Path,
    before: &BlobSource,
    after: &BlobSource,
) -> Result<FileDiff, DiffError> {
    let mut diff =
        review_model::diff_blobs_with_presence(path, before.as_deref(), after.as_deref())?;
    diff.patch = patch_with_modes(diff.patch, before, after);
    Ok(FileDiff {
        path: path.to_path_buf(),
        rows: diff.rows,
        patch: diff.patch,
        added: diff.added,
        removed: diff.removed,
        fingerprint: sources_fingerprint(before, after),
    })
}

fn patch_with_modes(mut patch: String, before: &BlobSource, after: &BlobSource) -> String {
    patch = normalize_quoted_patch_paths(patch);
    if let (Some(before_mode), Some(after_mode)) = (before.mode(), after.mode()) {
        if before_mode != after_mode {
            let modes = format!("old mode {before_mode:o}\nnew mode {after_mode:o}\n");
            if let Some(header_end) = patch.find('\n') {
                patch.insert_str(header_end + 1, &modes);
            } else {
                patch.push('\n');
                patch.push_str(&modes);
            }
        }
    } else if let Some(mode) = after.mode().filter(|_| before.is_missing()) {
        patch = patch.replacen(
            "new file mode 100644",
            &format!("new file mode {mode:o}"),
            1,
        );
    } else if let Some(mode) = before.mode().filter(|_| after.is_missing()) {
        patch = patch.replacen(
            "deleted file mode 100644",
            &format!("deleted file mode {mode:o}"),
            1,
        );
    }
    patch
}

fn normalize_quoted_patch_paths(patch: String) -> String {
    if !patch.contains("--- a/\"") && !patch.contains("+++ b/\"") {
        return patch;
    }
    let mut normalized = String::with_capacity(patch.len());
    let mut in_header = true;
    for line in patch.split_inclusive('\n') {
        if in_header {
            if let Some(path) = line.strip_prefix("--- a/\"") {
                normalized.push_str("--- \"a/");
                normalized.push_str(path);
                continue;
            }
            if let Some(path) = line.strip_prefix("+++ b/\"") {
                normalized.push_str("+++ \"b/");
                normalized.push_str(path);
                continue;
            }
            if line.starts_with("+++ ") {
                in_header = false;
            }
        }
        normalized.push_str(line);
    }
    normalized
}

fn skipped_diff(path: &Path, size: u64, before: &BlobSource, after: &BlobSource) -> FileDiff {
    let mut diff = skipped_file_diff(path, size, false, before.is_missing(), after.is_missing());
    diff.patch = patch_with_modes(diff.patch, before, after);
    FileDiff {
        path: path.to_path_buf(),
        rows: diff.rows,
        patch: diff.patch,
        added: 0,
        removed: 0,
        fingerprint: sources_fingerprint(before, after),
    }
}

fn content_fingerprint(before: &[u8], after: &[u8]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    before.len().hash(&mut hasher);
    before.hash(&mut hasher);
    after.len().hash(&mut hasher);
    after.hash(&mut hasher);
    hasher.finish()
}

fn sources_fingerprint(before: &BlobSource, after: &BlobSource) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    hash_source(&mut hasher, before);
    hash_source(&mut hasher, after);
    hasher.finish()
}

fn hash_source(hasher: &mut impl Hasher, source: &BlobSource) {
    match source {
        BlobSource::Missing => 0u8.hash(hasher),
        BlobSource::Content { content, mode } => {
            1u8.hash(hasher);
            mode.hash(hasher);
            content.len().hash(hasher);
            content.hash(hasher);
        }
        BlobSource::TooLarge {
            size,
            identity,
            mode,
        } => {
            2u8.hash(hasher);
            mode.hash(hasher);
            size.hash(hasher);
            identity.hash(hasher);
        }
    }
}

fn read_worktree(root: &Path, path: &Path) -> Result<BlobSource, DiffError> {
    let file_path = root.join(path);
    let metadata = match std::fs::symlink_metadata(&file_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(BlobSource::Missing);
        }
        Err(error) => return Err(error.into()),
    };
    if metadata.file_type().is_symlink() {
        let target = std::fs::read_link(&file_path)?;
        #[cfg(unix)]
        let content = {
            use std::os::unix::ffi::OsStrExt;
            target.as_os_str().as_bytes().to_vec()
        };
        #[cfg(windows)]
        let content = target.to_string_lossy().as_bytes().to_vec();
        return Ok(BlobSource::Content {
            content,
            mode: 0o120000,
        });
    }
    let mut file = std::fs::File::open(&file_path)?;
    let metadata = file.metadata()?;
    let size = metadata.len();
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::MetadataExt;
        if metadata.mode() & 0o111 == 0 {
            0o100644
        } else {
            0o100755
        }
    };
    #[cfg(windows)]
    let mode = 0o100644;
    if size > MAX_DIFF_BYTES as u64 {
        return Ok(BlobSource::TooLarge {
            size,
            identity: worktree_identity(&metadata),
            mode,
        });
    }
    let mut content = Vec::with_capacity(size as usize);
    (&mut file)
        .take(MAX_DIFF_BYTES as u64 + 1)
        .read_to_end(&mut content)?;
    if content.len() > MAX_DIFF_BYTES {
        let metadata = file.metadata()?;
        return Ok(BlobSource::TooLarge {
            size: metadata.len(),
            identity: worktree_identity(&metadata),
            mode,
        });
    }
    Ok(BlobSource::Content { content, mode })
}

fn worktree_identity(metadata: &std::fs::Metadata) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    metadata.len().hash(&mut hasher);
    metadata.modified().ok().hash(&mut hasher);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        metadata.mode().hash(&mut hasher);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes().hash(&mut hasher);
    }
    hasher.finish()
}

fn read_blob(repo: &Repository, id: gix::ObjectId, mode: u32) -> Result<BlobSource, DiffError> {
    if mode == 0o160000 {
        return Err(DiffError::Submodule);
    }
    let size = repo.find_header(id)?.size();
    if size > MAX_DIFF_BYTES as u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        id.as_slice().hash(&mut hasher);
        return Ok(BlobSource::TooLarge {
            size,
            identity: hasher.finish(),
            mode,
        });
    }
    let mut object = repo.find_object(id)?;
    Ok(BlobSource::Content {
        content: std::mem::take(&mut object.data),
        mode,
    })
}

fn read_index_blob(repo: &Repository, path: &Path) -> Result<BlobSource, DiffError> {
    let index = repo.index_or_empty()?;
    let bytes = path.as_os_str().as_encoded_bytes();
    let Some(entry) = index.entry_by_path(gix::bstr::BStr::new(bytes)) else {
        return Ok(BlobSource::Missing);
    };
    read_blob(repo, entry.id, entry.mode.bits())
}

fn read_head_blob(repo: &Repository, path: &Path) -> Result<BlobSource, DiffError> {
    let mut head = repo.head()?;
    if head.id().is_none() {
        return Ok(BlobSource::Missing);
    }
    let tree = head.peel_to_commit()?.tree()?;
    let Some(entry) = tree.lookup_entry_by_path(path)? else {
        return Ok(BlobSource::Missing);
    };
    read_blob(repo, entry.id().detach(), u32::from(entry.mode().value()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static NEXT_REPO: AtomicU64 = AtomicU64::new(0);

    struct TestRepo {
        path: PathBuf,
        cli: crate::cli_runner::GitCli,
    }

    impl TestRepo {
        fn new(label: &str) -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let id = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "githunk-diff-{label}-{}-{nonce}-{id}",
                std::process::id()
            ));
            std::fs::create_dir(&path).unwrap();
            let cli = crate::cli_runner::GitCli::default();
            let repo = Self { path, cli };
            repo.git(&["init", "-q", "-b", "main"]);
            repo.git(&["config", "user.name", "GitHunk Tests"]);
            repo.git(&["config", "user.email", "githunk@example.invalid"]);
            std::fs::write(repo.path.join("tracked.txt"), "one\ntwo\n").unwrap();
            repo.git(&["add", "."]);
            repo.git(&["commit", "-qm", "initial"]);
            repo
        }

        fn git(&self, args: &[&str]) {
            self.cli.run(&self.path, args).unwrap();
        }

        fn context(&self) -> RepoContext {
            RepoContext::open(&self.path).unwrap()
        }

        fn head(&self) -> [u8; 20] {
            let repo = gix::open(&self.path).unwrap();
            repo.head_id()
                .unwrap()
                .detach()
                .as_slice()
                .try_into()
                .unwrap()
        }
    }

    impl Drop for TestRepo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn commit_to_worktree_diff_uses_commit_as_a_and_worktree_as_b() {
        let repo = TestRepo::new("commit-worktree");
        std::fs::write(repo.path.join("tracked.txt"), "one\nworking\n").unwrap();
        let context = repo.context();
        let change = FileChange {
            path: PathBuf::from("tracked.txt"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Modified),
        };
        let diff = load_commit_worktree_file_diff(&context, &repo.head(), &change).unwrap();
        assert_eq!(diff.added, 1);
        assert_eq!(diff.removed, 1);
        assert!(diff.rows.iter().any(
            |row| matches!(row, DiffRow::CodeLine { content, .. } if content.as_ref() == "working")
        ));
    }

    #[test]
    fn fingerprints_raw_content_instead_of_rendered_rows() {
        let first = diff_contents(Path::new("a.rs"), b"same\n", b"same\n").unwrap();
        let identical = diff_contents(Path::new("a.rs"), b"same\n", b"same\n").unwrap();
        let changed = diff_contents(Path::new("a.rs"), b"same\n", b"diff\n").unwrap();
        assert_eq!(first.fingerprint, identical.fingerprint);
        assert_ne!(first.fingerprint, changed.fingerprint);
    }

    #[test]
    fn leaves_unquoted_patch_paths_in_place() {
        let patch =
            String::from("diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n-a\n+b\n");
        let allocation = patch.as_ptr();

        let normalized = normalize_quoted_patch_paths(patch);

        assert_eq!(normalized.as_ptr(), allocation);
        assert!(normalized.contains("--- a/a.rs\n+++ b/a.rs"));
    }

    #[test]
    fn rejects_large_worktree_files_from_metadata() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("githunk-large-diff-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = std::fs::File::create(dir.join("large.bin")).unwrap();
        file.set_len(MAX_DIFF_BYTES as u64 + 1024).unwrap();

        let source = read_worktree(&dir, Path::new("large.bin")).unwrap();
        assert_eq!(source.large_size(), Some(MAX_DIFF_BYTES as u64 + 1024));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn loads_worktree_diff_against_index() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("githunk-diff-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for args in [
            vec!["init", "-q"],
            vec!["config", "user.name", "GitHunk Test"],
            vec!["config", "user.email", "test@example.com"],
        ] {
            assert!(
                Command::new("git")
                    .current_dir(&dir)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        std::fs::write(dir.join("a.rs"), "one\ntwo\n").unwrap();
        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args(["add", "."])
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args(["commit", "-qm", "initial"])
                .status()
                .unwrap()
                .success()
        );
        std::fs::write(dir.join("a.rs"), "one\nthree\n").unwrap();

        let context = RepoContext::open(&dir).unwrap();
        let repo = gix::open(&dir).unwrap();
        let changes = crate::status::list_changes(&repo).unwrap();
        let diff = load_file_diff(&context, &changes[0]).unwrap();
        assert_eq!(diff.added, 1);
        assert_eq!(diff.removed, 1);
        assert!(diff.rows.iter().any(
            |row| matches!(row, DiffRow::CodeLine { content, .. } if content.as_ref() == "three")
        ));

        std::fs::write(dir.join("a.rs"), "one\nfour\n").unwrap();
        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args(["add", "."])
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args(["commit", "-qm", "second"])
                .status()
                .unwrap()
                .success()
        );
        let history =
            crate::commit_store::load_history(&context, &crate::cli_runner::GitCli::default())
                .unwrap();
        let oid = history.head.unwrap();
        let commit_diff = load_commit_file_diff(
            &context,
            &oid,
            &FileChange {
                path: PathBuf::from("a.rs"),
                old_path: None,
                staged: Some(ChangeKind::Modified),
                unstaged: None,
            },
        )
        .unwrap();
        assert_eq!(commit_diff.added, 1);
        assert_eq!(commit_diff.removed, 1);
        assert!(commit_diff.rows.iter().any(
            |row| matches!(row, DiffRow::CodeLine { content, .. } if content.as_ref() == "four")
        ));
        assert!(commit_diff.rows.iter().any(
            |row| matches!(row, DiffRow::CodeLine { content, .. } if content.as_ref() == "two")
        ));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn staged_addition_in_an_unborn_repository_compares_against_missing_head() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("githunk-unborn-diff-{nonce}"));
        std::fs::create_dir(&dir).unwrap();
        let cli = crate::cli_runner::GitCli::default();
        cli.run(&dir, &["init", "-q", "-b", "main"]).unwrap();
        std::fs::write(dir.join("first.txt"), "first\n").unwrap();
        cli.run(&dir, &["add", "first.txt"]).unwrap();

        let context = RepoContext::open(&dir).unwrap();
        let repo = gix::open(&dir).unwrap();
        let changes = crate::status::list_changes(&repo).unwrap();
        assert_eq!(changes.len(), 1);
        let diff = load_file_diff(&context, &changes[0]).unwrap();
        assert!(diff.patch.contains("new file mode 100644"));
        assert!(diff.patch.contains("--- /dev/null"));
        assert!(diff.patch.contains("+first"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn preserves_empty_file_addition_and_deletion_headers() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("githunk-empty-diff-{nonce}"));
        std::fs::create_dir(&dir).unwrap();
        for args in [
            vec!["init", "-q", "-b", "main"],
            vec!["config", "user.name", "GitHunk Tests"],
            vec!["config", "user.email", "githunk@example.invalid"],
        ] {
            assert!(
                Command::new("git")
                    .current_dir(&dir)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        std::fs::write(dir.join("base.txt"), "base\n").unwrap();
        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args(["add", "."])
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args(["commit", "-qm", "initial"])
                .status()
                .unwrap()
                .success()
        );
        std::fs::write(dir.join("empty.txt"), "").unwrap();
        let context = RepoContext::open(&dir).unwrap();
        let added = FileChange {
            path: PathBuf::from("empty.txt"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Added),
        };
        let diff = load_file_diff(&context, &added).unwrap();
        assert!(diff.patch.contains("new file mode 100644"));
        assert!(diff.patch.contains("--- /dev/null"));
        assert!(!diff.patch.contains("+++ /dev/null"));

        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args(["add", "empty.txt"])
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args(["commit", "-qm", "add empty file"])
                .status()
                .unwrap()
                .success()
        );
        std::fs::remove_file(dir.join("empty.txt")).unwrap();
        let deleted = FileChange {
            path: PathBuf::from("empty.txt"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Deleted),
        };
        let diff = load_file_diff(&context, &deleted).unwrap();
        assert!(diff.patch.contains("deleted file mode 100644"));
        assert!(diff.patch.contains("+++ /dev/null"));
        assert!(!diff.patch.contains("--- /dev/null"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn reads_symlink_targets_instead_of_following_them() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("githunk-symlink-diff-{nonce}"));
        std::fs::create_dir(&dir).unwrap();
        for args in [
            vec!["init", "-q", "-b", "main"],
            vec!["config", "user.name", "GitHunk Tests"],
            vec!["config", "user.email", "githunk@example.invalid"],
        ] {
            assert!(
                Command::new("git")
                    .current_dir(&dir)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        std::os::unix::fs::symlink("missing-target.txt", dir.join("link")).unwrap();
        let context = RepoContext::open(&dir).unwrap();
        let change = FileChange {
            path: PathBuf::from("link"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Untracked),
        };
        let diff = load_file_diff(&context, &change).unwrap();
        assert!(diff.patch.contains("new file mode 120000"));
        assert!(diff.rows.iter().any(
            |row| matches!(row, DiffRow::CodeLine { content, .. } if content.as_ref() == "missing-target.txt")
        ));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn compares_a_committed_rename_against_its_old_path() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("githunk-rename-diff-{nonce}"));
        std::fs::create_dir(&dir).unwrap();
        for args in [
            vec!["init", "-q", "-b", "main"],
            vec!["config", "user.name", "GitHunk Tests"],
            vec!["config", "user.email", "githunk@example.invalid"],
        ] {
            assert!(
                Command::new("git")
                    .current_dir(&dir)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        std::fs::write(dir.join("old.txt"), "same\n").unwrap();
        for args in [vec!["add", "."], vec!["commit", "-qm", "initial"]] {
            assert!(
                Command::new("git")
                    .current_dir(&dir)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args(["mv", "old.txt", "new.txt"])
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args(["commit", "-qm", "rename"])
                .status()
                .unwrap()
                .success()
        );
        let context = RepoContext::open(&dir).unwrap();
        let cli = crate::cli_runner::GitCli::default();
        let oid = crate::commit_store::head_oid(&context, &cli)
            .unwrap()
            .unwrap();
        let changes = crate::commit_store::load_commit_files(&context, &cli, oid).unwrap();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].old_path, Some(PathBuf::from("old.txt")));
        let diff = load_commit_file_diff(&context, &oid, &changes[0]).unwrap();
        assert!(!diff.patch.contains("new file mode"));
        assert_eq!(diff.added, 0);
        assert_eq!(diff.removed, 0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn compares_complete_endpoint_trees_in_both_directions() {
        let repo = TestRepo::new("commit-pair");
        repo.git(&["checkout", "-qb", "side"]);
        std::fs::write(repo.path.join("tracked.txt"), "side\n").unwrap();
        repo.git(&["add", "tracked.txt"]);
        repo.git(&["commit", "-qm", "side"]);
        let side = repo.head();
        repo.git(&["checkout", "-q", "main"]);
        std::fs::write(repo.path.join("tracked.txt"), "one\nthree\n").unwrap();
        repo.git(&["add", "tracked.txt"]);
        repo.git(&["commit", "-qm", "target"]);
        let target = repo.head();
        let context = repo.context();
        let cli = repo.cli.clone();
        let pair = crate::commit_store::CommitPair::new(side, target);

        let files = crate::commit_store::load_commit_pair_files(&context, &cli, pair).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, Path::new("tracked.txt"));
        let diff = load_commit_pair_file_diff(&context, pair, &files[0]).unwrap();
        assert_eq!(diff.added, 2);
        assert_eq!(diff.removed, 1);
        assert!(diff.patch.contains("+three"));
        assert!(diff.patch.contains("-side"));

        let reverse = load_commit_pair_file_diff(&context, pair.reversed(), &files[0]).unwrap();
        assert!(reverse.patch.contains("+side"));
        assert!(reverse.patch.contains("-three"));
    }

    #[test]
    fn rejects_gitlinks_instead_of_reading_commit_objects_as_text() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("githunk-gitlink-diff-{nonce}"));
        std::fs::create_dir(&dir).unwrap();
        for args in [
            vec!["init", "-q", "-b", "main"],
            vec!["config", "user.name", "GitHunk Tests"],
            vec!["config", "user.email", "githunk@example.invalid"],
            vec!["commit", "--allow-empty", "-qm", "initial"],
        ] {
            assert!(
                Command::new("git")
                    .current_dir(&dir)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let context = RepoContext::open(&dir).unwrap();
        let cli = crate::cli_runner::GitCli::default();
        let oid = crate::commit_store::head_oid(&context, &cli)
            .unwrap()
            .unwrap();
        let oid = oid
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args([
                    "update-index",
                    "--add",
                    "--cacheinfo",
                    &format!("160000,{oid},submodule"),
                ])
                .status()
                .unwrap()
                .success()
        );
        let change = FileChange {
            path: PathBuf::from("submodule"),
            old_path: None,
            staged: Some(ChangeKind::Added),
            unstaged: None,
        };
        assert!(matches!(
            load_file_diff(&context, &change),
            Err(DiffError::Submodule)
        ));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn handles_oversized_untracked_staged_and_committed_files() {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("githunk-large-diff-{nonce}"));
        std::fs::create_dir(&dir).unwrap();
        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args(["init", "-b", "main"])
                .status()
                .unwrap()
                .success()
        );
        std::fs::File::create(dir.join("large.bin"))
            .unwrap()
            .set_len(review_model::diff_engine::MAX_DIFF_BYTES as u64 + 1)
            .unwrap();
        let context = RepoContext::open(&dir).unwrap();
        let change = FileChange {
            path: PathBuf::from("large.bin"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Added),
        };
        let diff = load_file_diff(&context, &change).unwrap();
        assert_eq!(diff.rows.len(), 2);
        assert!(diff.patch.contains("new file mode 100644"));
        assert!(matches!(
            &diff.rows[0],
            DiffRow::FileHeader { path, .. } if path == Path::new("large.bin")
        ));
        assert!(matches!(
            &diff.rows[1],
            DiffRow::LargeFileNotice {
                is_binary: false,
                ..
            }
        ));

        std::fs::write(dir.join("base.txt"), "base\n").unwrap();
        for args in [
            vec!["config", "user.name", "GitHunk Tests"],
            vec!["config", "user.email", "githunk@example.invalid"],
            vec!["add", "base.txt"],
            vec!["commit", "-qm", "initial"],
            vec!["add", "large.bin"],
        ] {
            assert!(
                Command::new("git")
                    .current_dir(&dir)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let staged = FileChange {
            path: PathBuf::from("large.bin"),
            old_path: None,
            staged: Some(ChangeKind::Added),
            unstaged: None,
        };
        let diff = load_file_diff(&context, &staged).unwrap();
        assert_eq!(diff.rows.len(), 2);
        assert!(diff.patch.contains("new file mode 100644"));
        assert!(matches!(
            &diff.rows[0],
            DiffRow::FileHeader { path, .. } if path == Path::new("large.bin")
        ));
        assert!(matches!(
            &diff.rows[1],
            DiffRow::LargeFileNotice {
                is_binary: false,
                ..
            }
        ));

        assert!(
            Command::new("git")
                .current_dir(&dir)
                .args(["commit", "-qm", "add large file"])
                .status()
                .unwrap()
                .success()
        );
        let repo = gix::open(&dir).unwrap();
        let oid = repo.head_id().unwrap().detach();
        let oid: [u8; 20] = oid.as_slice().try_into().unwrap();
        let commit_diff = load_commit_file_diff(
            &context,
            &oid,
            &FileChange {
                path: PathBuf::from("large.bin"),
                old_path: None,
                staged: Some(ChangeKind::Added),
                unstaged: None,
            },
        )
        .unwrap();
        assert!(commit_diff.patch.contains("new file mode 100644"));

        let modified = FileChange {
            path: PathBuf::from("large.bin"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Modified),
        };
        let first = load_file_diff(&context, &modified).unwrap();
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .open(dir.join("large.bin"))
            .unwrap();
        std::io::Write::write_all(&mut file, b"x").unwrap();
        let modified_at = std::fs::metadata(dir.join("large.bin"))
            .unwrap()
            .modified()
            .unwrap();
        file.set_modified(modified_at + std::time::Duration::from_secs(1))
            .unwrap();
        drop(file);
        let second = load_file_diff(&context, &modified).unwrap();
        assert_ne!(first.fingerprint, second.fingerprint);

        std::fs::remove_file(dir.join("large.bin")).unwrap();
        let deleted = FileChange {
            path: PathBuf::from("large.bin"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Deleted),
        };
        let diff = load_file_diff(&context, &deleted).unwrap();
        assert!(diff.patch.contains("deleted file mode 100644"));
        assert!(diff.patch.contains("+++ /dev/null"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn staged_then_modified_diff_compares_index_to_worktree() {
        let repo = TestRepo::new("staged-worktree");
        std::fs::write(repo.path.join("tracked.txt"), "staged\n").unwrap();
        repo.git(&["add", "tracked.txt"]);
        std::fs::write(repo.path.join("tracked.txt"), "worktree\n").unwrap();

        let context = repo.context();
        let git_repo = gix::open(&repo.path).unwrap();
        let changes = crate::status::list_changes(&git_repo).unwrap();
        let change = changes
            .iter()
            .find(|change| change.path == Path::new("tracked.txt"))
            .unwrap();
        assert_eq!(change.staged, Some(ChangeKind::Modified));
        assert_eq!(change.unstaged, Some(ChangeKind::Modified));

        let diff = load_file_diff(&context, change).unwrap();
        assert_eq!(diff.added, 1);
        assert_eq!(diff.removed, 1);
        assert!(diff.patch.contains("-staged\n+worktree\n"));
        assert!(!diff.patch.contains("-one\n"));
        assert!(!diff.patch.contains("-two\n"));

        let staged = load_staged_file_diff(&context, change).unwrap();
        assert_eq!(staged.added, 1);
        assert_eq!(staged.removed, 2);
        assert!(staged.patch.contains("-one\n-two\n+staged\n"));
        assert!(!staged.patch.contains("+worktree\n"));
        assert!(diff.rows.iter().any(
            |row| matches!(row, DiffRow::CodeLine { content, .. } if content.as_ref() == "worktree")
        ));
    }

    #[test]
    fn renamed_then_modified_diff_uses_the_new_index_path() {
        let repo = TestRepo::new("renamed-worktree");
        repo.git(&["mv", "tracked.txt", "renamed.txt"]);
        std::fs::write(repo.path.join("renamed.txt"), "worktree\n").unwrap();

        let context = repo.context();
        let git_repo = gix::open(&repo.path).unwrap();
        let changes = crate::status::list_changes(&git_repo).unwrap();
        let change = changes
            .iter()
            .find(|change| change.path == Path::new("renamed.txt"))
            .unwrap();
        assert_eq!(change.old_path, Some(PathBuf::from("tracked.txt")));
        assert!(change.staged.is_some());
        assert!(change.unstaged.is_some());

        let diff = load_file_diff(&context, change).unwrap();
        assert!(diff.patch.contains("-one\n-two\n+worktree\n"));
        assert!(!diff.patch.contains("--- /dev/null"));
        assert!(!diff.patch.contains("new file mode"));
    }

    #[test]
    fn commit_diff_compares_a_merge_to_its_first_parent() {
        let repo = TestRepo::new("merge-first-parent");
        std::fs::write(repo.path.join("tracked.txt"), "one\ntwo\nthree\nfour\n").unwrap();
        repo.git(&["commit", "-qam", "base"]);
        repo.git(&["checkout", "-qb", "side"]);
        std::fs::write(repo.path.join("tracked.txt"), "one\ntwo\nthree\nside\n").unwrap();
        repo.git(&["commit", "-qam", "side"]);
        repo.git(&["checkout", "-q", "main"]);
        std::fs::write(repo.path.join("tracked.txt"), "main\ntwo\nthree\nfour\n").unwrap();
        repo.git(&["commit", "-qam", "main"]);
        repo.git(&["merge", "--no-ff", "-m", "merge", "side"]);

        let diff = load_commit_file_diff(
            &repo.context(),
            &repo.head(),
            &FileChange {
                path: PathBuf::from("tracked.txt"),
                old_path: None,
                staged: Some(ChangeKind::Modified),
                unstaged: None,
            },
        )
        .unwrap();
        assert_eq!(diff.added, 1);
        assert_eq!(diff.removed, 1);
        assert!(diff.patch.contains("-four\n+side\n"));
        assert!(!diff.patch.contains("-one\n+main\n"));
    }

    #[cfg(unix)]
    #[test]
    fn executable_bit_changes_patch_headers_and_fingerprints() {
        use std::os::unix::fs::PermissionsExt;

        let repo = TestRepo::new("executable-mode");
        let path = repo.path.join("tracked.txt");
        let context = repo.context();
        let change = FileChange {
            path: PathBuf::from("tracked.txt"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Modified),
        };
        let original = load_file_diff(&context, &change).unwrap();
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).unwrap();

        let unstaged = load_file_diff(&context, &change).unwrap();
        assert_eq!(unstaged.added, 0);
        assert_eq!(unstaged.removed, 0);
        assert!(
            unstaged
                .patch
                .contains("old mode 100644\nnew mode 100755\n")
        );
        assert_ne!(original.fingerprint, unstaged.fingerprint);

        repo.git(&["add", "tracked.txt"]);
        let staged = load_file_diff(
            &context,
            &FileChange {
                path: PathBuf::from("tracked.txt"),
                old_path: None,
                staged: Some(ChangeKind::Modified),
                unstaged: None,
            },
        )
        .unwrap();
        assert!(staged.patch.contains("old mode 100644\nnew mode 100755\n"));
        assert_ne!(original.fingerprint, staged.fingerprint);
    }

    #[test]
    fn loads_diffs_for_unicode_paths_with_spaces() {
        let repo = TestRepo::new("unicode-path");
        let path = PathBuf::from("docs/你好 world.txt");
        std::fs::create_dir(repo.path.join("docs")).unwrap();
        std::fs::write(repo.path.join(&path), "before\n").unwrap();
        repo.git(&["add", "."]);
        repo.git(&["commit", "-qm", "add unicode path"]);
        std::fs::write(repo.path.join(&path), "after\n").unwrap();

        let context = repo.context();
        let git_repo = gix::open(&repo.path).unwrap();
        let changes = crate::status::list_changes(&git_repo).unwrap();
        let change = changes.iter().find(|change| change.path == path).unwrap();
        let diff = load_file_diff(&context, change).unwrap();
        assert_eq!(diff.path, path);
        assert!(diff.patch.contains(&format!(
            "diff --git {} {}\n",
            r#""a/docs/\344\275\240\345\245\275 world.txt""#,
            r#""b/docs/\344\275\240\345\245\275 world.txt""#
        )));
        assert!(
            diff.patch
                .contains(r#"--- "a/docs/\344\275\240\345\245\275 world.txt""#)
        );
        assert!(
            diff.patch
                .contains(r#"+++ "b/docs/\344\275\240\345\245\275 world.txt""#)
        );
        assert!(diff.patch.contains("-before\n+after\n"));
    }

    #[test]
    fn rejects_conflicts_before_opening_the_repository() {
        let repo = TestRepo::new("conflict-before-open");
        let context = RepoContext {
            work_dir: repo.path.join("missing"),
            git_dir: repo.path.join("missing").join(".git"),
            common_dir: repo.path.join("missing").join(".git"),
            parent_stack: Vec::new(),
        };
        for (staged, unstaged) in [
            (Some(ChangeKind::Conflict), None),
            (None, Some(ChangeKind::Conflict)),
        ] {
            let change = FileChange {
                path: PathBuf::from("tracked.txt"),
                old_path: None,
                staged,
                unstaged,
            };
            assert!(matches!(
                load_file_diff(&context, &change),
                Err(DiffError::Conflict)
            ));
        }
    }

    #[test]
    fn large_file_fingerprints_include_identity_size_and_mode() {
        fn source(size: u64, identity: u64, mode: u32) -> BlobSource {
            BlobSource::TooLarge {
                size,
                identity,
                mode,
            }
        }

        let before = source(4096, 10, 0o100644);
        let after = source(4096, 20, 0o100644);
        let identical = sources_fingerprint(&before, &source(4096, 10, 0o100644));
        let changed_identity = sources_fingerprint(&before, &after);
        let changed_mode = sources_fingerprint(&before, &source(4096, 10, 0o100755));
        let changed_size = sources_fingerprint(&before, &source(8192, 10, 0o100644));
        assert_eq!(sources_fingerprint(&before, &before), identical);
        assert_ne!(changed_identity, identical);
        assert_ne!(changed_mode, identical);
        assert_ne!(changed_size, identical);
    }
}
