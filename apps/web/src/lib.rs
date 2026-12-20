pub mod assets;
mod pet_canvas;
mod terminal_command;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

#[cfg(target_family = "wasm")]
use githunk_backend::GitBackendCapabilities;
use githunk_backend::{
    AppServices, BackendError, BackendRouter, BoxFuture, DemoRepoBackend,
    MemoryAsyncPersistenceStore, OriginConnectionState, RepoBackend, RepoServiceBundle,
    StaticBackendRouter,
};
use githunk_git_types::RepoOrigin;
use githunk_git_types::workspace::WorkspaceStore;
use std::path::Path;

use githunk_platform::{AppHost, HostCapabilities, PlatformError};
use githunk_plugin_remote_client::DemoAsyncGitService;
pub use githunk_ui::i18n::current as current_locale;
use githunk_ui::keymap::KeymapStore;
pub use githunk_ui::settings::ThemePreference;
use githunk_ui::settings::{AppSettings, LanguagePreference};
pub use githunk_ui::{CommandPalettePresentation, ShellPlatformCallbacks, WindowChromeOptions};
use githunk_workbench::AppShell;
use githunk_workbench::shell::{AppBootstrapPaths, StartupConfig, apply_theme};
pub use githunk_workbench::shell::{apply_locale_direct, apply_theme_direct};
use gpui_kit::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, MouseButton, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Point, Render, StyleRefinement, Styled, TaskExt, Window,
    WindowOptions, div,
};

#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
fn is_safe_external_url(url: &str) -> bool {
    if url.chars().any(char::is_control) {
        return false;
    }
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("https://") || lower.starts_with("http://")
}

#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
fn mime_type_for_export_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("md" | "markdown") => "text/markdown;charset=utf-8",
        Some("csv") => "text/csv;charset=utf-8",
        Some("json") => "application/json;charset=utf-8",
        Some("txt") => "text/plain;charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Browser/WASM [`AppHost`] exposing Web-safe capabilities without local OS calls.
#[derive(Clone, Copy, Debug, Default)]
pub struct WebAppHost;

impl AppHost for WebAppHost {
    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities::web()
    }

    fn open_url(&self, url: &str) -> Result<(), PlatformError> {
        if !is_safe_external_url(url) {
            return Err(PlatformError::Failed(
                "refusing to open non-http(s) URL".to_owned(),
            ));
        }
        #[cfg(target_family = "wasm")]
        {
            let window = web_sys::window()
                .ok_or_else(|| PlatformError::Failed("browser window unavailable".to_owned()))?;
            window
                .open_with_url_and_target_and_features(url.trim(), "_blank", "noopener,noreferrer")
                .map_err(|err| PlatformError::Failed(format!("window.open failed: {err:?}")))?;
            Ok(())
        }
        #[cfg(not(target_family = "wasm"))]
        {
            Err(PlatformError::Unsupported(format!("open_url({url})")))
        }
    }

    fn write_exported_file(&self, path: &Path, contents: &[u8]) -> Result<(), PlatformError> {
        #[cfg(target_family = "wasm")]
        {
            use wasm_bindgen::JsCast;

            let window = web_sys::window()
                .ok_or_else(|| PlatformError::Failed("browser window unavailable".to_owned()))?;
            let document = window
                .document()
                .ok_or_else(|| PlatformError::Failed("browser document unavailable".to_owned()))?;
            let array = js_sys::Uint8Array::from(contents);
            let parts = js_sys::Array::of1(&array.into());
            let opts = web_sys::BlobPropertyBag::new();
            opts.set_type(mime_type_for_export_path(path));
            let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts)
                .map_err(|err| PlatformError::Failed(format!("Blob::new failed: {err:?}")))?;
            let object_url = web_sys::Url::create_object_url_with_blob(&blob).map_err(|err| {
                PlatformError::Failed(format!("URL.createObjectURL failed: {err:?}"))
            })?;

            let filename = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "export.bin".to_owned());
            let element = document.create_element("a").map_err(|err| {
                let _ = web_sys::Url::revoke_object_url(&object_url);
                PlatformError::Failed(format!("createElement('a') failed: {err:?}"))
            })?;
            let anchor: web_sys::HtmlAnchorElement = element.dyn_into().map_err(|_| {
                let _ = web_sys::Url::revoke_object_url(&object_url);
                PlatformError::Failed("anchor cast failed".to_owned())
            })?;
            let body = document.body().ok_or_else(|| {
                let _ = web_sys::Url::revoke_object_url(&object_url);
                PlatformError::Failed("document body unavailable".to_owned())
            })?;
            anchor.set_href(&object_url);
            anchor.set_download(&filename);
            let html_el: &web_sys::HtmlElement = anchor.as_ref();
            let _ = html_el.style().set_property("display", "none");
            let node: &web_sys::Node = anchor.as_ref();
            if let Err(err) = body.append_child(node) {
                let _ = web_sys::Url::revoke_object_url(&object_url);
                return Err(PlatformError::Failed(format!(
                    "appendChild failed: {err:?}"
                )));
            }
            html_el.click();
            let _ = body.remove_child(node);
            // Defer blob URL revocation so Safari/Firefox/Chromium start the download
            // stream before the object URL becomes invalid.
            let url_for_revoke = object_url.clone();
            let cleanup = wasm_bindgen::closure::Closure::once_into_js(move || {
                let _ = web_sys::Url::revoke_object_url(&url_for_revoke);
            });
            if let Some(func) = cleanup.dyn_ref::<js_sys::Function>()
                && window
                    .set_timeout_with_callback_and_timeout_and_arguments_0(func, 5_000)
                    .is_err()
            {
                let _ = web_sys::Url::revoke_object_url(&object_url);
            }
            Ok(())
        }
        #[cfg(not(target_family = "wasm"))]
        {
            let _ = contents;
            Err(PlatformError::Unsupported(format!(
                "write_exported_file({})",
                path.display()
            )))
        }
    }
}

/// Dynamic single-origin router used by `apps/web` so the `AppShell` can mount
/// immediately in `Connecting` state and swap in the live WebSocket service
/// bundle once the RPC handshake succeeds.
#[derive(Clone)]
pub struct WebBackendRouter {
    origin: RepoOrigin,
    bundle: Rc<RefCell<Option<Rc<RepoServiceBundle>>>>,
    state: Rc<RefCell<OriginConnectionState>>,
}

impl WebBackendRouter {
    pub fn new(origin: RepoOrigin, initial_state: OriginConnectionState) -> Self {
        Self {
            origin,
            bundle: Rc::new(RefCell::new(None)),
            state: Rc::new(RefCell::new(initial_state)),
        }
    }

    pub fn set_connected(
        &self,
        bundle: Rc<RepoServiceBundle>,
        server_version: String,
        read_only: bool,
    ) {
        *self.bundle.borrow_mut() = Some(bundle);
        *self.state.borrow_mut() = OriginConnectionState::Connected {
            server_version,
            read_only,
        };
    }

    pub fn set_error(&self, message: String) {
        *self.state.borrow_mut() = OriginConnectionState::Error(message);
    }
}

impl BackendRouter for WebBackendRouter {
    fn default_origin(&self) -> RepoOrigin {
        self.origin.clone()
    }

    fn supports(&self, origin: &RepoOrigin) -> bool {
        self.origin.connection_key() == origin.connection_key()
    }

    fn resolve(&self, origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>> {
        if self.origin.connection_key() == origin.connection_key() {
            self.bundle.borrow().clone()
        } else {
            None
        }
    }

    fn connect(
        &self,
        origin: RepoOrigin,
    ) -> BoxFuture<'_, Result<Rc<RepoServiceBundle>, BackendError>> {
        let resolved = self.resolve(&origin);
        Box::pin(async move {
            resolved.ok_or_else(|| {
                BackendError::Io(format!(
                    "web backend for {} is not connected",
                    origin.connection_key()
                ))
            })
        })
    }

    fn disconnect(&self, origin: &RepoOrigin) {
        if self.origin.connection_key() == origin.connection_key() {
            *self.bundle.borrow_mut() = None;
            *self.state.borrow_mut() = OriginConnectionState::Disconnected;
        }
    }

    fn connection_state(&self, origin: &RepoOrigin) -> OriginConnectionState {
        if self.origin.connection_key() == origin.connection_key() {
            self.state.borrow().clone()
        } else {
            OriginConnectionState::Disconnected
        }
    }

    fn connected_origins(&self) -> Vec<RepoOrigin> {
        if self.bundle.borrow().is_some() {
            vec![self.origin.clone()]
        } else {
            Vec::new()
        }
    }
}

/// Derives a WebSocket RPC URL from page location components.
pub fn derive_ws_url(protocol: &str, host: &str) -> String {
    let scheme = if protocol == "https:" { "wss" } else { "ws" };
    format!("{scheme}://{host}/ws")
}

/// Extracts a raw query parameter value from a URL search string (e.g. `?repo=/path`).
pub fn parse_query_param(search: &str, key: &str) -> Option<String> {
    let query = search.strip_prefix('?').unwrap_or(search);
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == key
            && !v.is_empty()
        {
            return Some(percent_decode(v));
        }
    }
    None
}

/// Removes a sensitive query parameter (such as `token`) from a URL search string.
pub fn strip_query_param(search: &str, key: &str) -> String {
    let query = search.strip_prefix('?').unwrap_or(search);
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            if pair.is_empty() {
                return false;
            }
            let name = pair.split_once('=').map_or(*pair, |(k, _)| k);
            name != key
        })
        .collect();
    if kept.is_empty() {
        String::new()
    } else {
        format!("?{}", kept.join("&"))
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(target_family = "wasm")]
const WEB_UI_FONT: &[u8] = include_bytes!("../assets/fonts/NotoSans-Regular.ttf");
#[cfg(target_family = "wasm")]
const WEB_MONO_FONT: &[u8] = include_bytes!("../assets/fonts/FiraMono-Medium.ttf");

#[cfg(target_family = "wasm")]
fn browser_is_macos() -> bool {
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

fn web_bootstrap_paths() -> AppBootstrapPaths {
    AppBootstrapPaths {
        activity_cache_dir: PathBuf::from("/virtual/activity-cache"),
        reviews_dir: PathBuf::from("/virtual/reviews"),
        settings_path: None,
        keymap_path: None,
        workspaces_path: None,
    }
}

fn web_startup_config() -> StartupConfig {
    let settings = AppSettings {
        theme: ThemePreference::TokyoNight,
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
    githunk_ui::i18n::apply(LanguagePreference::Auto);
    githunk_ui::keymap::bind_default_context_keys(cx);
    githunk_ui::keymap::apply_keybindings(&KeymapStore::default(), cx);
}

fn standalone_web_platform_callbacks() -> ShellPlatformCallbacks {
    ShellPlatformCallbacks {
        titlebar_leading_inset: Some(gpui_kit::px(8.0)),
        ..Default::default()
    }
}

/// Creates a standalone `AppShell` entity preloaded with the in-memory demo repository.
fn attach_web_plugins(
    app: AppShell,
    review_store: Rc<dyn githunk_plugin_review_api::AsyncReviewStore>,
) -> AppShell {
    app.with_plugin(std::rc::Rc::new(githunk_pet::PetPlugin::new()))
        .with_plugin(std::rc::Rc::new(githunk_activity::ActivityPlugin::new()))
        .with_plugin(std::rc::Rc::new(
            githunk_terminal::TerminalPlugin::new()
                .with_backend_factory(std::rc::Rc::new(terminal_command::CommandTerminalFactory)),
        ))
        .with_plugin(std::rc::Rc::new(githunk_workbench::LogPanelPlugin::new()))
        .with_plugin(std::rc::Rc::new(
            githunk_plugin_review_ui::ReviewPlugin::new(review_store),
        ))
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
        let review_store: Rc<dyn githunk_plugin_review_api::AsyncReviewStore> =
            Rc::new(githunk_plugin_review_api::MemoryAsyncReviewStore::default());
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
            review_store,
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

fn init_web_runtime(cx: &mut App) {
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

/// In-memory terminal command executor for Demo mode so the Web terminal
/// responds interactively to common Git and shell commands without a server.
#[derive(Clone)]
pub struct DemoTerminalExecutor {
    backend: Arc<DemoRepoBackend>,
}

impl DemoTerminalExecutor {
    pub fn new(backend: Arc<DemoRepoBackend>) -> Self {
        Self { backend }
    }
}

impl githunk_backend::AsyncTerminalExecutor for DemoTerminalExecutor {
    fn run_command(
        &self,
        cwd: PathBuf,
        command: String,
    ) -> BoxFuture<'_, Result<githunk_backend::TerminalCommandOutput, BackendError>> {
        let backend = Arc::clone(&self.backend);
        Box::pin(async move {
            let trimmed = command.trim();
            let cwd_str = cwd.to_string_lossy().into_owned();
            let (stdout, stderr, exit_code) = match trimmed {
                "help" => (
                    "Demo terminal commands:\n  git status\n  git log\n  git branch\n  git tag\n  git stash list\n  pwd\n  ls\n  whoami\n  echo <text>\n  clear / reset\n".to_owned(),
                    String::new(),
                    0,
                ),
                "pwd" => (format!("{cwd_str}\n"), String::new(), 0),
                "whoami" => ("demo\n".to_owned(), String::new(), 0),
                "ls" | "ls -la" | "ls -l" => {
                    let changes = backend.list_changes().unwrap_or_default();
                    let mut names: Vec<String> = changes
                        .into_iter()
                        .map(|c| c.path.to_string_lossy().into_owned())
                        .collect();
                    if names.is_empty() {
                        names.push("README.md".to_owned());
                    }
                    names.sort();
                    names.dedup();
                    (format!("{}\n", names.join("\n")), String::new(), 0)
                }
                "git status" | "git status -s" => {
                    let changes = backend.list_changes().unwrap_or_default();
                    if changes.is_empty() {
                        ("On branch main\nnothing to commit, working tree clean\n".to_owned(), String::new(), 0)
                    } else {
                        let mut out = String::from("On branch main\n");
                        for c in changes {
                            let s = c.staged.map_or(' ', |_| 'M');
                            let u = c.unstaged.map_or(' ', |_| 'M');
                            out.push_str(&format!("{s}{u} {}\n", c.path.display()));
                        }
                        (out, String::new(), 0)
                    }
                }
                "git log" | "git log --oneline" => {
                    let commits = backend.list_commits(15).unwrap_or_default();
                    let out = commits
                        .into_iter()
                        .map(|c| format!("{} {}", &c.oid[..c.oid.len().min(7)], c.subject))
                        .collect::<Vec<_>>()
                        .join("\n");
                    (format!("{out}\n"), String::new(), 0)
                }
                "git branch" | "git branch -a" => {
                    let refs = backend.list_refs().unwrap_or_default();
                    let out = refs
                        .into_iter()
                        .filter(|r| {
                            matches!(
                                r.kind,
                                githunk_git_types::RefKind::LocalBranch
                                    | githunk_git_types::RefKind::RemoteBranch
                            )
                        })
                        .map(|r| {
                            if r.is_head {
                                format!("* {}", r.name)
                            } else {
                                format!("  {}", r.name)
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    (format!("{out}\n"), String::new(), 0)
                }
                "git tag" => {
                    let refs = backend.list_refs().unwrap_or_default();
                    let out = refs
                        .into_iter()
                        .filter(|r| matches!(r.kind, githunk_git_types::RefKind::Tag))
                        .map(|r| r.name)
                        .collect::<Vec<_>>()
                        .join("\n");
                    (if out.is_empty() { out } else { format!("{out}\n") }, String::new(), 0)
                }
                "git stash list" => {
                    let stashes = backend.list_stashes().unwrap_or_default();
                    let out = stashes
                        .into_iter()
                        .map(|s| format!("stash@{{{}}}: {}", s.index, s.message))
                        .collect::<Vec<_>>()
                        .join("\n");
                    (if out.is_empty() { out } else { format!("{out}\n") }, String::new(), 0)
                }
                other if other.starts_with("echo ") => {
                    (format!("{}\n", &other[5..]), String::new(), 0)
                }
                other => (
                    String::new(),
                    format!("demo-sh: command not available in browser demo: {other}\nType `help` for supported demo commands.\n"),
                    127,
                ),
            };
            Ok(githunk_backend::TerminalCommandOutput {
                stdout,
                stderr,
                exit_code,
                cwd: cwd_str,
                truncated: false,
            })
        })
    }
}

/// Builds the in-memory Demo [`AppServices`] bundle used by `launch_demo_workbench`.
pub fn build_demo_services() -> (AppServices, PathBuf) {
    let demo_backend = Arc::new(DemoRepoBackend::new());
    let demo_path = demo_backend.context().work_dir.clone();
    let bundle =
        Rc::new(DemoAsyncGitService::from_backend(Arc::clone(&demo_backend))).into_bundle();
    let router = Rc::new(StaticBackendRouter::new(
        bundle,
        OriginConnectionState::Connected {
            server_version: "demo".to_owned(),
            read_only: false,
        },
    ));
    let services = AppServices {
        router,
        persistence: Rc::new(MemoryAsyncPersistenceStore::default()),
        activity: None,
        terminal: Some(Rc::new(DemoTerminalExecutor::new(demo_backend))),
    };
    (services, demo_path)
}

fn web_application() -> gpui_kit::Application {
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

/// Full-window Web host that mounts `AppShell` alongside the free-roaming pet
/// overlay (backed by an independent Canvas 2D DOM overlay on WebAssembly so
/// pet animation never triggers full-window redraws). `AppShell` is only
/// wrapped in `.cached(size_full())` while the in-window GPUI pet overlay is
/// actively animating so inner `.cached()` views keep working normally.
pub struct WebShellHost {
    content: Entity<AppShell>,
    pet_controller: Entity<githunk_pet::PetController>,
    pet_overlay: Entity<githunk_pet::PetRoamOverlayView>,
    context_menu_host: Entity<pet_canvas::WebPetContextMenuHost>,
    embedded: bool,
    cache_content: bool,
    _pet_overlay_sub: gpui_kit::Subscription,
    #[cfg(target_family = "wasm")]
    _pet_canvas_host: Option<Rc<pet_canvas::WebPetCanvasHost>>,
    #[cfg(target_family = "wasm")]
    _subscriptions: Vec<gpui_kit::Subscription>,
}

impl WebShellHost {
    fn observe_pet_overlay(
        pet_overlay: &Entity<githunk_pet::PetRoamOverlayView>,
        cx: &mut Context<Self>,
    ) -> (bool, gpui_kit::Subscription) {
        let cache_content = pet_overlay.read(cx).is_active_in_main_window();
        let sub = cx.observe(pet_overlay, |this, overlay, cx| {
            let active = overlay.read(cx).is_active_in_main_window();
            if this.cache_content != active {
                this.cache_content = active;
                cx.notify();
            }
        });
        (cache_content, sub)
    }

    fn wrap(shell: Entity<AppShell>, window: &Window, cx: &mut App) -> Entity<Self> {
        let (pet_controller, pet_overlay) = {
            let app = shell.read(cx);
            (
                app.pet_controller.clone(),
                app.pet_roam_overlay_view.clone(),
            )
        };
        let context_menu_host =
            cx.new(|_| pet_canvas::WebPetContextMenuHost::new(pet_controller.clone()));

        #[cfg(target_family = "wasm")]
        {
            pet_overlay.update(cx, |ov, cx| {
                ov.set_floating_window_active(true, cx);
                ov.set_external_handles_toy(true, cx);
            });
            let (cmd_tx, mut cmd_rx) = futures::channel::mpsc::unbounded();
            let canvas_host = pet_canvas::WebPetCanvasHost::mount(cmd_tx).map(Rc::new);
            let window_handle = window.window_handle();
            cx.new(|cx| {
                let (cache_content, pet_overlay_sub) = Self::observe_pet_overlay(&pet_overlay, cx);
                let mut subscriptions = Vec::new();
                if let Some(host) = canvas_host.as_ref() {
                    if let Some(visible) = web_sys::window()
                        .and_then(|w| w.document())
                        .map(|d| !d.hidden())
                    {
                        pet_controller.update(cx, |ctrl, cx| {
                            ctrl.set_window_visible(visible, cx);
                        });
                    }
                    host.sync(&pet_controller, &pet_overlay, &context_menu_host, cx);

                    let host_ctrl = Rc::clone(host);
                    let overlay_ctrl = pet_overlay.clone();
                    let menu_ctrl = context_menu_host.clone();
                    subscriptions.push(cx.observe(&pet_controller, move |_, pet_ctrl, cx| {
                        host_ctrl.sync(&pet_ctrl, &overlay_ctrl, &menu_ctrl, cx);
                    }));

                    let host_menu = Rc::clone(host);
                    let pet_for_menu = pet_controller.clone();
                    let overlay_menu = pet_overlay.clone();
                    subscriptions.push(cx.observe(&context_menu_host, move |_, menu_host, cx| {
                        host_menu.sync(&pet_for_menu, &overlay_menu, &menu_host, cx);
                    }));

                    let host_cmds = Rc::clone(host);
                    let pet_for_cmds = pet_controller.clone();
                    let overlay_for_cmds = pet_overlay.clone();
                    let menu_for_cmds = context_menu_host.clone();
                    cx.spawn(async move |_, cx| {
                        use futures::StreamExt as _;
                        while let Some(cmd) = cmd_rx.next().await {
                            let updated = window_handle.update(cx, |_, window, cx| {
                                pet_canvas::apply_dom_command(
                                    cmd,
                                    &pet_for_cmds,
                                    &overlay_for_cmds,
                                    &menu_for_cmds,
                                    &host_cmds,
                                    window,
                                    cx,
                                );
                            });
                            if updated.is_err() {
                                break;
                            }
                        }
                    })
                    .detach();
                }

                Self {
                    content: shell,
                    pet_controller,
                    pet_overlay,
                    context_menu_host,
                    embedded: false,
                    cache_content,
                    _pet_overlay_sub: pet_overlay_sub,
                    _pet_canvas_host: canvas_host,
                    _subscriptions: subscriptions,
                }
            })
        }

        #[cfg(not(target_family = "wasm"))]
        {
            let _ = window;
            cx.new(|cx| {
                let (cache_content, pet_overlay_sub) = Self::observe_pet_overlay(&pet_overlay, cx);
                Self {
                    content: shell,
                    pet_controller,
                    pet_overlay,
                    context_menu_host,
                    embedded: false,
                    cache_content,
                    _pet_overlay_sub: pet_overlay_sub,
                }
            })
        }
    }

    fn wrap_embedded(shell: Entity<AppShell>, cx: &mut App) -> Entity<Self> {
        let (pet_controller, pet_overlay) = {
            let app = shell.read(cx);
            (
                app.pet_controller.clone(),
                app.pet_roam_overlay_view.clone(),
            )
        };
        let context_menu_host =
            cx.new(|_| pet_canvas::WebPetContextMenuHost::new(pet_controller.clone()));
        cx.new(|cx| {
            let (cache_content, pet_overlay_sub) = Self::observe_pet_overlay(&pet_overlay, cx);
            Self {
                content: shell,
                pet_controller,
                pet_overlay,
                context_menu_host,
                embedded: true,
                cache_content,
                _pet_overlay_sub: pet_overlay_sub,
                #[cfg(target_family = "wasm")]
                _pet_canvas_host: None,
                #[cfg(target_family = "wasm")]
                _subscriptions: Vec::new(),
            }
        })
    }

    fn handle_pet_mouse_move(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (cursor, win_size, should_track) = {
            let ctrl = self.pet_controller.read(cx);
            let cursor = ctrl.to_local_cursor(position);
            let win_size = ctrl.effective_window_size(window);
            let roaming = ctrl.settings.species.is_visible()
                && ctrl.runtime.habitat == githunk_pet::PetHabitatMode::FreeRoam;
            let should_track = if ctrl.runtime.is_pointer_tracking() || ctrl.runtime.cursor_chase {
                true
            } else if roaming {
                let rem_scale = ctrl.rem_scale.clamp(0.5, 4.0);
                let pet_size = (
                    (githunk_pet::ROAM_PET_BASE_W_PX * rem_scale)
                        .round()
                        .max(1.0),
                    (githunk_pet::ROAM_PET_BASE_H_PX * rem_scale)
                        .round()
                        .max(1.0),
                );
                let (px_left, px_top) = ctrl.runtime.clamped_pixel_pos(win_size, pet_size);
                let cx_pet = px_left + pet_size.0 * 0.5;
                let cy_pet = px_top + pet_size.1 * 0.5;
                let dx = cursor.0 - cx_pet;
                let dy = cursor.1 - cy_pet;
                let max_radius = githunk_pet::CURSOR_LOOK_RADIUS_PX * rem_scale;
                dx * dx + dy * dy <= max_radius * max_radius
                    || ctrl.runtime.physics.has_cursor_look_target()
            } else {
                false
            };
            (cursor, win_size, should_track)
        };
        if !should_track {
            return;
        }
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.handle_window_mouse_move(cursor, win_size, cx);
        });
    }

    fn handle_pet_mouse_up(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (cursor, win_size) = {
            let ctrl = self.pet_controller.read(cx);
            if !ctrl.runtime.is_pointer_tracking() {
                return;
            }
            (
                ctrl.to_local_cursor(position),
                ctrl.effective_window_size(window),
            )
        };
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.handle_window_mouse_up(cursor, win_size, cx);
        });
    }
}

impl Render for WebShellHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div().size_full().relative();
        if self.embedded {
            let ctrl = self.pet_controller.clone();
            root = root.child(
                gpui_kit::canvas(
                    move |bounds, _, cx| {
                        ctrl.read(cx).set_embedded_bounds(
                            (f32::from(bounds.origin.x), f32::from(bounds.origin.y)),
                            (f32::from(bounds.size.width), f32::from(bounds.size.height)),
                        );
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            );
        }
        let content = if self.cache_content {
            self.content
                .clone()
                .cached(StyleRefinement::default().size_full())
                .into_any_element()
        } else {
            self.content.clone().into_any_element()
        };
        root.child(content)
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                this.handle_pet_mouse_move(event.position, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.handle_pet_mouse_up(event.position, window, cx);
                }),
            )
            .child(self.pet_overlay.clone())
            .child(self.context_menu_host.clone())
    }
}

/// Launches the GitHunk Web shell directly with an interactive in-memory
/// demo repository (no backend server or URL parameters required).
pub fn launch_demo_workbench() {
    web_application()
        .with_assets(assets::WebAssets::new())
        .run(move |cx: &mut App| {
            init_web_runtime(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                let (services, demo_path) = build_demo_services();
                let startup = web_startup_config();
                let paths = web_bootstrap_paths();
                let host: Arc<dyn AppHost> = Arc::new(WebAppHost);
                let shell = cx.new(|cx| {
                    let review_store: Rc<dyn githunk_plugin_review_api::AsyncReviewStore> =
                        Rc::new(githunk_plugin_review_api::MemoryAsyncReviewStore::default());
                    let mut app = attach_web_plugins(
                        AppShell::new_with_services(
                            startup,
                            paths,
                            services,
                            host,
                            standalone_web_platform_callbacks(),
                            window,
                            cx,
                        ),
                        review_store,
                    );
                    app.mount_plugins(cx);
                    app.open_repository_for_origin(RepoOrigin::Demo, demo_path, true, cx);
                    app
                });
                let host_view = WebShellHost::wrap(shell, window, cx);
                cx.new(|cx| gpui_kit::component::Root::new(host_view, window, cx))
            })
            .detach_and_log_err(cx);
        });
}

/// Launches the GitHunk Web shell connected to a `githunk-server` WebSocket RPC endpoint.
pub fn launch_web_workbench(endpoint_label: Option<String>) {
    web_application()
        .with_assets(assets::WebAssets::new())
        .run(move |cx: &mut App| {
            init_web_runtime(cx);
            let endpoint = endpoint_label.clone();
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                let origin = RepoOrigin::RemoteWeb {
                    endpoint: endpoint.clone().unwrap_or_else(|| "/ws".to_owned()),
                };
                let initial_state = if endpoint.is_some() {
                    OriginConnectionState::Connecting
                } else {
                    OriginConnectionState::Disconnected
                };
                let router = Rc::new(WebBackendRouter::new(origin.clone(), initial_state));
                let swappable_review_store =
                    Rc::new(githunk_plugin_review_api::SwappableAsyncReviewStore::new(Rc::new(
                        githunk_plugin_review_api::MemoryAsyncReviewStore::default(),
                    )));
                let services = AppServices {
                    router: router.clone(),
                    persistence: Rc::new(MemoryAsyncPersistenceStore::default()),
                    activity: None,
                    terminal: None,
                };
                let startup = web_startup_config();
                let paths = web_bootstrap_paths();
                let host: Arc<dyn AppHost> = Arc::new(WebAppHost);
                let shell = cx.new(|cx| {
                    let mut app = attach_web_plugins(
                        AppShell::new_with_services(
                            startup,
                            paths,
                            services,
                            host,
                            standalone_web_platform_callbacks(),
                            window,
                            cx,
                        ),
                        Rc::clone(&swappable_review_store)
                            as Rc<dyn githunk_plugin_review_api::AsyncReviewStore>,
                    );
                    app.mount_plugins(cx);
                    app.show_initial_hub(cx);
                    app
                });

                #[cfg(target_family = "wasm")]
                if let Some(ws_url) = endpoint.clone() {
                    let repo_param = current_repo_query_param();
                    let auth_token = take_token_query_param_and_scrub_url();
                    let shell_weak = shell.downgrade();
                    let window_handle = window.window_handle();
                    let router_for_connect = Rc::clone(&router);
                    let review_store_for_connect = Rc::clone(&swappable_review_store);
                    let origin_for_connect = origin.clone();

                    cx.spawn(async move |cx| {
                        let mut initialized = false;
                        let mut backoff_ms: u64 = 1_000;
                        loop {
                            let result = connect_web_session(&ws_url, auth_token.clone()).await;
                            let connected_client = match result {
                                Ok(session) => {
                                    backoff_ms = 1_000;
                                    let client_for_watch = Rc::clone(&session.client);
                                    let first_connect = !initialized;
                                    initialized = true;
                                    let updated = window_handle.update(cx, |_, window, cx| {
                                        shell_weak.update(cx, |app, cx| {
                                            let bundle = Rc::new(
                                                githunk_plugin_remote_client::WebSocketAsyncGitService::new(
                                                    origin_for_connect.clone(),
                                                    Rc::clone(&session.client),
                                                    GitBackendCapabilities::remote_full(
                                                        session.read_only,
                                                    ),
                                                ),
                                            )
                                            .into_bundle();
                                            router_for_connect.set_connected(
                                                bundle,
                                                format!("RPC v{}", session.protocol_version),
                                                session.read_only,
                                            );
                                            app.services.activity = Some(Rc::new(
                                                githunk_plugin_remote_client::WebSocketAsyncActivityBackend::new(
                                                    Rc::clone(&session.client),
                                                ),
                                            ));
                                            review_store_for_connect.replace(Rc::new(
                                                githunk_plugin_remote_client::WebSocketAsyncReviewStore::new(
                                                    Rc::clone(&session.client),
                                                    session.read_only,
                                                ),
                                            ));
                                            app.services.persistence = Rc::new(
                                                githunk_plugin_remote_client::WebSocketAsyncPersistenceStore::new(
                                                    Rc::clone(&session.client),
                                                    session.read_only,
                                                ),
                                            );
                                            app.set_terminal_executor(
                                                Some(Rc::new(
                                                    githunk_plugin_remote_client::WebSocketAsyncTerminalExecutor::new(
                                                        Rc::clone(&session.client),
                                                        session.read_only,
                                                    ),
                                                )),
                                                cx,
                                            );
                                            if !session.read_only {
                                                let client_settings = Rc::clone(&session.client);
                                                app.platform_callbacks.on_save_settings_json =
                                                    Some(Rc::new(move |json: String| {
                                                        let client = Rc::clone(&client_settings);
                                                        wasm_bindgen_futures::spawn_local(
                                                            async move {
                                                                if let Err(err) = client
                                                                    .save_settings_json(json)
                                                                    .await
                                                                {
                                                                    log::warn!(
                                                                        "Could not save remote settings: {err}"
                                                                    );
                                                                }
                                                            },
                                                        );
                                                    }));
                                                let client_keymap = Rc::clone(&session.client);
                                                app.platform_callbacks.on_save_keymap_json =
                                                    Some(Rc::new(move |json: String| {
                                                        let client = Rc::clone(&client_keymap);
                                                        wasm_bindgen_futures::spawn_local(
                                                            async move {
                                                                if let Err(err) = client
                                                                    .save_keymap_json(json)
                                                                    .await
                                                                {
                                                                    log::warn!(
                                                                        "Could not save remote keymap: {err}"
                                                                    );
                                                                }
                                                            },
                                                        );
                                                    }));
                                            }

                                            if first_connect {
                                                app.apply_remote_bootstrap_state(
                                                    origin_for_connect.clone(),
                                                    session.settings_json.as_deref(),
                                                    session.keymap_json.as_deref(),
                                                    session.workspaces_json.as_deref(),
                                                    &session.discovered_repos,
                                                    window,
                                                    cx,
                                                );

                                                let has_saved_tabs =
                                                    !app.tab_state.workspaces.tabs().is_empty();
                                                if has_saved_tabs {
                                                    app.restore_repositories(cx);
                                                } else {
                                                    app.tab_state.session_restored = true;
                                                }

                                                if let Some(repo) = repo_param.clone() {
                                                    app.open_repository_for_origin(
                                                        origin_for_connect.clone(),
                                                        PathBuf::from(repo),
                                                        true,
                                                        cx,
                                                    );
                                                } else if !has_saved_tabs
                                                    && let Some(repo) = session
                                                        .discovered_repos
                                                        .first()
                                                        .map(|r| r.path.clone())
                                                {
                                                    app.open_repository_for_origin(
                                                        origin_for_connect.clone(),
                                                        PathBuf::from(repo),
                                                        true,
                                                        cx,
                                                    );
                                                }
                                            } else {
                                                app.tab_state.open_error = None;
                                                app.sync_remote_connection_badge(cx);
                                                cx.notify();
                                            }
                                        })
                                    });
                                    if updated.is_err() {
                                        break;
                                    }
                                    Some(client_for_watch)
                                }
                                Err(err) => {
                                    let updated = window_handle.update(cx, |_, _, cx| {
                                        shell_weak.update(cx, |app, cx| {
                                            router_for_connect.set_error(err.clone());
                                            app.tab_state.open_error = Some(err.clone());
                                            app.sync_remote_connection_badge(cx);
                                            cx.notify();
                                        })
                                    });
                                    if updated.is_err() {
                                        break;
                                    }
                                    None
                                }
                            };

                            if let Some(client) = connected_client {
                                let reason = client
                                    .wait_closed()
                                    .await
                                    .unwrap_or_else(|_| "connection closed".to_owned());
                                let updated = window_handle.update(cx, |_, _, cx| {
                                    shell_weak.update(cx, |app, cx| {
                                        router_for_connect.disconnect(&origin_for_connect);
                                        router_for_connect.set_error(format!(
                                            "{reason}; reconnecting..."
                                        ));
                                        app.sync_remote_connection_badge(cx);
                                        cx.notify();
                                    })
                                });
                                if updated.is_err() {
                                    break;
                                }
                            }

                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(backoff_ms))
                                .await;
                            backoff_ms = (backoff_ms * 2).min(15_000);
                        }
                    })
                    .detach();
                }

                let _ = (&endpoint, &swappable_review_store);
                let host_view = WebShellHost::wrap(shell, window, cx);
                cx.new(|cx| gpui_kit::component::Root::new(host_view, window, cx))
            })
            .detach_and_log_err(cx);
        });
}

#[cfg(target_family = "wasm")]
struct WebConnectedSession {
    client: Rc<githunk_plugin_remote_client::WebSocketRpcClient>,
    discovered_repos: Vec<githunk_git_types::RepoSummary>,
    settings_json: Option<String>,
    keymap_json: Option<String>,
    workspaces_json: Option<String>,
    read_only: bool,
    protocol_version: u32,
}

#[cfg(target_family = "wasm")]
async fn connect_web_session(
    ws_url: &str,
    auth_token: Option<String>,
) -> Result<WebConnectedSession, String> {
    let client = Rc::new(
        githunk_plugin_remote_client::WebSocketRpcClient::connect(ws_url)
            .await
            .map_err(|e| e.to_string())?,
    );
    let caps = client
        .handshake("githunk-web", auth_token)
        .await
        .map_err(|e| e.to_string())?;
    let discovered_repos = client.discover_repos().await.unwrap_or_default();
    let settings_json = client.load_settings_json().await.ok().flatten();
    let keymap_json = client.load_keymap_json().await.ok().flatten();
    let workspaces_json = client.load_workspaces_json().await.ok().flatten();

    Ok(WebConnectedSession {
        client,
        discovered_repos,
        settings_json,
        keymap_json,
        workspaces_json,
        read_only: caps.read_only,
        protocol_version: caps.protocol_version,
    })
}

#[cfg(target_family = "wasm")]
fn current_ws_url() -> String {
    if let Some(window) = web_sys::window() {
        let location = window.location();
        if let (Ok(protocol), Ok(host)) = (location.protocol(), location.host()) {
            return derive_ws_url(&protocol, &host);
        }
    }
    "/ws".to_owned()
}

#[cfg(target_family = "wasm")]
fn current_repo_query_param() -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    parse_query_param(&search, "repo")
}

#[cfg(target_family = "wasm")]
fn take_token_query_param_and_scrub_url() -> Option<String> {
    let window = web_sys::window()?;
    let location = window.location();
    let search = location.search().ok()?;
    let token = parse_query_param(&search, "token")?;
    let cleaned_search = strip_query_param(&search, "token");
    if let (Ok(pathname), Ok(hash), Ok(history)) =
        (location.pathname(), location.hash(), window.history())
    {
        let new_url = format!("{pathname}{cleaned_search}{hash}");
        let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&new_url));
    }
    Some(token)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_app_host_and_demo_services_wire_app_shell() {
        let host = WebAppHost;
        assert!(!host.capabilities().is_desktop);

        let (services, demo_path) = build_demo_services();
        assert_eq!(services.router.default_origin(), RepoOrigin::Demo);
        assert!(services.router.supports(&RepoOrigin::Demo));
        assert!(!services.router.supports(&RepoOrigin::Local));
        assert!(services.router.resolve(&RepoOrigin::Demo).is_some());
        assert!(services.router.resolve(&RepoOrigin::Local).is_none());
        assert!(!demo_path.as_os_str().is_empty());
    }

    #[test]
    fn web_backend_router_tracks_connection_lifecycle() {
        let origin = RepoOrigin::RemoteWeb {
            endpoint: "wss://example.com/ws".to_owned(),
        };
        let router = WebBackendRouter::new(origin.clone(), OriginConnectionState::Connecting);
        assert_eq!(router.default_origin(), origin);
        assert!(router.resolve(&origin).is_none());
        assert_eq!(
            router.connection_state(&origin),
            OriginConnectionState::Connecting
        );

        let demo_bundle = Rc::new(DemoAsyncGitService::new()).into_bundle();
        router.set_connected(demo_bundle, "RPC v1".to_owned(), false);
        assert!(router.resolve(&origin).is_some());
        assert_eq!(
            router.connection_state(&origin),
            OriginConnectionState::Connected {
                server_version: "RPC v1".to_owned(),
                read_only: false,
            }
        );

        router.disconnect(&origin);
        assert!(router.resolve(&origin).is_none());
        assert_eq!(
            router.connection_state(&origin),
            OriginConnectionState::Disconnected
        );
    }

    #[test]
    fn derives_ws_url_parses_and_strips_query_params() {
        let http_host = "example.com";
        assert_eq!(
            derive_ws_url("http:", http_host),
            format!("{}://{http_host}/ws", "ws")
        );
        assert_eq!(
            derive_ws_url("https:", http_host),
            format!("{}://{http_host}/ws", "wss")
        );
        assert_eq!(
            parse_query_param("?repo=%2Fhome%2Fdev%2Fgithunk&token=abc", "repo"),
            Some("/home/dev/githunk".to_owned())
        );
        assert_eq!(
            parse_query_param("?repo=/a&token=abc", "token"),
            Some("abc".to_owned())
        );
        assert_eq!(strip_query_param("?repo=/a&token=abc", "token"), "?repo=/a");
        assert_eq!(strip_query_param("?token=abc", "token"), "");
        assert_eq!(parse_query_param("?repo=", "repo"), None);
    }

    #[test]
    fn open_url_allows_only_http_and_https_without_controls() {
        assert!(is_safe_external_url("https://github.com/org/repo"));
        assert!(is_safe_external_url("http://localhost:4173"));
        assert!(!is_safe_external_url("javascript:alert(1)"));
        assert!(!is_safe_external_url("data:text/html,<h1>x</h1>"));
        assert!(!is_safe_external_url("file:///etc/passwd"));
        assert!(!is_safe_external_url("https://example.com/\n"));
    }

    #[test]
    fn export_mime_types_match_expected_extensions() {
        assert_eq!(
            mime_type_for_export_path(Path::new("review.md")),
            "text/markdown;charset=utf-8"
        );
        assert_eq!(
            mime_type_for_export_path(Path::new("REPORT.MARKDOWN")),
            "text/markdown;charset=utf-8"
        );
        assert_eq!(
            mime_type_for_export_path(Path::new("report.csv")),
            "text/csv;charset=utf-8"
        );
        assert_eq!(
            mime_type_for_export_path(Path::new("settings.json")),
            "application/json;charset=utf-8"
        );
        assert_eq!(
            mime_type_for_export_path(Path::new("notes.txt")),
            "text/plain;charset=utf-8"
        );
        assert_eq!(
            mime_type_for_export_path(Path::new("archive.bin")),
            "application/octet-stream"
        );
    }

    #[test]
    fn demo_terminal_executor_runs_git_and_shell_commands() {
        let (services, demo_path) = build_demo_services();
        let exec = services
            .terminal
            .expect("demo terminal executor configured");

        fn poll_ready<T>(mut fut: BoxFuture<'_, T>) -> T {
            let waker = std::task::Waker::noop();
            let mut cx = std::task::Context::from_waker(waker);
            match fut.as_mut().poll(&mut cx) {
                std::task::Poll::Ready(val) => val,
                std::task::Poll::Pending => panic!("demo future should be immediately ready"),
            }
        }

        let status =
            poll_ready(exec.run_command(demo_path.clone(), "git status".to_owned())).unwrap();
        assert_eq!(status.exit_code, 0);
        assert!(status.stdout.contains("On branch"));

        let log = poll_ready(exec.run_command(demo_path.clone(), "git log".to_owned())).unwrap();
        assert_eq!(log.exit_code, 0);
        assert!(!log.stdout.trim().is_empty());

        let pwd = poll_ready(exec.run_command(demo_path.clone(), "pwd".to_owned())).unwrap();
        assert_eq!(pwd.exit_code, 0);
        assert!(
            pwd.stdout
                .contains(&demo_path.to_string_lossy().into_owned())
        );

        let unknown =
            poll_ready(exec.run_command(demo_path, "nonexistent_cmd".to_owned())).unwrap();
        assert_eq!(unknown.exit_code, 127);
        assert!(unknown.stderr.contains("not available"));
    }
}
