use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use githunk_git_types::{
    ChangeKind, CommitSummary, FileChange, FileDiffData, RefInfo, RefKind, RepoContext, ResetMode,
    StashEntry, SubmoduleInfo, WorkbenchWorktreeEntry,
};

use crate::{BackendError, RepoBackend};

const OID_C8: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";
const OID_C7: &str = "b2c3d4e5f60718293a4b5c6d7e8f901234567890";
const OID_C6: &str = "c3d4e5f60718293a4b5c6d7e8f901234567890ab";
const OID_C5: &str = "d4e5f60718293a4b5c6d7e8f901234567890abcd";
const OID_C4: &str = "e5f60718293a4b5c6d7e8f901234567890abcdef";
const OID_C3: &str = "f60718293a4b5c6d7e8f901234567890abcdef01";
const OID_C2: &str = "0718293a4b5c6d7e8f901234567890abcdef0123";
const OID_C1: &str = "18293a4b5c6d7e8f901234567890abcdef012345";

struct DemoState {
    commit_count: u64,
    head_branch: String,
    head_oid: String,
    changes: Vec<FileChange>,
    refs: Vec<RefInfo>,
    stashes: Vec<StashEntry>,
    worktrees: Vec<WorkbenchWorktreeEntry>,
    submodules: Vec<SubmoduleInfo>,
    commits: Vec<CommitSummary>,
    detached_commits: HashMap<String, CommitSummary>,
    working_diffs: HashMap<String, (Option<String>, Option<String>)>,
    commit_files: HashMap<String, Vec<FileChange>>,
    commit_diffs: HashMap<(String, String), (Option<String>, Option<String>)>,
}

/// Interactive, WASM-safe in-memory Git repository backend for demos and Web
/// previews without requiring a live `githunk-server` or local filesystem.
pub struct DemoRepoBackend {
    context: RepoContext,
    state: Mutex<DemoState>,
}

impl Default for DemoRepoBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl DemoRepoBackend {
    pub fn new() -> Self {
        Self {
            context: RepoContext {
                work_dir: PathBuf::from("/demo/githunk-playground"),
                git_dir: PathBuf::from("/demo/githunk-playground/.git"),
                common_dir: PathBuf::from("/demo/githunk-playground/.git"),
                parent_stack: Vec::new(),
            },
            state: Mutex::new(initial_state()),
        }
    }

    /// Resets the in-memory demo repository back to its initial sample state.
    pub fn reset(&self) {
        if let Ok(mut guard) = self.state.lock() {
            *guard = initial_state();
        }
    }

    /// Returns the number of commits created since initialization or reset.
    pub fn commit_count(&self) -> u64 {
        self.state.lock().map(|g| g.commit_count).unwrap_or(0)
    }

    /// Resets the current HEAD of the in-memory demo repository to `oid`.
    ///
    /// Supports both moving backward along first-parent history (e.g. Undo
    /// Commit) and moving forward to previously detached commits (e.g. Redo
    /// Commit).
    pub fn reset_commit(&self, oid: &str, mode: ResetMode) -> Result<(), BackendError> {
        let target_oid = oid.trim();
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;

        if target_oid == guard.head_oid {
            match mode {
                ResetMode::Soft => {}
                ResetMode::Mixed => {
                    for change in &mut guard.changes {
                        if let Some(staged_kind) = change.staged.take() {
                            change.unstaged.get_or_insert(match staged_kind {
                                ChangeKind::Added => ChangeKind::Untracked,
                                other => other,
                            });
                        }
                    }
                }
                ResetMode::Hard => {
                    guard.changes.clear();
                }
            }
            return Ok(());
        }

        // Case 1: Reset backward along the first-parent chain from HEAD.
        let mut chain_indices = Vec::new();
        let mut cursor = guard.head_oid.clone();
        let mut reached_target = false;
        while let Some(idx) = guard.commits.iter().position(|c| c.oid == cursor) {
            let parent = guard.commits[idx].parents.first().cloned();
            chain_indices.push(idx);
            if let Some(parent_oid) = parent {
                if parent_oid == target_oid {
                    reached_target = true;
                    break;
                }
                cursor = parent_oid;
            } else {
                break;
            }
        }

        if reached_target && guard.commits.iter().any(|c| c.oid == target_oid) {
            let mut popped = Vec::with_capacity(chain_indices.len());
            let mut remove_indices = chain_indices;
            remove_indices.sort_unstable_by(|a, b| b.cmp(a));
            for idx in remove_indices {
                popped.push(guard.commits.remove(idx));
            }
            let popped_count = popped.len() as u32;
            let mut restored_files = Vec::new();
            for commit in popped {
                if let Some(files) = guard.commit_files.get(&commit.oid) {
                    restored_files.extend(files.iter().cloned());
                }
                guard.detached_commits.insert(commit.oid.clone(), commit);
            }

            guard.head_oid = target_oid.to_owned();
            let active_branch = guard.head_branch.clone();
            for r in &mut guard.refs {
                if r.kind == RefKind::LocalBranch && r.name == active_branch {
                    r.target_oid = target_oid.to_owned();
                    r.ahead = r.ahead.saturating_sub(popped_count);
                }
            }

            match mode {
                ResetMode::Soft => {
                    for file in restored_files {
                        let staged_kind = file.staged.or(file.unstaged).unwrap_or(ChangeKind::Modified);
                        if let Some(existing) = guard.changes.iter_mut().find(|c| c.path == file.path) {
                            existing.staged = Some(staged_kind);
                        } else {
                            guard.changes.push(FileChange {
                                path: file.path,
                                old_path: file.old_path,
                                staged: Some(staged_kind),
                                unstaged: None,
                            });
                        }
                    }
                }
                ResetMode::Mixed => {
                    for change in &mut guard.changes {
                        if let Some(staged_kind) = change.staged.take() {
                            change.unstaged.get_or_insert(match staged_kind {
                                ChangeKind::Added => ChangeKind::Untracked,
                                other => other,
                            });
                        }
                    }
                    for file in restored_files {
                        let raw_kind = file.staged.or(file.unstaged).unwrap_or(ChangeKind::Modified);
                        let unstaged_kind = match raw_kind {
                            ChangeKind::Added => ChangeKind::Untracked,
                            other => other,
                        };
                        if let Some(existing) = guard.changes.iter_mut().find(|c| c.path == file.path) {
                            existing.unstaged = Some(unstaged_kind);
                        } else {
                            guard.changes.push(FileChange {
                                path: file.path,
                                old_path: file.old_path,
                                staged: None,
                                unstaged: Some(unstaged_kind),
                            });
                        }
                    }
                }
                ResetMode::Hard => {
                    guard.changes.clear();
                }
            }
            return Ok(());
        }

        // Case 2: Reset forward to a previously detached commit (e.g. Redo Commit).
        if guard.detached_commits.contains_key(target_oid) {
            let mut chain_oids = Vec::new();
            let mut cur = target_oid.to_owned();
            while let Some(commit) = guard.detached_commits.get(&cur) {
                chain_oids.push(cur.clone());
                if let Some(parent) = commit.parents.first() {
                    if guard.commits.iter().any(|c| c.oid == *parent) {
                        break;
                    }
                    cur = parent.clone();
                } else {
                    break;
                }
            }

            let mut restored_commits = Vec::with_capacity(chain_oids.len());
            for commit_oid in chain_oids {
                if let Some(commit) = guard.detached_commits.remove(&commit_oid) {
                    restored_commits.push(commit);
                }
            }
            let restored_count = restored_commits.len() as u32;
            let mut committed_paths = Vec::new();
            for commit in restored_commits.into_iter().rev() {
                if let Some(files) = guard.commit_files.get(&commit.oid) {
                    committed_paths.extend(files.iter().map(|f| f.path.clone()));
                }
                guard.commits.insert(0, commit);
            }

            guard.head_oid = target_oid.to_owned();
            let active_branch = guard.head_branch.clone();
            for r in &mut guard.refs {
                if r.kind == RefKind::LocalBranch && r.name == active_branch {
                    r.target_oid = target_oid.to_owned();
                    r.ahead += restored_count;
                }
            }

            match mode {
                ResetMode::Soft => {
                    for change in &mut guard.changes {
                        if committed_paths.iter().any(|p| p == &change.path) {
                            change.staged = None;
                        }
                    }
                    guard
                        .changes
                        .retain(|c| c.staged.is_some() || c.unstaged.is_some());
                }
                ResetMode::Mixed => {
                    for change in &mut guard.changes {
                        if committed_paths.iter().any(|p| p == &change.path) {
                            change.staged = None;
                        } else if let Some(staged_kind) = change.staged.take() {
                            change.unstaged.get_or_insert(match staged_kind {
                                ChangeKind::Added => ChangeKind::Untracked,
                                other => other,
                            });
                        }
                    }
                    guard
                        .changes
                        .retain(|c| c.staged.is_some() || c.unstaged.is_some());
                }
                ResetMode::Hard => {
                    guard.changes.clear();
                }
            }
            return Ok(());
        }

        // Case 3: Target exists elsewhere in commit history.
        if guard.commits.iter().any(|c| c.oid == target_oid) {
            guard.head_oid = target_oid.to_owned();
            let active_branch = guard.head_branch.clone();
            for r in &mut guard.refs {
                if r.kind == RefKind::LocalBranch && r.name == active_branch {
                    r.target_oid = target_oid.to_owned();
                }
            }
            match mode {
                ResetMode::Soft => {}
                ResetMode::Mixed => {
                    for change in &mut guard.changes {
                        if let Some(staged_kind) = change.staged.take() {
                            change.unstaged.get_or_insert(match staged_kind {
                                ChangeKind::Added => ChangeKind::Untracked,
                                other => other,
                            });
                        }
                    }
                }
                ResetMode::Hard => {
                    guard.changes.clear();
                }
            }
            return Ok(());
        }

        Err(BackendError::NotFound(format!(
            "commit not found in demo repo: {target_oid}"
        )))
    }
}

fn initial_changes() -> Vec<FileChange> {
    vec![
        FileChange {
            path: PathBuf::from("src/main.rs"),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        },
        FileChange {
            path: PathBuf::from("src/diff/renderer.rs"),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: Some(ChangeKind::Modified),
        },
        FileChange {
            path: PathBuf::from("crates/workbench/src/lib.rs"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Modified),
        },
        FileChange {
            path: PathBuf::from("docs/architecture.md"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Untracked),
        },
        FileChange {
            path: PathBuf::from("scripts/legacy.sh"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Deleted),
        },
    ]
}

fn initial_refs() -> Vec<RefInfo> {
    vec![
        RefInfo {
            name: "main".to_owned(),
            full_name: "refs/heads/main".to_owned(),
            kind: RefKind::LocalBranch,
            target_oid: OID_C8.to_owned(),
            is_head: true,
            upstream: Some("origin/main".to_owned()),
            ahead: 2,
            behind: 0,
        },
        RefInfo {
            name: "feat/web-workbench".to_owned(),
            full_name: "refs/heads/feat/web-workbench".to_owned(),
            kind: RefKind::LocalBranch,
            target_oid: OID_C7.to_owned(),
            is_head: false,
            upstream: Some("origin/feat/web-workbench".to_owned()),
            ahead: 1,
            behind: 1,
        },
        RefInfo {
            name: "fix/ws-auth".to_owned(),
            full_name: "refs/heads/fix/ws-auth".to_owned(),
            kind: RefKind::LocalBranch,
            target_oid: OID_C5.to_owned(),
            is_head: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        },
        RefInfo {
            name: "origin/main".to_owned(),
            full_name: "refs/remotes/origin/main".to_owned(),
            kind: RefKind::RemoteBranch,
            target_oid: OID_C6.to_owned(),
            is_head: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        },
        RefInfo {
            name: "origin/feat/web-workbench".to_owned(),
            full_name: "refs/remotes/origin/feat/web-workbench".to_owned(),
            kind: RefKind::RemoteBranch,
            target_oid: OID_C6.to_owned(),
            is_head: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        },
        RefInfo {
            name: "v0.1.0".to_owned(),
            full_name: "refs/tags/v0.1.0".to_owned(),
            kind: RefKind::Tag,
            target_oid: OID_C4.to_owned(),
            is_head: false,
            upstream: None,
            ahead: 0,
            behind: 0,
        },
    ]
}

fn initial_commits() -> Vec<CommitSummary> {
    vec![
        CommitSummary {
            oid: OID_C8.to_owned(),
            parents: vec![OID_C6.to_owned(), OID_C7.to_owned()],
            author_name: "Jarven".to_owned(),
            author_email: "jarven@githunk.dev".to_owned(),
            timestamp: 1_765_900_000,
            subject: "Merge branch 'feat/web-workbench' into main".to_owned(),
            body: "Unifies the 3-column workbench layout across desktop and WebAssembly.".to_owned(),
        },
        CommitSummary {
            oid: OID_C7.to_owned(),
            parents: vec![OID_C5.to_owned()],
            author_name: "Jarven".to_owned(),
            author_email: "jarven@githunk.dev".to_owned(),
            timestamp: 1_765_890_000,
            subject: "feat(workbench): add multi-lane commit graph and diff viewer".to_owned(),
            body: "Renders colored graph lanes via githunk-review-model and side-by-side line numbers.".to_owned(),
        },
        CommitSummary {
            oid: OID_C6.to_owned(),
            parents: vec![OID_C4.to_owned()],
            author_name: "Alice Chen".to_owned(),
            author_email: "alice@githunk.dev".to_owned(),
            timestamp: 1_765_860_000,
            subject: "perf(diff): avoid extra allocations in hunk coalescing".to_owned(),
            body: "Pre-allocates row buffers using the blob line count estimate.".to_owned(),
        },
        CommitSummary {
            oid: OID_C5.to_owned(),
            parents: vec![OID_C4.to_owned()],
            author_name: "Jarven".to_owned(),
            author_email: "jarven@githunk.dev".to_owned(),
            timestamp: 1_765_830_000,
            subject: "fix(web): detach WebSocket event handlers before drop".to_owned(),
            body: "Prevents wasm-bindgen recursive closure invocation when closing stale sockets.".to_owned(),
        },
        CommitSummary {
            oid: OID_C4.to_owned(),
            parents: vec![OID_C3.to_owned()],
            author_name: "Bob Lin".to_owned(),
            author_email: "bob@githunk.dev".to_owned(),
            timestamp: 1_765_780_000,
            subject: "chore(release): tag v0.1.0 multi-app workspace".to_owned(),
            body: "Cuts the initial workspace split for desktop, server, and web crates.".to_owned(),
        },
        CommitSummary {
            oid: OID_C3.to_owned(),
            parents: vec![OID_C2.to_owned()],
            author_name: "Alice Chen".to_owned(),
            author_email: "alice@githunk.dev".to_owned(),
            timestamp: 1_765_720_000,
            subject: "feat(server): add DiscoverRepos and bearer token auth".to_owned(),
            body: "Scans --root for Git repositories and verifies session cookies on /ws.".to_owned(),
        },
        CommitSummary {
            oid: OID_C2.to_owned(),
            parents: vec![OID_C1.to_owned()],
            author_name: "Jarven".to_owned(),
            author_email: "jarven@githunk.dev".to_owned(),
            timestamp: 1_765_650_000,
            subject: "feat(themes): add TokyoNight, OneDark, and Dracula palettes".to_owned(),
            body: "Defines shared ThemeConfig specs with syntax highlight tokens.".to_owned(),
        },
        CommitSummary {
            oid: OID_C1.to_owned(),
            parents: Vec::new(),
            author_name: "Jarven".to_owned(),
            author_email: "jarven@githunk.dev".to_owned(),
            timestamp: 1_765_600_000,
            subject: "chore: initial GitHunk repository layout".to_owned(),
            body: "Sets up Cargo workspace, gpui-kit runtime, and core domain types.".to_owned(),
        },
    ]
}

fn initial_working_diffs() -> HashMap<String, (Option<String>, Option<String>)> {
    let mut map = HashMap::new();
    map.insert(
        "src/main.rs".to_owned(),
        (
            Some(
                "fn main() {\n    let title = \"GitHunk\";\n    println!(\"Starting {title}...\");\n}\n"
                    .to_owned(),
            ),
            Some(
                "use githunk_workbench::{WorkbenchConfig, WorkbenchView};\n\nfn main() {\n    let config = WorkbenchConfig::default();\n    let title = config.title.clone();\n    println!(\"Starting {title} 3-column workbench...\");\n    let _view = WorkbenchView::new(config);\n}\n"
                    .to_owned(),
            ),
        ),
    );
    map.insert(
        "src/diff/renderer.rs".to_owned(),
        (
            Some(
                "pub struct DiffStyle {\n    pub tab_width: usize,\n    pub show_line_numbers: bool,\n}\n\nimpl Default for DiffStyle {\n    fn default() -> Self {\n        Self { tab_width: 4, show_line_numbers: true }\n    }\n}\n"
                    .to_owned(),
            ),
            Some(
                "pub struct DiffStyle {\n    pub tab_width: usize,\n    pub show_line_numbers: bool,\n    pub syntax_highlight: bool,\n    pub word_wrap: bool,\n}\n\nimpl Default for DiffStyle {\n    fn default() -> Self {\n        Self {\n            tab_width: 4,\n            show_line_numbers: true,\n            syntax_highlight: true,\n            word_wrap: false,\n        }\n    }\n}\n"
                    .to_owned(),
            ),
        ),
    );
    map.insert(
        "crates/workbench/src/lib.rs".to_owned(),
        (
            Some(
                "pub enum CenterMode {\n    Changes,\n}\n\npub fn default_layout() -> &'static str {\n    \"two-column\"\n}\n"
                    .to_owned(),
            ),
            Some(
                "pub enum CenterMode {\n    Graph,\n    Diff { path: String, staged: bool },\n    CommitDiff { oid: String, path: String },\n}\n\npub fn default_layout() -> &'static str {\n    \"three-column-gitkraken\"\n}\n"
                    .to_owned(),
            ),
        ),
    );
    map.insert(
        "docs/architecture.md".to_owned(),
        (
            None,
            Some(
                "# GitHunk Workbench Architecture\n\n- Left Sidebar: Local/Remote branches, Tags, Stashes, Worktrees, Submodules\n- Center Canvas: Multi-lane Commit Graph + Syntax-Highlighted Diff Viewer\n- Right Inspector: Staged/Unstaged file tree, Commit box, and Commit details\n"
                    .to_owned(),
            ),
        ),
    );
    map.insert(
        "scripts/legacy.sh".to_owned(),
        (
            Some(
                "#!/usr/bin/env bash\nset -euo pipefail\necho \"legacy build script\"\n".to_owned(),
            ),
            None,
        ),
    );
    map
}

fn initial_commit_files() -> HashMap<String, Vec<FileChange>> {
    let mut map = HashMap::new();
    map.insert(
        OID_C8.to_owned(),
        vec![
            FileChange {
                path: PathBuf::from("crates/workbench/src/graph.rs"),
                old_path: None,
                staged: Some(ChangeKind::Added),
                unstaged: None,
            },
            FileChange {
                path: PathBuf::from("crates/workbench/src/diff_view.rs"),
                old_path: None,
                staged: Some(ChangeKind::Added),
                unstaged: None,
            },
        ],
    );
    map.insert(
        OID_C7.to_owned(),
        vec![FileChange {
            path: PathBuf::from("crates/workbench/src/graph.rs"),
            old_path: None,
            staged: Some(ChangeKind::Added),
            unstaged: None,
        }],
    );
    map.insert(
        OID_C6.to_owned(),
        vec![FileChange {
            path: PathBuf::from("crates/review_model/src/diff.rs"),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        }],
    );
    map.insert(
        OID_C5.to_owned(),
        vec![FileChange {
            path: PathBuf::from("crates/remote_client/src/wasm.rs"),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        }],
    );
    map
}

fn initial_commit_diffs() -> HashMap<(String, String), (Option<String>, Option<String>)> {
    let mut map = HashMap::new();
    map.insert(
        (
            OID_C8.to_owned(),
            "crates/workbench/src/graph.rs".to_owned(),
        ),
        (
            None,
            Some("pub fn lane_color_index(lane: usize) -> usize {\n    lane % 8\n}\n".to_owned()),
        ),
    );
    map.insert(
        (OID_C8.to_owned(), "crates/workbench/src/diff_view.rs".to_owned()),
        (
            None,
            Some(
                "pub fn format_line_number(num: Option<usize>) -> String {\n    num.map_or_else(String::new, |n| n.to_string())\n}\n"
                    .to_owned(),
            ),
        ),
    );
    map.insert(
        (OID_C5.to_owned(), "crates/remote_client/src/wasm.rs".to_owned()),
        (
            Some("impl Drop for WebSocketRpcClient {\n    fn drop(&mut self) {\n        let _ = self.ws.close();\n    }\n}\n".to_owned()),
            Some("impl Drop for WebSocketRpcClient {\n    fn drop(&mut self) {\n        detach_ws_handlers(&self.ws);\n        let _ = self.ws.close();\n    }\n}\n".to_owned()),
        ),
    );
    map
}

fn initial_state() -> DemoState {
    DemoState {
        commit_count: 0,
        head_branch: "main".to_owned(),
        head_oid: OID_C8.to_owned(),
        changes: initial_changes(),
        refs: initial_refs(),
        stashes: vec![
            StashEntry {
                index: 0,
                oid: "99aabbccddeeff0011223344556677889900aabb".to_owned(),
                message: "WIP on main: prototype inline hunk staging".to_owned(),
            },
            StashEntry {
                index: 1,
                oid: "8899aabbccddeeff0011223344556677889900aa".to_owned(),
                message: "On feat/web-workbench: dark theme contrast tweaks".to_owned(),
            },
        ],
        worktrees: vec![
            WorkbenchWorktreeEntry {
                path: "/demo/githunk-playground".to_owned(),
                branch: Some("main".to_owned()),
                head_oid: Some(OID_C8.to_owned()),
                is_main: true,
            },
            WorkbenchWorktreeEntry {
                path: "/demo/githunk-playground/.worktrees/web-ui".to_owned(),
                branch: Some("feat/web-workbench".to_owned()),
                head_oid: Some(OID_C7.to_owned()),
                is_main: false,
            },
        ],
        submodules: vec![SubmoduleInfo {
            name: "third_party/gpui-kit".to_owned(),
            path: "third_party/gpui-kit".to_owned(),
            head_oid: Some("11223344556677889900aabbccddeeff00112233".to_owned()),
            status: "clean".to_owned(),
        }],
        commits: initial_commits(),
        detached_commits: HashMap::new(),
        working_diffs: initial_working_diffs(),
        commit_files: initial_commit_files(),
        commit_diffs: initial_commit_diffs(),
    }
}

fn demo_head_hex(commit_count: u64) -> String {
    format!("{commit_count:040x}")
}

impl RepoBackend for DemoRepoBackend {
    fn context(&self) -> &RepoContext {
        &self.context
    }

    fn list_changes(&self) -> Result<Vec<FileChange>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        Ok(guard.changes.clone())
    }

    fn head_hex(&self) -> Result<Option<String>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        Ok(Some(guard.head_oid.clone()))
    }

    fn stage_file(&self, path: &Path) -> Result<(), BackendError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let Some(entry) = guard.changes.iter_mut().find(|c| c.path == path) else {
            return Err(BackendError::InvalidInput(format!(
                "file not found in demo working tree: {}",
                path.display()
            )));
        };
        let next_staged = match entry.unstaged {
            Some(ChangeKind::Untracked) => Some(ChangeKind::Added),
            Some(kind) => Some(kind),
            None => entry.staged,
        };
        entry.staged = next_staged;
        entry.unstaged = None;
        Ok(())
    }

    fn unstage_file(&self, path: &Path) -> Result<(), BackendError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let Some(entry) = guard.changes.iter_mut().find(|c| c.path == path) else {
            return Err(BackendError::InvalidInput(format!(
                "file not found in demo index: {}",
                path.display()
            )));
        };
        if let Some(staged_kind) = entry.staged.take() {
            entry.unstaged = Some(match staged_kind {
                ChangeKind::Added => ChangeKind::Untracked,
                other => other,
            });
        }
        Ok(())
    }

    fn commit(&self, message: &str) -> Result<(), BackendError> {
        let trimmed = message.trim();
        if trimmed.is_empty() {
            return Err(BackendError::InvalidInput(
                "commit message must not be empty".to_owned(),
            ));
        }
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let staged_files: Vec<FileChange> = guard
            .changes
            .iter()
            .filter(|c| c.is_staged())
            .cloned()
            .collect();
        if staged_files.is_empty() {
            return Err(BackendError::InvalidInput(
                "no staged changes to commit".to_owned(),
            ));
        }

        let parent_oid = guard.head_oid.clone();
        guard.commit_count += 1;
        let new_oid = demo_head_hex(guard.commit_count + 0x1000);
        let (subject, body) = match trimmed.split_once('\n') {
            Some((s, b)) => (s.trim().to_owned(), b.trim().to_owned()),
            None => (trimmed.to_owned(), String::new()),
        };

        let mut committed_diffs = Vec::new();
        for file in &staged_files {
            let key = file.path.to_string_lossy().into_owned();
            if let Some(diff_pair) = guard.working_diffs.get(&key).cloned() {
                committed_diffs.push((key, diff_pair));
            }
        }
        for (path, diff_pair) in committed_diffs {
            guard
                .commit_diffs
                .insert((new_oid.clone(), path), diff_pair);
        }
        guard.commit_files.insert(new_oid.clone(), staged_files);

        let commit_count = guard.commit_count;
        guard.commits.insert(
            0,
            CommitSummary {
                oid: new_oid.clone(),
                parents: vec![parent_oid],
                author_name: "Demo User".to_owned(),
                author_email: "demo@githunk.dev".to_owned(),
                timestamp: 1_765_900_000 + (commit_count as i64) * 60,
                subject,
                body,
            },
        );
        guard.head_oid = new_oid.clone();
        let active_branch = guard.head_branch.clone();
        for r in &mut guard.refs {
            if r.kind == RefKind::LocalBranch && r.name == active_branch {
                r.target_oid = new_oid.clone();
                r.ahead += 1;
            }
        }

        for change in &mut guard.changes {
            change.staged = None;
        }
        guard
            .changes
            .retain(|c| c.staged.is_some() || c.unstaged.is_some());
        Ok(())
    }

    fn list_refs(&self) -> Result<Vec<RefInfo>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        Ok(guard.refs.clone())
    }

    fn list_stashes(&self) -> Result<Vec<StashEntry>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        Ok(guard.stashes.clone())
    }

    fn list_worktrees(&self) -> Result<Vec<WorkbenchWorktreeEntry>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        Ok(guard.worktrees.clone())
    }

    fn list_submodules(&self) -> Result<Vec<SubmoduleInfo>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        Ok(guard.submodules.clone())
    }

    fn list_commits(&self, limit: usize) -> Result<Vec<CommitSummary>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        Ok(guard.commits.iter().take(limit).cloned().collect())
    }

    fn file_diff(&self, path: &Path, _staged: bool) -> Result<FileDiffData, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let key = path.to_string_lossy().into_owned();
        let (old_content, new_content) = guard
            .working_diffs
            .get(&key)
            .cloned()
            .unwrap_or((None, Some(format!("// Preview for {key}\n"))));
        Ok(FileDiffData {
            path: key,
            old_content,
            new_content,
            is_binary: false,
        })
    }

    fn commit_changes(&self, oid: &str) -> Result<Vec<FileChange>, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        if let Some(files) = guard.commit_files.get(oid) {
            return Ok(files.clone());
        }
        Ok(vec![FileChange {
            path: PathBuf::from("README.md"),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        }])
    }

    fn commit_file_diff(&self, oid: &str, path: &Path) -> Result<FileDiffData, BackendError> {
        let guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let key = path.to_string_lossy().into_owned();
        let (old_content, new_content) = guard
            .commit_diffs
            .get(&(oid.to_owned(), key.clone()))
            .cloned()
            .unwrap_or_else(|| {
                (
                    Some(format!("// Previous version of {key}\n")),
                    Some(format!(
                        "// Updated in commit {}\n",
                        oid.chars().take(7).collect::<String>()
                    )),
                )
            });
        Ok(FileDiffData {
            path: key,
            old_content,
            new_content,
            is_binary: false,
        })
    }

    fn checkout_ref(&self, ref_name: &str) -> Result<(), BackendError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let Some(target) = guard
            .refs
            .iter()
            .find(|r| r.name == ref_name || r.full_name == ref_name)
            .cloned()
        else {
            return Err(BackendError::InvalidInput(format!(
                "ref not found in demo repo: {ref_name}"
            )));
        };
        guard.head_oid = target.target_oid.clone();
        guard.head_branch = target.name.clone();
        for r in &mut guard.refs {
            r.is_head = r.kind == RefKind::LocalBranch && r.name == target.name;
        }
        Ok(())
    }

    fn discard_file(&self, path: &Path) -> Result<(), BackendError> {
        let mut guard = self
            .state
            .lock()
            .map_err(|_| BackendError::Git("demo state lock poisoned".to_owned()))?;
        let Some(pos) = guard.changes.iter().position(|c| c.path == path) else {
            return Err(BackendError::InvalidInput(format!(
                "file not found in demo working tree: {}",
                path.display()
            )));
        };
        guard.changes[pos].unstaged = None;
        if guard.changes[pos].staged.is_none() {
            guard.changes.remove(pos);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_repo_supports_stage_unstage_commit_checkout_discard_and_reset() {
        let demo = DemoRepoBackend::new();
        let initial_head = demo.head_hex().unwrap().unwrap();
        assert_eq!(demo.list_changes().unwrap().len(), 5);
        assert_eq!(demo.list_commits(20).unwrap().len(), 8);
        assert!(!demo.list_refs().unwrap().is_empty());
        assert!(!demo.list_stashes().unwrap().is_empty());
        assert!(!demo.list_worktrees().unwrap().is_empty());
        assert!(!demo.list_submodules().unwrap().is_empty());

        let diff = demo
            .file_diff(Path::new("src/main.rs"), true)
            .expect("file diff");
        assert!(diff.old_content.is_some());
        assert!(diff.new_content.is_some());

        // Stage an untracked file and verify it becomes Added in staged.
        demo.stage_file(Path::new("docs/architecture.md")).unwrap();
        let doc = demo
            .list_changes()
            .unwrap()
            .into_iter()
            .find(|c| c.path == Path::new("docs/architecture.md"))
            .unwrap();
        assert_eq!(doc.staged, Some(ChangeKind::Added));
        assert_eq!(doc.unstaged, None);

        // Unstage src/main.rs and verify it moves to unstaged.
        demo.unstage_file(Path::new("src/main.rs")).unwrap();
        let main = demo
            .list_changes()
            .unwrap()
            .into_iter()
            .find(|c| c.path == Path::new("src/main.rs"))
            .unwrap();
        assert_eq!(main.staged, None);
        assert_eq!(main.unstaged, Some(ChangeKind::Modified));

        // Discard unstaged file.
        demo.discard_file(Path::new("scripts/legacy.sh")).unwrap();
        assert!(
            !demo
                .list_changes()
                .unwrap()
                .iter()
                .any(|c| c.path == Path::new("scripts/legacy.sh"))
        );

        // Commit staged changes advances HEAD and prepends commit to history.
        demo.commit("feat: demo commit").unwrap();
        assert_eq!(demo.commit_count(), 1);
        assert_ne!(demo.head_hex().unwrap().unwrap(), initial_head);
        assert_eq!(demo.list_commits(20).unwrap().len(), 9);
        assert_eq!(
            demo.list_commits(1).unwrap()[0].subject,
            "feat: demo commit"
        );

        // Checkout another local branch.
        demo.checkout_ref("feat/web-workbench").unwrap();
        assert_eq!(demo.head_hex().unwrap().as_deref(), Some(OID_C7));

        // Reset restores initial state.
        demo.reset();
        assert_eq!(demo.commit_count(), 0);
        assert_eq!(demo.head_hex().unwrap().unwrap(), initial_head);
        assert_eq!(demo.list_changes().unwrap().len(), 5);
        assert_eq!(demo.list_commits(20).unwrap().len(), 8);
    }

    #[test]
    fn demo_repo_supports_reset_commit_undo_and_redo() {
        let demo = DemoRepoBackend::new();
        let prev_head = demo.head_hex().unwrap().unwrap();

        // Initial state has src/main.rs (staged) and src/diff/renderer.rs (staged + unstaged).
        demo.commit("feat: test undo commit").unwrap();
        let committed_head = demo.head_hex().unwrap().unwrap();
        assert_ne!(committed_head, prev_head);
        assert_eq!(demo.list_commits(20).unwrap().len(), 9);
        assert!(
            !demo
                .list_changes()
                .unwrap()
                .iter()
                .any(|c| c.is_staged())
        );

        // Undo commit via soft reset restores HEAD, commit count, and staged files.
        demo.reset_commit(&prev_head, ResetMode::Soft).unwrap();
        assert_eq!(demo.head_hex().unwrap().as_deref(), Some(prev_head.as_str()));
        assert_eq!(demo.list_commits(20).unwrap().len(), 8);
        let changes_after_undo = demo.list_changes().unwrap();
        let main_file = changes_after_undo
            .iter()
            .find(|c| c.path == Path::new("src/main.rs"))
            .expect("src/main.rs restored");
        assert_eq!(main_file.staged, Some(ChangeKind::Modified));
        let renderer_file = changes_after_undo
            .iter()
            .find(|c| c.path == Path::new("src/diff/renderer.rs"))
            .expect("src/diff/renderer.rs preserved");
        assert_eq!(renderer_file.staged, Some(ChangeKind::Modified));
        assert_eq!(renderer_file.unstaged, Some(ChangeKind::Modified));

        // Redo commit via soft reset restores committed HEAD and clears staged entries.
        demo.reset_commit(&committed_head, ResetMode::Soft).unwrap();
        assert_eq!(
            demo.head_hex().unwrap().as_deref(),
            Some(committed_head.as_str())
        );
        assert_eq!(demo.list_commits(20).unwrap().len(), 9);
        assert!(
            !demo
                .list_changes()
                .unwrap()
                .iter()
                .any(|c| c.is_staged())
        );

        // Mixed reset unstages restored files; Hard reset clears all working tree changes.
        demo.reset_commit(&prev_head, ResetMode::Mixed).unwrap();
        assert!(
            !demo
                .list_changes()
                .unwrap()
                .iter()
                .any(|c| c.is_staged())
        );
        assert!(
            demo.list_changes()
                .unwrap()
                .iter()
                .any(|c| c.path == Path::new("src/main.rs") && c.unstaged == Some(ChangeKind::Modified))
        );

        demo.reset_commit(&prev_head, ResetMode::Hard).unwrap();
        assert!(demo.list_changes().unwrap().is_empty());

        // Unknown commit returns NotFound.
        assert!(matches!(
            demo.reset_commit("0000000000000000000000000000000000000000", ResetMode::Soft),
            Err(BackendError::NotFound(_))
        ));
    }
}
