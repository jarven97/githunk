pub use crate::error::ContextError;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoContext {
    pub work_dir: PathBuf,
    pub git_dir: PathBuf,
    pub common_dir: PathBuf,
    pub parent_stack: Vec<PathBuf>,
}

impl RepoContext {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, ContextError> {
        let path = path.as_ref();
        let repo = gix::discover(path).map_err(|source| ContextError::Open {
            path: path.to_path_buf(),
            source,
        })?;
        let work_dir = repo
            .workdir()
            .ok_or(ContextError::NoWorkTree)?
            .to_path_buf();
        Ok(Self {
            work_dir: canonical(&work_dir)?,
            common_dir: canonical(repo.common_dir())?,
            git_dir: canonical(repo.git_dir())?,
            parent_stack: Vec::new(),
        })
    }

    pub fn open_worktree(path: impl AsRef<Path>) -> Result<Self, ContextError> {
        let mut context = Self::open(path)?;
        context.parent_stack.clear();
        Ok(context)
    }

    pub fn open_with_parents(
        path: impl AsRef<Path>,
        parent_stack: Vec<PathBuf>,
    ) -> Result<Self, ContextError> {
        let mut context = Self::open(path)?;
        context.parent_stack = parent_stack;
        Ok(context)
    }

    pub fn enter_submodule(mut self, path: impl AsRef<Path>) -> Result<Self, ContextError> {
        let submodule_path = self.work_dir.join(path);
        let child = Self::open(&submodule_path)?;
        self.parent_stack.push(self.work_dir);
        self.work_dir = child.work_dir;
        self.git_dir = child.git_dir;
        self.common_dir = child.common_dir;
        Ok(self)
    }
}

fn canonical(path: &std::path::Path) -> Result<std::path::PathBuf, ContextError> {
    std::fs::canonicalize(path).map_err(|source| ContextError::Canonicalize {
        path: path.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static NEXT_REPO: AtomicU64 = AtomicU64::new(0);

    struct TestRepo(PathBuf);

    fn git_path(path: &Path) -> PathBuf {
        #[cfg(windows)]
        if let Some(stripped) = path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
            return PathBuf::from(stripped);
        }
        path.to_path_buf()
    }

    impl TestRepo {
        fn new() -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let id = NEXT_REPO.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("githunk-test-{}-{nonce}-{id}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            let status = Command::new("git")
                .args(["init", "-q"])
                .arg(&path)
                .status()
                .unwrap();
            assert!(status.success());
            let status = Command::new("git")
                .args(["config", "core.autocrlf", "false"])
                .current_dir(&path)
                .status()
                .unwrap();
            assert!(status.success());
            let path = std::fs::canonicalize(path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestRepo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn opens_repository_from_nested_directory() {
        let repo = TestRepo::new();
        std::fs::create_dir_all(repo.0.join("nested")).unwrap();
        let context = RepoContext::open(repo.0.join("nested")).unwrap();
        assert_eq!(context.work_dir, repo.0);
        assert!(context.git_dir.exists());
        assert_eq!(context.git_dir, context.common_dir);
        assert!(context.parent_stack.is_empty());
    }

    #[test]
    fn linked_worktree_shares_common_dir() {
        let repo = TestRepo::new();
        std::fs::write(repo.0.join("README"), "test").unwrap();
        for args in [
            vec!["add", "README"],
            vec![
                "-c",
                "user.name=GitHunk Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-qm",
                "initial",
            ],
        ] {
            let status = Command::new("git")
                .args(&args)
                .current_dir(&repo.0)
                .status()
                .unwrap();
            assert!(status.success());
        }
        let worktree = repo.0.join("linked");
        let status = Command::new("git")
            .args(["worktree", "add", "-qb", "linked"])
            .arg(git_path(&worktree))
            .current_dir(&repo.0)
            .status()
            .unwrap();
        assert!(status.success());
        let context = RepoContext::open_worktree(&worktree).unwrap();
        assert_eq!(context.work_dir, worktree);
        assert_ne!(context.git_dir, context.common_dir);
        assert_eq!(context.common_dir, repo.0.join(".git"));
    }

    #[test]
    fn rejects_non_repository() {
        let repo = TestRepo::new();
        let _ = std::fs::remove_dir_all(repo.0.join(".git"));
        assert!(RepoContext::open(&repo.0).is_err());
    }

    #[test]
    fn rejects_bare_repositories_without_a_worktree() {
        let repo = TestRepo::new();
        let bare = repo.0.join("bare.git");
        assert!(
            Command::new("git")
                .args(["init", "--bare", "-q"])
                .arg(git_path(&bare))
                .status()
                .unwrap()
                .success()
        );
        assert!(matches!(
            RepoContext::open(&bare),
            Err(ContextError::NoWorkTree)
        ));
    }

    #[test]
    fn enters_a_local_submodule_and_tracks_the_parent() {
        let parent = TestRepo::new();
        let child = TestRepo::new();
        std::fs::write(child.0.join("README"), "child\n").unwrap();
        for args in [
            vec!["add", "."],
            vec![
                "-c",
                "user.name=GitHunk Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-qm",
                "initial",
            ],
        ] {
            assert!(
                Command::new("git")
                    .args(args)
                    .current_dir(&child.0)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        assert!(
            Command::new("git")
                .args(["-c", "protocol.file.allow=always", "submodule", "add", "-q",])
                .arg(git_path(&child.0))
                .arg("modules/child")
                .current_dir(&parent.0)
                .status()
                .unwrap()
                .success()
        );

        let context = RepoContext::open(&parent.0)
            .unwrap()
            .enter_submodule("modules/child")
            .unwrap();
        assert_eq!(context.parent_stack, [parent.0.as_path()]);
        assert_eq!(context.work_dir, parent.0.join("modules/child"));
        assert_eq!(context.git_dir, context.common_dir);
        assert!(context.git_dir.starts_with(&parent.0));
    }

    #[cfg(unix)]
    #[test]
    fn canonicalizes_symlinked_repository_entrances() {
        use std::os::unix::fs::symlink;

        let repo = TestRepo::new();
        let alias = repo.0.join("alias");
        symlink(&repo.0, &alias).unwrap();
        let context = RepoContext::open(&alias).unwrap();
        assert_eq!(context.work_dir, repo.0);
        assert_eq!(context.git_dir, repo.0.join(".git"));
    }
}
