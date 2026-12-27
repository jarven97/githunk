use super::*;

pub use githunk_ui::types::{
    AppTabId, BottomPanelTab, CommitGraphColumn, CommitHistoryAction, DragInsertSide,
    SIDEBAR_COLLAPSE_THRESHOLD, SIDEBAR_DEFAULT_WIDTH, SIDEBAR_MAX_WIDTH, SettingsSection,
};

pub(crate) const ACTIVITY_PLUGIN_TAB: AppTabId =
    AppTabId::plugin(githunk_shell_services::ACTIVITY_PLUGIN_ID);

pub(crate) fn is_terminal_bottom_tab(tab: &BottomPanelTab) -> bool {
    tab.is(githunk_shell_services::TERMINAL_PLUGIN_ID)
}

pub(crate) fn repo_log_bottom_tab() -> BottomPanelTab {
    BottomPanelTab::new(githunk_shell_services::LOG_PANEL_REPO_LOG_TAB_ID)
}

pub(crate) fn reflog_bottom_tab() -> BottomPanelTab {
    BottomPanelTab::new(githunk_shell_services::LOG_PANEL_REFLOG_TAB_ID)
}

pub(crate) fn app_log_bottom_tab() -> BottomPanelTab {
    BottomPanelTab::new(githunk_shell_services::LOG_PANEL_APP_LOG_TAB_ID)
}

pub(crate) fn is_log_panel_tab(tab: &BottomPanelTab) -> bool {
    matches!(
        tab.id(),
        githunk_shell_services::LOG_PANEL_REPO_LOG_TAB_ID
            | githunk_shell_services::LOG_PANEL_REFLOG_TAB_ID
            | githunk_shell_services::LOG_PANEL_APP_LOG_TAB_ID
    )
}

pub type CommitFileTreeRevision = (
    u64,
    u64,
    Option<[u8; 20]>,
    Option<Comparison>,
    usize,
    u64,
    ui::FileTreeView,
);
pub type FileTreeRevision = (u64, u64, PathBuf, u64, ui::FileTreeView, bool);

pub struct AppTab {
    pub id: AppTabId,
    pub repository: Option<Entity<RepoTab>>,
}

pub use githunk_ui::ui::toolbar::{
    BranchSwitcherComboboxState, BranchSwitcherItem, RepoSwitcherComboboxState, RepoSwitcherItem,
    branch_switcher_items,
};

pub fn repository_tab_label_for_path(path: &Path, duplicate_names: &HashSet<String>) -> String {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    if !duplicate_names.contains(&name) {
        return name;
    }
    path.parent().and_then(Path::file_name).map_or_else(
        || path.display().to_string(),
        |parent| {
            let parent = parent.to_string_lossy();
            format!("{name} ({parent})")
        },
    )
}

#[cfg(any(test, feature = "test-support"))]
pub fn repository_tab_label(repository: &RepoTab, duplicate_names: &HashSet<String>) -> String {
    repository_tab_label_for_path(&repository.root_repo_path, duplicate_names)
}

impl AppTab {
    pub fn hub() -> Self {
        Self {
            id: AppTabId::Hub,
            repository: None,
        }
    }

    pub fn settings() -> Self {
        Self {
            id: AppTabId::Settings,
            repository: None,
        }
    }

    pub fn plugin(id: &'static str) -> Self {
        Self {
            id: AppTabId::plugin(id),
            repository: None,
        }
    }

    pub fn repository(id: u64, repository: Entity<RepoTab>) -> Self {
        Self {
            id: AppTabId::Repository(id),
            repository: Some(repository),
        }
    }
}

pub struct BranchGroupingRuleInput {
    pub id: String,
    pub pattern: Entity<InputState>,
}

impl BranchGroupingRuleInput {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn pattern(&self) -> &Entity<InputState> {
        &self.pattern
    }
}

pub const DIFF_STATE_CACHE_CAPACITY: usize = 3;
pub const COMPARISON_DIFF_CACHE_CAPACITY: usize = 2;
