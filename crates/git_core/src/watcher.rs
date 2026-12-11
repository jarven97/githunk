use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use notify::{RecommendedWatcher, RecursiveMode, Watcher, event::EventKind};

/// Bitmask describing which parts of a repository changed since the last
/// watcher notification, so callers can run a targeted incremental refresh
/// instead of rescanning refs, remotes, submodules, stashes, and linked
/// worktrees on every ordinary file save.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WatchScope(u8);

impl WatchScope {
    pub const EMPTY: Self = Self(0);
    pub const WORKTREE_FILES: Self = Self(1 << 0);
    pub const REFS_OR_HEAD: Self = Self(1 << 1);
    pub const CONFIG: Self = Self(1 << 2);
    pub const SUBMODULES: Self = Self(1 << 3);
    pub const WORKTREES_META: Self = Self(1 << 4);
    pub const STASH: Self = Self(1 << 5);
    pub const ALL: Self = Self(
        Self::WORKTREE_FILES.0
            | Self::REFS_OR_HEAD.0
            | Self::CONFIG.0
            | Self::SUBMODULES.0
            | Self::WORKTREES_META.0
            | Self::STASH.0,
    );

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn is_worktree_files_only(self) -> bool {
        self.0 == Self::WORKTREE_FILES.0
    }
}

#[derive(Debug)]
pub enum WatchEvent {
    Changed(WatchScope),
    Failed(String),
}

/// High-churn build, dependency, and cache directories whose recursive file
/// writes should not trigger repository refreshes.
const IGNORED_BUILD_DIRS: &[&str] = &[
    "target",
    "node_modules",
    ".next",
    ".nuxt",
    "dist",
    "build",
    "out",
    "__pycache__",
    ".venv",
    "venv",
    ".turbo",
    ".cache",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    ".gradle",
    ".idea",
    ".vscode",
    ".DS_Store",
    "bazel-out",
    "bazel-bin",
    "bazel-testlogs",
    ".bazel",
    "buck-out",
    ".buck",
    "cmake-build-debug",
    "cmake-build-release",
    ".parcel-cache",
    ".svelte-kit",
    ".angular",
    "Pods",
    "DerivedData",
    "vendor",
    ".terraform",
    "coverage",
    ".nyc_output",
];

pub fn spawn_watcher(paths: Vec<PathBuf>) -> (Box<dyn Watcher + Send>, mpsc::Receiver<WatchEvent>) {
    let (event_tx, event_rx) = mpsc::channel();
    let mut work_roots = Vec::new();
    let mut watch_paths = Vec::new();
    let mut metadata_paths = Vec::new();
    let push_unique = |list: &mut Vec<PathBuf>, path: PathBuf| {
        if !list.contains(&path) {
            list.push(path);
        }
    };
    for path in &paths {
        let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.clone());
        push_unique(&mut work_roots, canonical.clone());
        push_unique(&mut work_roots, path.clone());
        push_unique(&mut watch_paths, path.clone());
        if let Ok(repo) = crate::open_repo_cached(path) {
            for directory in [
                repo.git_dir().to_path_buf(),
                repo.common_dir().to_path_buf(),
            ] {
                let canonical_meta =
                    std::fs::canonicalize(&directory).unwrap_or_else(|_| directory.clone());
                push_unique(&mut metadata_paths, canonical_meta);
                push_unique(&mut metadata_paths, directory.clone());
                push_unique(&mut watch_paths, directory);
            }
        }
    }
    // Match the most specific metadata root first (e.g. `.git/worktrees/foo` before `.git`).
    metadata_paths.sort_by_key(|p| std::cmp::Reverse(p.as_os_str().len()));
    let relevant_metadata = metadata_paths;
    let handler_tx = event_tx.clone();
    let (debounce_tx, debounce_rx) = mpsc::channel::<WatchScope>();
    let handler = move |result: Result<notify::Event, notify::Error>| match result {
        Ok(event)
            if matches!(
                event.kind,
                EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
            ) =>
        {
            let mut scope = WatchScope::EMPTY;
            for path in &event.paths {
                scope = scope.union(classify_change(path, &work_roots, &relevant_metadata));
            }
            if !scope.is_empty() {
                let _ = debounce_tx.send(scope);
            }
        }
        Ok(_) => {}
        Err(error) => {
            let _ = handler_tx.send(WatchEvent::Failed(error.to_string()));
        }
    };
    let mut watcher = RecommendedWatcher::new(handler, notify::Config::default())
        .expect("failed to create watcher");
    for path in watch_paths {
        if let Err(error) = watcher.watch(&path, RecursiveMode::Recursive) {
            let _ = event_tx.send(WatchEvent::Failed(error.to_string()));
        }
    }
    std::thread::spawn(move || {
        while let Ok(mut scope) = debounce_rx.recv() {
            while let Ok(next) = debounce_rx.recv_timeout(Duration::from_millis(200)) {
                scope = scope.union(next);
            }
            if event_tx.send(WatchEvent::Changed(scope)).is_err() {
                break;
            }
        }
    });
    (Box::new(watcher), event_rx)
}

fn is_ignored_build_path(path: &Path, work_roots: &[PathBuf]) -> bool {
    let relative = work_roots
        .iter()
        .find_map(|root| path.strip_prefix(root).ok())
        .unwrap_or(path);
    relative.components().any(|component| {
        component
            .as_os_str()
            .to_str()
            .is_some_and(|name| IGNORED_BUILD_DIRS.contains(&name))
    })
}

fn classify_change(path: &Path, work_roots: &[PathBuf], metadata_paths: &[PathBuf]) -> WatchScope {
    if let Some(metadata_root) = metadata_paths
        .iter()
        .find(|metadata_root| path.starts_with(metadata_root))
    {
        let Ok(relative) = path.strip_prefix(metadata_root) else {
            return WatchScope::ALL;
        };
        if relative.file_name().is_some_and(|name| {
            matches!(name.to_str(), Some("index")) || name.to_string_lossy().ends_with(".lock")
        }) {
            return WatchScope::EMPTY;
        }
        let rel_str = relative.to_string_lossy();
        if rel_str == "logs/refs/stash" || rel_str == "logs\\refs\\stash" {
            return WatchScope::STASH.union(WatchScope::REFS_OR_HEAD);
        }
        if relative
            .components()
            .any(|component| matches!(component.as_os_str().to_str(), Some("objects" | "logs")))
        {
            return WatchScope::EMPTY;
        }
        if rel_str == "refs/stash" || rel_str == "refs\\stash" {
            return WatchScope::STASH.union(WatchScope::REFS_OR_HEAD);
        }
        if relative
            .components()
            .next()
            .and_then(|c| c.as_os_str().to_str())
            == Some("worktrees")
        {
            return WatchScope::WORKTREES_META.union(WatchScope::REFS_OR_HEAD);
        }
        if relative
            .components()
            .any(|component| component.as_os_str().to_str() == Some("refs"))
            || relative.file_name().is_some_and(|name| {
                matches!(
                    name.to_str(),
                    Some(
                        "HEAD" | "packed-refs" | "MERGE_HEAD" | "REBASE_HEAD" | "CHERRY_PICK_HEAD"
                    )
                )
            })
        {
            return WatchScope::REFS_OR_HEAD;
        }
        if relative.file_name().and_then(|n| n.to_str()) == Some("config") {
            return WatchScope::CONFIG;
        }
        if relative
            .file_name()
            .is_some_and(|name| matches!(name.to_str(), Some("commondir" | "gitdir")))
        {
            return WatchScope::WORKTREES_META;
        }
        return WatchScope::EMPTY;
    }

    if is_ignored_build_path(path, work_roots) {
        return WatchScope::EMPTY;
    }
    if path.file_name().and_then(|n| n.to_str()) == Some(".gitmodules") {
        return WatchScope::SUBMODULES.union(WatchScope::WORKTREE_FILES);
    }
    WatchScope::WORKTREE_FILES
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct WatchRepo(PathBuf);

    impl Drop for WatchRepo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn git(repo: &Path, args: &[&str]) {
        let status = Command::new("git")
            .current_dir(repo)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?} failed");
    }

    #[test]
    fn reports_external_reference_and_linked_worktree_head_changes() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let main = WatchRepo(
            std::env::temp_dir().join(format!("githunk-watch-{}-{nonce}", std::process::id())),
        );
        let linked = WatchRepo(std::env::temp_dir().join(format!(
            "githunk-watch-linked-{}-{nonce}",
            std::process::id()
        )));
        std::fs::create_dir_all(&main.0).unwrap();
        git(&main.0, &["init", "-q"]);
        git(&main.0, &["config", "user.name", "GitHunk Test"]);
        git(&main.0, &["config", "user.email", "test@example.com"]);
        git(&main.0, &["commit", "-qm", "initial", "--allow-empty"]);
        git(
            &main.0,
            &[
                "worktree",
                "add",
                "-qb",
                "linked",
                linked.0.to_str().unwrap(),
            ],
        );

        let (_watcher, receiver) = spawn_watcher(vec![main.0.clone(), linked.0.clone()]);
        git(
            &main.0,
            &["update-ref", "refs/remotes/origin/external", "HEAD"],
        );
        assert!(matches!(
            receiver.recv_timeout(Duration::from_secs(5)),
            Ok(WatchEvent::Changed(scope)) if scope.intersects(WatchScope::REFS_OR_HEAD)
        ));
        while receiver.try_recv().is_ok() {}

        git(
            &linked.0,
            &["commit", "-qm", "linked update", "--allow-empty"],
        );
        assert!(matches!(
            receiver.recv_timeout(Duration::from_secs(5)),
            Ok(WatchEvent::Changed(scope)) if scope.intersects(WatchScope::REFS_OR_HEAD)
        ));
    }

    #[test]
    fn classifies_worktree_metadata_and_ignores_build_dirs() {
        let work_roots = vec![PathBuf::from("/workspace/build/repo")];
        let metadata = vec![
            PathBuf::from("/workspace/build/repo/.git"),
            PathBuf::from("/workspace/build/repo/.git/worktrees/linked"),
        ];

        // Normal worktree file (even when repo parent dir is named "build") -> WORKTREE_FILES only.
        let src = classify_change(
            Path::new("/workspace/build/repo/src/main.rs"),
            &work_roots,
            &metadata,
        );
        assert!(src.is_worktree_files_only());

        // Build/cache directories inside the repo are ignored.
        for ignored in [
            "/workspace/build/repo/target/debug/app",
            "/workspace/build/repo/node_modules/pkg/index.js",
            "/workspace/build/repo/dist/bundle.js",
            "/workspace/build/repo/.next/cache/chunk.js",
        ] {
            assert_eq!(
                classify_change(Path::new(ignored), &work_roots, &metadata),
                WatchScope::EMPTY,
                "expected {ignored} to be ignored"
            );
        }

        // .gitmodules triggers SUBMODULES | WORKTREE_FILES.
        let gm = classify_change(
            Path::new("/workspace/build/repo/.gitmodules"),
            &work_roots,
            &metadata,
        );
        assert!(gm.contains(WatchScope::SUBMODULES));
        assert!(gm.contains(WatchScope::WORKTREE_FILES));

        // Refs & HEAD
        assert_eq!(
            classify_change(
                Path::new("/workspace/build/repo/.git/HEAD"),
                &work_roots,
                &metadata,
            ),
            WatchScope::REFS_OR_HEAD
        );
        assert_eq!(
            classify_change(
                Path::new("/workspace/build/repo/.git/refs/heads/main"),
                &work_roots,
                &metadata,
            ),
            WatchScope::REFS_OR_HEAD
        );
        assert_eq!(
            classify_change(
                Path::new("/workspace/build/repo/.git/packed-refs"),
                &work_roots,
                &metadata,
            ),
            WatchScope::REFS_OR_HEAD
        );

        // Stash ref & stash reflog
        assert!(
            classify_change(
                Path::new("/workspace/build/repo/.git/refs/stash"),
                &work_roots,
                &metadata,
            )
            .contains(WatchScope::STASH)
        );
        assert!(
            classify_change(
                Path::new("/workspace/build/repo/.git/logs/refs/stash"),
                &work_roots,
                &metadata,
            )
            .contains(WatchScope::STASH)
        );

        // Config
        assert_eq!(
            classify_change(
                Path::new("/workspace/build/repo/.git/config"),
                &work_roots,
                &metadata,
            ),
            WatchScope::CONFIG
        );

        // Worktrees metadata
        assert!(
            classify_change(
                Path::new("/workspace/build/repo/.git/worktrees/linked/HEAD"),
                &work_roots,
                &metadata,
            )
            .contains(WatchScope::WORKTREES_META)
        );

        // Ignored internal git files
        for ignored in [
            "/workspace/build/repo/.git/index",
            "/workspace/build/repo/.git/objects/ab/cd",
            "/workspace/build/repo/.git/refs/heads/main.lock",
            "/workspace/build/repo/.git/worktrees/linked/index",
            "/workspace/build/repo/.git/logs/HEAD",
            "/workspace/build/repo/.git/objects/pack/pack.pack",
        ] {
            assert_eq!(
                classify_change(Path::new(ignored), &work_roots, &metadata),
                WatchScope::EMPTY,
                "expected {ignored} to be ignored"
            );
        }
    }
}
