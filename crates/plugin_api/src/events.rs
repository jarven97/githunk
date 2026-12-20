use std::ops::Range;
use std::path::PathBuf;

use githunk_git_types::RepoOrigin;
use serde::{Deserialize, Serialize};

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

/// Line-level diff gutter annotation contributed by a plugin (e.g. AI Review,
/// CI failure hints, Blame metadata, or test coverage).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffGutterAnnotation {
    pub plugin_id: String,
    pub file_path: String,
    pub line: u32,
    pub severity: DiffAnnotationSeverity,
    pub badge: String,
    pub tooltip: String,
    pub command_id: Option<String>,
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
