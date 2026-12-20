use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SubmoduleConflictResolution {
    Current,
    Incoming,
    WorkingTree,
}

pub fn ignore_patterns_for_path(path: &Path) -> (String, Option<String>, Option<String>) {
    let normalized = path.to_string_lossy().replace('\\', "/");
    let exact = normalized.trim_start_matches('/').to_owned();
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .filter(|ext| !ext.is_empty())
        .map(|ext| format!("*.{ext}"));
    let dir = path.parent().and_then(|parent| {
        let s = parent.to_string_lossy().replace('\\', "/");
        let trimmed = s.trim_matches('/');
        (!trimmed.is_empty()).then(|| format!("{trimmed}/"))
    });
    (exact, ext, dir)
}
