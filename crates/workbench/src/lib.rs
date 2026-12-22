rust_i18n::i18n!("../ui/locales", fallback = "en");

macro_rules! t {
    ($($tokens:tt)*) => {
        rust_i18n::t!($($tokens)*)
    };
}
pub(crate) use t;

pub mod builtin_plugins;
pub mod cli_plugin;
pub mod mru;
pub mod plugin;
pub mod shell;
mod shell_ui;

pub use builtin_plugins::{
    LogOpenAppCommand, LogOpenReflogCommand, LogOpenRepoCommand, LogPanelPlugin,
};
pub use cli_plugin::{GIT_CLI_COMMANDS, GitCliPlugin};
pub use plugin::{
    ActiveRepoInfo, CliCommandRegistry, CliCommandSpec, CliInvocation, CliOutcome, PluginContext,
    PluginReadContext, PluginRegistry, ShellNavigator, TextDecoration, UiSlot, WorkbenchPlugin,
    WorkspaceSummary,
};
pub use shell::AppShell;

#[cfg(test)]
pub(crate) struct LocaleTestGuard(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

#[cfg(test)]
impl Drop for LocaleTestGuard {
    fn drop(&mut self) {
        githunk_ui::i18n::apply_locale("en");
    }
}

#[cfg(test)]
pub(crate) fn lock_locale_for_test() -> LocaleTestGuard {
    static LOCALE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LocaleTestGuard(LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) use githunk_logger::app_log;
#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) use githunk_ui::{actions, keymap, settings, state};
#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) use gpui_kit::rems;
#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) use shell as app;
#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) use shell::*;
#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) mod ui {
    pub(crate) use crate::shell_ui::*;
    pub(crate) use githunk_ui::ui::command_palette::{CommandPaletteCatalog, PaletteQueryMode};
}
#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) type GitHunk = AppShell;
#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) use githunk_ui::state::repo_tab::{ActiveDiff, RepoTab};

#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) mod workspaces {
    use std::path::{Path, PathBuf};

    pub(crate) use githunk_core::workspace::{HUB_TAB_ID, WorkspaceColor, WorkspaceStore};

    pub(crate) fn canonicalize_cached(path: &Path) -> PathBuf {
        std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    }

    pub(crate) fn load(path: &Path) -> WorkspaceStore {
        let Ok(text) = std::fs::read_to_string(path) else {
            return WorkspaceStore::default();
        };
        let Ok(mut store) = serde_json::from_str::<WorkspaceStore>(&text) else {
            return WorkspaceStore::default();
        };
        store.normalize_with(canonicalize_cached);
        store
    }

    pub(crate) fn save(path: &Path, store: &WorkspaceStore) -> std::io::Result<()> {
        crate::settings::save_json(path, store)
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) use tests::platform_host;
