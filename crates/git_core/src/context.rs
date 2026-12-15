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

    pub fn resolve_work_dir_from_common_dir(common_dir: &Path) -> Option<PathBuf> {
        let config_path = common_dir.join("config");
        if config_path.is_file()
            && let Ok(config) =
                gix::config::File::from_path_no_includes(config_path, gix::config::Source::Local)
            && let Some(worktree) = config.string("core.worktree")
        {
            let wt_str = String::from_utf8_lossy(worktree.as_ref());
            let wt_path = Path::new(wt_str.as_ref());
            let joined = if wt_path.is_absolute() {
                wt_path.to_path_buf()
            } else {
                common_dir.join(wt_path)
            };
            if let Ok(canon) = canonical(&joined) {
                return Some(canon);
            }
            if joined.exists() {
                return Some(joined);
            }
        }
        if let Ok(repo) = gix::open(common_dir)
            && let Some(workdir) = repo.workdir()
        {
            return Some(canonical(workdir).unwrap_or_else(|_| workdir.to_path_buf()));
        }
        if common_dir.file_name().is_some_and(|name| name == ".git") {
            return common_dir.parent().map(Path::to_path_buf);
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepoTargetKind {
    MainWorktree,
    LinkedWorktree { main_work_dir: PathBuf },
    Submodule,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedRepoTarget {
    pub root_work_dir: PathBuf,
    pub active_worktree: PathBuf,
    pub parent_stack: Vec<PathBuf>,
    pub common_dir: PathBuf,
    pub kind: RepoTargetKind,
}

impl ResolvedRepoTarget {
    pub fn is_submodule(&self) -> bool {
        matches!(self.kind, RepoTargetKind::Submodule)
    }

    pub fn is_linked_worktree(&self) -> bool {
        matches!(self.kind, RepoTargetKind::LinkedWorktree { .. })
    }
}

pub fn resolve_repository_target(
    path: impl AsRef<Path>,
) -> Result<ResolvedRepoTarget, ContextError> {
    let ctx = RepoContext::open(path)?;
    let mut ancestors_bottom_up = Vec::new();
    let mut current = ctx.work_dir.clone();

    while let Some(parent_dir) = current.parent() {
        let Ok(parent_repo) = gix::discover(parent_dir) else {
            break;
        };
        let Some(parent_raw_work_dir) = parent_repo.workdir() else {
            break;
        };
        let Ok(parent_work_dir) = canonical(parent_raw_work_dir) else {
            break;
        };
        let Ok(rel) = current.strip_prefix(&parent_work_dir) else {
            break;
        };
        if rel.as_os_str().is_empty() || !is_gitlink_in_repo(&parent_repo, rel) {
            break;
        }
        ancestors_bottom_up.push(parent_work_dir.clone());
        current = parent_work_dir;
    }

    if !ancestors_bottom_up.is_empty() {
        ancestors_bottom_up.reverse();
        let outermost = &ancestors_bottom_up[0];
        let root_work_dir = RepoContext::open(outermost)
            .ok()
            .and_then(|outer_ctx| {
                if outer_ctx.git_dir != outer_ctx.common_dir {
                    RepoContext::resolve_work_dir_from_common_dir(&outer_ctx.common_dir)
                } else {
                    Some(outer_ctx.work_dir)
                }
            })
            .unwrap_or_else(|| outermost.clone());
        return Ok(ResolvedRepoTarget {
            root_work_dir,
            active_worktree: ctx.work_dir,
            parent_stack: ancestors_bottom_up,
            common_dir: ctx.common_dir,
            kind: RepoTargetKind::Submodule,
        });
    }

    if ctx.git_dir != ctx.common_dir
        && let Some(main_work_dir) = RepoContext::resolve_work_dir_from_common_dir(&ctx.common_dir)
            .filter(|main| main != &ctx.work_dir)
    {
        return Ok(ResolvedRepoTarget {
            root_work_dir: main_work_dir.clone(),
            active_worktree: ctx.work_dir,
            parent_stack: Vec::new(),
            common_dir: ctx.common_dir,
            kind: RepoTargetKind::LinkedWorktree { main_work_dir },
        });
    }

    Ok(ResolvedRepoTarget {
        root_work_dir: ctx.work_dir.clone(),
        active_worktree: ctx.work_dir,
        parent_stack: Vec::new(),
        common_dir: ctx.common_dir,
        kind: RepoTargetKind::MainWorktree,
    })
}

fn is_gitlink_in_repo(repo: &gix::Repository, rel_path: &Path) -> bool {
    let normalized = rel_path.to_string_lossy().replace('\\', "/");
    if let Ok(index) = repo.index_or_empty()
        && let Some(entry) = index.entry_by_path(gix::bstr::BStr::new(normalized.as_bytes()))
        && entry.mode.bits() == 0o160000
    {
        return true;
    }
    if let Ok(Some(submodules)) = repo.submodules() {
        for sub in submodules {
            if let Ok(sub_path) = sub.path()
                && sub_path == normalized.as_bytes()
            {
                return true;
            }
        }
    }
    false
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

    #[test]
    fn resolve_work_dir_from_submodule_common_dir() {
        let dir = std::env::temp_dir().join(format!(
            "githunk-submodule-ctx-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let super_dir = dir.join("super");
        let sub_dir = super_dir.join("modules").join("child");
        let sub_common = super_dir.join(".git").join("modules").join("child");
        std::fs::create_dir_all(&sub_dir).unwrap();
        std::fs::create_dir_all(&sub_common).unwrap();
        std::fs::write(sub_common.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::create_dir_all(sub_common.join("objects")).unwrap();
        std::fs::create_dir_all(sub_common.join("refs")).unwrap();
        std::fs::write(
            sub_common.join("config"),
            "[core]\n\trepositoryformatversion = 0\n\tworktree = ../../../modules/child\n",
        )
        .unwrap();
        std::fs::write(sub_dir.join(".git"), "gitdir: ../../.git/modules/child\n").unwrap();

        let opened = RepoContext::open(&sub_dir).unwrap();
        assert_eq!(
            opened.common_dir,
            std::fs::canonicalize(&sub_common).unwrap()
        );
        let resolved = RepoContext::resolve_work_dir_from_common_dir(&opened.common_dir).unwrap();
        assert_eq!(resolved, opened.work_dir);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_repository_target_handles_main_linked_worktree_and_nested_submodules() {
        let root = TestRepo::new();
        std::fs::write(root.0.join("README"), "root\n").unwrap();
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
            assert!(
                Command::new("git")
                    .args(&args)
                    .current_dir(&root.0)
                    .status()
                    .unwrap()
                    .success()
            );
        }

        // Main worktree (including subdirectory inside it)
        std::fs::create_dir_all(root.0.join("src")).unwrap();
        let resolved_main = resolve_repository_target(root.0.join("src")).unwrap();
        assert_eq!(resolved_main.kind, RepoTargetKind::MainWorktree);
        assert_eq!(resolved_main.root_work_dir, root.0);
        assert_eq!(resolved_main.active_worktree, root.0);
        assert!(resolved_main.parent_stack.is_empty());

        // Linked worktree placed inside `.worktrees/` of main repo
        let linked = root.0.join(".worktrees").join("feature");
        std::fs::create_dir_all(linked.parent().unwrap()).unwrap();
        assert!(
            Command::new("git")
                .args(["worktree", "add", "-qb", "feature"])
                .arg(git_path(&linked))
                .current_dir(&root.0)
                .status()
                .unwrap()
                .success()
        );
        let resolved_linked = resolve_repository_target(&linked).unwrap();
        assert_eq!(
            resolved_linked.kind,
            RepoTargetKind::LinkedWorktree {
                main_work_dir: root.0.clone()
            }
        );
        assert_eq!(resolved_linked.root_work_dir, root.0);
        assert_eq!(resolved_linked.active_worktree, linked);
        assert!(resolved_linked.parent_stack.is_empty());

        // Nested submodule: leaf -> mid -> root
        let leaf = TestRepo::new();
        std::fs::write(leaf.0.join("leaf.txt"), "leaf\n").unwrap();
        for args in [
            vec!["add", "."],
            vec![
                "-c",
                "user.name=GitHunk Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-qm",
                "leaf init",
            ],
        ] {
            assert!(
                Command::new("git")
                    .args(&args)
                    .current_dir(&leaf.0)
                    .status()
                    .unwrap()
                    .success()
            );
        }

        let mid = TestRepo::new();
        assert!(
            Command::new("git")
                .args(["-c", "protocol.file.allow=always", "submodule", "add", "-q"])
                .arg(git_path(&leaf.0))
                .arg("vendor/leaf")
                .current_dir(&mid.0)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=GitHunk Test",
                    "-c",
                    "user.email=test@example.com",
                    "commit",
                    "-qm",
                    "mid init",
                ])
                .current_dir(&mid.0)
                .status()
                .unwrap()
                .success()
        );

        assert!(
            Command::new("git")
                .args(["-c", "protocol.file.allow=always", "submodule", "add", "-q"])
                .arg(git_path(&mid.0))
                .arg("modules/mid")
                .current_dir(&root.0)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "protocol.file.allow=always",
                    "submodule",
                    "update",
                    "--init",
                    "--recursive",
                    "-q",
                ])
                .current_dir(&root.0)
                .status()
                .unwrap()
                .success()
        );

        let mid_in_root = root.0.join("modules/mid");
        let leaf_in_root = mid_in_root.join("vendor/leaf");
        let resolved_mid = resolve_repository_target(&mid_in_root).unwrap();
        assert_eq!(resolved_mid.kind, RepoTargetKind::Submodule);
        assert_eq!(resolved_mid.root_work_dir, root.0);
        assert_eq!(resolved_mid.active_worktree, mid_in_root);
        assert_eq!(resolved_mid.parent_stack, vec![root.0.clone()]);

        let resolved_leaf = resolve_repository_target(&leaf_in_root).unwrap();
        assert_eq!(resolved_leaf.kind, RepoTargetKind::Submodule);
        assert_eq!(resolved_leaf.root_work_dir, root.0);
        assert_eq!(resolved_leaf.active_worktree, leaf_in_root);
        assert_eq!(
            resolved_leaf.parent_stack,
            vec![root.0.clone(), mid_in_root]
        );

        // Submodule inside linked worktree resolves root_work_dir to main repo, parent_stack to linked worktree
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=GitHunk Test",
                    "-c",
                    "user.email=test@example.com",
                    "commit",
                    "-qm",
                    "add mid submodule",
                ])
                .current_dir(&root.0)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args(["merge", "-q", "main"])
                .current_dir(&linked)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "protocol.file.allow=always",
                    "submodule",
                    "update",
                    "--init",
                    "--recursive",
                    "-q",
                ])
                .current_dir(&linked)
                .status()
                .unwrap()
                .success()
        );
        let sub_in_linked = linked.join("modules/mid");
        let resolved_sub_in_linked = resolve_repository_target(&sub_in_linked).unwrap();
        assert_eq!(resolved_sub_in_linked.kind, RepoTargetKind::Submodule);
        assert_eq!(resolved_sub_in_linked.root_work_dir, root.0);
        assert_eq!(resolved_sub_in_linked.active_worktree, sub_in_linked);
        assert_eq!(resolved_sub_in_linked.parent_stack, vec![linked]);
    }
}
