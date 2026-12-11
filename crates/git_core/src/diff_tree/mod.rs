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
mod tests;
