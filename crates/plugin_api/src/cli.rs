use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::{App, Window};
use serde::{Deserialize, Serialize};

use crate::{PluginContext, ServiceKey};

/// Static metadata describing a CLI subcommand contributed by a plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CliCommandSpec {
    /// Canonical subcommand name (e.g. `"show"`, `"blame"`, `"log"`, `"ws"`).
    pub name: &'static str,
    /// Optional short aliases (e.g. `&["workspace"]`).
    pub aliases: &'static [&'static str],
    /// Single-line summary shown in top-level `githunk --help`.
    pub summary: &'static str,
    /// Usage synopsis shown in `githunk <cmd> --help`.
    pub usage: &'static str,
    /// Example invocations shown in `githunk <cmd> --help`.
    pub examples: &'static [&'static str],
}

impl CliCommandSpec {
    /// Returns `true` if `token` matches either [`Self::name`] or any entry in [`Self::aliases`].
    pub fn matches(&self, token: &str) -> bool {
        self.name == token || self.aliases.contains(&token)
    }
}

/// Serializable CLI subcommand invocation forwarded from the terminal CLI
/// (either directly on cold start or over IPC to a running instance).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CliInvocation {
    /// Canonical subcommand name (or alias) invoked by the user.
    pub command: String,
    /// Raw arguments following the subcommand name.
    pub args: Vec<String>,
    /// Working directory of the terminal that invoked the CLI.
    pub cwd: PathBuf,
}

/// Outcome returned by a [`CliCommandHandler`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CliOutcome {
    Handled {
        exit_code: i32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stdout: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stderr: Option<String>,
    },
    Failed {
        exit_code: i32,
        message: String,
    },
}

impl CliOutcome {
    pub fn ok() -> Self {
        Self::Handled {
            exit_code: 0,
            stdout: None,
            stderr: None,
        }
    }

    pub fn ok_with_stdout(stdout: impl Into<String>) -> Self {
        Self::Handled {
            exit_code: 0,
            stdout: Some(stdout.into()),
            stderr: None,
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self::Failed {
            exit_code: 1,
            message: message.into(),
        }
    }

    pub fn error_with_code(exit_code: i32, message: impl Into<String>) -> Self {
        Self::Failed {
            exit_code,
            message: message.into(),
        }
    }

    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Handled { exit_code: 0, .. })
    }

    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Handled { exit_code, .. } | Self::Failed { exit_code, .. } => *exit_code,
        }
    }
}

/// Handler callback invoked when a registered CLI subcommand is dispatched.
pub type CliCommandHandler =
    Rc<dyn Fn(&CliInvocation, PluginContext, &mut Window, &mut App) -> CliOutcome>;

struct CliCommandEntry {
    owner: &'static str,
    is_runtime: bool,
    spec: CliCommandSpec,
    handler: CliCommandHandler,
}

/// Host-provided 1-to-many registry of CLI subcommands and their handlers,
/// exposed through [`crate::ServiceRegistry`] via [`CliCommandServiceKey`].
#[derive(Default)]
pub struct CliCommandRegistry {
    entries: RefCell<Vec<CliCommandEntry>>,
}

impl CliCommandRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a static CLI subcommand (survives disable/re-enable and
    /// supports [`crate::ActivationPolicy::OnCliCommand`] lazy activation).
    pub(crate) fn register(
        &self,
        owner: &'static str,
        spec: CliCommandSpec,
        handler: CliCommandHandler,
    ) {
        self.insert(owner, false, spec, handler);
    }

    /// Registers a runtime CLI subcommand (automatically reclaimed on deactivate).
    pub(crate) fn register_runtime(
        &self,
        owner: &'static str,
        spec: CliCommandSpec,
        handler: CliCommandHandler,
    ) {
        self.insert(owner, true, spec, handler);
    }

    fn insert(
        &self,
        owner: &'static str,
        is_runtime: bool,
        spec: CliCommandSpec,
        handler: CliCommandHandler,
    ) {
        let mut entries = self.entries.borrow_mut();
        if let Some(existing) = entries.iter_mut().find(|e| e.spec.name == spec.name) {
            if existing.owner != owner {
                log::warn!(
                    "plugin '{owner}' attempted to overwrite CLI command '{}' owned by '{}'",
                    spec.name,
                    existing.owner
                );
                return;
            }
            existing.is_runtime = is_runtime;
            existing.spec = spec;
            existing.handler = handler;
        } else {
            if let Some(conflict) = entries.iter().find(|e| {
                e.owner != owner && spec.aliases.iter().any(|alias| e.spec.matches(alias))
            }) {
                log::warn!(
                    "plugin '{owner}' CLI command '{}' alias collides with '{}' owned by '{}'",
                    spec.name,
                    conflict.spec.name,
                    conflict.owner
                );
                return;
            }
            entries.push(CliCommandEntry {
                owner,
                is_runtime,
                spec,
                handler,
            });
        }
    }

    /// Removes runtime CLI subcommands owned by `owner`.
    pub(crate) fn unregister_runtime_by_owner(&self, owner: &str) -> usize {
        let mut entries = self.entries.borrow_mut();
        let before = entries.len();
        entries.retain(|e| !(e.owner == owner && e.is_runtime));
        before - entries.len()
    }

    /// Removes all CLI subcommands (static and runtime) owned by `owner`.
    pub(crate) fn unregister_all_by_owner(&self, owner: &str) -> usize {
        let mut entries = self.entries.borrow_mut();
        let before = entries.len();
        entries.retain(|e| e.owner != owner);
        before - entries.len()
    }

    pub fn all(&self) -> Vec<CliCommandSpec> {
        self.entries.borrow().iter().map(|e| e.spec).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.borrow().is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.borrow().len()
    }

    /// Resolves a subcommand name or alias to its registered [`CliCommandSpec`].
    pub fn resolve(&self, token: &str) -> Option<CliCommandSpec> {
        self.entries
            .borrow()
            .iter()
            .find(|e| e.spec.matches(token))
            .map(|e| e.spec)
    }

    /// Resolves a subcommand name or alias to its canonical name.
    pub fn canonical_name(&self, token: &str) -> Option<&'static str> {
        self.resolve(token).map(|spec| spec.name)
    }

    /// Resolves a subcommand name or alias to `(owner, spec, handler)`.
    pub fn resolve_handler(
        &self,
        token: &str,
    ) -> Option<(&'static str, CliCommandSpec, CliCommandHandler)> {
        self.entries
            .borrow()
            .iter()
            .find(|e| e.spec.matches(token))
            .map(|e| (e.owner, e.spec, Rc::clone(&e.handler)))
    }
}

/// [`ServiceKey`] for discovering the host's [`CliCommandRegistry`].
pub struct CliCommandServiceKey;
impl ServiceKey for CliCommandServiceKey {
    type Service = CliCommandRegistry;
}

/// Read-only workspace descriptor returned by [`ShellNavigator::list_workspaces`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceSummary {
    pub id: String,
    pub name: String,
    pub repo_count: usize,
}

/// Controlled navigation API exposed on [`crate::PluginContext::nav`] so plugins
/// (including CLI subcommand handlers) can drive `AppShell` navigation without
/// depending on `githunk-workbench` internals.
pub trait ShellNavigator {
    /// Opens one or more local repository paths in workbench tabs.
    fn open_repositories(&self, paths: Vec<PathBuf>, cx: &mut App);

    /// Opens `repo_path` and reveals the commit referenced by `rev` (40-char SHA,
    /// short SHA, branch/tag name, or revspec such as `HEAD`).
    fn open_and_reveal_commit(
        &self,
        repo_path: PathBuf,
        rev: String,
        cx: &mut App,
    ) -> Result<(), String>;

    /// Opens `repo_path`, selects `rel_path`, and opens the blame view (optionally
    /// targeting 1-based `line`).
    fn open_file_blame(
        &self,
        repo_path: PathBuf,
        rel_path: String,
        line: Option<usize>,
        cx: &mut App,
    ) -> Result<(), String>;

    /// Opens `repo_path`, selects `rel_path`, and opens the file history view.
    fn open_file_history(
        &self,
        repo_path: PathBuf,
        rel_path: String,
        cx: &mut App,
    ) -> Result<(), String>;

    /// Opens `repo_path`, previews `rel_path`, and optionally moves the code
    /// cursor to 1-based `line`.
    fn open_repo_file_at(
        &self,
        _repo_path: PathBuf,
        _rel_path: String,
        _line: Option<usize>,
        _cx: &mut App,
    ) -> Result<(), String> {
        Err("file navigation is not available in this context".into())
    }

    /// Opens all repositories belonging to the workspace matching `id_or_name`.
    fn open_workspace(&self, id_or_name: &str, cx: &mut App) -> Result<(), String>;

    /// Lists all configured workspaces in display order.
    fn list_workspaces(&self, cx: &App) -> Vec<WorkspaceSummary>;

    /// Opens the Settings tab focused on the page with `page_id` (e.g. `"pet"`).
    fn open_settings_page(&self, _page_id: &str, _cx: &mut App) {}

    /// Dispatches a plugin command ID via the host shell's deferred queue.
    fn execute_command(&self, _command_id: &str, _cx: &mut App) {}

    /// Persists the current [`crate::PluginSettingsStore`] snapshot to disk and notifies the shell.
    fn persist_plugin_settings(&self, _cx: &mut App) {}

    /// Enables or disables a toggleable plugin at runtime, persisting the
    /// preference and running its `on_activate` / `on_deactivate` hook.
    fn set_plugin_enabled(&self, _plugin_id: &'static str, _enabled: bool, _cx: &mut App) {}

    /// Mounts a plugin-contributed view directly into the active repository's center pane.
    fn open_center_view(&self, _view_id: String, _render: CenterViewRenderFn, _cx: &mut App) {}

    /// Mounts a plugin-contributed view into the active repository's center pane
    /// alongside an optional companion right-side Inspector view.
    fn open_center_view_with_inspector(
        &self,
        view_id: String,
        render: CenterViewRenderFn,
        inspector: Option<CenterViewRenderFn>,
        cx: &mut App,
    ) {
        let _ = inspector;
        self.open_center_view(view_id, render, cx);
    }

    /// Closes the active plugin center view (when `view_id` is `None` or matches the active id).
    fn close_center_view(&self, _view_id: Option<&str>, _cx: &mut App) {}

    /// Triggers a refresh of the currently active repository tab (if any).
    fn refresh_active_repository(&self, _cx: &mut App) {}

    /// Switches to the Hub workspaces view.
    fn open_hub(&self, _cx: &mut App) {}

    /// Switches to the Hub and activates the plugin [`crate::ViewSlot::NavigationPage`]
    /// matching `view_id` (e.g. `"forge.accounts"`).
    fn open_hub_navigation_view(&self, _view_id: &'static str, _cx: &mut App) {}

    /// Opens `repo_path` and filters its commit graph by the given author emails.
    fn open_repo_and_filter_author(
        &self,
        _repo_path: PathBuf,
        _emails: Vec<String>,
        _cx: &mut App,
    ) {
    }

    /// Opens or activates the repository tab identified by `repo_id` (and
    /// optional `submodule_path`), returning `(tab_id, has_history)`.
    fn open_repo_for_target(
        &self,
        _repo_id: &str,
        _submodule_path: Option<&str>,
        _cx: &mut App,
    ) -> Option<(u64, bool)> {
        None
    }

    /// Renders all currently visible plugin views registered for `slot`.
    fn render_views_for_slot(
        &self,
        _slot: crate::ViewSlot,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Vec<gpui_kit::AnyElement> {
        Vec::new()
    }

    /// Broadcasts a [`crate::WorkbenchEvent`] through the workbench plugin host.
    fn emit_event(&self, _event: crate::WorkbenchEvent, _cx: &mut App) {}
}

/// Callback rendering a plugin-contributed view inside the main center pane.
pub type CenterViewRenderFn =
    std::rc::Rc<dyn Fn(&mut gpui_kit::Window, &mut App) -> gpui_kit::AnyElement>;

/// Service wrapper exposing [`ShellNavigator`] through [`crate::ServiceRegistry`].
pub struct SharedShellNavigator(pub std::rc::Rc<dyn ShellNavigator>);

/// [`crate::ServiceKey`] for retrieving [`SharedShellNavigator`] from [`crate::ServiceRegistry`].
pub struct ShellNavigatorKey;

impl crate::ServiceKey for ShellNavigatorKey {
    type Service = SharedShellNavigator;
}

/// No-op [`ShellNavigator`] implementation for unit tests and headless contexts.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopShellNavigator;

impl ShellNavigator for NoopShellNavigator {
    fn open_repositories(&self, _paths: Vec<PathBuf>, _cx: &mut App) {}

    fn open_and_reveal_commit(
        &self,
        _repo_path: PathBuf,
        _rev: String,
        _cx: &mut App,
    ) -> Result<(), String> {
        Err("navigation is not available in this context".into())
    }

    fn open_file_blame(
        &self,
        _repo_path: PathBuf,
        _rel_path: String,
        _line: Option<usize>,
        _cx: &mut App,
    ) -> Result<(), String> {
        Err("navigation is not available in this context".into())
    }

    fn open_file_history(
        &self,
        _repo_path: PathBuf,
        _rel_path: String,
        _cx: &mut App,
    ) -> Result<(), String> {
        Err("navigation is not available in this context".into())
    }

    fn open_workspace(&self, _id_or_name: &str, _cx: &mut App) -> Result<(), String> {
        Err("navigation is not available in this context".into())
    }

    fn list_workspaces(&self, _cx: &App) -> Vec<WorkspaceSummary> {
        Vec::new()
    }
}
