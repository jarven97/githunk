use std::path::Path;

pub use githunk_ui::sync_registry::*;

/// Builds an ephemeral deduplication key for manual submodule refreshes so
/// submodule fetches never collide with or occupy the parent repository's
/// persistent `repo_id`.
pub fn submodule_sync_key(git_dir: &Path) -> String {
    let canonical = githunk_platform::normalize_lexical_path(git_dir);
    submodule_sync_key_from_normalized(&canonical)
}
