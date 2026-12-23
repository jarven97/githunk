use std::collections::HashSet;
use std::path::{Path, PathBuf};

use githunk_core::RepoTargetKind;

/// Scans a workspace folder for valid Git repositories (checking direct
/// children and one nested level for grouped folders), filtering out invalid
/// directories and deduplicating by common git directory.
pub fn discover_workspace_repositories(root: &Path) -> Vec<PathBuf> {
    const SKIP_DIRS: &[&str] = &[
        "node_modules",
        "target",
        "vendor",
        "build",
        "dist",
        "__pycache__",
        "venv",
    ];

    let mut seen_roots = HashSet::new();
    let mut found = Vec::new();

    if let Ok(entries) = std::fs::read_dir(root) {
        let mut child_dirs: Vec<PathBuf> = entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                if name_str.starts_with('.') || SKIP_DIRS.contains(&name_str.as_ref()) {
                    return None;
                }
                path.is_dir().then_some(path)
            })
            .collect();
        child_dirs.sort();

        for child in child_dirs {
            if try_collect_git_repo(&child, &mut seen_roots, &mut found) {
                continue;
            }
            if let Ok(grand_entries) = std::fs::read_dir(&child) {
                let mut grand_dirs: Vec<PathBuf> = grand_entries
                    .flatten()
                    .filter_map(|entry| {
                        let path = entry.path();
                        let name = entry.file_name();
                        let name_str = name.to_string_lossy();
                        if name_str.starts_with('.') || SKIP_DIRS.contains(&name_str.as_ref()) {
                            return None;
                        }
                        path.is_dir().then_some(path)
                    })
                    .collect();
                grand_dirs.sort();
                for grand in grand_dirs {
                    try_collect_git_repo(&grand, &mut seen_roots, &mut found);
                }
            }
        }
    }

    if found.is_empty() {
        try_collect_git_repo(root, &mut seen_roots, &mut found);
    }

    found.sort();
    found
}

fn try_collect_git_repo(
    dir: &Path,
    seen_roots: &mut HashSet<PathBuf>,
    found: &mut Vec<PathBuf>,
) -> bool {
    if !dir.join(".git").exists() {
        return false;
    }
    let Ok(resolved) = crate::resolve_repository_target(dir) else {
        return false;
    };
    if matches!(resolved.kind, RepoTargetKind::Submodule) {
        return true;
    }
    if seen_roots.insert(resolved.root_work_dir.clone()) {
        found.push(resolved.root_work_dir);
    }
    true
}
