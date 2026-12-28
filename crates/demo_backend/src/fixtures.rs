use std::collections::HashMap;
use std::path::PathBuf;

use githunk_core::{
    ChangeKind, CommitSummary, FileChange, RefInfo, RefKind, StashEntry, SubmoduleInfo,
};

use super::{DemoRepoState, DemoWorkspaceState, DemoWorktreeState};

pub(super) const MAIN_WORKTREE_PATH: &str = "/demo/githunk-playground";
pub(super) const MAIN_GIT_DIR: &str = "/demo/githunk-playground/.git";
pub(super) const LINKED_WORKTREE_PATH: &str = "/demo/githunk-playground/.worktrees/web-ui";
pub(super) const LINKED_WORKTREE_GIT_DIR: &str = "/demo/githunk-playground/.git/worktrees/web-ui";
pub(super) const SUBMODULE_REL_PATH: &str = "third_party/gpui-kit";
pub(super) const SUBMODULE_WORK_DIR: &str = "/demo/githunk-playground/third_party/gpui-kit";
pub(super) const SUBMODULE_GIT_DIR: &str =
    "/demo/githunk-playground/.git/modules/third_party/gpui-kit";

const OID_C8: &str = "a1b2c3d4e5f60718293a4b5c6d7e8f9012345678";
pub(super) const OID_C7: &str = "b2c3d4e5f60718293a4b5c6d7e8f901234567890";
const OID_C6: &str = "c3d4e5f60718293a4b5c6d7e8f901234567890ab";
pub(super) const OID_C5: &str = "d4e5f60718293a4b5c6d7e8f901234567890abcd";
const OID_C4: &str = "e5f60718293a4b5c6d7e8f901234567890abcdef";
const OID_C3: &str = "f60718293a4b5c6d7e8f901234567890abcdef01";
const OID_C2: &str = "0718293a4b5c6d7e8f901234567890abcdef0123";
const OID_C1: &str = "18293a4b5c6d7e8f901234567890abcdef012345";

pub(super) const SUB_OID_3: &str = "11223344556677889900aabbccddeeff00112233";
pub(super) const SUB_OID_2: &str = "223344556677889900aabbccddeeff0011223344";
const SUB_OID_1: &str = "3344556677889900aabbccddeeff001122334455";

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

fn initial_linked_worktree_changes() -> Vec<FileChange> {
    vec![
        FileChange {
            path: PathBuf::from("crates/diff/src/overview.rs"),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        },
        FileChange {
            path: PathBuf::from("crates/ui/src/sidebar.rs"),
            old_path: None,
            staged: None,
            unstaged: Some(ChangeKind::Modified),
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
            body: "Unifies the 3-column workbench layout across desktop and WebAssembly."
                .to_owned(),
        },
        CommitSummary {
            oid: OID_C7.to_owned(),
            parents: vec![OID_C5.to_owned()],
            author_name: "Jarven".to_owned(),
            author_email: "jarven@githunk.dev".to_owned(),
            timestamp: 1_765_890_000,
            subject: "feat(workbench): add multi-lane commit graph and diff viewer".to_owned(),
            body: "Renders colored graph lanes via githunk-core and side-by-side line numbers."
                .to_owned(),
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
            body: "Prevents wasm-bindgen recursive closure invocation when closing stale sockets."
                .to_owned(),
        },
        CommitSummary {
            oid: OID_C4.to_owned(),
            parents: vec![OID_C3.to_owned()],
            author_name: "Bob Lin".to_owned(),
            author_email: "bob@githunk.dev".to_owned(),
            timestamp: 1_765_780_000,
            subject: "chore(release): tag v0.1.0 multi-app workspace".to_owned(),
            body: "Cuts the initial workspace split for desktop, server, and web crates."
                .to_owned(),
        },
        CommitSummary {
            oid: OID_C3.to_owned(),
            parents: vec![OID_C2.to_owned()],
            author_name: "Alice Chen".to_owned(),
            author_email: "alice@githunk.dev".to_owned(),
            timestamp: 1_765_720_000,
            subject: "feat(server): add DiscoverRepos and bearer token auth".to_owned(),
            body: "Scans --root for Git repositories and verifies session cookies on /ws."
                .to_owned(),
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

fn initial_linked_worktree_diffs() -> HashMap<String, (Option<String>, Option<String>)> {
    let mut map = HashMap::new();
    map.insert(
        "crates/diff/src/overview.rs".to_owned(),
        (
            Some("const DIFF_OVERVIEW_MARKER_OPACITY: f32 = 0.4;\n".to_owned()),
            Some("const DIFF_OVERVIEW_MARKER_OPACITY: f32 = 0.25;\n".to_owned()),
        ),
    );
    map.insert(
        "crates/ui/src/sidebar.rs".to_owned(),
        (
            Some("pub const HOVER_OPEN_DELAY_MS: u64 = 100;\n".to_owned()),
            Some("pub const HOVER_OPEN_DELAY_MS: u64 = 300;\n".to_owned()),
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
            path: PathBuf::from("crates/core/src/diff.rs"),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        }],
    );
    map.insert(
        OID_C5.to_owned(),
        vec![FileChange {
            path: PathBuf::from("plugins/remote/client/src/wasm.rs"),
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
        (OID_C5.to_owned(), "plugins/remote/client/src/wasm.rs".to_owned()),
        (
            Some("impl Drop for WebSocketRpcClient {\n    fn drop(&mut self) {\n        let _ = self.ws.close();\n    }\n}\n".to_owned()),
            Some("impl Drop for WebSocketRpcClient {\n    fn drop(&mut self) {\n        detach_ws_handlers(&self.ws);\n        let _ = self.ws.close();\n    }\n}\n".to_owned()),
        ),
    );
    map
}

fn initial_playground_repo() -> DemoRepoState {
    DemoRepoState {
        common_dir: PathBuf::from(MAIN_GIT_DIR),
        commit_count: 0,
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
        submodules: vec![SubmoduleInfo {
            name: SUBMODULE_REL_PATH.to_owned(),
            path: SUBMODULE_REL_PATH.to_owned(),
            head_oid: Some(SUB_OID_3.to_owned()),
            status: "clean".to_owned(),
        }],
        commits: initial_commits(),
        detached_commits: HashMap::new(),
        commit_files: initial_commit_files(),
        commit_diffs: initial_commit_diffs(),
        worktrees: vec![
            DemoWorktreeState {
                path: PathBuf::from(MAIN_WORKTREE_PATH),
                git_dir: PathBuf::from(MAIN_GIT_DIR),
                is_main: true,
                head_branch: Some("main".to_owned()),
                head_oid: OID_C8.to_owned(),
                changes: initial_changes(),
                working_diffs: initial_working_diffs(),
            },
            DemoWorktreeState {
                path: PathBuf::from(LINKED_WORKTREE_PATH),
                git_dir: PathBuf::from(LINKED_WORKTREE_GIT_DIR),
                is_main: false,
                head_branch: Some("feat/web-workbench".to_owned()),
                head_oid: OID_C7.to_owned(),
                changes: initial_linked_worktree_changes(),
                working_diffs: initial_linked_worktree_diffs(),
            },
        ],
    }
}

fn initial_submodule_repo() -> DemoRepoState {
    let mut commit_files = HashMap::new();
    commit_files.insert(
        SUB_OID_3.to_owned(),
        vec![FileChange {
            path: PathBuf::from("crates/base/src/scrollbar.rs"),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        }],
    );
    commit_files.insert(
        SUB_OID_2.to_owned(),
        vec![FileChange {
            path: PathBuf::from("crates/component/src/theme/mod.rs"),
            old_path: None,
            staged: Some(ChangeKind::Modified),
            unstaged: None,
        }],
    );

    let mut commit_diffs = HashMap::new();
    commit_diffs.insert(
        (
            SUB_OID_3.to_owned(),
            "crates/base/src/scrollbar.rs".to_owned(),
        ),
        (
            Some("const SCROLLBAR_IDLE: Duration = Duration::from_secs(2);\n".to_owned()),
            Some("const SCROLLBAR_IDLE: Duration = Duration::from_millis(700);\n".to_owned()),
        ),
    );

    let mut working_diffs = HashMap::new();
    working_diffs.insert(
        "crates/component/src/title_bar.rs".to_owned(),
        (
            Some("pub const TITLE_BAR_HEIGHT: f32 = 34.0;\n".to_owned()),
            Some("pub const TITLE_BAR_HEIGHT: f32 = 36.0;\n".to_owned()),
        ),
    );

    DemoRepoState {
        common_dir: PathBuf::from(SUBMODULE_GIT_DIR),
        commit_count: 0,
        refs: vec![
            RefInfo {
                name: "main".to_owned(),
                full_name: "refs/heads/main".to_owned(),
                kind: RefKind::LocalBranch,
                target_oid: SUB_OID_3.to_owned(),
                is_head: true,
                upstream: Some("origin/main".to_owned()),
                ahead: 1,
                behind: 0,
            },
            RefInfo {
                name: "feat/scrollbar-motion".to_owned(),
                full_name: "refs/heads/feat/scrollbar-motion".to_owned(),
                kind: RefKind::LocalBranch,
                target_oid: SUB_OID_2.to_owned(),
                is_head: false,
                upstream: None,
                ahead: 0,
                behind: 0,
            },
            RefInfo {
                name: "origin/main".to_owned(),
                full_name: "refs/remotes/origin/main".to_owned(),
                kind: RefKind::RemoteBranch,
                target_oid: SUB_OID_2.to_owned(),
                is_head: false,
                upstream: None,
                ahead: 0,
                behind: 0,
            },
            RefInfo {
                name: "v0.4.0".to_owned(),
                full_name: "refs/tags/v0.4.0".to_owned(),
                kind: RefKind::Tag,
                target_oid: SUB_OID_1.to_owned(),
                is_head: false,
                upstream: None,
                ahead: 0,
                behind: 0,
            },
        ],
        stashes: Vec::new(),
        submodules: Vec::new(),
        commits: vec![
            CommitSummary {
                oid: SUB_OID_3.to_owned(),
                parents: vec![SUB_OID_2.to_owned()],
                author_name: "Jarven".to_owned(),
                author_email: "jarven@githunk.dev".to_owned(),
                timestamp: 1_765_880_000,
                subject: "feat(scrollbar): tune idle and fade-out motion".to_owned(),
                body: "Exposes ScrollbarMotion builders so host apps can tune auto-hide timing."
                    .to_owned(),
            },
            CommitSummary {
                oid: SUB_OID_2.to_owned(),
                parents: vec![SUB_OID_1.to_owned()],
                author_name: "Alice Chen".to_owned(),
                author_email: "alice@githunk.dev".to_owned(),
                timestamp: 1_765_820_000,
                subject: "feat(theme): project semantic tokens onto gpui_base::Theme".to_owned(),
                body: "Keeps scrollbar, resizable handles, and tooltip motion in sync.".to_owned(),
            },
            CommitSummary {
                oid: SUB_OID_1.to_owned(),
                parents: Vec::new(),
                author_name: "Jarven".to_owned(),
                author_email: "jarven@githunk.dev".to_owned(),
                timestamp: 1_765_700_000,
                subject: "chore(release): gpui-kit v0.4.0 submodule baseline".to_owned(),
                body: "Initial gpui-kit submodule commit referenced by githunk-playground."
                    .to_owned(),
            },
        ],
        detached_commits: HashMap::new(),
        commit_files,
        commit_diffs,
        worktrees: vec![DemoWorktreeState {
            path: PathBuf::from(SUBMODULE_WORK_DIR),
            git_dir: PathBuf::from(SUBMODULE_GIT_DIR),
            is_main: true,
            head_branch: Some("main".to_owned()),
            head_oid: SUB_OID_3.to_owned(),
            changes: vec![FileChange {
                path: PathBuf::from("crates/component/src/title_bar.rs"),
                old_path: None,
                staged: None,
                unstaged: Some(ChangeKind::Modified),
            }],
            working_diffs,
        }],
    }
}

pub(super) fn initial_workspace() -> DemoWorkspaceState {
    DemoWorkspaceState {
        playground: initial_playground_repo(),
        submodule: initial_submodule_repo(),
    }
}

pub(super) fn demo_head_hex(commit_count: u64) -> String {
    format!("{commit_count:040x}")
}
