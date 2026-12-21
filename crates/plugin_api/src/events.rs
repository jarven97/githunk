use std::ops::Range;
use std::path::PathBuf;

use githunk_core::RepoOrigin;
use serde::{Deserialize, Serialize};

/// Side of a diff hunk referenced by a line anchor or gutter annotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffLineSide {
    Original,
    Modified,
}

/// Line-range anchor within a diff file.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DiffAnchor {
    pub file_path: String,
    pub side: DiffLineSide,
    pub start_line: u32,
    pub end_line: u32,
}

/// Specification for an inline popover anchored to a diff line range.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffInlinePopoverSpec {
    pub plugin_id: String,
    pub popover_key: String,
    pub anchor: DiffAnchor,
}

/// High-level summary of the diff target currently inspected in the active tab.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActiveDiffTarget {
    WorkingTree,
    Commit {
        oid: String,
    },
    CommitRange {
        base_oid: String,
        target_oid: String,
        branch_name: Option<String>,
    },
}

/// Severity level for generic user-facing action notifications.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationLevel {
    Info,
    Success,
    Warning,
    Error,
}

/// Generic user-facing outcome notification emitted by any plugin or host
/// surface. Consumers (Toasts, OS notifications, audio cues, companion widgets)
/// react without knowing which plugin emitted the notification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionNotification {
    pub level: NotificationLevel,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(default)]
    pub silent: bool,
}

/// Generic workflow progress snapshot emitted by any plugin or host task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressSnapshot {
    pub id: String,
    pub completed: u32,
    pub total: u32,
}

/// High-level Git or workspace operation kind emitted with
/// [`WorkbenchEvent::GitOperationCompleted`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GitOperationKind {
    RepoOpened,
    PushSuccess,
    PullUpdated,
    BranchSwitched,
    WorktreeSwitched,
    SubmoduleEntered,
    StashSaved,
    StashPopped,
    TagCreated,
    HardResetCompleted,
    MergeSuccess,
    MergeConflict,
    ConflictResolved,
    RebaseSuccess,
    CherryPickSuccess,
    RevertSuccess,
    BisectMarked,
    BisectFound,
    OperationAborted,
    OperationFailed,
    TerminalCommandFinished,
}

/// Current repository alert state reported with [`WorkbenchEvent::WorkspaceRuntimeSync`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceAlertState {
    #[default]
    Normal,
    Conflict,
    Rebasing,
    Bisecting,
}

/// Per-day commit totals reported with [`WorkbenchEvent::ActivitySummaryUpdated`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityDaySummary {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub commits: u32,
    pub insertions: u64,
    pub deletions: u64,
}

/// Aggregated user commit activity summary broadcast to plugins.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivitySummarySnapshot {
    pub days: Vec<ActivityDaySummary>,
    pub early_bird_commits: u32,
    pub night_owl_commits: u32,
    pub max_weekly_repos: usize,
}

/// Read-only lifecycle and Git workflow events broadcast from the microkernel
/// to active plugins.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkbenchEvent {
    RepoOpened {
        origin: RepoOrigin,
        worktree_path: PathBuf,
    },
    TabActivated {
        origin: RepoOrigin,
        worktree_path: PathBuf,
        branch: Option<String>,
    },
    DiffTargetChanged {
        origin: RepoOrigin,
        worktree_path: PathBuf,
        target: ActiveDiffTarget,
    },
    DiffViewCleared,
    ActionNotified {
        notification: ActionNotification,
    },
    ProgressUpdated {
        progress: ProgressSnapshot,
    },
    ActivityDataInvalidated {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<String>,
    },
    Committed {
        origin: RepoOrigin,
        worktree_path: PathBuf,
        summary: String,
    },
    Pushed {
        origin: RepoOrigin,
        worktree_path: PathBuf,
    },
    Pulled {
        origin: RepoOrigin,
        worktree_path: PathBuf,
    },
    ConflictStateChanged {
        origin: RepoOrigin,
        worktree_path: PathBuf,
        has_conflicts: bool,
    },
    GitOperationCompleted {
        kind: GitOperationKind,
    },
    TypingPulse,
    ActivitySummaryUpdated {
        summary: ActivitySummarySnapshot,
    },
    WorkspaceRuntimeSync {
        window_width_bits: u32,
        window_height_bits: u32,
        rem_scale_bits: u32,
        is_busy: bool,
        busy_label: Option<String>,
        modal_open: bool,
        repo_name: Option<String>,
        alert_state: WorkspaceAlertState,
        conflict_count: usize,
        dirty_count: usize,
    },
    PluginSettingChanged {
        plugin_id: String,
        key: String,
        value: serde_json::Value,
    },
    PluginActivated {
        plugin_id: String,
    },
    PluginDeactivated {
        plugin_id: String,
    },
    BusyStateChanged {
        busy: bool,
        label: Option<String>,
    },
    AppFocusChanged {
        focused: bool,
    },
}

/// Inline decoration emitted by a plugin for commit messages or review text
/// (for example, `#123` / `!45` autolinks).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextDecoration {
    pub range: Range<usize>,
    pub label: String,
    pub url: Option<String>,
    pub command_id: Option<String>,
}

/// Severity badge for plugin-contributed diff gutter annotations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffAnnotationSeverity {
    Info,
    Hint,
    Warning,
    Error,
}

/// Line-level diff gutter annotation contributed by a plugin (e.g. Review
/// comments, AI Review, CI failure hints, Blame metadata, or test coverage).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffGutterAnnotation {
    pub plugin_id: String,
    pub file_path: String,
    pub line: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_line: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side: Option<DiffLineSide>,
    pub severity: DiffAnnotationSeverity,
    pub badge: String,
    pub tooltip: String,
    pub command_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub popover_key: Option<String>,
}

/// Lightweight ring buffer / bus recording recent workbench events for
/// observability and testing.
#[derive(Default)]
pub struct EventBus {
    history: Vec<WorkbenchEvent>,
    max_history: usize,
}

impl EventBus {
    pub fn new(max_history: usize) -> Self {
        Self {
            history: Vec::new(),
            max_history,
        }
    }

    pub fn record(&mut self, event: WorkbenchEvent) {
        if self.max_history == 0 {
            return;
        }
        if self.history.len() >= self.max_history {
            self.history.remove(0);
        }
        self.history.push(event);
    }

    pub fn recent(&self) -> &[WorkbenchEvent] {
        &self.history
    }

    pub fn clear(&mut self) {
        self.history.clear();
    }
}
