macro_rules! t {
    ($($tokens:tt)*) => {
        rust_i18n::t!($($tokens)*)
    };
}
pub(crate) use t;

pub(crate) use githunk_logger::app_log;
mod cli;
mod custom_commands;
mod dock;
mod drag_drop;
mod events;
mod i18n;
mod keymap;
mod open_in;
mod pet_window;
mod pet_window_platform;
mod resource_limits;
mod settings;
#[cfg_attr(windows, allow(dead_code))]
mod shell_environment;
mod state;
mod themes;
mod tray;
mod ui;
mod update_view;
mod workspaces;

mod actions;
mod app;

use std::path::PathBuf;
use std::time::Instant;

use gpui_kit::component::TitleBar;
use gpui_kit::*;

rust_i18n::i18n!("locales", fallback = "en");

pub(crate) use actions::*;
pub(crate) use app::*;
#[cfg(test)]
use state::repo_tab::{ActiveDiff, RepoTab};

#[derive(Default)]
struct MainWindowState {
    window: Option<WindowHandle<gpui_kit::base::Root>>,
    app: Option<Entity<GitHunk>>,
    _pet_window_manager: Option<Entity<pet_window::PetFloatingWindowManager>>,
}

impl Global for MainWindowState {}

struct IpcServerGlobal(#[allow(dead_code)] Option<cli::IpcServerGuard>);

impl Global for IpcServerGlobal {}

#[cfg(target_os = "macos")]
fn register_system_fonts(cx: &mut App) {
    use std::borrow::Cow;

    let text_system = cx.text_system();
    let available = text_system.all_font_names();
    let missing: Vec<&'static str> = [
        ("Helvetica", "/System/Library/Fonts/Helvetica.ttc"),
        ("Menlo", "/System/Library/Fonts/Menlo.ttc"),
    ]
    .into_iter()
    .filter_map(|(family, path)| (!available.iter().any(|name| name == family)).then_some(path))
    .collect();
    if missing.is_empty() {
        return;
    }
    let fonts = missing
        .into_iter()
        .filter_map(|path| std::fs::read(path).ok().map(Cow::Owned))
        .collect::<Vec<_>>();
    if !fonts.is_empty() {
        text_system
            .add_fonts(fonts)
            .expect("failed to register macOS system fonts");
    }
}

fn default_window_size(visible: Option<gpui_kit::Size<Pixels>>) -> gpui_kit::Size<Pixels> {
    match visible {
        None => size(px(1800.), px(1080.)),
        Some(display) => {
            let max_width = f32::from(display.width);
            let max_height = f32::from(display.height);
            let width = (max_width * 0.92)
                .clamp(1760.0, 2048.0)
                .min(max_width)
                .round();
            let height = (max_height * 0.92)
                .clamp(1060.0, 1240.0)
                .min(max_height)
                .round();
            size(px(width), px(height))
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct WindowBuildTimings {
    app_new_ms: u64,
    root_ms: u64,
}

type MainWindowOpenResult = Result<(
    WindowHandle<gpui_kit::base::Root>,
    Entity<GitHunk>,
    WindowBuildTimings,
)>;

fn create_main_window(startup: Option<StartupConfig>, cx: &mut App) -> Task<MainWindowOpenResult> {
    let initial_size = default_window_size(
        cx.primary_display()
            .map(|display| display.visible_bounds().size),
    );
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            initial_size,
            cx,
        ))),
        window_min_size: Some(size(px(960.), px(640.))),
        ..TitleBar::window_options()
    };
    #[cfg(target_os = "macos")]
    if let Some(titlebar) = &mut options.titlebar {
        titlebar.traffic_light_position = Some(point(px(12.0), px(13.0)));
    }
    let mut startup = startup;
    let app_view = std::rc::Rc::new(std::cell::RefCell::new(None));
    let app_view_for_build = app_view.clone();
    let build_timings = std::rc::Rc::new(std::cell::Cell::new(WindowBuildTimings::default()));
    let build_timings_for_cb = build_timings.clone();
    let pet_parts = std::rc::Rc::new(std::cell::RefCell::new(None));
    let pet_parts_for_build = pet_parts.clone();
    let window_task = cx.open_window(options, move |window, cx| {
        let app_new_started = Instant::now();
        let startup = startup.take().unwrap_or_else(StartupConfig::load);
        let app = cx.new(|cx| GitHunk::new_with_startup_config(startup, window, cx));
        let app_new_ms = app_new_started.elapsed().as_millis() as u64;
        let root_started = Instant::now();
        let (pet_controller, pet_overlay) = {
            let app_ref = app.read(cx);
            (
                app_ref.pet_controller.clone(),
                app_ref.pet_roam_overlay_view.clone(),
            )
        };
        let context_menu_host =
            cx.new(|_| pet_window::PetContextMenuHost::new(pet_controller.clone()));
        *pet_parts_for_build.borrow_mut() = Some((
            pet_controller.clone(),
            pet_overlay.clone(),
            context_menu_host.clone(),
        ));
        let app_for_drop = app.downgrade();
        let drop_target = drag_drop::install_with_pet_overlay(
            app.clone(),
            pet_controller,
            pet_overlay,
            context_menu_host,
            window,
            cx,
            move |paths, cx| {
                if let Some(app) = app_for_drop.upgrade() {
                    app.update(cx, |app, cx| app.open_repositories(paths.to_vec(), cx));
                }
            },
        );
        *app_view_for_build.borrow_mut() = Some(app);
        let root = cx.new(|cx| gpui_kit::base::Root::new(drop_target, window, cx));
        window.activate_window();
        build_timings_for_cb.set(WindowBuildTimings {
            app_new_ms,
            root_ms: root_started.elapsed().as_millis() as u64,
        });
        root
    });
    cx.spawn(async move |cx| {
        let handle = window_task.await?;
        let app = app_view
            .borrow_mut()
            .take()
            .expect("GitHunk window content was created");
        let timings = build_timings.get();
        let (pet_controller, pet_overlay, context_menu_host) = pet_parts
            .borrow_mut()
            .take()
            .expect("GitHunk pet parts were created");
        cx.update(|cx| {
            let pet_window_manager = pet_window::PetFloatingWindowManager::install(
                handle,
                pet_controller,
                pet_overlay,
                context_menu_host,
                cx,
            );
            cx.set_global(MainWindowState {
                window: Some(handle),
                app: Some(app.clone()),
                _pet_window_manager: Some(pet_window_manager),
            });
        });
        Ok((handle, app, timings))
    })
}

/// Ensures the live main window exists (bringing it to the foreground or
/// creating a new one if all windows were closed) and runs `on_ready` once it
/// is available, keeping tray and Dock actions functional.
fn with_main_window(
    cx: &mut App,
    on_ready: impl FnOnce(WindowHandle<gpui_kit::base::Root>, Entity<GitHunk>, &mut App) + 'static,
) {
    let existing = cx.try_global::<MainWindowState>().and_then(|state| {
        let handle = state.window?;
        let app = state.app.clone()?;
        let is_open = cx
            .windows()
            .iter()
            .any(|window| window.window_id() == handle.window_id());
        is_open.then_some((handle, app))
    });
    cx.activate(true);
    if let Some((handle, app)) = existing {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
        on_ready(handle, app, cx);
        return;
    }
    let open_task = create_main_window(None, cx);
    cx.spawn(async move |cx| match open_task.await {
        Ok((handle, app, _)) => {
            cx.update(|cx| {
                app.update(cx, |app, cx| app.start_session(cx));
                on_ready(handle, app, cx);
            });
        }
        Err(error) => log::error!("failed to open GitHunk window: {error}"),
    })
    .detach();
}

fn ensure_main_window(cx: &mut App) {
    with_main_window(cx, |_, _, _| {});
}

fn open_repository_picker_in_main_window(cx: &mut App) {
    with_main_window(cx, |handle, app, cx| {
        let _ = handle.update(cx, |_, window, cx| {
            app.update(cx, |app, cx| app.open_picker(window, cx));
        });
    });
}

fn open_paths_in_main_window(paths: Vec<PathBuf>, cx: &mut App) {
    if paths.is_empty() {
        return;
    }
    with_main_window(cx, move |_, app, cx| {
        app.update(cx, |app, cx| app.open_repositories(paths, cx));
    });
}

fn open_settings_in_main_window(cx: &mut App) {
    with_main_window(cx, |_, app, cx| {
        app.update(cx, |app, cx| app.open_settings(cx));
    });
}

fn open_command_palette_in_main_window(cx: &mut App) {
    with_main_window(cx, |handle, app, cx| {
        let _ = handle.update(cx, |_, window, cx| {
            app.update(cx, |app, cx| app.open_command_palette(window, cx));
        });
    });
}

fn refresh_in_main_window(cx: &mut App) {
    with_main_window(cx, |handle, _, cx| {
        let _ = handle.update(cx, |_, window, cx| {
            window.dispatch_action(Box::new(Refresh), cx);
        });
    });
}

fn main() {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let cli_env_set = std::env::var_os(cli::CLI_ENV_FLAG).is_some();
    let cli_paths = match cli::parse_cli_args(std::env::args_os().skip(1), &cwd, cli_env_set) {
        cli::CliAction::PrintVersion => {
            println!("{}", cli::version_text());
            return;
        }
        cli::CliAction::PrintHelp => {
            print!("{}", cli::help_text());
            return;
        }
        cli::CliAction::Launch { paths, detach, .. } => {
            if cli::try_forward_to_running_instance(&paths) {
                return;
            }
            if detach && cli::spawn_detached_gui(&paths).is_ok() {
                return;
            }
            paths
        }
    };

    // Raise the soft file-descriptor limit before worker pools or child Git
    // processes start so multi-repository sessions do not exhaust macOS's
    // default 256-FD soft limit.
    let fd_headroom = resource_limits::ensure_file_descriptor_headroom();
    // Initialize the subprocess spawner and isolated Git worker pools on the
    // main thread (unmasked signal mask) before GPUI dispatches background work
    // onto macOS GCD queues, which block `SIGCHLD` and would otherwise hang
    // .NET credential helpers like GCM.
    githunk_git_core::init_process_spawner();
    githunk_executor::init_git_executor();
    let app_started = Instant::now();
    // Preload small JSON config files in parallel while Cocoa/GPUI bootstraps
    // so startup reads each file only once off the main thread.
    let preload_config = std::thread::spawn(StartupConfig::load);
    let (events, receiver) = events::install();
    let events_for_urls = events.clone();
    let events_for_ipc = events.clone();
    let ipc_guard = cli::start_ipc_server(move |request| {
        if !request.paths.is_empty() {
            events_for_ipc.send(events::AppEvent::OpenPaths(request.paths));
        } else if request.activate {
            events_for_ipc.send(events::AppEvent::Action(events::AppAction::ActivateWindow));
        }
    });

    let application = gpui_kit::application().with_assets(gpui_kit::assets::AllAssets);
    application.on_open_urls(move |urls| {
        let paths = dock::parse_open_urls(&urls);
        if !paths.is_empty() {
            events_for_urls.send(events::AppEvent::OpenPaths(paths));
        }
    });
    application.on_reopen(|cx| {
        ensure_main_window(cx);
    });

    application.run(move |cx| {
        let gpui_boot_ms = app_started.elapsed().as_millis() as u64;
        let _events = events;
        cx.set_global(IpcServerGlobal(ipc_guard));
        let kit_init_started = Instant::now();
        gpui_kit::init(cx);
        #[cfg(target_os = "macos")]
        {
            cx.set_activation_policy(gpui_kit::ActivationPolicy::Regular);
            dock::apply_runtime_app_icon();
        }
        let kit_init_ms = kit_init_started.elapsed().as_millis() as u64;
        let config_started = Instant::now();
        let startup_config = preload_config
            .join()
            .unwrap_or_else(|_| StartupConfig::load());
        let startup_theme = startup_config.settings.theme;
        let startup_zoom = settings::sanitize_ui_zoom(startup_config.settings.ui_zoom);
        cx.set_global(CurrentUiZoom(startup_zoom));
        let startup_code_font_size =
            settings::sanitize_code_diff_font_size(startup_config.settings.code_diff_font_size);
        cx.set_global(app::CurrentCodeDiffFontSize(startup_code_font_size));
        let startup_recent_paths = startup_config.workspaces.repository_paths();
        i18n::apply(startup_config.settings.language);
        if let Some(directory) = settings::default_path().parent() {
            let _ = githunk_git_core::oplog::enable_with_retention(
                directory.join("logs"),
                startup_config.settings.log_retention_days,
            );
        }
        app_log::install_logger();
        match &fd_headroom {
            Ok(report) => {
                if report.previous_soft != report.current_soft {
                    app_log::info(
                        "app",
                        "rlimit-nofile",
                        format!(
                            "soft={:?} -> {:?} (hard={:?})",
                            report.previous_soft, report.current_soft, report.hard
                        ),
                    );
                }
            }
            Err(error) => {
                app_log::warn("app", "rlimit-nofile", format!("failed to raise: {error}"));
            }
        }
        let config_ms = config_started.elapsed().as_millis() as u64;
        let fonts_theme_started = Instant::now();
        #[cfg(target_os = "macos")]
        register_system_fonts(cx);
        apply_theme(startup_theme, None, cx);
        let fonts_theme_ms = fonts_theme_started.elapsed().as_millis() as u64;

        let dock_tray_started = Instant::now();
        // Global action handlers keep Dock menu and menu bar items functional
        // even when all windows are closed.
        cx.on_action(|_: &OpenRepository, cx| open_repository_picker_in_main_window(cx));
        cx.on_action(|action: &OpenRecentRepository, cx| {
            open_paths_in_main_window(vec![action.path.clone()], cx);
        });
        cx.on_action(|_: &OpenSettings, cx| open_settings_in_main_window(cx));
        cx.on_action(|_: &OpenCommandPalette, cx| open_command_palette_in_main_window(cx));
        cx.on_action(|_: &CheckUpdates, cx| githunk_updater::check(true, cx));
        cx.on_action(|_: &QuitApp, cx| cx.quit());

        events::set_action_handler(cx, |action, cx| match action {
            events::AppAction::ActivateWindow => ensure_main_window(cx),
            events::AppAction::OpenRepository => open_repository_picker_in_main_window(cx),
            events::AppAction::OpenRecentRepository(path) => {
                open_paths_in_main_window(vec![path.clone()], cx);
            }
            events::AppAction::OpenSettings => open_settings_in_main_window(cx),
            events::AppAction::Refresh => refresh_in_main_window(cx),
        });
        events::set_open_paths_handler(cx, open_paths_in_main_window);
        events::set_tray_menu_handler(cx, tray::dispatch_menu);
        events::listen(receiver, cx);

        dock::refresh_with_store(&startup_config.workspaces, cx);
        tray::init_with_recent(startup_recent_paths, cx);
        githunk_updater::init(cx, githunk_updater::default_check_path());
        githunk_updater::set_open_window_handler(cx, update_view::open_first);
        let dock_tray_ms = dock_tray_started.elapsed().as_millis() as u64;

        let window_started = Instant::now();
        let open_task = create_main_window(Some(startup_config), cx);
        cx.spawn(async move |cx| {
            let (_, app, window_timings) = open_task.await.expect("failed to open GitHunk window");
            let window_ms = window_started.elapsed().as_millis() as u64;
            cx.update(|cx| {
                githunk_updater::schedule_automatic_check(cx);
                app_log::timed(
                    "app",
                    "startup",
                    format!(
                        "locale={}, theme={:?} (gpui_boot={}ms, kit_init={}ms, config={}ms, fonts_theme={}ms, dock_tray={}ms, window={}ms[app_new={}ms, root={}ms])",
                        i18n::current(),
                        startup_theme,
                        gpui_boot_ms,
                        kit_init_ms,
                        config_ms,
                        fonts_theme_ms,
                        dock_tray_ms,
                        window_ms,
                        window_timings.app_new_ms,
                        window_timings.root_ms,
                    ),
                    app_started,
                );
                app.update(cx, |app, cx| {
                    app.start_session(cx);
                    if !cli_paths.is_empty() {
                        app.open_repositories(cli_paths, cx);
                    }
                });
            });
        })
        .detach();
    });
}

#[cfg(test)]
mod tests;
