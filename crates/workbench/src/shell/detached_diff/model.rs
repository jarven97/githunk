use std::path::{Path, PathBuf};
use std::sync::Arc;

use githunk_core::{
    ChangeKind, CompareTransformOptions, FileChange, JsonErrorLocation, looks_like_json,
};
use githunk_ui::state::{Comparison, repo_tab::ActiveDiff};
use gpui_kit::{App, Entity, WindowHandle};

use super::{DetachedRepoDiffWindowView, ScratchCompareWindowView};

/// Plugin tab identifier used on non-desktop (WASM/Web) hosts where native
/// secondary OS windows are unavailable.
pub const COMPARE_TAB_PLUGIN_ID: &str = "compare";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CompareLanguage {
    #[default]
    Auto,
    Json,
    Rust,
    TypeScript,
    Yaml,
    Toml,
    Markdown,
    Plain,
}

impl CompareLanguage {
    pub const ALL: &'static [Self] = &[
        Self::Auto,
        Self::Json,
        Self::Rust,
        Self::TypeScript,
        Self::Yaml,
        Self::Toml,
        Self::Markdown,
        Self::Plain,
    ];

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|&l| l == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Json => "JSON",
            Self::Rust => "Rust",
            Self::TypeScript => "TS",
            Self::Yaml => "YAML",
            Self::Toml => "TOML",
            Self::Markdown => "Markdown",
            Self::Plain => "Plain",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Auto | Self::Plain => "txt",
            Self::Json => "json",
            Self::Rust => "rs",
            Self::TypeScript => "ts",
            Self::Yaml => "yaml",
            Self::Toml => "toml",
            Self::Markdown => "md",
        }
    }

    pub fn syntax_lang(self) -> &'static str {
        match self {
            Self::Auto | Self::Plain => "plain",
            Self::Json => "json",
            Self::Rust => "rust",
            Self::TypeScript => "typescript",
            Self::Yaml => "yaml",
            Self::Toml => "toml",
            Self::Markdown => "markdown",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScratchViewState {
    #[default]
    Edit,
    Diff,
}

#[derive(Clone, Debug)]
pub struct ScratchSession {
    pub id: u64,
    pub title: String,
    pub left_label: String,
    pub right_label: String,
    pub left_text: String,
    pub right_text: String,
    pub language: CompareLanguage,
    pub options: CompareTransformOptions,
    pub view_state: ScratchViewState,
    pub diff_patch: Arc<String>,
    pub added: u32,
    pub removed: u32,
    pub left_json_error: Option<JsonErrorLocation>,
    pub right_json_error: Option<JsonErrorLocation>,
    pub identical: bool,
    pub dirty_generation: u64,
    pub computed_generation: u64,
}

impl ScratchSession {
    pub fn new(id: u64, title: String, left_label: String, right_label: String) -> Self {
        Self {
            id,
            title,
            left_label,
            right_label,
            left_text: String::new(),
            right_text: String::new(),
            language: CompareLanguage::Auto,
            options: CompareTransformOptions::default(),
            view_state: ScratchViewState::Edit,
            diff_patch: Arc::new(String::new()),
            added: 0,
            removed: 0,
            left_json_error: None,
            right_json_error: None,
            identical: true,
            dirty_generation: 0,
            computed_generation: 0,
        }
    }

    pub fn effective_is_json(&self) -> bool {
        self.language == CompareLanguage::Json
            || self.options.format_json
            || (self.language == CompareLanguage::Auto
                && (looks_like_json(None, &self.left_text)
                    || looks_like_json(None, &self.right_text)))
    }

    pub fn effective_filename(&self) -> String {
        if self.language != CompareLanguage::Auto {
            return format!("compare.{}", self.language.extension());
        }
        for label in [&self.left_label, &self.right_label] {
            let p = Path::new(label);
            if p.extension().is_some()
                && let Some(name) = p.file_name()
            {
                return name.to_string_lossy().into_owned();
            }
        }
        if looks_like_json(None, &self.left_text) || looks_like_json(None, &self.right_text) {
            "compare.json".to_owned()
        } else {
            "compare.txt".to_owned()
        }
    }

    pub fn effective_syntax_lang(&self) -> String {
        if self.language != CompareLanguage::Auto {
            return self.language.syntax_lang().to_owned();
        }
        let filename = self.effective_filename();
        githunk_ui::ui::detect_language(Path::new(&filename)).unwrap_or_else(|| "plain".to_owned())
    }

    pub fn mark_dirty(&mut self) {
        self.dirty_generation = self.dirty_generation.wrapping_add(1);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetachedRepoFileKind {
    WorkingTreeUnstaged,
    WorkingTreeStaged,
    Commit,
    Comparison,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DetachedRepoContext {
    WorkingTree,
    Commit { oid: [u8; 20], short_sha: String },
    Comparison { comparison: Comparison, label: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetachedRepoFileEntry {
    pub path: PathBuf,
    pub old_path: Option<PathBuf>,
    pub kind: DetachedRepoFileKind,
    pub status: ChangeKind,
    pub is_selected: bool,
}

#[derive(Clone, Debug)]
pub struct DetachedRepoSnapshot {
    pub tab_id: u64,
    pub repo_name: String,
    pub worktree: PathBuf,
    pub context: DetachedRepoContext,
    pub target: Option<ActiveDiff>,
    pub path: Option<PathBuf>,
    pub old_path: Option<PathBuf>,
    pub is_working_tree: bool,
    pub has_change: bool,
    pub change_is_staged: bool,
    pub added: u32,
    pub removed: u32,
    pub patch: Arc<String>,
    pub full_patch: Arc<String>,
    pub raw_changes: Vec<FileChange>,
    pub submodules: Vec<String>,
    pub in_conflict: bool,
    pub files: Vec<DetachedRepoFileEntry>,
    pub active_file_index: Option<usize>,
    pub busy: bool,
    pub error: Option<String>,
    pub loading: bool,
}

impl DetachedRepoSnapshot {
    pub fn is_json_candidate(&self) -> bool {
        let Some(path) = self.path.as_deref() else {
            return false;
        };
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase());
        matches!(
            ext.as_deref(),
            Some("json" | "jsonc" | "geojson" | "ipynb" | "webmanifest")
        )
    }

    pub fn preferred_patch(&self) -> &str {
        if !self.full_patch.is_empty() {
            self.full_patch.as_str()
        } else {
            self.patch.as_str()
        }
    }

    pub fn context_badge(&self) -> String {
        match &self.context {
            DetachedRepoContext::WorkingTree => t!("diff.context_working_tree").to_string(),
            DetachedRepoContext::Commit { short_sha, .. } => short_sha.clone(),
            DetachedRepoContext::Comparison { label, .. } => label.clone(),
        }
    }
}

pub struct DetachedRepoWindowSlot {
    pub id: u64,
    pub tab_id: u64,
    pub handle: WindowHandle<gpui_kit::base::Root>,
    pub view: Entity<DetachedRepoDiffWindowView>,
}

/// Manages all independent secondary windows:
/// - **Scratch Compare**: strictly single-instance (launched from Status Bar or Command Palette).
/// - **Repository Diff**: multi-instance, fully isolated snapshots (launched from DiffViewer Pop-Out).
pub struct DetachedDiffState {
    pub scratch_window: Option<WindowHandle<gpui_kit::base::Root>>,
    pub scratch_view: Option<Entity<ScratchCompareWindowView>>,
    pub scratch_web_tab_open: bool,
    pub repo_windows: Vec<DetachedRepoWindowSlot>,
    pub next_repo_window_id: u64,
}

impl Default for DetachedDiffState {
    fn default() -> Self {
        Self::new()
    }
}

impl DetachedDiffState {
    pub fn new() -> Self {
        Self {
            scratch_window: None,
            scratch_view: None,
            scratch_web_tab_open: false,
            repo_windows: Vec::new(),
            next_repo_window_id: 1,
        }
    }

    pub fn allocate_repo_window_id(&mut self) -> u64 {
        let id = self.next_repo_window_id;
        self.next_repo_window_id = self.next_repo_window_id.wrapping_add(1).max(1);
        id
    }

    pub fn is_scratch_desktop_alive(&self, cx: &App) -> bool {
        self.scratch_window
            .is_some_and(|handle| cx.windows().contains(&handle.into()))
    }

    pub fn is_scratch_open(&self, cx: &App) -> bool {
        self.is_scratch_desktop_alive(cx) || self.scratch_web_tab_open
    }

    pub fn clear_scratch(&mut self) {
        self.scratch_window = None;
        self.scratch_view = None;
        self.scratch_web_tab_open = false;
    }

    pub fn prune_dead_repo_windows(&mut self, cx: &App) {
        let live = cx.windows();
        self.repo_windows
            .retain(|slot| live.contains(&slot.handle.into()));
    }

    pub fn has_any_repo_window(&self, cx: &App) -> bool {
        let live = cx.windows();
        self.repo_windows
            .iter()
            .any(|slot| live.contains(&slot.handle.into()))
    }

    pub fn live_repo_window_count(&self, cx: &App) -> usize {
        let live = cx.windows();
        self.repo_windows
            .iter()
            .filter(|slot| live.contains(&slot.handle.into()))
            .count()
    }

    pub fn repo_window(&self, window_id: u64) -> Option<&DetachedRepoWindowSlot> {
        self.repo_windows.iter().find(|slot| slot.id == window_id)
    }

    pub fn remove_repo_window(&mut self, window_id: u64) -> Option<DetachedRepoWindowSlot> {
        let pos = self
            .repo_windows
            .iter()
            .position(|slot| slot.id == window_id)?;
        Some(self.repo_windows.remove(pos))
    }
}
