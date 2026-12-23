//! Main-thread event bus for native tray callbacks, Dock file drops, and
//! forwarded commands.
//!
//! `install()` registers tray-icon's process-global callback before any tray is
//! created. `listen()` drains on GPUI's foreground executor.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::SyncSender;

use futures::StreamExt as _;
use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use githunk_workbench::CliInvocation;
use gpui_kit::{App, Global};
use tray_icon::menu::MenuEvent;

use crate::cli::IpcResponse;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AppAction {
    ActivateWindow,
    OpenRepository,
    OpenRecentRepository(PathBuf),
    OpenSettings,
    Refresh,
    QuitApp,
}

#[derive(Debug)]
pub(crate) enum AppEvent {
    TrayMenu(String),
    CheckUpdates,
    Action(AppAction),
    OpenPaths(Vec<PathBuf>),
    CliInvocation {
        invocation: CliInvocation,
        reply: SyncSender<IpcResponse>,
    },
}

impl AppEvent {
    pub(crate) fn from_tray_menu_id(id: &str) -> Option<Self> {
        match id {
            "show-window" => Some(Self::Action(AppAction::ActivateWindow)),
            "open-repository" => Some(Self::Action(AppAction::OpenRepository)),
            "settings" => Some(Self::Action(AppAction::OpenSettings)),
            "refresh" => Some(Self::Action(AppAction::Refresh)),
            "check-updates" => Some(Self::CheckUpdates),
            "quit" => Some(Self::TrayMenu("quit".to_string())),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Events(UnboundedSender<AppEvent>);

impl Events {
    pub(crate) fn send(&self, event: AppEvent) {
        if let Err(error) = self.0.unbounded_send(event) {
            log::error!("Event bus is closed: {error}");
        }
    }
}

type ActionCallback = dyn Fn(&AppAction, &mut App) + Send + Sync;
struct ActionHandler(Arc<ActionCallback>);

impl Global for ActionHandler {}

type TrayMenuCallback = dyn Fn(&str, &mut App) + Send + Sync;
struct TrayMenuHandler(Arc<TrayMenuCallback>);

impl Global for TrayMenuHandler {}

type OpenPathsCallback = dyn Fn(Vec<PathBuf>, &mut App) + Send + Sync;
struct OpenPathsHandler(Arc<OpenPathsCallback>);

impl Global for OpenPathsHandler {}

type CliInvocationCallback = dyn Fn(CliInvocation, SyncSender<IpcResponse>, &mut App) + Send + Sync;
struct CliInvocationHandler(Arc<CliInvocationCallback>);

impl Global for CliInvocationHandler {}

pub(crate) fn set_tray_menu_handler(
    cx: &mut App,
    handler: impl Fn(&str, &mut App) + Send + Sync + 'static,
) {
    cx.set_global(TrayMenuHandler(Arc::new(handler)));
}

/// Install a handler for application actions (Open Repository, Open Recent,
/// Settings, Refresh) during application setup.
pub(crate) fn set_action_handler(
    cx: &mut App,
    handler: impl Fn(&AppAction, &mut App) + Send + Sync + 'static,
) {
    cx.set_global(ActionHandler(Arc::new(handler)));
}

/// Install a handler for external file/folder paths opened via macOS Dock drop
/// (`application:openURLs:`) or CLI arguments.
pub(crate) fn set_open_paths_handler(
    cx: &mut App,
    handler: impl Fn(Vec<PathBuf>, &mut App) + Send + Sync + 'static,
) {
    cx.set_global(OpenPathsHandler(Arc::new(handler)));
}

/// Install a handler for plugin CLI subcommand invocations forwarded over IPC.
pub(crate) fn set_cli_invocation_handler(
    cx: &mut App,
    handler: impl Fn(CliInvocation, SyncSender<IpcResponse>, &mut App) + Send + Sync + 'static,
) {
    cx.set_global(CliInvocationHandler(Arc::new(handler)));
}

pub(crate) fn perform_action(action: &AppAction, cx: &mut App) {
    let handler = cx
        .try_global::<ActionHandler>()
        .map(|handler| handler.0.clone());
    if let Some(handler) = handler {
        handler(action, cx);
    } else {
        log::warn!("No application action handler installed for {action:?}");
    }
}

/// Install native callbacks. Must run before `tray::init` or any tray creation.
pub(crate) fn install() -> (Events, UnboundedReceiver<AppEvent>) {
    let (sender, receiver) = mpsc::unbounded();
    let events = Events(sender);
    let menus = events.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        let id = event.id.as_ref().to_owned();
        let event = AppEvent::from_tray_menu_id(&id).unwrap_or(AppEvent::TrayMenu(id));
        menus.send(event);
    })));
    (events, receiver)
}

/// Drain the queue forever on the GPUI main thread.
pub(crate) fn listen(mut receiver: UnboundedReceiver<AppEvent>, cx: &mut App) {
    cx.spawn(async move |cx| {
        while let Some(event) = receiver.next().await {
            cx.update(|cx| dispatch(event, cx));
        }
    })
    .detach();
}

pub(crate) fn dispatch(event: AppEvent, cx: &mut App) {
    match event {
        AppEvent::TrayMenu(id) => {
            if let Some(handler) = cx
                .try_global::<TrayMenuHandler>()
                .map(|handler| handler.0.clone())
            {
                handler(&id, cx);
            } else {
                log::debug!("Ignoring unknown tray menu id: {id}");
            }
        }
        AppEvent::CheckUpdates => crate::updater_host::check(true, cx),
        AppEvent::Action(action) => perform_action(&action, cx),
        AppEvent::OpenPaths(paths) => {
            if paths.is_empty() {
                return;
            }
            if let Some(handler) = cx
                .try_global::<OpenPathsHandler>()
                .map(|handler| handler.0.clone())
            {
                handler(paths, cx);
            } else {
                log::warn!("No open-paths handler installed for {} paths", paths.len());
            }
        }
        AppEvent::CliInvocation { invocation, reply } => {
            if let Some(handler) = cx
                .try_global::<CliInvocationHandler>()
                .map(|handler| handler.0.clone())
            {
                handler(invocation, reply, cx);
            } else {
                log::warn!(
                    "No CLI invocation handler installed for command '{}'",
                    invocation.command
                );
                let _ = reply.send(IpcResponse::error(
                    1,
                    "CLI command handler is not initialized",
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tray_command_has_an_event() {
        assert!(matches!(
            AppEvent::from_tray_menu_id("open-repository"),
            Some(AppEvent::Action(AppAction::OpenRepository)),
        ));
        assert!(matches!(
            AppEvent::from_tray_menu_id("settings"),
            Some(AppEvent::Action(AppAction::OpenSettings)),
        ));
        assert!(matches!(
            AppEvent::from_tray_menu_id("refresh"),
            Some(AppEvent::Action(AppAction::Refresh)),
        ));
        assert!(matches!(
            AppEvent::from_tray_menu_id("check-updates"),
            Some(AppEvent::CheckUpdates),
        ));
        assert!(AppEvent::from_tray_menu_id("unknown").is_none());
    }

    #[test]
    fn bus_preserves_event_order() {
        let (sender, mut receiver) = mpsc::unbounded();
        let events = Events(sender);
        events.send(AppEvent::Action(AppAction::OpenRepository));
        events.send(AppEvent::CheckUpdates);
        events.send(AppEvent::TrayMenu("quit".into()));
        assert!(matches!(
            receiver.try_recv(),
            Ok(AppEvent::Action(AppAction::OpenRepository)),
        ));
        assert!(matches!(receiver.try_recv(), Ok(AppEvent::CheckUpdates)));
        assert!(matches!(receiver.try_recv(), Ok(AppEvent::TrayMenu(id)) if id == "quit"));
        drop(events);
        assert!(receiver.try_recv().is_err());
    }
}
