use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::diff_row::DiffRow;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubmoduleDiff {
    pub before_oid: Option<String>,
    pub after_oid: Option<String>,
    pub dirty: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageDiffSide {
    pub format: DiffImageFormat,
    pub bytes: Arc<Vec<u8>>,
    pub size_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageDiff {
    pub before: Option<ImageDiffSide>,
    pub after: Option<ImageDiffSide>,
}

/// Generic locator for binary/media diff blobs (images, PDF, Word, video, audio).
/// Avoids eagerly loading large files into memory or RPC frames.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BinaryBlobLocator {
    WorktreePath(PathBuf),
    GitBlobOid([u8; 20]),
    InlineBytes(Arc<Vec<u8>>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BinarySideRef {
    pub size_bytes: u64,
    pub mime: Option<String>,
    pub locator: BinaryBlobLocator,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BinaryDiffRef {
    pub before: Option<BinarySideRef>,
    pub after: Option<BinarySideRef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileDiff {
    pub path: PathBuf,
    #[serde(default)]
    pub old_path: Option<PathBuf>,
    pub rows: Arc<Vec<DiffRow>>,
    pub patch: Arc<String>,
    pub full_patch: Arc<String>,
    pub added: u32,
    pub removed: u32,
    pub fingerprint: u64,
    pub submodule: Option<SubmoduleDiff>,
    pub image: Option<ImageDiff>,
    #[serde(default)]
    pub binary: Option<BinaryDiffRef>,
    pub markdown_preview: Option<Arc<String>>,
    pub markdown_before: Option<Arc<String>>,
    pub conflict_stages: Option<ConflictStages>,
    #[serde(default)]
    pub encoding: crate::TextEncoding,
    #[serde(skip)]
    pub raw_before: Option<Arc<Vec<u8>>>,
    #[serde(skip)]
    pub raw_after: Option<Arc<Vec<u8>>>,
}

impl FileDiff {
    /// Returns `true` when two diffs represent the same file content, patch,
    /// and metadata so UI refreshes can skip resetting scroll or fold state.
    pub fn is_equivalent_to(&self, other: &Self) -> bool {
        self.path == other.path
            && self.old_path == other.old_path
            && self.fingerprint == other.fingerprint
            && self.added == other.added
            && self.removed == other.removed
            && self.encoding == other.encoding
            && (Arc::ptr_eq(&self.patch, &other.patch) || *self.patch == *other.patch)
            && (Arc::ptr_eq(&self.full_patch, &other.full_patch)
                || *self.full_patch == *other.full_patch)
            && self.submodule == other.submodule
            && self.image == other.image
            && self.binary == other.binary
            && match (&self.markdown_preview, &other.markdown_preview) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || *a == *b,
                (None, None) => true,
                _ => false,
            }
            && match (&self.markdown_before, &other.markdown_before) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || *a == *b,
                (None, None) => true,
                _ => false,
            }
            && self.conflict_stages == other.conflict_stages
    }

    /// Returns `true` when raw source bytes are retained and can be re-decoded
    /// with a different [`crate::TextEncoding`] in-memory.
    pub fn can_redecode(&self) -> bool {
        self.image.is_none()
            && self.submodule.is_none()
            && (self.raw_before.is_some() || self.raw_after.is_some())
    }

    /// Re-decodes and re-diffs the retained raw bytes using `requested` encoding.
    pub fn redecode(&self, requested: crate::TextEncoding) -> Option<Self> {
        if !self.can_redecode() {
            return None;
        }
        let before = self.raw_before.as_deref().map(Vec::as_slice);
        let after = self.raw_after.as_deref().map(Vec::as_slice);
        let blob =
            crate::diff_blobs_with_encoding(&self.path, before, after, requested).ok()?;
        let (markdown_before, markdown_preview) = if crate::is_markdown_path(&self.path) {
            (
                before
                    .and_then(|b| crate::decode_bytes(b, blob.encoding))
                    .map(|d| Arc::new(d.text)),
                after
                    .and_then(|b| crate::decode_bytes(b, blob.encoding))
                    .map(|d| Arc::new(d.text)),
            )
        } else {
            (None, None)
        };
        let binary = if blob.is_binary {
            self.binary.clone()
        } else {
            None
        };
        Some(Self {
            path: self.path.clone(),
            old_path: self.old_path.clone(),
            rows: blob.rows,
            patch: Arc::new(blob.patch),
            full_patch: Arc::new(blob.full_patch),
            added: blob.added,
            removed: blob.removed,
            fingerprint: self.fingerprint,
            submodule: self.submodule.clone(),
            image: self.image.clone(),
            binary,
            markdown_preview,
            markdown_before,
            conflict_stages: self.conflict_stages.clone(),
            encoding: blob.encoding,
            raw_before: self.raw_before.clone(),
            raw_after: self.raw_after.clone(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoFilePreview {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub content: RepoFilePreviewContent,
    #[serde(default)]
    pub encoding: crate::TextEncoding,
    #[serde(skip)]
    pub raw_bytes: Option<Arc<Vec<u8>>>,
}

impl RepoFilePreview {
    pub fn can_redecode(&self) -> bool {
        self.raw_bytes.is_some()
            && matches!(
                self.content,
                RepoFilePreviewContent::Text { .. } | RepoFilePreviewContent::Binary { .. }
            )
    }

    pub fn redecode(&self, requested: crate::TextEncoding) -> Option<Self> {
        let raw = self.raw_bytes.as_deref()?;
        let is_markdown = crate::is_markdown_path(&self.path);
        let (encoding, content) = match crate::decode_bytes(raw, requested) {
            Some(decoded) => {
                let line_count = decoded.text.lines().count();
                (
                    decoded.encoding,
                    RepoFilePreviewContent::Text {
                        text: Arc::new(decoded.text),
                        line_count,
                        is_markdown,
                    },
                )
            }
            None => (
                crate::TextEncoding::Utf8,
                RepoFilePreviewContent::Binary {
                    size_bytes: self.size_bytes,
                },
            ),
        };
        Some(Self {
            path: self.path.clone(),
            size_bytes: self.size_bytes,
            content,
            encoding,
            raw_bytes: self.raw_bytes.clone(),
        })
    }
}
