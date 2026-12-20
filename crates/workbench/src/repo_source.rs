use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::{App, WeakEntity, Window};

use crate::AppShell;

/// Context passed to a [`RepoSourceProvider`] when the user opens its
/// connection dialog from the Hub or Command Palette.
pub struct RepoSourceConnectContext {
    pub app: WeakEntity<AppShell>,
    pub router: Rc<dyn githunk_backend::BackendRouter>,
}

impl RepoSourceConnectContext {
    /// Opens a repository or workspace folder on `origin` and refreshes the
    /// remote connection badge in `AppShell`.
    pub fn open_folder(&self, origin: githunk_git_types::RepoOrigin, path: PathBuf, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.open_folder_for_origin(origin, path, cx);
                app.sync_remote_connection_badge(cx);
            })
            .ok();
    }

    /// Synchronizes the status-bar remote connection badge after a connection
    /// attempt or state change.
    pub fn sync_connection_badge(&self, cx: &mut App) {
        self.app
            .update(cx, |app, cx| {
                app.sync_remote_connection_badge(cx);
                cx.notify();
            })
            .ok();
    }
}

/// Pluggable repository source entry (for example Remote-SSH) registered by
/// the host application onto [`AppShell`].
///
/// The open-source core registers no external providers by default, so no
/// remote-specific buttons, commands, or dialogs appear unless a host wires
/// one in via [`AppShell::with_repo_source_provider`].
pub trait RepoSourceProvider: 'static {
    /// Stable unique identifier used for element IDs, MRU keys, and dispatch.
    fn id(&self) -> &'static str;

    /// Button label shown in the Hub header toolbar.
    fn hub_label(&self) -> String;

    /// Command title shown in the Command Palette.
    fn command_palette_label(&self) -> String;

    /// Additional search keywords for matching in the Command Palette.
    fn command_palette_keywords(&self) -> &'static [&'static str];

    /// Opens the provider's connection dialog inside `window`.
    fn open_connect_dialog(
        &self,
        connect_ctx: RepoSourceConnectContext,
        window: &mut Window,
        cx: &mut App,
    );
}
