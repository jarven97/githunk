use std::path::{Component, Path};

use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PathSafetyError {
    #[error("path is empty")]
    Empty,
    #[error("path contains NUL byte")]
    ContainsNull,
    #[error("absolute path is not allowed: {0}")]
    AbsoluteNotAllowed(String),
    #[error("parent directory traversal is not allowed: {0}")]
    TraversalNotAllowed(String),
    #[error("path escapes repository root: {0}")]
    EscapesRoot(String),
    #[error("I/O error resolving path: {0}")]
    Io(String),
}

/// Validates a repository-relative path received over RPC:
/// rejects empty paths, NUL bytes, absolute paths, prefixes, and `..` segments.
pub fn validate_repo_relative_path(raw: &str) -> Result<(), PathSafetyError> {
    if raw.is_empty() {
        return Err(PathSafetyError::Empty);
    }
    if raw.contains('\0') {
        return Err(PathSafetyError::ContainsNull);
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(PathSafetyError::AbsoluteNotAllowed(raw.to_owned()));
    }
    if raw.len() >= 2 && raw.as_bytes()[0].is_ascii_alphabetic() && raw.as_bytes()[1] == b':' {
        return Err(PathSafetyError::AbsoluteNotAllowed(raw.to_owned()));
    }
    for segment in raw.split(['/', '\\']) {
        if segment == ".." {
            return Err(PathSafetyError::TraversalNotAllowed(raw.to_owned()));
        }
        if segment.contains(':') {
            return Err(PathSafetyError::AbsoluteNotAllowed(raw.to_owned()));
        }
        if segment
            .trim_end_matches(['.', ' '])
            .eq_ignore_ascii_case(".git")
        {
            return Err(PathSafetyError::TraversalNotAllowed(raw.to_owned()));
        }
    }
    let path = Path::new(raw);
    let mut saw_normal = false;
    for component in path.components() {
        match component {
            Component::ParentDir => {
                return Err(PathSafetyError::TraversalNotAllowed(raw.to_owned()));
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(PathSafetyError::AbsoluteNotAllowed(raw.to_owned()));
            }
            Component::CurDir => {}
            Component::Normal(seg) => {
                if seg.to_string_lossy().eq_ignore_ascii_case(".git") {
                    return Err(PathSafetyError::TraversalNotAllowed(raw.to_owned()));
                }
                saw_normal = true;
            }
        }
    }
    if !saw_normal {
        return Err(PathSafetyError::Empty);
    }
    Ok(())
}

/// Validates a root path string received over RPC against NUL bytes and `..` segments.
pub fn validate_root_path(raw: &str) -> Result<(), PathSafetyError> {
    if raw.is_empty() {
        return Err(PathSafetyError::Empty);
    }
    if raw.contains('\0') {
        return Err(PathSafetyError::ContainsNull);
    }
    for segment in raw.split(['/', '\\']) {
        if segment == ".." {
            return Err(PathSafetyError::TraversalNotAllowed(raw.to_owned()));
        }
    }
    Ok(())
}

/// Canonicalizes `candidate` on native hosts and verifies that it resides inside
/// `allowed_root` (preventing symlink escapes outside the configured root).
///
/// Strips safe Windows verbatim (`\\?\` / `\\?\UNC\`) prefixes so the returned
/// path is safe for Git CLI, shells, and display, and compares roots with
/// OS-appropriate path semantics.
#[cfg(not(target_family = "wasm"))]
pub fn canonicalize_within_root(
    allowed_root: &Path,
    candidate: &Path,
) -> Result<std::path::PathBuf, PathSafetyError> {
    let root = githunk_util::path::canonicalize_path(allowed_root)
        .map_err(|e| PathSafetyError::Io(format!("{}: {e}", allowed_root.display())))?;
    let resolved = githunk_util::path::canonicalize_path(candidate)
        .map_err(|e| PathSafetyError::Io(format!("{}: {e}", candidate.display())))?;
    if !githunk_util::path::path_starts_with_lexical(&resolved, &root) {
        return Err(PathSafetyError::EscapesRoot(
            candidate.display().to_string(),
        ));
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_safe_and_unsafe_relative_paths() {
        assert!(validate_repo_relative_path("src/main.rs").is_ok());
        assert!(validate_repo_relative_path("crates/a/b.toml").is_ok());
        assert!(validate_repo_relative_path("README.md").is_ok());

        assert_eq!(validate_repo_relative_path(""), Err(PathSafetyError::Empty));
        assert_eq!(
            validate_repo_relative_path("src\0main.rs"),
            Err(PathSafetyError::ContainsNull)
        );
        assert!(matches!(
            validate_repo_relative_path("/etc/passwd"),
            Err(PathSafetyError::AbsoluteNotAllowed(_))
        ));
        assert!(matches!(
            validate_repo_relative_path("../secret"),
            Err(PathSafetyError::TraversalNotAllowed(_))
        ));
        assert!(matches!(
            validate_repo_relative_path("src/../../secret"),
            Err(PathSafetyError::TraversalNotAllowed(_))
        ));
        assert!(matches!(
            validate_repo_relative_path("src\\..\\secret"),
            Err(PathSafetyError::TraversalNotAllowed(_))
        ));
        assert!(validate_repo_relative_path(".git").is_err());
        assert!(validate_repo_relative_path(".GIT/config").is_err());
        assert!(validate_repo_relative_path(".").is_err());
        assert!(validate_repo_relative_path("./.").is_err());
        assert!(validate_repo_relative_path("C:foo").is_err());
        assert!(validate_repo_relative_path(".gitignore").is_ok());
        assert!(validate_repo_relative_path(".github/workflows/ci.yml").is_ok());
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn canonicalize_within_root_rejects_symlink_escape() {
        let base = std::env::temp_dir().join(format!(
            "githunk-path-safety-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let root = base.join("root");
        let outside = base.join("outside");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let inside = root.join("file.txt");
        std::fs::write(&inside, b"ok").unwrap();
        let outside_file = outside.join("secret.txt");
        std::fs::write(&outside_file, b"nope").unwrap();

        assert!(canonicalize_within_root(&root, &inside).is_ok());
        assert!(matches!(
            canonicalize_within_root(&root, &outside_file),
            Err(PathSafetyError::EscapesRoot(_))
        ));

        #[cfg(unix)]
        {
            let link = root.join("escape");
            std::os::unix::fs::symlink(&outside_file, &link).unwrap();
            assert!(matches!(
                canonicalize_within_root(&root, &link),
                Err(PathSafetyError::EscapesRoot(_))
            ));
        }

        let _ = std::fs::remove_dir_all(&base);
    }
}
