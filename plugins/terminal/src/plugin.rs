//! Microkernel [`WorkbenchPlugin`] adapter for the cross-platform integrated
//! terminal module.
//!
//! Host applications (`apps/desktop`, `apps/web`) inject their platform
//! [`TerminalBackendFactory`] via [`TerminalPlugin::with_backend_factory`],
//! which `TerminalPlugin::on_activate` registers under [`TerminalBackendKey`] in
//! `ServiceRegistry`.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use githunk_plugin_api::{
    ActivationPolicy, ActivePluginRegistrar, CloseBlocker, CloseGuard, CloseGuardBackgroundTask,
    CloseGuardScope, CommandMarker, CommandProvider, CommandSpec, KeybindingContext,
    KeybindingSpec, LocalizedText, PluginContext, PluginError, PluginManifest, PluginReadContext,
    PluginRegistrar, PluginShortcutSpec, ViewContribution, ViewSlot, WorkbenchDiffHostKey,
    WorkbenchEvent, WorkbenchPlugin,
};
use githunk_shell_services::HostTerminalExecutorKey;
use gpui_kit::assets::IconName;
use gpui_kit::{App, Window};

use crate::backend::{TerminalBackendFactory, TerminalBackendKey};
use crate::runtime::TerminalRuntimeController;

pub struct TerminalToggleCommand;
impl CommandMarker for TerminalToggleCommand {
    const ID: &'static str = "terminal.toggle";
}

pub struct TerminalNewSessionCommand;
impl CommandMarker for TerminalNewSessionCommand {
    const ID: &'static str = "terminal.new_session";
}

pub struct TerminalCloseCommand;
impl CommandMarker for TerminalCloseCommand {
    const ID: &'static str = "terminal.close";
}

pub struct TerminalPrevSessionCommand;
impl CommandMarker for TerminalPrevSessionCommand {
    const ID: &'static str = "terminal.prev_session";
}

pub struct TerminalNextSessionCommand;
impl CommandMarker for TerminalNextSessionCommand {
    const ID: &'static str = "terminal.next_session";
}

pub struct TerminalSplitRightCommand;
impl CommandMarker for TerminalSplitRightCommand {
    const ID: &'static str = "terminal.split_right";
}

pub struct TerminalSplitDownCommand;
impl CommandMarker for TerminalSplitDownCommand {
    const ID: &'static str = "terminal.split_down";
}

pub struct TerminalOpenInRepoCommand;
impl CommandMarker for TerminalOpenInRepoCommand {
    const ID: &'static str = "terminal.open_in_repo";
}

pub struct TerminalSendActiveFileCommand;
impl CommandMarker for TerminalSendActiveFileCommand {
    const ID: &'static str = "terminal.send_active_file_path";
}

fn resolve_terminal_dir(ctx: &PluginContext) -> PathBuf {
    ctx.active_repo
        .as_ref()
        .map(|repo| repo.worktree_path.clone())
        .or_else(|| ctx.host.home_dir())
        .or_else(|| ctx.host.default_export_dir())
        .unwrap_or_else(|| PathBuf::from("."))
}

struct TerminalCommandProvider {
    runtime: Rc<TerminalRuntimeController>,
}

impl CommandProvider for TerminalCommandProvider {
    fn commands(&self, _ctx: &PluginReadContext<'_>) -> Vec<CommandSpec> {
        let cat_terminal = rust_i18n::t!("command_palette.category.terminal").into_owned();
        let toggle_kb = KeybindingSpec::new("ctrl-`", KeybindingContext::Global);
        let new_kb = KeybindingSpec::new("ctrl-shift-`", KeybindingContext::Global);
        let prev_kb = KeybindingSpec::new("ctrl-pageup", KeybindingContext::Global);
        let next_kb = KeybindingSpec::new("ctrl-pagedown", KeybindingContext::Global);
        vec![
            CommandSpec::for_marker::<TerminalToggleCommand>(
                cat_terminal.clone(),
                rust_i18n::t!("command_palette.action.open_terminal").into_owned(),
                IconName::SquareTerminal,
            )
            .with_default_keybinding(toggle_kb)
            .with_mru_key("terminal.open")
            .with_keywords(vec![
                "open".into(),
                "show".into(),
                "toggle".into(),
                "terminal".into(),
                "shell".into(),
                "pty".into(),
                "打开".into(),
                "终端".into(),
            ]),
            CommandSpec::for_marker::<TerminalNewSessionCommand>(
                cat_terminal.clone(),
                rust_i18n::t!("command_palette.action.new_terminal").into_owned(),
                IconName::Plus,
            )
            .with_default_keybinding(new_kb)
            .with_mru_key("terminal.new")
            .with_keywords(vec![
                "open".into(),
                "new".into(),
                "create".into(),
                "terminal".into(),
                "shell".into(),
                "session".into(),
                "新建".into(),
                "终端".into(),
                "新建终端".into(),
            ]),
            CommandSpec::for_marker::<TerminalCloseCommand>(
                cat_terminal.clone(),
                rust_i18n::t!("command_palette.action.close_terminal").into_owned(),
                IconName::Close,
            )
            .with_mru_key("terminal.close")
            .with_keywords(vec![
                "close".into(),
                "kill".into(),
                "terminal".into(),
                "shell".into(),
                "关闭".into(),
                "终端".into(),
            ]),
            CommandSpec::for_marker::<TerminalPrevSessionCommand>(
                cat_terminal.clone(),
                rust_i18n::t!("command_palette.action.prev_terminal").into_owned(),
                IconName::ChevronLeft,
            )
            .with_default_keybinding(prev_kb)
            .with_keywords(vec![
                "previous".into(),
                "prev".into(),
                "switch".into(),
                "terminal".into(),
                "tab".into(),
                "上一个".into(),
                "终端".into(),
            ]),
            CommandSpec::for_marker::<TerminalNextSessionCommand>(
                cat_terminal.clone(),
                rust_i18n::t!("command_palette.action.next_terminal").into_owned(),
                IconName::ChevronRight,
            )
            .with_default_keybinding(next_kb)
            .with_keywords(vec![
                "next".into(),
                "switch".into(),
                "terminal".into(),
                "tab".into(),
                "下一个".into(),
                "终端".into(),
            ]),
            CommandSpec::for_marker::<TerminalSplitRightCommand>(
                cat_terminal.clone(),
                rust_i18n::t!("command_palette.action.split_terminal_right").into_owned(),
                IconName::Columns2,
            )
            .with_keywords(vec![
                "split".into(),
                "right".into(),
                "pane".into(),
                "terminal".into(),
                "分屏".into(),
                "向右".into(),
            ]),
            CommandSpec::for_marker::<TerminalSplitDownCommand>(
                cat_terminal.clone(),
                rust_i18n::t!("command_palette.action.split_terminal_down").into_owned(),
                IconName::Rows2,
            )
            .with_keywords(vec![
                "split".into(),
                "down".into(),
                "pane".into(),
                "terminal".into(),
                "分屏".into(),
                "向下".into(),
            ]),
            CommandSpec::for_marker::<TerminalOpenInRepoCommand>(
                cat_terminal.clone(),
                rust_i18n::t!("command_palette.action.open_repo_in_terminal").into_owned(),
                IconName::FolderOpen,
            )
            .with_keywords(vec![
                "repo".into(),
                "repository".into(),
                "open".into(),
                "terminal".into(),
                "仓库".into(),
                "终端".into(),
            ]),
            CommandSpec::for_marker::<TerminalSendActiveFileCommand>(
                cat_terminal,
                rust_i18n::t!("command_palette.action.send_active_file_to_terminal").into_owned(),
                IconName::FileCode,
            )
            .with_keywords(vec![
                "send".into(),
                "file".into(),
                "path".into(),
                "terminal".into(),
                "发送".into(),
                "路径".into(),
            ]),
        ]
    }

    fn execute(
        &self,
        command_id: &str,
        ctx: PluginContext,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some(panel_nav) = ctx
            .services
            .get::<githunk_shell_services::BuiltinPanelNavigatorKey>()
        else {
            return false;
        };
        match command_id {
            "terminal.open" => {
                panel_nav.0.open_bottom_panel_tab(TerminalPlugin::ID, cx);
                true
            }
            TerminalToggleCommand::ID => {
                panel_nav.0.toggle_bottom_panel_tab(TerminalPlugin::ID, cx);
                true
            }
            TerminalNewSessionCommand::ID => {
                let dir = ctx
                    .active_repo
                    .as_ref()
                    .map(|repo| repo.worktree_path.clone())
                    .or_else(|| ctx.host.home_dir())
                    .or_else(|| ctx.host.default_export_dir())
                    .unwrap_or_else(|| PathBuf::from("."));
                panel_nav.0.open_bottom_panel_tab(TerminalPlugin::ID, cx);
                let runtime = Rc::clone(&self.runtime);
                let win_handle = window.window_handle();
                cx.defer(move |cx| {
                    let _ = win_handle.update(cx, |_, window, cx| {
                        runtime.add_session_in_last_scope(dir, window, cx);
                    });
                });
                true
            }
            TerminalCloseCommand::ID => {
                if !self.runtime.close_active_session_if_multiple(window, cx) {
                    panel_nav
                        .0
                        .close_bottom_panel_if_tab(TerminalPlugin::ID, cx);
                }
                true
            }
            TerminalPrevSessionCommand::ID => {
                self.runtime
                    .select_adjacent_session_in_last_scope(-1, window, cx)
            }
            TerminalNextSessionCommand::ID => {
                self.runtime
                    .select_adjacent_session_in_last_scope(1, window, cx)
            }
            TerminalSplitRightCommand::ID => {
                let dir = resolve_terminal_dir(&ctx);
                panel_nav.0.open_bottom_panel_tab(TerminalPlugin::ID, cx);
                let runtime = Rc::clone(&self.runtime);
                let win_handle = window.window_handle();
                cx.defer(move |cx| {
                    let _ = win_handle.update(cx, |_, window, cx| {
                        runtime.split_active_in_last_scope(
                            crate::split_layout::SplitAxis::Horizontal,
                            dir,
                            window,
                            cx,
                        );
                    });
                });
                true
            }
            TerminalSplitDownCommand::ID => {
                let dir = resolve_terminal_dir(&ctx);
                panel_nav.0.open_bottom_panel_tab(TerminalPlugin::ID, cx);
                let runtime = Rc::clone(&self.runtime);
                let win_handle = window.window_handle();
                cx.defer(move |cx| {
                    let _ = win_handle.update(cx, |_, window, cx| {
                        runtime.split_active_in_last_scope(
                            crate::split_layout::SplitAxis::Vertical,
                            dir,
                            window,
                            cx,
                        );
                    });
                });
                true
            }
            TerminalOpenInRepoCommand::ID => {
                let dir = resolve_terminal_dir(&ctx);
                panel_nav.0.open_bottom_panel_tab(TerminalPlugin::ID, cx);
                let runtime = Rc::clone(&self.runtime);
                let win_handle = window.window_handle();
                cx.defer(move |cx| {
                    let _ = win_handle.update(cx, |_, window, cx| {
                        runtime.add_session_in_last_scope(dir, window, cx);
                    });
                });
                true
            }
            TerminalSendActiveFileCommand::ID => {
                let dir = resolve_terminal_dir(&ctx);
                let active_path = ctx
                    .service::<WorkbenchDiffHostKey>()
                    .and_then(|diff| diff.active_code_file_path(cx))
                    .map(PathBuf::from)
                    .unwrap_or_else(|| dir.clone());
                let escaped = format!("{} ", crate::settings::shell_escape_path(&active_path));
                panel_nav.0.open_bottom_panel_tab(TerminalPlugin::ID, cx);
                let runtime = Rc::clone(&self.runtime);
                let win_handle = window.window_handle();
                cx.defer(move |cx| {
                    let _ = win_handle.update(cx, |_, window, cx| {
                        runtime.send_text_to_active_in_last_scope(escaped, false, dir, window, cx);
                    });
                });
                true
            }
            _ => false,
        }
    }
}

fn format_terminal_close_blocker(commands: Vec<String>) -> Option<CloseBlocker> {
    if commands.is_empty() {
        return None;
    }
    let count = commands.len();
    let cmds = commands.join(", ");
    let is_zh = rust_i18n::locale().to_ascii_lowercase().starts_with("zh");
    let message = if is_zh {
        format!("有 {count} 个终端任务正在运行：{cmds}")
    } else {
        format!("{count} terminal task(s) still running: {cmds}")
    };
    Some(CloseBlocker {
        source_id: TerminalPlugin::ID.to_owned(),
        message,
    })
}

struct TerminalCloseGuard {
    runtime: Rc<TerminalRuntimeController>,
}

impl CloseGuard for TerminalCloseGuard {
    fn check(&self, scope: &CloseGuardScope, cx: &App) -> Vec<CloseBlocker> {
        let commands = if let Some(has_repo) = scope.closing_bottom_panel_has_repo {
            self.runtime.running_commands_for_scope(has_repo, cx)
        } else {
            let tab_ids: HashSet<u64> = scope.closing_tab_ids.iter().copied().collect();
            self.runtime
                .running_commands_sync_for_tabs(&tab_ids, scope.closing_all, cx)
        };
        format_terminal_close_blocker(commands)
            .into_iter()
            .collect()
    }

    fn prepare_async_check(
        &self,
        scope: &CloseGuardScope,
        cx: &App,
    ) -> Option<CloseGuardBackgroundTask> {
        let shell_pids = if let Some(has_repo) = scope.closing_bottom_panel_has_repo {
            self.runtime.shell_pids_for_scope(has_repo, cx)
        } else {
            let tab_ids: HashSet<u64> = scope.closing_tab_ids.iter().copied().collect();
            self.runtime
                .shell_pids_for_tabs(&tab_ids, scope.closing_all, cx)
        };
        if shell_pids.is_empty() {
            return None;
        }
        let pid_inspector = self.runtime.pid_inspector()?;
        Some(Box::new(move || {
            let commands = pid_inspector(&shell_pids);
            format_terminal_close_blocker(commands)
                .into_iter()
                .collect()
        }))
    }
}

/// Built-in [`WorkbenchPlugin`] for the integrated terminal panel.
#[derive(Default)]
pub struct TerminalPlugin {
    backend_factory: Option<Rc<dyn TerminalBackendFactory>>,
    runtime: RefCell<Option<Rc<TerminalRuntimeController>>>,
}

impl TerminalPlugin {
    pub const ID: &'static str = "terminal";

    pub fn new() -> Self {
        Self {
            backend_factory: None,
            runtime: RefCell::new(None),
        }
    }

    /// Configures the host-provided [`TerminalBackendFactory`] registered under
    /// [`TerminalBackendKey`] when this plugin activates.
    pub fn with_backend_factory(mut self, factory: Rc<dyn TerminalBackendFactory>) -> Self {
        self.backend_factory = Some(factory);
        self
    }
}

impl WorkbenchPlugin for TerminalPlugin {
    fn id(&self) -> &'static str {
        Self::ID
    }

    fn display_name(&self) -> String {
        "Integrated Terminal".to_owned()
    }

    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: Self::ID,
            display_name: "Integrated Terminal",
            version: env!("CARGO_PKG_VERSION"),
            dependencies: &[],
            activation: ActivationPolicy::Startup,
            toggleable: true,
        }
    }

    fn set_locale(&self, locale: &str) {
        crate::set_locale(locale);
    }

    fn on_mount(
        &self,
        registrar: &mut PluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        registrar.register_settings_section(crate::settings::terminal_settings_section());
        Ok(())
    }

    fn on_activate(
        &self,
        registrar: &mut ActivePluginRegistrar<'_>,
        _cx: &mut App,
    ) -> Result<(), PluginError> {
        if let Some(factory) = &self.backend_factory {
            registrar.provide_service::<TerminalBackendKey>(Rc::clone(factory));
        }
        let runtime = Rc::new(TerminalRuntimeController::new(
            self.backend_factory.clone(),
            registrar.services(),
            Some(registrar.settings().read_only()),
        ));
        *self.runtime.borrow_mut() = Some(Rc::clone(&runtime));
        registrar.register_close_guard(Rc::new(TerminalCloseGuard {
            runtime: Rc::clone(&runtime),
        }));
        let runtime_for_render = Rc::clone(&runtime);
        let runtime_for_activate = Rc::clone(&runtime);
        let runtime_for_commands = Rc::clone(&runtime);
        #[cfg(any(test, feature = "test-support"))]
        registrar.provide_service::<crate::runtime::TerminalTestServiceKey>(
            runtime as Rc<dyn crate::runtime::TerminalTestService>,
        );
        registrar.register_view(
            ViewContribution::new(
                Self::ID,
                ViewSlot::BottomPanelTab,
                rust_i18n::t!("terminal.tab_title").into_owned(),
                IconName::Terminal,
                Rc::new(move |ctx, _window, cx| {
                    let dir = runtime_for_render
                        .last_scope()
                        .as_ref()
                        .map(|(_, dir)| dir.clone())
                        .or_else(|| {
                            ctx.active_repo
                                .as_ref()
                                .map(|repo| repo.worktree_path.clone())
                        })
                        .or_else(|| ctx.host.home_dir())
                        .or_else(|| ctx.host.default_export_dir())
                        .unwrap_or_else(|| PathBuf::from("."));
                    crate::panel::render_terminal_panel(Rc::clone(&runtime_for_render), dir, cx)
                }),
            )
            .with_on_activate(Rc::new(move |ctx, window, cx| {
                let dir = ctx
                    .active_repo
                    .as_ref()
                    .map(|repo| repo.worktree_path.clone())
                    .or_else(|| ctx.host.home_dir())
                    .or_else(|| ctx.host.default_export_dir())
                    .unwrap_or_else(|| PathBuf::from("."));
                runtime_for_activate.focus_last_scope(dir, window, cx);
            }))
            .with_localized_title(LocalizedText::bilingual("Terminal", "终端"))
            .with_order(10),
        );
        let toggle_kb = KeybindingSpec::new("ctrl-`", KeybindingContext::Global);
        let new_kb = KeybindingSpec::new("ctrl-shift-`", KeybindingContext::Global);
        let prev_kb = KeybindingSpec::new("ctrl-pageup", KeybindingContext::Global);
        let next_kb = KeybindingSpec::new("ctrl-pagedown", KeybindingContext::Global);
        registrar.register_command_provider(Rc::new(TerminalCommandProvider {
            runtime: runtime_for_commands,
        }));
        registrar.register_shortcut(
            PluginShortcutSpec::for_marker::<TerminalToggleCommand>(
                LocalizedText::bilingual("Terminal", "终端"),
                LocalizedText::bilingual("Toggle Integrated Terminal", "切换集成终端"),
            )
            .with_default_keybinding(toggle_kb),
        );
        registrar.register_shortcut(
            PluginShortcutSpec::for_marker::<TerminalNewSessionCommand>(
                LocalizedText::bilingual("Terminal", "终端"),
                LocalizedText::bilingual("New Terminal", "新建终端"),
            )
            .with_default_keybinding(new_kb),
        );
        registrar.register_shortcut(
            PluginShortcutSpec::for_marker::<TerminalCloseCommand>(
                LocalizedText::bilingual("Terminal", "终端"),
                LocalizedText::bilingual("Close Current Terminal", "关闭当前终端"),
            ),
        );
        registrar.register_shortcut(
            PluginShortcutSpec::for_marker::<TerminalPrevSessionCommand>(
                LocalizedText::bilingual("Terminal", "终端"),
                LocalizedText::bilingual("Previous Terminal", "上一个终端"),
            )
            .with_default_keybinding(prev_kb),
        );
        registrar.register_shortcut(
            PluginShortcutSpec::for_marker::<TerminalNextSessionCommand>(
                LocalizedText::bilingual("Terminal", "终端"),
                LocalizedText::bilingual("Next Terminal", "下一个终端"),
            )
            .with_default_keybinding(next_kb),
        );
        Ok(())
    }

    fn on_event(&self, event: &WorkbenchEvent, ctx: &PluginContext, cx: &mut App) {
        let Some(runtime) = self.runtime.borrow().clone() else {
            return;
        };
        match event {
            WorkbenchEvent::BottomPanelVisibilityChanged {
                visible,
                active_tab_id,
                scope,
            } => {
                runtime.sync_visibility(*visible && active_tab_id == Self::ID, scope.clone(), cx);
            }
            WorkbenchEvent::BottomPanelClosed { has_active_repo } => {
                if *has_active_repo {
                    runtime.clear_all_repo_sessions();
                } else {
                    runtime.clear_fallback_sessions();
                }
            }
            WorkbenchEvent::RepositoryTabClosed {
                remaining_tab_ids, ..
            } => {
                let open: HashSet<u64> = remaining_tab_ids.iter().copied().collect();
                runtime.retain_open_tabs(&open);
            }
            WorkbenchEvent::BackendServicesUpdated => {
                let exec = ctx
                    .services
                    .get::<HostTerminalExecutorKey>()
                    .and_then(|slot| slot.get());
                runtime.set_executor(exec, cx);
            }
            _ => {}
        }
    }

    fn on_deactivate(&self, _cx: &mut App) {
        if let Some(runtime) = self.runtime.borrow_mut().take() {
            runtime.clear_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_plugin_declares_startup_activation() {
        let plugin = TerminalPlugin::new();
        assert_eq!(plugin.id(), TerminalPlugin::ID);
        assert_eq!(plugin.manifest().activation, ActivationPolicy::Startup);
        assert!(plugin.manifest().toggleable);
    }
}
