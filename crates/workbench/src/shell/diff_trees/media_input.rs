use std::hash::{Hash, Hasher};
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use githunk_backend::AsyncRepoReadService;
use githunk_core::{
    BinaryBlobLocator, BinarySideRef, FileDiff, RepoContext, RepoFilePreview,
    RepoFilePreviewContent,
};
use githunk_diff::{DiffBlobFuture, DiffBlobLoader, DiffRenderInput, DiffSideResource};

/// Maximum lazy blob size fetched into memory for rich diff/preview renderers.
pub const MAX_LAZY_MEDIA_BLOB_BYTES: u64 = 64 * 1024 * 1024;

struct RepoBlobLoader {
    read: Rc<dyn AsyncRepoReadService>,
    context: RepoContext,
    oid: [u8; 20],
    max_bytes: u64,
}

impl DiffBlobLoader for RepoBlobLoader {
    fn load_bytes(&self) -> DiffBlobFuture {
        let read = Rc::clone(&self.read);
        let context = self.context.clone();
        let oid = self.oid;
        let max_bytes = self.max_bytes;
        Box::pin(async move {
            read.load_blob_bytes(context, oid, max_bytes)
                .await
                .map_err(|error| error.to_string())
        })
    }
}

fn hash_path_and_tag(path: &Path, tag: u8, payload: &[u8]) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.as_os_str().as_encoded_bytes().hash(&mut hasher);
    tag.hash(&mut hasher);
    payload.hash(&mut hasher);
    hasher.finish()
}

fn side_from_binary_ref(
    path: &Path,
    side: &BinarySideRef,
    read: &Rc<dyn AsyncRepoReadService>,
    context: &RepoContext,
) -> DiffSideResource {
    let mut resource = match &side.locator {
        BinaryBlobLocator::InlineBytes(bytes) => {
            DiffSideResource::from_bytes(path, Arc::clone(bytes))
        }
        BinaryBlobLocator::WorktreePath(local_path) => {
            let hash = hash_path_and_tag(local_path, 1, &side.size_bytes.to_le_bytes());
            DiffSideResource::from_local_path(local_path.clone(), side.size_bytes, hash)
        }
        BinaryBlobLocator::GitBlobOid(oid) => {
            let hash = hash_path_and_tag(path, 2, oid);
            DiffSideResource::from_lazy(
                path,
                side.size_bytes,
                hash,
                Rc::new(RepoBlobLoader {
                    read: Rc::clone(read),
                    context: context.clone(),
                    oid: *oid,
                    max_bytes: MAX_LAZY_MEDIA_BLOB_BYTES,
                }),
            )
        }
    };
    if let Some(mime) = &side.mime {
        resource = resource.with_mime(mime.clone());
    }
    resource
}

fn combine_input_fingerprint(
    diff_fingerprint: u64,
    before: Option<&DiffSideResource>,
    after: Option<&DiffSideResource>,
) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    diff_fingerprint.hash(&mut hasher);
    before.map(|s| s.content_hash).hash(&mut hasher);
    after.map(|s| s.content_hash).hash(&mut hasher);
    hasher.finish()
}

/// Converts a backend [`FileDiff`] into a format-agnostic [`DiffRenderInput`]
/// for built-in and plugin-registered [`githunk_diff::DiffRenderer`]s.
pub fn build_diff_render_input(
    diff: &FileDiff,
    read: Option<&Rc<dyn AsyncRepoReadService>>,
    context: Option<&RepoContext>,
) -> Option<DiffRenderInput> {
    if let Some(img) = &diff.image {
        let before = img
            .before
            .as_ref()
            .map(|side| DiffSideResource::from_bytes(&diff.path, Arc::clone(&side.bytes)));
        let after = img
            .after
            .as_ref()
            .map(|side| DiffSideResource::from_bytes(&diff.path, Arc::clone(&side.bytes)));
        let fingerprint =
            combine_input_fingerprint(diff.fingerprint, before.as_ref(), after.as_ref());
        return Some(DiffRenderInput {
            path: diff.path.clone(),
            old_path: diff.old_path.clone(),
            before,
            after,
            text_patch: None,
            is_binary: true,
            fingerprint,
        });
    }

    if diff.markdown_before.is_some() || diff.markdown_preview.is_some() {
        let before = diff
            .markdown_before
            .as_ref()
            .map(|s| DiffSideResource::from_text(&diff.path, Arc::clone(s), diff.fingerprint));
        let after = diff.markdown_preview.as_ref().map(|s| {
            DiffSideResource::from_text(&diff.path, Arc::clone(s), diff.fingerprint.wrapping_add(1))
        });
        let patch = if !diff.full_patch.is_empty() {
            Some(Arc::clone(&diff.full_patch))
        } else if !diff.patch.is_empty() {
            Some(Arc::clone(&diff.patch))
        } else {
            None
        };
        let fingerprint =
            combine_input_fingerprint(diff.fingerprint, before.as_ref(), after.as_ref());
        return Some(DiffRenderInput {
            path: diff.path.clone(),
            old_path: diff.old_path.clone(),
            before,
            after,
            text_patch: patch,
            is_binary: false,
            fingerprint,
        });
    }

    if let (Some(binary), Some(read), Some(context)) = (&diff.binary, read, context) {
        let before = binary
            .before
            .as_ref()
            .map(|side| side_from_binary_ref(&diff.path, side, read, context));
        let after = binary
            .after
            .as_ref()
            .map(|side| side_from_binary_ref(&diff.path, side, read, context));
        if before.is_some() || after.is_some() {
            let fingerprint =
                combine_input_fingerprint(diff.fingerprint, before.as_ref(), after.as_ref());
            return Some(DiffRenderInput {
                path: diff.path.clone(),
                old_path: diff.old_path.clone(),
                before,
                after,
                text_patch: None,
                is_binary: true,
                fingerprint,
            });
        }
    }

    None
}

/// Converts a [`RepoFilePreview`] into a [`DiffSideResource`] so single-file
/// previews reuse the exact same [`githunk_diff::DiffRenderer`] registry as diffs.
pub fn build_preview_side_resource(
    path: &Path,
    preview: &RepoFilePreview,
    work_dir: Option<&Path>,
) -> Option<DiffSideResource> {
    match &preview.content {
        RepoFilePreviewContent::Image(side) => {
            Some(DiffSideResource::from_bytes(path, Arc::clone(&side.bytes)))
        }
        RepoFilePreviewContent::Text {
            text,
            is_markdown: true,
            ..
        } => {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            path.as_os_str().as_encoded_bytes().hash(&mut hasher);
            text.as_bytes().hash(&mut hasher);
            Some(DiffSideResource::from_text(
                path,
                Arc::clone(text),
                hasher.finish(),
            ))
        }
        RepoFilePreviewContent::Binary { size_bytes }
        | RepoFilePreviewContent::TooLarge { size_bytes } => {
            let local_path = work_dir.map(|root| root.join(path))?;
            let hash = hash_path_and_tag(&local_path, 3, &size_bytes.to_le_bytes());
            Some(DiffSideResource::from_local_path(
                local_path,
                *size_bytes,
                hash,
            ))
        }
        RepoFilePreviewContent::Text {
            is_markdown: false, ..
        }
        | RepoFilePreviewContent::Submodule { .. }
        | RepoFilePreviewContent::Missing => None,
    }
}
