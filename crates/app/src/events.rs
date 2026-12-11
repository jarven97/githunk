//! Main-thread event bus for native tray callbacks and forwarded commands.
//!
//! `install()` registers tray-icon's process-global callback before any tray is
//! created. `listen()` drains on GPUI's foreground executor. Open Repository and
//! Refresh are application-owned actions: install a handler to dispatch the
//! existing GPUI actions without coupling this module to `main.rs`.

use std::sync::Arc;

use futures::StreamExt as _;
use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use gpui_kit::{App, Global};
use tray_icon::menu::MenuEvent;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AppAction {
    OpenRepository,
    Refresh,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum AppEvent {
    TrayMenu(String),
    CheckUpdates,
    Action(AppAction),
}

impl AppEvent {
    pub(crate) fn from_tray_menu_id(id: &str) -> Option<Self> {
        match id {
            "open-repository" => Some(Self::Action(AppAction::OpenRepository)),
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

pub(crate) fn set_tray_menu_handler(
    cx: &mut App,
    handler: impl Fn(&str, &mut App) + Send + Sync + 'static,
) {
    cx.set_global(TrayMenuHandler(Arc::new(handler)));
}

/// Install a handler for Open Repository and Refresh during application setup.
/// The handler runs on the GPUI main thread and should dispatch the app's
/// existing actions, e.g. `cx.dispatch_action(&OpenRepository)`.
pub(crate) fn set_action_handler(
    cx: &mut App,
    handler: impl Fn(&AppAction, &mut App) + Send + Sync + 'static,
) {
    cx.set_global(ActionHandler(Arc::new(handler)));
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
        AppEvent::CheckUpdates => githunk_updater::check(true, cx),
        AppEvent::Action(action) => perform_action(&action, cx),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tray_command_has_an_event() {
        assert_eq!(
            AppEvent::from_tray_menu_id("open-repository"),
            Some(AppEvent::Action(AppAction::OpenRepository)),
        );
        assert_eq!(
            AppEvent::from_tray_menu_id("refresh"),
            Some(AppEvent::Action(AppAction::Refresh)),
        );
        assert_eq!(
            AppEvent::from_tray_menu_id("check-updates"),
            Some(AppEvent::CheckUpdates),
        );
        assert_eq!(AppEvent::from_tray_menu_id("unknown"), None);
    }

    #[test]
    fn bus_preserves_event_order() {
        let (sender, mut receiver) = mpsc::unbounded();
        let events = Events(sender);
        events.send(AppEvent::Action(AppAction::OpenRepository));
        events.send(AppEvent::CheckUpdates);
        events.send(AppEvent::TrayMenu("quit".into()));
        assert_eq!(
            receiver.try_recv().unwrap(),
            AppEvent::Action(AppAction::OpenRepository),
        );
        assert!(matches!(receiver.try_recv(), Ok(AppEvent::CheckUpdates)));
        assert!(matches!(receiver.try_recv(), Ok(AppEvent::TrayMenu(id)) if id == "quit"));
        drop(events);
        assert!(receiver.try_recv().is_err());
    }
}
