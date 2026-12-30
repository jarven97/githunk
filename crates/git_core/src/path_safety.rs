use std::io;
use std::path::{Component, Path, PathBuf};

/// Validates that `path` is a safe relative path inside `root` (no absolute
/// prefixes, no `..` traversal, no `.git` metadata components, and no
/// intermediate symlink escape outside `root`).
///
/// The final path component itself is allowed to be a symlink so that worktree
/// diffing and deletion can inspect or unlink the symlink without following it.
pub fn resolve_worktree_path(root: &Path, path: &Path) -> io::Result<PathBuf> {
    let canonical_root = githunk_util::path::canonicalize_path(root)?;
    let mut normalized = PathBuf::new();
    let mut saw_normal = false;

    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(seg) => {
                if seg
                    .to_string_lossy()
                    .trim_end_matches(['.', ' '])
                    .eq_ignore_ascii_case(".git")
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "refusing to access .git metadata path",
                    ));
                }
                saw_normal = true;
                normalized.push(seg);
            }
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("unsafe worktree path: {}", path.display()),
                ));
            }
        }
    }

    if !saw_normal {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "worktree path cannot be empty",
        ));
    }

    let joined = canonical_root.join(&normalized);
    let mut ancestor = joined.parent();
    while let Some(dir) = ancestor {
        match std::fs::symlink_metadata(dir) {
            Ok(_) => {
                let canonical_dir = githunk_util::path::canonicalize_path(dir)?;
                if !githunk_util::path::path_starts_with_lexical(&canonical_dir, &canonical_root) {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!("path escapes repository via symlink: {}", path.display()),
                    ));
                }
                break;
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                ancestor = dir.parent();
            }
            Err(err) => return Err(err),
        }
    }

    Ok(joined)
}

/// Validates that `path` resolves (including following any leaf symlink) to a
/// location strictly inside `root` before passing it to an external opener.
pub fn resolve_worktree_open_target(root: &Path, path: &Path) -> io::Result<PathBuf> {
    let canonical_root = githunk_util::path::canonicalize_path(root)?;
    let joined = resolve_worktree_path(&canonical_root, path)?;
    let canonical_target = githunk_util::path::canonicalize_path(&joined)?;
    if !githunk_util::path::path_starts_with_lexical(&canonical_target, &canonical_root) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("target escapes repository via symlink: {}", path.display()),
        ));
    }
    Ok(canonical_target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(label: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "githunk-path-safety-{label}-{}-{nonce}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn rejects_traversal_absolute_empty_and_dot_git_paths() {
        let root = temp_dir("basic");
        std::fs::create_dir_all(root.join(".git")).unwrap();

        for bad in [
            Path::new(""),
            Path::new("."),
            Path::new(".."),
            Path::new("../outside.txt"),
            Path::new("sub/../../outside.txt"),
            Path::new("/etc/passwd"),
            Path::new(".git"),
            Path::new(".git/config"),
            Path::new(".GIT/hooks/pre-commit"),
        ] {
            assert!(
                resolve_worktree_path(&root, bad).is_err(),
                "expected rejection for {}",
                bad.display()
            );
        }

        // .gitignore and .github must still be allowed.
        assert!(resolve_worktree_path(&root, Path::new(".gitignore")).is_ok());
        assert!(resolve_worktree_path(&root, Path::new(".github/workflows/ci.yml")).is_ok());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_intermediate_symlink_escape_and_external_open_target() {
        use std::os::unix::fs::symlink;

        let base = temp_dir("symlink");
        let repo = base.join("repo");
        let outside = base.join("outside");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "secret").unwrap();

        // Intermediate directory symlink pointing outside repo.
        symlink(&outside, repo.join("escape_dir")).unwrap();
        assert!(resolve_worktree_path(&repo, Path::new("escape_dir/secret.txt")).is_err());

        // Leaf symlink pointing outside repo: resolve_worktree_path allows inspecting/unlinking
        // the symlink itself, while resolve_worktree_open_target rejects opening external targets.
        symlink(outside.join("secret.txt"), repo.join("leaf_link")).unwrap();
        assert!(resolve_worktree_path(&repo, Path::new("leaf_link")).is_ok());
        assert!(resolve_worktree_open_target(&repo, Path::new("leaf_link")).is_err());

        let _ = std::fs::remove_dir_all(&base);
    }
}
