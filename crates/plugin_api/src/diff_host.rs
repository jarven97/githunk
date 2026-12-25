use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_backend::BackendRouter;
use githunk_core::{RepoContext, RepoOrigin};
use githunk_platform::AppHost;
use gpui_kit::App;

use crate::{ActiveDiffTarget, DiffSide, ServiceKey, WorkbenchEvent};

/// Generic read-only snapshot of an open repository tab's active diff target.
#[derive(Clone, Debug)]
pub struct ActiveDiffContext {
    pub repo_id: String,
    pub repo_name: String,
    pub submodule_path: Option<String>,
    pub work_dir: PathBuf,
    pub common_dir: PathBuf,
    pub origin: RepoOrigin,
    pub target: ActiveDiffTarget,
    pub total_files: u32,
    pub target_author: Option<(String, String)>,
    pub repo_context: Option<RepoContext>,
    pub use_mailmap: bool,
}

/// Resolved repository display and workspace metadata for a `repo_id`.
#[derive(Clone, Debug)]
pub struct ResolvedRepoInfo {
    pub display_name: String,
    pub work_dir: Option<PathBuf>,
    pub origin: RepoOrigin,
    pub workspace_id: Option<String>,
    pub workspace_name: Option<String>,
}

/// Snapshot of a branch tip and repository refs needed for branch-level diff operations.
#[derive(Clone, Debug)]
pub struct BranchRefInfo {
    pub tab_id: u64,
    pub worktree: PathBuf,
    pub generation: u64,
    pub repo_context: RepoContext,
    pub branches: Vec<String>,
    pub remote_branches: Vec<String>,
    pub branch_tips: Vec<(String, [u8; 20])>,
    pub tip: [u8; 20],
    pub branch_ref: String,
}

/// Shared persisted diff-view preferences synchronized between local diffs
/// and plugin-hosted review views (such as PR Review).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiffViewPreferences {
    pub mode: githunk_diff::DiffMode,
    pub full_context: bool,
    pub inline_unit: Option<githunk_diff::DiffInlineUnit>,
    pub multi_file: bool,
}

impl Default for DiffViewPreferences {
    fn default() -> Self {
        Self {
            mode: githunk_diff::DiffMode::Split,
            full_context: false,
            inline_unit: Some(githunk_diff::DiffInlineUnit::Word),
            multi_file: false,
        }
    }
}

/// Generic diff/code-view host capability exposed by the workbench shell via
/// [`crate::ServiceRegistry`] so diff-aware plugins (Code Review, AI Review,
/// Coverage, Blame extensions) can inspect active diff targets, capture code
/// excerpts, and drive diff navigation without plugin-specific workbench glue.
pub trait WorkbenchDiffHost {
    fn active_diff_context(&self, cx: &App) -> Option<ActiveDiffContext>;

    fn open_diff_contexts(&self, cx: &App) -> Vec<ActiveDiffContext>;

    fn resolve_repo_info(
        &self,
        repo_id: &str,
        submodule_path: Option<&str>,
        cx: &App,
    ) -> ResolvedRepoInfo;

    fn active_workspace_info(&self, cx: &App) -> Option<(String, String)>;

    fn workspace_name(&self, workspace_id: &str, cx: &App) -> Option<String>;

    fn active_code_file_path(&self, cx: &App) -> Option<String>;

    fn normalize_diff_range(
        &self,
        path: &str,
        side: DiffSide,
        start_line: usize,
        end_line: usize,
        cx: &App,
    ) -> (DiffSide, usize, usize);

    fn capture_active_diff_excerpt(
        &self,
        path: &str,
        side: Option<&str>,
        start_line: Option<u32>,
        end_line: Option<u32>,
        cx: &App,
    ) -> Option<String>;

    fn branch_ref_info(&self, branch_name: &str, cx: &App) -> Option<BranchRefInfo>;

    fn is_tab_current(&self, tab_id: u64, worktree: &Path, generation: u64, cx: &App) -> bool;

    fn select_diff_file(&self, path: PathBuf, is_comparison: bool, cx: &mut App);

    fn scroll_and_focus_code_line(
        &self,
        path: &str,
        side: DiffSide,
        line: usize,
        cx: &mut App,
    ) -> bool;

    fn set_code_cursor(&self, path: &str, side: DiffSide, line: usize, cx: &mut App);

    fn clear_diff_selection(&self, cx: &mut App);

    fn open_commit_target(&self, oid: [u8; 20], cx: &mut App);

    fn open_commit_pair_target(&self, base: [u8; 20], target: [u8; 20], cx: &mut App);

    fn show_tab_notice(&self, message: String, cx: &mut App);

    fn emit_event(&self, event: WorkbenchEvent, cx: &mut App);

    fn notify_shell(&self, cx: &mut App);

    /// Returns whether replacing lines directly in `rel_path` in the active
    /// local working tree is supported on this host/origin.
    fn can_edit_working_tree_file(&self, _rel_path: &str, _cx: &App) -> bool {
        false
    }

    /// Safely replaces 1-based inclusive `start_line..=end_line` in `rel_path`
    /// inside the active local working tree after verifying `expected_lines`.
    fn apply_working_tree_line_replacement(
        &self,
        _rel_path: &str,
        _start_line: usize,
        _end_line: usize,
        _expected_lines: &[String],
        _replacement: &str,
        _cx: &mut App,
    ) -> Result<(), String> {
        Err("Applying suggestions to the working tree is not supported here.".to_owned())
    }

    fn host(&self) -> Arc<dyn AppHost>;

    fn router(&self) -> Rc<dyn BackendRouter>;

    fn diff_view_preferences(&self, _cx: &App) -> DiffViewPreferences {
        DiffViewPreferences::default()
    }

    fn set_diff_view_preferences(&self, _prefs: DiffViewPreferences, _cx: &mut App) {}
}

/// Service registry key exposing the workbench-provided [`WorkbenchDiffHost`].
pub struct WorkbenchDiffHostKey;

impl ServiceKey for WorkbenchDiffHostKey {
    type Service = dyn WorkbenchDiffHost;
}
