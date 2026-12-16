use std::rc::Rc;
use std::sync::Arc;

use githunk_backend::{ActivityBackend, DemoRepoBackend, RepoBackend, ReviewLedgerStore};
use githunk_git_types::FileChange;
use githunk_platform::{NoopPlatformHost, PlatformHost};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, IntoElement, Render, SharedString, Window, div, rems};

type RefreshCallback = Rc<dyn Fn(&mut Context<WorkbenchView>)>;

/// Configuration injected into the cross-platform [`WorkbenchView`] by each
/// host application (`apps/desktop` or `apps/web`).
#[derive(Clone)]
pub struct WorkbenchConfig {
    pub title: SharedString,
    pub mode_label: SharedString,
    pub endpoint_label: Option<SharedString>,
    pub platform: Arc<dyn PlatformHost>,
    pub repo_backend: Option<Arc<dyn RepoBackend>>,
    pub activity_backend: Option<Arc<dyn ActivityBackend>>,
    pub ledger_store: Option<Arc<dyn ReviewLedgerStore>>,
}

impl Default for WorkbenchConfig {
    fn default() -> Self {
        Self {
            title: "GitHunk".into(),
            mode_label: "Web".into(),
            endpoint_label: None,
            platform: Arc::new(NoopPlatformHost),
            repo_backend: None,
            activity_backend: None,
            ledger_store: None,
        }
    }
}

/// Connection state displayed in the workbench header bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectionState {
    Disconnected,
    Connecting,
    Connected,
    Error(String),
}

/// Cross-platform, WASM-safe workbench view shared between `apps/web` and
/// `apps/desktop` remote-workspace previews.
pub struct WorkbenchView {
    config: WorkbenchConfig,
    demo_backend: Option<Arc<DemoRepoBackend>>,
    repo_loaded: bool,
    connection: ConnectionState,
    head_hex: Option<String>,
    changes: Vec<FileChange>,
    last_error: Option<String>,
    status_message: Option<String>,
    on_refresh: Option<RefreshCallback>,
}

impl WorkbenchView {
    pub fn new(config: WorkbenchConfig) -> Self {
        let repo_loaded = config.repo_backend.is_some();
        let connection = if repo_loaded {
            ConnectionState::Connected
        } else {
            ConnectionState::Disconnected
        };
        let mut view = Self {
            config,
            demo_backend: None,
            repo_loaded,
            connection,
            head_hex: None,
            changes: Vec::new(),
            last_error: None,
            status_message: None,
            on_refresh: None,
        };
        view.refresh_repo_state();
        view
    }

    /// Creates and activates an interactive in-memory demo repository inside
    /// the workbench without requiring a live server or URL parameters.
    pub fn load_demo_repository(&mut self) {
        let demo = Arc::new(DemoRepoBackend::new());
        self.demo_backend = Some(Arc::clone(&demo));
        self.repo_loaded = true;
        self.on_refresh = None;
        self.config.mode_label = "Demo".into();
        self.config.endpoint_label = Some("githunk/demo-playground".into());
        self.config.repo_backend = Some(demo);
        self.last_error = None;
        self.status_message = Some(
            "Demo repository created in memory — try Stage, Unstage, Commit Staged, or Reset Demo."
                .to_owned(),
        );
        self.refresh_repo_state();
    }

    /// Resets the active in-memory demo repository back to its initial state.
    pub fn reset_demo_repository(&mut self) {
        if let Some(demo) = self.demo_backend.clone() {
            demo.reset();
            self.last_error = None;
            self.status_message = Some("Demo repository reset to initial changes.".to_owned());
            self.refresh_repo_state();
        }
    }

    pub fn is_demo_mode(&self) -> bool {
        self.demo_backend.is_some()
    }

    pub fn has_loaded_repo(&self) -> bool {
        self.repo_loaded
    }

    pub fn set_connection_state(&mut self, state: ConnectionState) {
        self.connection = state;
    }

    pub fn set_repo_backend(&mut self, backend: Option<Arc<dyn RepoBackend>>) {
        self.demo_backend = None;
        self.repo_loaded = backend.is_some();
        self.connection = if self.repo_loaded {
            ConnectionState::Connected
        } else {
            ConnectionState::Disconnected
        };
        self.config.repo_backend = backend;
        self.refresh_repo_state();
    }

    pub fn set_status_message(&mut self, message: impl Into<String>) {
        self.status_message = Some(message.into());
    }

    pub fn set_endpoint_label(&mut self, label: Option<SharedString>) {
        self.config.endpoint_label = label;
    }

    /// Registers an optional async refresh callback (used by `apps/web` to
    /// trigger live WebSocket refreshes when the user clicks Refresh).
    pub fn set_on_refresh(&mut self, callback: impl Fn(&mut Context<Self>) + 'static) {
        self.on_refresh = Some(Rc::new(callback));
    }

    /// Applies a pre-fetched repository snapshot (used by async browser
    /// WebSocket clients in `apps/web`).
    pub fn apply_repo_snapshot(&mut self, head_hex: Option<String>, changes: Vec<FileChange>) {
        self.repo_loaded = true;
        self.head_hex = head_hex;
        self.changes = changes;
        self.last_error = None;
        self.connection = ConnectionState::Connected;
    }

    pub fn set_error(&mut self, error: impl Into<String>) {
        let msg = error.into();
        self.last_error = Some(msg.clone());
        self.connection = ConnectionState::Error(msg);
    }

    pub fn changes(&self) -> &[FileChange] {
        &self.changes
    }

    pub fn head_hex(&self) -> Option<&str> {
        self.head_hex.as_deref()
    }

    pub fn connection_state(&self) -> &ConnectionState {
        &self.connection
    }

    pub fn platform(&self) -> &dyn PlatformHost {
        self.config.platform.as_ref()
    }

    /// Synchronously pulls `HEAD` and working-tree changes from the active
    /// [`RepoBackend`] (used on native tests or fast in-memory backends).
    pub fn refresh_repo_state(&mut self) {
        let Some(backend) = self.config.repo_backend.clone() else {
            self.head_hex = None;
            self.changes.clear();
            return;
        };
        match backend.head_hex() {
            Ok(hex) => self.head_hex = hex,
            Err(err) => {
                self.last_error = Some(err.to_string());
                return;
            }
        }
        match backend.list_changes() {
            Ok(changes) => {
                self.changes = changes;
                self.last_error = None;
                self.connection = ConnectionState::Connected;
            }
            Err(err) => {
                self.last_error = Some(err.to_string());
            }
        }
    }

    fn render_header(&self, cx: &Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let conn_label = match &self.connection {
            ConnectionState::Disconnected => "Disconnected",
            ConnectionState::Connecting => "Connecting...",
            ConnectionState::Connected => "Connected",
            ConnectionState::Error(_) => "Error",
        };
        let head_short = self
            .head_hex
            .as_deref()
            .map(|h| h.chars().take(7).collect::<String>());
        let is_demo = self.is_demo_mode();
        let can_commit =
            self.config.repo_backend.is_some() && self.changes.iter().any(|c| c.is_staged());

        h_flex()
            .id("workbench-header")
            .h_11()
            .flex_shrink_0()
            .px_4()
            .items_center()
            .justify_between()
            .gap_3()
            .bg(colors.sidebar)
            .border_b_1()
            .border_color(colors.border)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(self.config.title.clone()),
                    )
                    .child(
                        Tag::secondary()
                            .small()
                            .child(self.config.mode_label.clone()),
                    )
                    .when_some(self.config.endpoint_label.clone(), |row, ep| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(ep),
                        )
                    }),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .when_some(head_short, |row, short| {
                        row.child(Tag::secondary().small().child(format!("HEAD {short}")))
                    })
                    .child(match &self.connection {
                        ConnectionState::Connected => Tag::primary().small().child(conn_label),
                        _ => Tag::secondary().small().child(conn_label),
                    })
                    .when(can_commit, |row| {
                        row.child(
                            Button::new("workbench-commit")
                                .primary()
                                .small()
                                .label("Commit Staged")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    if let Some(backend) = view.config.repo_backend.clone() {
                                        match backend.commit("chore: commit staged changes") {
                                            Ok(()) => {
                                                view.refresh_repo_state();
                                                view.set_status_message(
                                                    "Committed staged changes.",
                                                );
                                            }
                                            Err(err) => {
                                                view.last_error = Some(err.to_string());
                                            }
                                        }
                                        cx.notify();
                                    }
                                })),
                        )
                    })
                    .when(is_demo, |row| {
                        row.child(
                            Button::new("workbench-reset-demo")
                                .ghost()
                                .small()
                                .label("Reset Demo")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.reset_demo_repository();
                                    cx.notify();
                                })),
                        )
                    })
                    .when(!is_demo, |row| {
                        row.child(
                            Button::new("workbench-create-demo")
                                .ghost()
                                .small()
                                .label("Create Demo Repo")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.load_demo_repository();
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        Button::new("workbench-refresh")
                            .ghost()
                            .small()
                            .label("Refresh")
                            .on_click(cx.listener(|view, _, _, cx| {
                                if let Some(callback) = view.on_refresh.clone() {
                                    callback(cx);
                                } else {
                                    view.refresh_repo_state();
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_changes_panel(&self, cx: &Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let has_repo_source = self.repo_loaded || self.config.repo_backend.is_some();

        let body: AnyElement = if !has_repo_source {
            let (heading, subtitle) = if self.connection == ConnectionState::Connected {
                (
                    "No Repository Open",
                    "Connected to GitHunk Server. Create an in-memory demo repository below, or pass ?repo=<path> in the URL.",
                )
            } else {
                (
                    "Connect to a GitHunk Server",
                    "Run `cargo web --root <path>` to browse repositories, or create an in-memory demo repository below.",
                )
            };
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_3()
                .p_8()
                .child(
                    div()
                        .text_base()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(heading),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(colors.muted_foreground)
                        .child(subtitle),
                )
                .child(
                    Button::new("workbench-empty-create-demo")
                        .primary()
                        .small()
                        .label("Create Demo Repo")
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.load_demo_repository();
                            cx.notify();
                        })),
                )
                .into_any_element()
        } else if self.changes.is_empty() {
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .gap_2()
                .p_6()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .child("Working tree clean"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child("No staged, unstaged, or untracked changes."),
                )
                .when(self.is_demo_mode(), |col| {
                    col.child(
                        Button::new("workbench-clean-reset-demo")
                            .ghost()
                            .small()
                            .label("Reset Demo Changes")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.reset_demo_repository();
                                cx.notify();
                            })),
                    )
                })
                .into_any_element()
        } else {
            let has_sync_backend = self.config.repo_backend.is_some();
            v_flex()
                .id("workbench-changes-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_3()
                .gap_1()
                .children(self.changes.iter().enumerate().map(|(ix, change)| {
                    let path_text = change.path.display().to_string();
                    let status_text = change
                        .staged
                        .or(change.unstaged)
                        .map(|k| format!("{k:?}"))
                        .unwrap_or_else(|| "Unknown".to_owned());
                    let is_staged = change.is_staged();
                    let is_unstaged = change.is_unstaged();
                    let badge = match (is_staged, is_unstaged) {
                        (true, true) => "Staged + Unstaged",
                        (true, false) => "Staged",
                        (false, true) => "Unstaged",
                        (false, false) => "Other",
                    };
                    let path_for_stage = change.path.clone();
                    let path_for_unstage = change.path.clone();
                    h_flex()
                        .id(("workbench-change-row", ix))
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_3()
                        .py_1p5()
                        .rounded_sm()
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.background)
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .truncate()
                                .child(path_text),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .flex_shrink_0()
                                .child(Tag::secondary().small().child(badge))
                                .child(Tag::secondary().small().child(status_text))
                                .when(has_sync_backend && is_unstaged, |row| {
                                    row.child(
                                        Button::new(("workbench-stage", ix))
                                            .ghost()
                                            .small()
                                            .label("Stage")
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                if let Some(backend) =
                                                    view.config.repo_backend.clone()
                                                {
                                                    if let Err(err) =
                                                        backend.stage_file(&path_for_stage)
                                                    {
                                                        view.last_error = Some(err.to_string());
                                                    } else {
                                                        view.refresh_repo_state();
                                                    }
                                                    cx.notify();
                                                }
                                            })),
                                    )
                                })
                                .when(has_sync_backend && is_staged, |row| {
                                    row.child(
                                        Button::new(("workbench-unstage", ix))
                                            .ghost()
                                            .small()
                                            .label("Unstage")
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                if let Some(backend) =
                                                    view.config.repo_backend.clone()
                                                {
                                                    if let Err(err) =
                                                        backend.unstage_file(&path_for_unstage)
                                                    {
                                                        view.last_error = Some(err.to_string());
                                                    } else {
                                                        view.refresh_repo_state();
                                                    }
                                                    cx.notify();
                                                }
                                            })),
                                    )
                                }),
                        )
                }))
                .into_any_element()
        };

        v_flex()
            .h_full()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(body)
            .into_any_element()
    }
}

impl Render for WorkbenchView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        let header = self.render_header(cx);
        let main = self.render_changes_panel(cx);
        let banner_error = self.last_error.clone();
        let banner_status = self.status_message.clone();

        v_flex()
            .id("githunk-workbench")
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .bg(colors.background)
            .text_color(colors.foreground)
            .child(header)
            .when_some(banner_error, |col, err| {
                col.child(
                    div()
                        .px_4()
                        .py_2()
                        .text_xs()
                        .text_color(colors.danger)
                        .bg(colors.sidebar)
                        .border_b_1()
                        .border_color(colors.border)
                        .child(err),
                )
            })
            .when_some(banner_status, |col, msg| {
                col.child(
                    div()
                        .px_4()
                        .py_1p5()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .bg(colors.sidebar)
                        .border_b_1()
                        .border_color(colors.border)
                        .child(msg),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_stretch()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .child(
                        v_flex()
                            .w(rems(16.0))
                            .h_full()
                            .flex_shrink_0()
                            .p_3()
                            .gap_2()
                            .bg(colors.sidebar)
                            .border_r_1()
                            .border_color(colors.border)
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(colors.muted_foreground)
                                    .child("WORKSPACE"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(colors.foreground)
                                    .child(format!("Changes ({})", self.changes.len())),
                            )
                            .child(div().text_xs().text_color(colors.muted_foreground).child(
                                if self.config.activity_backend.is_some() {
                                    "Activity: Ready"
                                } else {
                                    "Activity: Offline"
                                },
                            ))
                            .child(div().text_xs().text_color(colors.muted_foreground).child(
                                if self.config.ledger_store.is_some() {
                                    "Reviews: Ready"
                                } else {
                                    "Reviews: Offline"
                                },
                            )),
                    )
                    .child(main),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use githunk_backend::BackendError;
    use githunk_git_types::{ChangeKind, RepoContext};
    use std::path::{Path, PathBuf};

    struct MockRepoBackend {
        context: RepoContext,
        changes: Vec<FileChange>,
    }

    impl RepoBackend for MockRepoBackend {
        fn context(&self) -> &RepoContext {
            &self.context
        }

        fn list_changes(&self) -> Result<Vec<FileChange>, BackendError> {
            Ok(self.changes.clone())
        }

        fn head_hex(&self) -> Result<Option<String>, BackendError> {
            Ok(Some("abcdef1234567890".to_owned()))
        }

        fn stage_file(&self, _path: &Path) -> Result<(), BackendError> {
            Ok(())
        }

        fn unstage_file(&self, _path: &Path) -> Result<(), BackendError> {
            Ok(())
        }

        fn commit(&self, _message: &str) -> Result<(), BackendError> {
            Ok(())
        }
    }

    #[test]
    fn workbench_loads_repo_state_from_backend() {
        let backend = Arc::new(MockRepoBackend {
            context: RepoContext {
                work_dir: PathBuf::from("/repo"),
                git_dir: PathBuf::from("/repo/.git"),
                common_dir: PathBuf::from("/repo/.git"),
                parent_stack: Vec::new(),
            },
            changes: vec![FileChange {
                path: PathBuf::from("src/main.rs"),
                old_path: None,
                staged: None,
                unstaged: Some(ChangeKind::Modified),
            }],
        });

        let view = WorkbenchView::new(WorkbenchConfig {
            repo_backend: Some(backend),
            ..Default::default()
        });
        assert_eq!(view.connection_state(), &ConnectionState::Connected);
        assert_eq!(view.head_hex(), Some("abcdef1234567890"));
        assert_eq!(view.changes().len(), 1);
    }

    #[test]
    fn workbench_creates_and_resets_demo_repository() {
        let mut view = WorkbenchView::new(WorkbenchConfig::default());
        assert!(!view.is_demo_mode());
        assert_eq!(view.connection_state(), &ConnectionState::Disconnected);

        view.load_demo_repository();
        assert!(view.is_demo_mode());
        assert_eq!(view.connection_state(), &ConnectionState::Connected);
        assert_eq!(view.changes().len(), 5);
        assert!(view.head_hex().is_some());

        view.reset_demo_repository();
        assert_eq!(view.changes().len(), 5);
    }

    #[test]
    fn connected_without_repo_does_not_mark_repo_loaded() {
        let mut view = WorkbenchView::new(WorkbenchConfig::default());
        view.set_connection_state(ConnectionState::Connected);
        assert!(!view.has_loaded_repo());

        view.apply_repo_snapshot(Some("1234567".to_owned()), Vec::new());
        assert!(view.has_loaded_repo());
    }
}
