use std::path::{Component, Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use notify::{EventKindMask, RecommendedWatcher, RecursiveMode, Watcher, event::EventKind};

const FSEVENT_LATENCY: Duration = Duration::from_millis(150);

fn watcher_config() -> notify::Config {
    notify::Config::default()
        .with_event_kinds(EventKindMask::CORE)
        .with_fsevent_latency(FSEVENT_LATENCY)
        .with_follow_symlinks(false)
}

pub use githunk_core::{WatchEvent, WatchScope};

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

pub fn spawn_watcher(
    paths: Vec<PathBuf>,
) -> Result<(Box<dyn Watcher + Send>, mpsc::Receiver<WatchEvent>), notify::Error> {
    let (event_tx, event_rx) = mpsc::channel();
    let watcher = spawn_watcher_with_callback(paths, move |event| event_tx.send(event).is_ok())?;
    Ok((watcher, event_rx))
}

struct RepoIgnoreMatcher {
    work_roots: Vec<PathBuf>,
    common_dir: PathBuf,
    workdir: PathBuf,
    search: gix::ignore::Search,
}

impl RepoIgnoreMatcher {
    fn load(work_roots: Vec<PathBuf>, common_dir: PathBuf, workdir: PathBuf) -> Self {
        let search = build_ignore_search(&common_dir, &workdir);
        Self {
            work_roots,
            common_dir,
            workdir,
            search,
        }
    }

    fn reload(&mut self) {
        self.search = build_ignore_search(&self.common_dir, &self.workdir);
    }

    fn is_ignored_with_dir(&self, path: &Path, is_dir: bool) -> bool {
        let Some(normalized) = self
            .work_roots
            .iter()
            .find_map(|root| githunk_util::path::strip_path_prefix_posix_lexical(path, root))
            .or_else(|| {
                let resolved = githunk_util::path::canonicalize_best_effort(path);
                self.work_roots.iter().find_map(|root| {
                    githunk_util::path::strip_path_prefix_posix_lexical(&resolved, root)
                })
            })
        else {
            return false;
        };
        if normalized.is_empty() {
            return false;
        }
        if matches!(
            normalized.rsplit('/').next(),
            Some(".gitignore" | ".gitmodules")
        ) {
            return false;
        }
        let case = if cfg!(any(target_os = "macos", target_os = "windows")) {
            gix::glob::pattern::Case::Fold
        } else {
            gix::glob::pattern::Case::Sensitive
        };

        // Check ancestor directories first (matching Git's directory-pruning semantics).
        let mut cursor = 0;
        while let Some(slash_rel) = normalized[cursor..].find('/') {
            let dir_end = cursor + slash_rel;
            let dir_prefix = &normalized[..dir_end];
            if !dir_prefix.is_empty()
                && let Some(m) =
                    self.search
                        .pattern_matching_relative_path(dir_prefix.into(), Some(true), case)
                && !m.pattern.is_negative()
            {
                return true;
            }
            cursor = dir_end + 1;
        }

        self.search
            .pattern_matching_relative_path(normalized.as_str().into(), Some(is_dir), case)
            .is_some_and(|m| !m.pattern.is_negative())
    }
}

fn build_ignore_search(common_dir: &Path, workdir: &Path) -> gix::ignore::Search {
    let parse = gix::ignore::search::Ignore::default();
    let mut buf = Vec::new();
    let mut search =
        gix::ignore::Search::from_git_dir(common_dir, None, &mut buf, parse).unwrap_or_default();
    let gitignore_path = workdir.join(".gitignore");
    if let Ok(bytes) = std::fs::read(&gitignore_path) {
        let _ = search.add_patterns_buffer(&bytes, gitignore_path, Some(workdir), parse);
    }
    search
}

/// Spawns a recursive repository watcher and invokes `emit` whenever a
/// debounced [`WatchEvent`] is ready. Returning `false` from `emit` stops the
/// debounce thread cleanly (for example when an async receiver is dropped).
pub fn spawn_watcher_with_callback(
    paths: Vec<PathBuf>,
    emit: impl Fn(WatchEvent) -> bool + Send + Sync + 'static,
) -> Result<Box<dyn Watcher + Send>, notify::Error> {
    let emit = std::sync::Arc::new(emit);
    let mut work_roots = Vec::new();
    let mut watch_paths = Vec::new();
    let mut metadata_paths = Vec::new();
    let mut ignore_matchers = Vec::new();
    let push_unique = |list: &mut Vec<PathBuf>, path: PathBuf| {
        if !list.contains(&path) {
            list.push(path);
        }
    };
    for path in &paths {
        let canonical = githunk_util::path::canonicalize_path(path)
            .unwrap_or_else(|_| githunk_util::path::strip_windows_verbatim_prefix(path));
        push_unique(&mut work_roots, canonical.clone());
        push_unique(&mut work_roots, path.clone());
        push_unique(&mut watch_paths, path.clone());
        if let Ok(repo) = crate::open_repo_cached(path) {
            let repo_roots = if githunk_util::path::paths_equivalent_lexical(&canonical, path) {
                vec![canonical.clone()]
            } else {
                vec![canonical.clone(), path.clone()]
            };
            ignore_matchers.push(RepoIgnoreMatcher::load(
                repo_roots,
                repo.common_dir().to_path_buf(),
                canonical,
            ));
            for directory in [
                repo.git_dir().to_path_buf(),
                repo.common_dir().to_path_buf(),
            ] {
                let canonical_meta = githunk_util::path::canonicalize_path(&directory)
                    .unwrap_or_else(|_| {
                        githunk_util::path::strip_windows_verbatim_prefix(&directory)
                    });
                push_unique(&mut metadata_paths, canonical_meta);
                push_unique(&mut metadata_paths, directory.clone());
                push_unique(&mut watch_paths, directory);
            }
        }
    }
    // Match the most specific metadata root first (e.g. `.git/worktrees/foo` before `.git`).
    metadata_paths.sort_by_key(|p| std::cmp::Reverse(p.as_os_str().len()));
    let relevant_metadata = metadata_paths;
    let ignore_matchers = std::sync::Arc::new(parking_lot::Mutex::new(ignore_matchers));
    let handler_emit = std::sync::Arc::clone(&emit);
    let (debounce_tx, debounce_rx) = mpsc::channel::<WatchScope>();
    let handler = move |result: Result<notify::Event, notify::Error>| match result {
        Ok(event)
            if matches!(
                event.kind,
                EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
            ) =>
        {
            let mut scope = WatchScope::EMPTY;
            let mut needs_reload = false;
            let mut ignore_candidates: Vec<&Path> = Vec::new();
            for path in &event.paths {
                match classify_fast_path(path, &work_roots, &relevant_metadata) {
                    FastPathOutcome::Resolved {
                        scope: resolved,
                        reload_ignores,
                    } => {
                        scope = scope.union(resolved);
                        needs_reload |= reload_ignores;
                    }
                    FastPathOutcome::NeedsIgnoreCheck => {
                        ignore_candidates.push(path.as_path());
                    }
                }
            }
            let check_ignores =
                !ignore_candidates.is_empty() && !scope.contains(WatchScope::WORKTREE_FILES);
            if needs_reload || check_ignores {
                let candidate_dirs: Vec<(&Path, bool)> = if check_ignores {
                    ignore_candidates
                        .into_iter()
                        .map(|p| (p, p.is_dir()))
                        .collect()
                } else {
                    Vec::new()
                };
                let mut matchers = ignore_matchers.lock();
                if needs_reload {
                    for matcher in matchers.iter_mut() {
                        matcher.reload();
                    }
                }
                if check_ignores {
                    for (path, is_dir) in candidate_dirs {
                        if !matchers.iter().any(|m| m.is_ignored_with_dir(path, is_dir)) {
                            scope = scope.union(WatchScope::WORKTREE_FILES);
                            break;
                        }
                    }
                }
            }
            if !scope.is_empty() {
                let _ = debounce_tx.send(scope);
            }
        }
        Ok(_) => {}
        Err(error) => {
            let _ = handler_emit(WatchEvent::Failed(error.to_string()));
        }
    };
    let mut watcher = match RecommendedWatcher::new(handler, watcher_config()) {
        Ok(watcher) => watcher,
        Err(error) => {
            let _ = emit(WatchEvent::Failed(error.to_string()));
            return Err(error);
        }
    };
    for path in watch_paths {
        if let Err(error) = watcher.watch(&path, RecursiveMode::Recursive) {
            let _ = emit(WatchEvent::Failed(error.to_string()));
        }
    }
    std::thread::spawn(move || {
        while let Ok(mut scope) = debounce_rx.recv() {
            let max_deadline = std::time::Instant::now() + Duration::from_millis(1000);
            loop {
                let remaining = max_deadline.saturating_duration_since(std::time::Instant::now());
                if remaining.is_zero() {
                    break;
                }
                let wait = remaining.min(Duration::from_millis(200));
                match debounce_rx.recv_timeout(wait) {
                    Ok(next) => scope = scope.union(next),
                    Err(_) => break,
                }
            }
            if !emit(WatchEvent::Changed(scope)) {
                break;
            }
        }
    });
    Ok(Box::new(watcher))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FastPathOutcome {
    Resolved {
        scope: WatchScope,
        reload_ignores: bool,
    },
    NeedsIgnoreCheck,
}

fn is_metadata_info_exclude(relative: &Path) -> bool {
    let mut components = relative.components();
    matches!(
        (components.next(), components.next(), components.next()),
        (Some(Component::Normal(dir)), Some(Component::Normal(file)), None)
            if dir == "info" && file == "exclude"
    )
}

fn classify_metadata_path(relative: &Path) -> WatchScope {
    if relative
        .file_name()
        .is_some_and(|name| name.to_string_lossy().ends_with(".lock"))
    {
        return WatchScope::EMPTY;
    }
    if relative == Path::new("index")
        || (relative
            .components()
            .next()
            .and_then(|c| c.as_os_str().to_str())
            == Some("worktrees")
            && relative.file_name().and_then(|n| n.to_str()) == Some("index"))
    {
        return WatchScope::WORKTREE_FILES;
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
                    "HEAD"
                        | "packed-refs"
                        | "MERGE_HEAD"
                        | "REBASE_HEAD"
                        | "CHERRY_PICK_HEAD"
                        | "REVERT_HEAD",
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
    WatchScope::EMPTY
}

/// Lock-free, syscall-free fast path for classifying filesystem events before
/// acquiring `ignore_matchers` or calling `stat` in `.gitignore` matching.
fn classify_fast_path(
    path: &Path,
    work_roots: &[PathBuf],
    metadata_paths: &[PathBuf],
) -> FastPathOutcome {
    classify_fast_path_for_os(
        path,
        work_roots,
        metadata_paths,
        cfg!(windows),
        cfg!(target_os = "macos"),
    )
}

fn classify_fast_path_for_os(
    path: &Path,
    work_roots: &[PathBuf],
    metadata_paths: &[PathBuf],
    windows_semantics: bool,
    strip_macos_private: bool,
) -> FastPathOutcome {
    if let Some(rel_str) = metadata_paths.iter().find_map(|metadata_root| {
        githunk_util::path::strip_path_prefix_posix_for_os(
            path,
            metadata_root,
            windows_semantics,
            strip_macos_private,
        )
    }) {
        let relative = Path::new(&rel_str);
        if is_metadata_info_exclude(relative) {
            return FastPathOutcome::Resolved {
                scope: WatchScope::EMPTY,
                reload_ignores: true,
            };
        }
        return FastPathOutcome::Resolved {
            scope: classify_metadata_path(relative),
            reload_ignores: false,
        };
    }

    if is_ignored_build_path_for_os(path, work_roots, windows_semantics, strip_macos_private) {
        return FastPathOutcome::Resolved {
            scope: WatchScope::EMPTY,
            reload_ignores: false,
        };
    }

    match path.file_name().and_then(|n| n.to_str()) {
        Some(".gitmodules") => FastPathOutcome::Resolved {
            scope: WatchScope::SUBMODULES.union(WatchScope::WORKTREE_FILES),
            reload_ignores: false,
        },
        Some(".gitignore") => FastPathOutcome::Resolved {
            scope: WatchScope::WORKTREE_FILES,
            reload_ignores: true,
        },
        _ => FastPathOutcome::NeedsIgnoreCheck,
    }
}

fn is_ignored_build_path_for_os(
    path: &Path,
    work_roots: &[PathBuf],
    windows_semantics: bool,
    strip_macos_private: bool,
) -> bool {
    let Some(relative) = work_roots.iter().find_map(|root| {
        githunk_util::path::strip_path_prefix_posix_for_os(
            path,
            root,
            windows_semantics,
            strip_macos_private,
        )
    }) else {
        return false;
    };
    relative
        .split('/')
        .any(|segment| IGNORED_BUILD_DIRS.contains(&segment))
}

#[cfg(test)]
fn classify_change(path: &Path, work_roots: &[PathBuf], metadata_paths: &[PathBuf]) -> WatchScope {
    classify_change_with_ignores(path, work_roots, metadata_paths, &[])
}

#[cfg(test)]
fn classify_change_with_ignores(
    path: &Path,
    work_roots: &[PathBuf],
    metadata_paths: &[PathBuf],
    ignore_matchers: &[RepoIgnoreMatcher],
) -> WatchScope {
    match classify_fast_path(path, work_roots, metadata_paths) {
        FastPathOutcome::Resolved { scope, .. } => scope,
        FastPathOutcome::NeedsIgnoreCheck => {
            if ignore_matchers
                .iter()
                .any(|m| m.is_ignored_with_dir(path, path.is_dir()))
            {
                WatchScope::EMPTY
            } else {
                WatchScope::WORKTREE_FILES
            }
        }
    }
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

        let (_watcher, receiver) =
            spawn_watcher(vec![main.0.clone(), linked.0.clone()]).expect("spawn test watcher");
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

        // Windows verbatim/case/separator mismatch must still classify `.git/index.lock`
        // as metadata (EMPTY) and NOT drop events because an ancestor is named "build".
        let win_roots = vec![PathBuf::from(r"\\?\C:\Users\dev\build\repo")];
        let win_meta = vec![PathBuf::from(r"\\?\C:\Users\dev\build\repo\.git")];
        assert!(matches!(
            classify_fast_path_for_os(
                Path::new(r"C:\Users\Dev\Build\Repo\.git\index.lock"),
                &win_roots,
                &win_meta,
                true,
                false,
            ),
            FastPathOutcome::Resolved { scope, .. } if scope.is_empty()
        ));
        assert!(matches!(
            classify_fast_path_for_os(
                Path::new("c:/users/dev/build/repo/src/main.rs"),
                &win_roots,
                &win_meta,
                true,
                false,
            ),
            FastPathOutcome::NeedsIgnoreCheck
        ));
        assert!(matches!(
            classify_fast_path_for_os(
                Path::new(r"C:\Users\dev\build\repo\target\debug\app.exe"),
                &win_roots,
                &win_meta,
                true,
                false,
            ),
            FastPathOutcome::Resolved { scope, .. } if scope.is_empty()
        ));
        // Path outside work_roots whose ancestors contain "build" must NOT be falsely ignored.
        assert!(!is_ignored_build_path_for_os(
            Path::new(r"C:\Users\dev\build\other-repo\src\lib.rs"),
            &win_roots,
            true,
            false,
        ));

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

        // Index updates (e.g. external `git add` after resolving conflicts) refresh worktree status.
        for index_path in [
            "/workspace/build/repo/.git/index",
            "/workspace/build/repo/.git/worktrees/linked/index",
        ] {
            assert_eq!(
                classify_change(Path::new(index_path), &work_roots, &metadata),
                WatchScope::WORKTREE_FILES,
                "expected {index_path} to refresh worktree files"
            );
        }

        // Ignored internal git files
        for ignored in [
            "/workspace/build/repo/.git/index.lock",
            "/workspace/build/repo/.git/objects/ab/cd",
            "/workspace/build/repo/.git/refs/heads/main.lock",
            "/workspace/build/repo/.git/worktrees/linked/index.lock",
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

    #[test]
    fn reports_external_index_staging_after_conflict_resolution() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let repo = WatchRepo(std::env::temp_dir().join(format!(
            "githunk-watch-index-{}-{nonce}",
            std::process::id()
        )));
        std::fs::create_dir_all(&repo.0).unwrap();
        git(&repo.0, &["init", "-q"]);
        git(&repo.0, &["config", "user.name", "GitHunk Test"]);
        git(&repo.0, &["config", "user.email", "test@example.com"]);
        std::fs::write(repo.0.join("file.txt"), "base\n").unwrap();
        git(&repo.0, &["add", "file.txt"]);
        git(&repo.0, &["commit", "-qm", "base"]);

        let branch = String::from_utf8(
            Command::new("git")
                .current_dir(&repo.0)
                .args(["branch", "--show-current"])
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap();
        let branch = branch.trim();
        git(&repo.0, &["checkout", "-qb", "other"]);
        std::fs::write(repo.0.join("file.txt"), "other\n").unwrap();
        git(&repo.0, &["commit", "-qam", "other"]);
        git(&repo.0, &["checkout", "-q", branch]);
        std::fs::write(repo.0.join("file.txt"), "main\n").unwrap();
        git(&repo.0, &["commit", "-qam", "main"]);
        let merge_status = Command::new("git")
            .current_dir(&repo.0)
            .args(["merge", "other"])
            .status()
            .unwrap();
        assert!(!merge_status.success());
        std::fs::write(repo.0.join("file.txt"), "resolved\n").unwrap();

        let (_watcher, receiver) = spawn_watcher(vec![repo.0.clone()]).expect("spawn test watcher");
        while receiver.try_recv().is_ok() {}

        // Only `.git/index` changes when an external tool stages an already-edited file.
        git(&repo.0, &["add", "file.txt"]);
        assert!(matches!(
            receiver.recv_timeout(Duration::from_secs(5)),
            Ok(WatchEvent::Changed(scope)) if scope.intersects(WatchScope::WORKTREE_FILES)
        ));
    }

    #[test]
    fn gitignore_matcher_prunes_ignored_dirs_and_respects_negations() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let repo = WatchRepo(std::env::temp_dir().join(format!(
            "githunk-watch-ignore-{}-{nonce}",
            std::process::id()
        )));
        std::fs::create_dir_all(repo.0.join("generated/sub")).unwrap();
        std::fs::create_dir_all(repo.0.join("local_scratch")).unwrap();
        git(&repo.0, &["init", "-q"]);
        std::fs::write(
            repo.0.join(".gitignore"),
            "generated/\n*.log\n!important.log\n",
        )
        .unwrap();
        std::fs::write(repo.0.join(".git/info/exclude"), "local_scratch/\n").unwrap();

        let canonical = githunk_util::path::canonicalize_path(&repo.0).unwrap();
        let common_dir = canonical.join(".git");
        let work_roots = vec![canonical.clone(), repo.0.clone()];
        let metadata = vec![common_dir.clone()];
        let matchers = vec![RepoIgnoreMatcher::load(
            work_roots.clone(),
            common_dir,
            canonical.clone(),
        )];

        // Ignored directory subtree from .gitignore -> pruned (EMPTY).
        assert_eq!(
            classify_change_with_ignores(
                &canonical.join("generated/sub/output.rs"),
                &work_roots,
                &metadata,
                &matchers,
            ),
            WatchScope::EMPTY
        );
        // Ignored extension from .gitignore -> pruned (EMPTY).
        assert_eq!(
            classify_change_with_ignores(
                &canonical.join("debug.log"),
                &work_roots,
                &metadata,
                &matchers,
            ),
            WatchScope::EMPTY
        );
        // Negated pattern (!important.log) -> still triggers WORKTREE_FILES.
        assert_eq!(
            classify_change_with_ignores(
                &canonical.join("important.log"),
                &work_roots,
                &metadata,
                &matchers,
            ),
            WatchScope::WORKTREE_FILES
        );
        // Ignored directory from .git/info/exclude -> pruned (EMPTY).
        assert_eq!(
            classify_change_with_ignores(
                &canonical.join("local_scratch/notes.txt"),
                &work_roots,
                &metadata,
                &matchers,
            ),
            WatchScope::EMPTY
        );
        // Edits to .gitignore itself must always trigger WORKTREE_FILES.
        assert_eq!(
            classify_change_with_ignores(
                &canonical.join(".gitignore"),
                &work_roots,
                &metadata,
                &matchers,
            ),
            WatchScope::WORKTREE_FILES
        );
    }

    #[test]
    fn watcher_config_uses_core_events_latency_and_disables_symlinks() {
        let config = watcher_config();
        assert_eq!(config.event_kinds(), EventKindMask::CORE);
        assert_eq!(config.fsevent_latency(), FSEVENT_LATENCY);
        assert!(!config.follow_symlinks());
    }

    #[test]
    fn fast_path_resolves_metadata_build_dirs_and_ignore_rules_without_locking() {
        let work_roots = vec![PathBuf::from("/workspace/repo")];
        let metadata = vec![PathBuf::from("/workspace/repo/.git")];

        assert_eq!(
            classify_fast_path(
                Path::new("/workspace/repo/.git/objects/ab/cd"),
                &work_roots,
                &metadata,
            ),
            FastPathOutcome::Resolved {
                scope: WatchScope::EMPTY,
                reload_ignores: false,
            }
        );
        assert_eq!(
            classify_fast_path(
                Path::new("/workspace/repo/.git/info/exclude"),
                &work_roots,
                &metadata,
            ),
            FastPathOutcome::Resolved {
                scope: WatchScope::EMPTY,
                reload_ignores: true,
            }
        );
        assert_eq!(
            classify_fast_path(
                Path::new("/workspace/repo/target/debug/exclude"),
                &work_roots,
                &metadata,
            ),
            FastPathOutcome::Resolved {
                scope: WatchScope::EMPTY,
                reload_ignores: false,
            }
        );
        assert_eq!(
            classify_fast_path(
                Path::new("/workspace/repo/.gitignore"),
                &work_roots,
                &metadata,
            ),
            FastPathOutcome::Resolved {
                scope: WatchScope::WORKTREE_FILES,
                reload_ignores: true,
            }
        );
        assert_eq!(
            classify_fast_path(
                Path::new("/workspace/repo/.gitmodules"),
                &work_roots,
                &metadata,
            ),
            FastPathOutcome::Resolved {
                scope: WatchScope::SUBMODULES.union(WatchScope::WORKTREE_FILES),
                reload_ignores: false,
            }
        );
        assert_eq!(
            classify_fast_path(
                Path::new("/workspace/repo/src/lib.rs"),
                &work_roots,
                &metadata,
            ),
            FastPathOutcome::NeedsIgnoreCheck
        );
    }
}
