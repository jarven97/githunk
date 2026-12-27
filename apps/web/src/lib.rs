pub mod assets;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

#[cfg(target_family = "wasm")]
use githunk_backend::GitBackendCapabilities;
use githunk_backend::{
    AppServices, BackendError, BackendRouter, BoxFuture, MemoryAsyncPersistenceStore,
    OriginConnectionState, RepoBackend, RepoServiceBundle, StaticBackendRouter,
};
use githunk_core::RepoOrigin;
use githunk_core::workspace::WorkspaceStore;
use githunk_demo_backend::{DemoAsyncGitService, DemoRepoBackend};
use std::path::Path;

use githunk_platform::{AppHost, HostCapabilities, PlatformError};
pub use githunk_ui::i18n::current as current_locale;
use githunk_ui::keymap::KeymapStore;
pub use githunk_ui::settings::ThemePreference;
use githunk_ui::settings::{AppSettings, LanguagePreference};
pub use githunk_ui::{CommandPalettePresentation, ShellPlatformCallbacks, WindowChromeOptions};
use githunk_workbench::AppShell;
use githunk_workbench::shell::{AppBootstrapPaths, StartupConfig, apply_theme};
pub use githunk_workbench::shell::{apply_locale_direct, apply_theme_direct};
use gpui_kit::{
    App, AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, TaskExt, Window,
    WindowOptions, div,
};

mod demo;
pub use demo::*;
mod host;
pub use host::*;
mod shell_host;
pub use shell_host::*;
#[cfg(test)]
mod tests;

#[cfg(target_family = "wasm")]
pub(crate) const WEB_UI_FONT: &[u8] = include_bytes!("../assets/fonts/NotoSans-Regular.ttf");
#[cfg(target_family = "wasm")]
pub(crate) const WEB_MONO_FONT: &[u8] = include_bytes!("../assets/fonts/FiraMono-Medium.ttf");

#[cfg(target_family = "wasm")]
pub(crate) fn browser_is_macos() -> bool {
    let Some(window) = web_sys::window() else {
        return false;
    };
    let nav = window.navigator();
    if let Ok(platform) = nav.platform()
        && platform.to_ascii_lowercase().contains("mac")
    {
        return true;
    }
    if let Ok(ua) = nav.user_agent()
        && ua.to_ascii_lowercase().contains("macintosh")
    {
        return true;
    }
    false
}

pub(crate) fn web_bootstrap_paths() -> AppBootstrapPaths {
    AppBootstrapPaths {
        settings_path: None,
        keymap_path: None,
        workspaces_path: None,
    }
}

pub(crate) fn web_startup_config() -> StartupConfig {
    let settings = AppSettings {
        theme: ThemePreference::TokyoNight,
        language: initial_web_language_preference(),
        ..Default::default()
    };
    StartupConfig {
        settings,
        workspaces: WorkspaceStore::default(),
        keymap: KeymapStore::default(),
    }
}

/// Initializes GitHunk's language grammars, i18n, and keybindings inside a host
/// GPUI application that has already called `gpui_kit::init(cx)` and loaded fonts.
pub fn init_embedded_runtime(cx: &mut App) {
    #[cfg(target_family = "wasm")]
    {
        githunk_ui::keymap::set_macos_platform(browser_is_macos());
    }
    githunk_workbench::shell::register_extra_languages();
    githunk_ui::i18n::apply(initial_web_language_preference());
    githunk_ui::keymap::bind_default_context_keys(cx);
    githunk_ui::keymap::apply_keybindings(&KeymapStore::default(), cx);
}

pub(crate) fn standalone_web_platform_callbacks() -> ShellPlatformCallbacks {
    ShellPlatformCallbacks {
        titlebar_leading_inset: Some(gpui_kit::px(8.0)),
        ..Default::default()
    }
}

#[cfg(target_family = "wasm")]
pub(crate) type WsConnectedHook =
    Rc<dyn Fn(Rc<githunk_remote_client::WebSocketRpcClient>, bool)>;

/// Generic lifecycle hooks populated by compiled-in web plugins during
/// [`attach_web_plugins`] without coupling `WebShellHost` to specific plugins.
#[derive(Default)]
pub(crate) struct WebPluginHooks {
    #[cfg(target_family = "wasm")]
    pub(crate) on_ws_connected: Vec<WsConnectedHook>,
}

/// Attaches compiled-in web plugins to an `AppShell`.
pub(crate) fn attach_web_plugins(app: AppShell, hooks: &mut WebPluginHooks) -> AppShell {
    let _ = hooks;
    #[cfg(feature = "plugin-pet")]
    let app = app.with_plugin(std::rc::Rc::new(githunk_plugin_pet::PetPlugin::new()));
    #[cfg(feature = "plugin-activity")]
    let app = app.with_plugin(std::rc::Rc::new(githunk_plugin_activity::ActivityPlugin::new()));
    #[cfg(feature = "plugin-terminal")]
    let app = app.with_plugin(std::rc::Rc::new(
        githunk_plugin_terminal::TerminalPlugin::new()
            .with_backend_factory(std::rc::Rc::new(githunk_plugin_terminal::CommandTerminalFactory)),
    ));
    #[cfg(feature = "plugin-log-panel")]
    let app = app.with_plugin(std::rc::Rc::new(
        githunk_plugin_log_panel::LogPanelPlugin::new(),
    ));
    #[cfg(feature = "plugin-review")]
    let app = {
        let store = Rc::new(githunk_plugin_review_api::SwappableAsyncReviewStore::new(
            Rc::new(githunk_plugin_review_api::MemoryAsyncReviewStore::default()),
        ));
        #[cfg(target_family = "wasm")]
        {
            let store_for_ws = Rc::clone(&store);
            hooks
                .on_ws_connected
                .push(Rc::new(move |client, read_only| {
                    store_for_ws.replace(Rc::new(
                        githunk_plugin_review_remote::WebSocketAsyncReviewStore::new(
                            client, read_only,
                        ),
                    ));
                }));
        }
        let store_dyn: Rc<dyn githunk_plugin_review_api::AsyncReviewStore> =
            Rc::clone(&store) as Rc<dyn githunk_plugin_review_api::AsyncReviewStore>;
        app.with_plugin(Rc::new(githunk_plugin_review_ui::ReviewPlugin::new(
            store_dyn,
        )))
    };
    app
}

pub fn create_demo_app_shell(window: &mut Window, cx: &mut App) -> Entity<AppShell> {
    create_demo_app_shell_with_callbacks(standalone_web_platform_callbacks(), window, cx)
}

/// Creates an embeddable `AppShell` entity preloaded with the in-memory demo repository
/// using explicit host chrome options and callbacks (e.g. Playground Web OS).
pub fn create_demo_app_shell_with_callbacks(
    platform_callbacks: ShellPlatformCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> Entity<AppShell> {
    let (services, demo_path) = build_demo_services();
    let startup = web_startup_config();
    let paths = web_bootstrap_paths();
    let host: Arc<dyn AppHost> = Arc::new(WebAppHost);
    cx.new(|cx| {
        let mut hooks = WebPluginHooks::default();
        let mut app = attach_web_plugins(
            AppShell::new_with_services(
                startup,
                paths,
                services,
                host,
                platform_callbacks,
                window,
                cx,
            ),
            &mut hooks,
        );
        app.mount_plugins(cx);
        app.open_repository_for_origin(RepoOrigin::Demo, demo_path, true, cx);
        app
    })
}

/// Creates an embeddable [`WebShellHost`] wrapping `AppShell` with in-window
/// pet drag/roam overlay support for multi-window hosts (e.g. Playground Web OS).
pub fn create_demo_embedded_host_with_callbacks(
    platform_callbacks: ShellPlatformCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> Entity<WebShellHost> {
    let shell = create_demo_app_shell_with_callbacks(platform_callbacks, window, cx);
    WebShellHost::wrap_embedded(shell, cx)
}

pub(crate) fn init_web_runtime(cx: &mut App) {
    #[cfg(target_family = "wasm")]
    {
        use std::borrow::Cow;
        let _ = cx.text_system().add_fonts(vec![
            Cow::Borrowed(WEB_UI_FONT),
            Cow::Borrowed(WEB_MONO_FONT),
        ]);
    }
    gpui_kit::init(cx);
    init_embedded_runtime(cx);
    apply_theme(ThemePreference::TokyoNight, None, cx);
}

pub(crate) fn web_application() -> gpui_kit::Application {
    #[cfg(target_family = "wasm")]
    {
        let platform = gpui_kit::web::WebPlatform::new_with_backend_and_font_fallback(
            true,
            gpui_kit::web::WebBackendPreference::Auto,
            gpui_kit::web::CanvasFontFallback::EmojiAndCjk,
        );
        gpui_kit::Application::with_platform(std::rc::Rc::new(platform))
    }
    #[cfg(not(target_family = "wasm"))]
    {
        gpui_kit::application()
    }
}

#[cfg(target_family = "wasm")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn start_web() {
    gpui_kit::platform::web_init();
    log::set_max_level(log::LevelFilter::Info);
    launch_web_workbench(Some(current_ws_url()));
}

#[cfg(target_family = "wasm")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn start_demo() {
    gpui_kit::platform::web_init();
    log::set_max_level(log::LevelFilter::Info);
    launch_demo_workbench();
}
