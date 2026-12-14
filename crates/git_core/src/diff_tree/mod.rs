pub use crate::error::DiffError;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use githunk_review_model::DiffRow;
use githunk_review_model::diff_engine::{MAX_DIFF_BYTES, skipped_file_diff};
use gix::Repository;

use crate::context::RepoContext;
use crate::status::{ChangeKind, FileChange};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubmoduleDiff {
    pub before_oid: Option<String>,
    pub after_oid: Option<String>,
    pub dirty: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffImageFormat {
    Png,
    Jpeg,
    Webp,
    Gif,
    Svg,
    Bmp,
    Tiff,
    Ico,
}

impl DiffImageFormat {
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "png" => Some(Self::Png),
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "webp" => Some(Self::Webp),
            "gif" => Some(Self::Gif),
            "svg" => Some(Self::Svg),
            "bmp" => Some(Self::Bmp),
            "tif" | "tiff" => Some(Self::Tiff),
            "ico" => Some(Self::Ico),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageDiffSide {
    pub format: DiffImageFormat,
    pub bytes: Arc<Vec<u8>>,
    pub size_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageDiff {
    pub before: Option<ImageDiffSide>,
    pub after: Option<ImageDiffSide>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictStages {
    /// Stage 1: Common ancestor (Base), if present in the Git index.
    pub base: Option<Arc<String>>,
    /// Stage 2: Current (Ours), if present in the Git index.
    pub current: Option<Arc<String>>,
    /// Stage 3: Incoming (Theirs), if present in the Git index.
    pub incoming: Option<Arc<String>>,
    /// Working tree text containing conflict markers.
    pub working: Arc<String>,
}

#[derive(Clone, Debug)]
pub struct FileDiff {
    pub path: PathBuf,
    pub rows: Arc<Vec<DiffRow>>,
    pub patch: Arc<String>,
    pub full_patch: Arc<String>,
    pub added: u32,
    pub removed: u32,
    pub fingerprint: u64,
    pub submodule: Option<SubmoduleDiff>,
    pub image: Option<ImageDiff>,
    pub markdown_preview: Option<Arc<String>>,
    pub markdown_before: Option<Arc<String>>,
    pub conflict_stages: Option<ConflictStages>,
}

impl FileDiff {
    /// Returns `true` when two diffs represent the same file content, patch,
    /// and metadata so UI refreshes can skip resetting scroll or fold state.
    pub fn is_equivalent_to(&self, other: &Self) -> bool {
        self.path == other.path
            && self.fingerprint == other.fingerprint
            && self.added == other.added
            && self.removed == other.removed
            && (Arc::ptr_eq(&self.patch, &other.patch) || *self.patch == *other.patch)
            && (Arc::ptr_eq(&self.full_patch, &other.full_patch)
                || *self.full_patch == *other.full_patch)
            && self.submodule == other.submodule
            && self.image == other.image
            && self.conflict_stages == other.conflict_stages
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepoFilePreviewContent {
    Text {
        text: Arc<String>,
        line_count: usize,
        is_markdown: bool,
    },
    Image(ImageDiffSide),
    Binary {
        size_bytes: u64,
    },
    TooLarge {
        size_bytes: u64,
    },
    Submodule {
        oid: Option<String>,
        dirty: bool,
    },
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoFilePreview {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub content: RepoFilePreviewContent,
}

enum BlobSource {
    Missing,
    Content {
        content: Vec<u8>,
        mode: u32,
    },
    TooLarge {
        size: u64,
        identity: u64,
        mode: u32,
    },
    Gitlink {
        id: Option<gix::ObjectId>,
        dirty: bool,
    },
}

impl BlobSource {
    fn large_size(&self) -> Option<u64> {
        match self {
            Self::TooLarge { size, .. } => Some(*size),
            Self::Missing | Self::Content { .. } | Self::Gitlink { .. } => None,
        }
    }

    fn mode(&self) -> Option<u32> {
        match self {
            Self::Content { mode, .. } | Self::TooLarge { mode, .. } => Some(*mode),
            Self::Gitlink { .. } => Some(0o160000),
            Self::Missing => None,
        }
    }

    fn is_missing(&self) -> bool {
        matches!(self, Self::Missing)
    }

    fn as_deref(&self) -> Option<&[u8]> {
        match self {
            Self::Content { content, .. } => Some(content),
            Self::Missing | Self::TooLarge { .. } | Self::Gitlink { .. } => None,
        }
    }

    fn gitlink_info(&self) -> Option<(Option<gix::ObjectId>, bool)> {
        match self {
            Self::Gitlink { id, dirty } => Some((*id, *dirty)),
            _ => None,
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
    let mut diffs = load_worktree_file_diffs(context, std::slice::from_ref(change), staged)?;
    Ok(diffs.pop().expect("single change yields single diff"))
}

/// Loads diffs for a batch of working-tree changes while opening the cached
/// repository, `.git/index`, and `HEAD` tree at most **once** across the entire
/// batch (avoiding repeated 20MB+ index parses when selecting a folder in huge
/// repositories).
pub fn load_worktree_file_diffs(
    context: &RepoContext,
    changes: &[FileChange],
    staged: bool,
) -> Result<Vec<FileDiff>, DiffError> {
    for change in changes {
        if change.unstaged == Some(ChangeKind::Conflict)
            || change.staged == Some(ChangeKind::Conflict)
        {
            return Err(DiffError::Conflict);
        }
    }
    if changes.is_empty() {
        return Ok(Vec::new());
    }
    let repo = crate::open_repo_cached(&context.work_dir)?;
    let mut cached_index = None;
    let mut cached_head_tree: Option<Option<gix::ObjectId>> = None;
    let mut read_index_entry = |path: &Path| -> Result<BlobSource, DiffError> {
        let index = match cached_index.as_ref() {
            Some(index) => index,
            None => cached_index.insert(repo.index_or_empty()?),
        };
        let bytes = path.as_os_str().as_encoded_bytes();
        let Some(entry) = index.entry_by_path(gix::bstr::BStr::new(bytes)) else {
            return Ok(BlobSource::Missing);
        };
        read_blob(&repo, entry.id, entry.mode.bits())
    };
    let mut diffs = Vec::with_capacity(changes.len());
    for change in changes {
        let path = &change.path;
        let before_path = change.old_path.as_deref().unwrap_or(path);
        let (before, after) = if staged {
            let before = read_cached_head_blob(&repo, &mut cached_head_tree, before_path)?;
            let after = read_index_entry(path)?;
            (before, after)
        } else if change.is_untracked() {
            (BlobSource::Missing, read_worktree(&context.work_dir, path)?)
        } else if change.unstaged.is_some() {
            let before = read_index_entry(path)?;
            let after = read_worktree(&context.work_dir, path)?;
            (before, after)
        } else {
            let before = read_cached_head_blob(&repo, &mut cached_head_tree, before_path)?;
            let after = read_index_entry(path)?;
            (before, after)
        };
        if let Some(size) = before.large_size().or_else(|| after.large_size()) {
            diffs.push(skipped_diff(path, size, &before, &after));
        } else {
            diffs.push(diff_sources(path, &before, &after)?);
        }
    }
    Ok(diffs)
}

pub fn load_commit_file_diff(
    context: &RepoContext,
    oid: &[u8; 20],
    change: &FileChange,
) -> Result<FileDiff, DiffError> {
    let mut diffs = load_commit_file_diffs(context, oid, std::slice::from_ref(change))?;
    Ok(diffs.pop().expect("single change yields single diff"))
}

/// Loads diffs for a batch of files in a single commit while resolving the
/// commit, its tree, and its parent tree once per batch.
pub fn load_commit_file_diffs(
    context: &RepoContext,
    oid: &[u8; 20],
    changes: &[FileChange],
) -> Result<Vec<FileDiff>, DiffError> {
    if changes.is_empty() {
        return Ok(Vec::new());
    }
    let repo = crate::open_repo_cached(&context.work_dir)?;
    let commit = repo.find_object(*oid)?.try_into_commit()?;
    let commit_tree_id = commit.tree()?.id;
    let parent_tree_id = commit
        .parent_ids()
        .next()
        .map(|parent| Ok::<_, DiffError>(parent.object()?.into_commit().tree()?.id))
        .transpose()?;
    let mut p3_tree_id_cache: Option<Option<gix::ObjectId>> = None;
    let mut diffs = Vec::with_capacity(changes.len());
    for change in changes {
        let path = &change.path;
        let mut after = read_tree_blob(&repo, commit_tree_id, path)?;
        let mut before = match parent_tree_id {
            Some(tree_id) => {
                read_tree_blob(&repo, tree_id, change.old_path.as_deref().unwrap_or(path))?
            }
            None => BlobSource::Missing,
        };
        // Support viewing untracked files saved inside a 3-parent Git stash (`stash -u`).
        if after.is_missing() && before.is_missing() {
            let p3_tree_id = *p3_tree_id_cache.get_or_insert_with(|| {
                let parents: Vec<_> = commit.parent_ids().collect();
                if parents.len() == 3
                    && let Ok(p3_obj) = parents[2].object()
                    && let Ok(p3_commit) = p3_obj.try_into_commit()
                    && p3_commit.parent_ids().count() == 0
                    && let Ok(p3_tree) = p3_commit.tree()
                {
                    Some(p3_tree.id)
                } else {
                    None
                }
            });
            if let Some(p3_tree_id) = p3_tree_id {
                after = read_tree_blob(&repo, p3_tree_id, path)?;
                before = BlobSource::Missing;
            }
        }
        if let Some(size) = before.large_size().or_else(|| after.large_size()) {
            diffs.push(skipped_diff(path, size, &before, &after));
        } else {
            diffs.push(diff_sources(path, &before, &after)?);
        }
    }
    Ok(diffs)
}

pub fn load_commit_pair_file_diff(
    context: &RepoContext,
    pair: crate::commit_store::CommitPair,
    change: &FileChange,
) -> Result<FileDiff, DiffError> {
    let mut diffs = load_commit_pair_file_diffs(context, pair, std::slice::from_ref(change))?;
    Ok(diffs.pop().expect("single change yields single diff"))
}

/// Loads diffs for a batch of files between two commits while resolving both
/// commit trees once per batch.
pub fn load_commit_pair_file_diffs(
    context: &RepoContext,
    pair: crate::commit_store::CommitPair,
    changes: &[FileChange],
) -> Result<Vec<FileDiff>, DiffError> {
    if changes.is_empty() {
        return Ok(Vec::new());
    }
    let repo = crate::open_repo_cached(&context.work_dir)?;
    let base_tree_id = repo.find_object(pair.base)?.try_into_commit()?.tree()?.id;
    let target_tree_id = repo.find_object(pair.target)?.try_into_commit()?.tree()?.id;
    let mut diffs = Vec::with_capacity(changes.len());
    for change in changes {
        let path = &change.path;
        let before = read_tree_blob(
            &repo,
            base_tree_id,
            change.old_path.as_deref().unwrap_or(path),
        )?;
        let after = read_tree_blob(&repo, target_tree_id, path)?;
        if let Some(size) = before.large_size().or_else(|| after.large_size()) {
            diffs.push(skipped_diff(path, size, &before, &after));
        } else {
            diffs.push(diff_sources(path, &before, &after)?);
        }
    }
    Ok(diffs)
}

pub fn load_commit_worktree_file_diff(
    context: &RepoContext,
    oid: &[u8; 20],
    change: &FileChange,
) -> Result<FileDiff, DiffError> {
    let mut diffs = load_commit_worktree_file_diffs(context, oid, std::slice::from_ref(change))?;
    Ok(diffs.pop().expect("single change yields single diff"))
}

/// Loads diffs for a batch of files between a commit and the working tree while
/// resolving the commit tree once per batch.
pub fn load_commit_worktree_file_diffs(
    context: &RepoContext,
    oid: &[u8; 20],
    changes: &[FileChange],
) -> Result<Vec<FileDiff>, DiffError> {
    for change in changes {
        if change.unstaged == Some(ChangeKind::Conflict)
            || change.staged == Some(ChangeKind::Conflict)
        {
            return Err(DiffError::Conflict);
        }
    }
    if changes.is_empty() {
        return Ok(Vec::new());
    }
    let repo = crate::open_repo_cached(&context.work_dir)?;
    let commit_tree_id = repo.find_object(*oid)?.try_into_commit()?.tree()?.id;
    let mut diffs = Vec::with_capacity(changes.len());
    for change in changes {
        let path = &change.path;
        let before = read_tree_blob(
            &repo,
            commit_tree_id,
            change.old_path.as_deref().unwrap_or(path),
        )?;
        let after = read_worktree(&context.work_dir, path)?;
        if let Some(size) = before.large_size().or_else(|| after.large_size()) {
            diffs.push(skipped_diff(path, size, &before, &after));
        } else {
            diffs.push(diff_sources(path, &before, &after)?);
        }
    }
    Ok(diffs)
}

pub fn load_repo_file_preview(context: &RepoContext, path: &Path) -> Result<FileDiff, DiffError> {
    let after = read_worktree(&context.work_dir, path)?;
    if let Some(size) = after.large_size() {
        return Ok(skipped_diff(path, size, &BlobSource::Missing, &after));
    }
    diff_sources(path, &BlobSource::Missing, &after)
}

/// Loads a worktree file for pure read-only preview (no diff calculation).
/// Enforces worktree containment via [`crate::resolve_worktree_path`].
pub fn load_repo_file_content(
    context: &RepoContext,
    path: &Path,
) -> Result<RepoFilePreview, DiffError> {
    let source = read_worktree(&context.work_dir, path)?;
    let (size_bytes, content) = match source {
        BlobSource::Missing => (0, RepoFilePreviewContent::Missing),
        BlobSource::TooLarge { size, .. } => {
            (size, RepoFilePreviewContent::TooLarge { size_bytes: size })
        }
        BlobSource::Gitlink { id, dirty } => (
            0,
            RepoFilePreviewContent::Submodule {
                oid: id.map(|oid| oid.to_string()),
                dirty,
            },
        ),
        BlobSource::Content { content, .. } => {
            let size_bytes = content.len() as u64;
            if let Some(format) = DiffImageFormat::from_path(path) {
                (
                    size_bytes,
                    RepoFilePreviewContent::Image(ImageDiffSide {
                        format,
                        bytes: Arc::new(content),
                        size_bytes,
                    }),
                )
            } else if content.contains(&0) {
                (size_bytes, RepoFilePreviewContent::Binary { size_bytes })
            } else {
                match String::from_utf8(content) {
                    Ok(text) => {
                        let line_count = text.lines().count();
                        let is_markdown = is_markdown_path(path);
                        (
                            size_bytes,
                            RepoFilePreviewContent::Text {
                                text: Arc::new(text),
                                line_count,
                                is_markdown,
                            },
                        )
                    }
                    Err(_) => (size_bytes, RepoFilePreviewContent::Binary { size_bytes }),
                }
            }
        }
    };
    Ok(RepoFilePreview {
        path: path.to_path_buf(),
        size_bytes,
        content,
    })
}

/// Loads the 3-way Git index stages (`:1:` base, `:2:` ours/current, `:3:` theirs/incoming)
/// alongside the working tree text for a conflicted file.
pub fn load_conflict_stages(
    context: &RepoContext,
    path: &Path,
) -> Result<ConflictStages, DiffError> {
    let working = match read_worktree(&context.work_dir, path)? {
        BlobSource::Content { content, .. } => {
            Arc::new(String::from_utf8_lossy(&content).into_owned())
        }
        _ => Arc::new(String::new()),
    };
    let repo = crate::open_repo_cached(&context.work_dir)?;
    let index = repo.index_or_empty()?;
    let normalized = path.to_string_lossy().replace('\\', "/");
    let lookup_stage = |stage: gix::index::entry::Stage| -> Option<Arc<String>> {
        let entry =
            index.entry_by_path_and_stage(gix::bstr::BStr::new(normalized.as_bytes()), stage)?;
        let blob = read_blob(&repo, entry.id, entry.mode.bits()).ok()?;
        let bytes = blob.as_deref()?;
        if bytes.contains(&0) {
            return None;
        }
        Some(Arc::new(String::from_utf8_lossy(bytes).into_owned()))
    };
    Ok(ConflictStages {
        base: lookup_stage(gix::index::entry::Stage::Base),
        current: lookup_stage(gix::index::entry::Stage::Ours),
        incoming: lookup_stage(gix::index::entry::Stage::Theirs),
        working,
    })
}

/// Builds a [`FileDiff`] with [`SubmoduleDiff`] metadata when a conflicted
/// path is a submodule (gitlink) in the Git index or working tree.
/// Returns `Ok(None)` for non-submodule conflicts.
pub fn load_submodule_conflict_diff(
    context: &RepoContext,
    path: &Path,
) -> Result<Option<FileDiff>, DiffError> {
    let repo = crate::open_repo_cached(&context.work_dir)?;
    let index = repo.index_or_empty()?;
    let normalized = path.to_string_lossy().replace('\\', "/");
    let stage_gitlink = |stage: gix::index::entry::Stage| -> Option<gix::ObjectId> {
        let entry =
            index.entry_by_path_and_stage(gix::bstr::BStr::new(normalized.as_bytes()), stage)?;
        (entry.mode.bits() == 0o160000).then_some(entry.id)
    };
    let base_oid = stage_gitlink(gix::index::entry::Stage::Base);
    let ours_oid = stage_gitlink(gix::index::entry::Stage::Ours);
    let theirs_oid = stage_gitlink(gix::index::entry::Stage::Theirs);
    let worktree = read_worktree(&context.work_dir, path)?;
    let worktree_gitlink = worktree.gitlink_info();

    if worktree_gitlink.is_none()
        && base_oid.is_none()
        && ours_oid.is_none()
        && theirs_oid.is_none()
    {
        return Ok(None);
    }

    let dirty = worktree_gitlink.is_some_and(|(_, is_dirty)| is_dirty);
    let before = ours_oid
        .or(base_oid)
        .map_or(BlobSource::Missing, |id| BlobSource::Gitlink {
            id: Some(id),
            dirty: false,
        });
    let after = if let Some(id) = theirs_oid {
        BlobSource::Gitlink {
            id: Some(id),
            dirty,
        }
    } else if ours_oid.is_some() {
        // Submodule was present on ours and deleted on theirs.
        BlobSource::Missing
    } else if let Some((id, is_dirty)) = worktree_gitlink {
        BlobSource::Gitlink {
            id,
            dirty: is_dirty,
        }
    } else {
        BlobSource::Missing
    };

    Ok(Some(submodule_diff(path, &before, &after)))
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
    let diff = githunk_review_model::diff_blobs_with_presence(path, Some(before), Some(after))?;
    let image = DiffImageFormat::from_path(path).map(|format| ImageDiff {
        before: Some(ImageDiffSide {
            format,
            bytes: Arc::new(before.to_vec()),
            size_bytes: before.len() as u64,
        }),
        after: Some(ImageDiffSide {
            format,
            bytes: Arc::new(after.to_vec()),
            size_bytes: after.len() as u64,
        }),
    });
    let (markdown_before, markdown_preview) = if is_markdown_path(path) {
        (
            std::str::from_utf8(before)
                .ok()
                .map(|s| Arc::new(s.to_owned())),
            std::str::from_utf8(after)
                .ok()
                .map(|s| Arc::new(s.to_owned())),
        )
    } else {
        (None, None)
    };
    Ok(FileDiff {
        path: path.to_path_buf(),
        rows: diff.rows,
        patch: Arc::new(normalize_quoted_patch_paths(diff.patch)),
        full_patch: Arc::new(normalize_quoted_patch_paths(diff.full_patch)),
        added: diff.added,
        removed: diff.removed,
        fingerprint: content_fingerprint(before, after),
        submodule: None,
        image,
        markdown_preview,
        markdown_before,
        conflict_stages: None,
    })
}

fn is_markdown_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "md" | "markdown" | "mdx"))
}

fn extract_image_diff(path: &Path, before: &BlobSource, after: &BlobSource) -> Option<ImageDiff> {
    let format = DiffImageFormat::from_path(path)?;
    let side = |source: &BlobSource| -> Option<ImageDiffSide> {
        let bytes = source.as_deref()?;
        Some(ImageDiffSide {
            format,
            bytes: Arc::new(bytes.to_vec()),
            size_bytes: bytes.len() as u64,
        })
    };
    let before_side = side(before);
    let after_side = side(after);
    if before_side.is_none() && after_side.is_none() {
        return None;
    }
    Some(ImageDiff {
        before: before_side,
        after: after_side,
    })
}

fn diff_sources(
    path: &Path,
    before: &BlobSource,
    after: &BlobSource,
) -> Result<FileDiff, DiffError> {
    if before.gitlink_info().is_some() || after.gitlink_info().is_some() {
        return Ok(submodule_diff(path, before, after));
    }
    let mut diff =
        githunk_review_model::diff_blobs_with_presence(path, before.as_deref(), after.as_deref())?;
    diff.patch = patch_with_modes(diff.patch, before, after);
    diff.full_patch = patch_with_modes(diff.full_patch, before, after);
    let image = extract_image_diff(path, before, after);
    let (markdown_before, markdown_preview) = if is_markdown_path(path) {
        (
            before
                .as_deref()
                .and_then(|bytes| std::str::from_utf8(bytes).ok())
                .map(|s| Arc::new(s.to_owned())),
            after
                .as_deref()
                .and_then(|bytes| std::str::from_utf8(bytes).ok())
                .map(|s| Arc::new(s.to_owned())),
        )
    } else {
        (None, None)
    };
    Ok(FileDiff {
        path: path.to_path_buf(),
        rows: diff.rows,
        patch: Arc::new(diff.patch),
        full_patch: Arc::new(diff.full_patch),
        added: diff.added,
        removed: diff.removed,
        fingerprint: sources_fingerprint(before, after),
        submodule: None,
        image,
        markdown_preview,
        markdown_before,
        conflict_stages: None,
    })
}

fn submodule_diff(path: &Path, before: &BlobSource, after: &BlobSource) -> FileDiff {
    let (before_oid, _) = before.gitlink_info().unwrap_or((None, false));
    let (after_oid, dirty) = after.gitlink_info().unwrap_or((None, false));
    let before_hex = before_oid.map(|id| id.to_string());
    let after_hex = after_oid.map(|id| id.to_string());
    let before_text = before_hex
        .as_ref()
        .map(|oid| format!("Subproject commit {oid}"));
    let after_text = after_hex.as_ref().map(|oid| {
        if dirty {
            format!("Subproject commit {oid}-dirty")
        } else {
            format!("Subproject commit {oid}")
        }
    });
    let display_path = path.to_string_lossy().replace('\\', "/");
    let mut patch = format!("diff --git a/{display_path} b/{display_path}\n");
    match (&before_text, &after_text) {
        (None, Some(after_line)) => {
            patch.push_str(&format!(
                "new file mode 160000\n--- /dev/null\n+++ b/{display_path}\n@@ -0,0 +1 @@\n+{after_line}\n"
            ));
        }
        (Some(before_line), None) => {
            patch.push_str(&format!(
                "deleted file mode 160000\n--- a/{display_path}\n+++ /dev/null\n@@ -1 +0,0 @@\n-{before_line}\n"
            ));
        }
        (Some(before_line), Some(after_line)) => {
            patch.push_str(&format!(
                "--- a/{display_path}\n+++ b/{display_path}\n@@ -1 +1 @@\n-{before_line}\n+{after_line}\n"
            ));
        }
        (None, None) => {}
    }
    let added = u32::from(after_text.is_some());
    let removed = u32::from(before_text.is_some());
    let rows = githunk_review_model::diff_blobs_with_presence(
        path,
        before_text.as_deref().map(str::as_bytes),
        after_text.as_deref().map(str::as_bytes),
    )
    .map(|diff| diff.rows)
    .unwrap_or_default();
    let patch = Arc::new(patch);
    let full_patch = Arc::clone(&patch);
    FileDiff {
        path: path.to_path_buf(),
        rows,
        patch,
        full_patch,
        added,
        removed,
        fingerprint: sources_fingerprint(before, after),
        submodule: Some(SubmoduleDiff {
            before_oid: before_hex,
            after_oid: after_hex,
            dirty,
        }),
        image: None,
        markdown_preview: None,
        markdown_before: None,
        conflict_stages: None,
    }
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
    let diff = skipped_file_diff(path, size, false, before.is_missing(), after.is_missing());
    let patch = Arc::new(patch_with_modes(diff.patch, before, after));
    let full_patch = Arc::clone(&patch);
    FileDiff {
        path: path.to_path_buf(),
        rows: diff.rows,
        patch,
        full_patch,
        added: 0,
        removed: 0,
        fingerprint: sources_fingerprint(before, after),
        submodule: None,
        image: None,
        markdown_preview: None,
        markdown_before: None,
        conflict_stages: None,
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
        BlobSource::Gitlink { id, dirty } => {
            3u8.hash(hasher);
            id.map(|oid| oid.as_bytes().to_vec()).hash(hasher);
            dirty.hash(hasher);
        }
    }
}

fn read_worktree(root: &Path, path: &Path) -> Result<BlobSource, DiffError> {
    let file_path = crate::resolve_worktree_path(root, path)?;
    let metadata = match std::fs::symlink_metadata(&file_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(BlobSource::Missing);
        }
        Err(error) => return Err(error.into()),
    };
    if metadata.file_type().is_dir() && file_path.join(".git").exists() {
        let sub_repo = crate::open_repo_cached(&file_path).ok();
        let id = sub_repo
            .as_ref()
            .and_then(|sub| sub.head_id().ok().map(|head| head.detach()));
        let dirty = sub_repo
            .as_ref()
            .is_some_and(crate::status::is_dirty_tracked);
        return Ok(BlobSource::Gitlink { id, dirty });
    }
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
        return Ok(BlobSource::Gitlink {
            id: Some(id),
            dirty: false,
        });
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

fn read_cached_head_blob(
    repo: &Repository,
    cached_head_tree: &mut Option<Option<gix::ObjectId>>,
    path: &Path,
) -> Result<BlobSource, DiffError> {
    let head_tree_id = match *cached_head_tree {
        Some(tree_id) => tree_id,
        None => {
            let mut head = repo.head()?;
            let resolved = if head.id().is_none() {
                None
            } else {
                Some(head.peel_to_commit()?.tree()?.id)
            };
            *cached_head_tree = Some(resolved);
            resolved
        }
    };
    let Some(tree_id) = head_tree_id else {
        return Ok(BlobSource::Missing);
    };
    read_tree_blob(repo, tree_id, path)
}

#[cfg(test)]
mod tests;
