use std::cell::RefCell;
use std::sync::Arc;

use gpui_diff::{DiffDocumentFile as DiffFile, DiffLinePosition};

pub use gpui_diff::{DIFF_OVERVIEW_MARKER_OPACITY, compute_overview_marker_fractions};

struct CachedParsedPatch {
    ptr: usize,
    len: usize,
    sample_hash: u64,
    parsed: Option<Arc<githunk_core::ParsedPatch>>,
}

thread_local! {
    static PARSED_PATCH_CACHE: RefCell<Option<CachedParsedPatch>> = const { RefCell::new(None) };
}

fn patch_sample_hash(patch: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let bytes = patch.as_bytes();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn cached_parsed_single_file_patch(
    patch: &str,
) -> Option<Arc<githunk_core::ParsedPatch>> {
    let ptr = patch.as_ptr() as usize;
    let len = patch.len();
    let sample_hash = patch_sample_hash(patch);
    PARSED_PATCH_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(entry) = cache.as_ref()
            && entry.ptr == ptr
            && entry.len == len
            && entry.sample_hash == sample_hash
        {
            return entry.parsed.clone();
        }
        let parsed = githunk_core::parse_single_file_patch(patch).map(Arc::new);
        *cache = Some(CachedParsedPatch {
            ptr,
            len,
            sample_hash,
            parsed: parsed.clone(),
        });
        parsed
    })
}

pub fn first_diff_change_position(_patch: &str, files: &[DiffFile]) -> Option<DiffLinePosition> {
    gpui_diff::first_change_position(files)
}

pub(super) fn clear_overview_caches() {
    PARSED_PATCH_CACHE.with(|cache| {
        *cache.borrow_mut() = None;
    });
}
