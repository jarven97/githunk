macro_rules! t {
    ($($tokens:tt)*) => {
        rust_i18n::t!($($tokens)*)
    };
}
pub(crate) use t;

pub(crate) use githunk_logger::app_log;
mod autostart;
mod cli;
mod dock;
mod drag_drop;
mod events;
mod global_hotkey;
#[cfg(feature = "plugin-pet")]
mod pet_window;
#[cfg(feature = "plugin-pet")]
mod pet_window_platform;
mod platform_host;
mod secrets;
#[cfg(feature = "plugin-terminal")]
mod terminal_pty_host;
pub(crate) use githunk_ui::{actions, i18n, keymap, settings};
#[cfg(test)]
mod desktop_tests;
mod tray;
mod update_view;
mod updater_host;
mod workspaces;

pub(crate) use githunk_workbench::shell as app;
pub(crate) type GitHunk = githunk_workbench::AppShell;

use std::path::PathBuf;
use std::time::Instant;

use gpui_kit::component::TitleBar;
use gpui_kit::*;

rust_i18n::i18n!("../../crates/ui/locales", fallback = "en");

use actions::{
    CheckUpdates, OpenCommandPalette, OpenRecentRepository, OpenRepository, OpenSettings, QuitApp,
    Refresh,
};
pub(crate) use app::{CurrentUiZoom, StartupConfig, apply_theme};

type MainWindowReadyCallback =
    Box<dyn FnOnce(WindowHandle<gpui_kit::base::Root>, Entity<GitHunk>, &mut App) + 'static>;

#[derive(Default)]
struct MainWindowState {
    window: Option<WindowHandle<gpui_kit::base::Root>>,
    app: Option<Entity<GitHunk>>,
    opening: bool,
    pending: Vec<MainWindowReadyCallback>,
    #[cfg(feature = "plugin-pet")]
    _pet_window_manager: Option<Entity<pet_window::PetFloatingWindowManager>>,
    #[cfg(feature = "plugin-pet")]
    _pet_lifecycle_sub: Option<Subscription>,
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
    if !fonts.is_empty()
        && let Err(err) = text_system.add_fonts(fonts)
    {
        log::warn!("failed to register macOS system fonts: {err}");
    }
}

const MAIN_WINDOW_MIN_WIDTH: f32 = 960.0;
const MAIN_WINDOW_MIN_HEIGHT: f32 = 640.0;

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

fn rect_intersection_area(a: Bounds<Pixels>, b: Bounds<Pixels>) -> f32 {
    let left = f32::from(a.left()).max(f32::from(b.left()));
    let right = f32::from(a.right()).min(f32::from(b.right()));
    let top = f32::from(a.top()).max(f32::from(b.top()));
    let bottom = f32::from(a.bottom()).min(f32::from(b.bottom()));
    (right - left).max(0.0) * (bottom - top).max(0.0)
}

fn clamp_bounds_into_display(
    rect: Bounds<Pixels>,
    display: Bounds<Pixels>,
    min_size: Size<Pixels>,
) -> Bounds<Pixels> {
    let disp_x = f32::from(display.origin.x);
    let disp_y = f32::from(display.origin.y);
    let disp_w = f32::from(display.size.width).max(1.0);
    let disp_h = f32::from(display.size.height).max(1.0);
    let min_w = f32::from(min_size.width).min(disp_w);
    let min_h = f32::from(min_size.height).min(disp_h);
    let width = f32::from(rect.size.width).clamp(min_w, disp_w).round();
    let height = f32::from(rect.size.height).clamp(min_h, disp_h).round();
    let max_x = disp_x + (disp_w - width).max(0.0);
    let max_y = disp_y + (disp_h - height).max(0.0);
    let x = f32::from(rect.origin.x).clamp(disp_x, max_x).round();
    let y = f32::from(rect.origin.y).clamp(disp_y, max_y).round();
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

fn center_size_in_display(
    desired: Size<Pixels>,
    display: Bounds<Pixels>,
    min_size: Size<Pixels>,
) -> Bounds<Pixels> {
    let disp_x = f32::from(display.origin.x);
    let disp_y = f32::from(display.origin.y);
    let disp_w = f32::from(display.size.width).max(1.0);
    let disp_h = f32::from(display.size.height).max(1.0);
    let min_w = f32::from(min_size.width).min(disp_w);
    let min_h = f32::from(min_size.height).min(disp_h);
    let width = f32::from(desired.width).clamp(min_w, disp_w).round();
    let height = f32::from(desired.height).clamp(min_h, disp_h).round();
    let x = (disp_x + (disp_w - width) * 0.5).round();
    let y = (disp_y + (disp_h - height) * 0.5).round();
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

/// Resolves initial window bounds from persisted geometry, clamping it into
/// connected display visible bounds so unplugging an external monitor or
/// changing DPI never leaves the main window off-screen.
fn resolve_initial_window_bounds(
    saved: Option<settings::SavedWindowBounds>,
    displays: &[Bounds<Pixels>],
    primary_visible: Option<Bounds<Pixels>>,
    min_size: Size<Pixels>,
) -> Option<WindowBounds> {
    let saved = saved.and_then(settings::SavedWindowBounds::sanitized)?;
    let saved_rect = Bounds::new(
        point(px(saved.x), px(saved.y)),
        size(px(saved.width), px(saved.height)),
    );
    let best_display = displays
        .iter()
        .copied()
        .map(|display| (display, rect_intersection_area(saved_rect, display)))
        .max_by(|a, b| a.1.total_cmp(&b.1));

    const MIN_VISIBLE_AREA: f32 = 120.0 * 80.0;
    let clamped = match best_display {
        Some((display, area)) if area >= MIN_VISIBLE_AREA => {
            clamp_bounds_into_display(saved_rect, display, min_size)
        }
        _ => {
            let fallback = primary_visible.or_else(|| displays.first().copied())?;
            center_size_in_display(saved_rect.size, fallback, min_size)
        }
    };

    Some(if saved.maximized {
        WindowBounds::Maximized(clamped)
    } else {
        WindowBounds::Windowed(clamped)
    })
}

fn saved_bounds_from_window(window: &Window) -> Option<settings::SavedWindowBounds> {
    match window.window_bounds() {
        WindowBounds::Windowed(bounds) => settings::SavedWindowBounds {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            width: f32::from(bounds.size.width),
            height: f32::from(bounds.size.height),
            maximized: false,
        }
        .sanitized(),
        WindowBounds::Maximized(bounds) => settings::SavedWindowBounds {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            width: f32::from(bounds.size.width),
            height: f32::from(bounds.size.height),
            maximized: true,
        }
        .sanitized(),
        WindowBounds::Fullscreen(_) => None,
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
    let min_size = size(px(MAIN_WINDOW_MIN_WIDTH), px(MAIN_WINDOW_MIN_HEIGHT));
    let primary_visible = cx.primary_display().map(|display| display.visible_bounds());
    let displays: Vec<Bounds<Pixels>> = cx
        .displays()
        .into_iter()
        .map(|display| display.visible_bounds())
        .collect();
    let saved_bounds = startup.as_ref().and_then(|cfg| cfg.settings.window_bounds);
    let window_bounds =
        resolve_initial_window_bounds(saved_bounds, &displays, primary_visible, min_size)
            .unwrap_or_else(|| {
                let initial_size = default_window_size(primary_visible.map(|b| b.size));
                WindowBounds::Windowed(Bounds::centered(None, initial_size, cx))
            });
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut options = WindowOptions {
        window_bounds: Some(window_bounds),
        window_min_size: Some(min_size),
        ..TitleBar::window_options()
    };
    #[cfg(target_os = "macos")]
    if let Some(titlebar) = &mut options.titlebar {
        let initial_zoom = startup
            .as_ref()
            .map(|cfg| cfg.settings.ui_zoom)
            .or_else(|| cx.try_global::<CurrentUiZoom>().map(|z| z.0))
            .unwrap_or(settings::UI_ZOOM_DEFAULT);
        titlebar.traffic_light_position = Some(
            githunk_ui::ui::titlebar::macos_traffic_light_position(initial_zoom),
        );
    }
    let mut startup = startup;
    let app_view = std::rc::Rc::new(std::cell::RefCell::new(None));
    let app_view_for_build = app_view.clone();
    let build_timings = std::rc::Rc::new(std::cell::Cell::new(WindowBuildTimings::default()));
    let build_timings_for_cb = build_timings.clone();
    #[cfg(feature = "plugin-pet")]
    let pet_parts = std::rc::Rc::new(std::cell::RefCell::new(None));
    #[cfg(feature = "plugin-pet")]
    let pet_parts_for_build = pet_parts.clone();
    #[cfg(feature = "plugin-pet")]
    let drop_target_holder = std::rc::Rc::new(std::cell::RefCell::new(None));
    #[cfg(feature = "plugin-pet")]
    let drop_target_for_build = drop_target_holder.clone();
    let window_task = cx.open_window(options, move |window, cx| {
        let app_new_started = Instant::now();
        let startup = startup
            .take()
            .unwrap_or_else(platform_host::load_startup_config);
        let app = cx.new(|cx| platform_host::new_desktop_app(startup, window, cx));
        let app_id = app.entity_id();
        let app_for_close = app.downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            app_for_close.upgrade().is_none_or(|app| {
                app.update(cx, |app, cx| app.handle_window_should_close(window, cx))
            })
        });
        app.update(cx, |_, cx| {
            cx.observe_window_bounds(window, |app, window, _| {
                let Some(next) = saved_bounds_from_window(window) else {
                    return;
                };
                if app.settings_form.settings.window_bounds != Some(next) {
                    app.settings_form.settings.window_bounds = Some(next);
                    app.save_settings();
                }
            })
            .detach();
        });
        let app_new_ms = app_new_started.elapsed().as_millis() as u64;
        let root_started = Instant::now();
        let app_for_drop = app.downgrade();
        #[cfg(feature = "plugin-pet")]
        let drop_target = {
            let initial_pet = app
                .read(cx)
                .plugins
                .services()
                .get::<githunk_pet::PetRuntimeServiceKey>()
                .map(|pet| (pet.controller.clone(), pet.roam_overlay.clone()));
            let initial_pet_parts = initial_pet.map(|(pet_controller, pet_overlay)| {
                let context_menu_host =
                    cx.new(|_| pet_window::PetContextMenuHost::new(pet_controller.clone()));
                (pet_controller, pet_overlay, context_menu_host)
            });
            *pet_parts_for_build.borrow_mut() = initial_pet_parts.clone();
            let dt = drag_drop::install_with_optional_pet_overlay(
                app.clone(),
                initial_pet_parts,
                window,
                cx,
                move |paths, cx| {
                    if let Some(app) = app_for_drop.upgrade() {
                        app.update(cx, |app, cx| app.open_repositories(paths.to_vec(), cx));
                    }
                },
            );
            *drop_target_for_build.borrow_mut() = Some(dt.clone());
            dt
        };
        #[cfg(not(feature = "plugin-pet"))]
        let drop_target = drag_drop::install(app.clone(), window, cx, move |paths, cx| {
            if let Some(app) = app_for_drop.upgrade() {
                app.update(cx, |app, cx| app.open_repositories(paths.to_vec(), cx));
            }
        });
        *app_view_for_build.borrow_mut() = Some(app);
        let root = cx.new(|cx| gpui_kit::base::Root::new(drop_target, window, cx));
        cx.observe_release(&root, move |_, cx| {
            if cx.has_global::<MainWindowState>() {
                #[cfg(feature = "plugin-pet")]
                let old_manager = {
                    let state = cx.global_mut::<MainWindowState>();
                    if state.app.as_ref().is_some_and(|a| a.entity_id() == app_id) {
                        state.window = None;
                        state.app = None;
                        state._pet_lifecycle_sub = None;
                        state._pet_window_manager.take()
                    } else {
                        None
                    }
                };
                #[cfg(feature = "plugin-pet")]
                if let Some(mgr) = old_manager {
                    mgr.update(cx, |mgr, cx| mgr.close_and_detach(cx));
                }
                #[cfg(not(feature = "plugin-pet"))]
                {
                    let state = cx.global_mut::<MainWindowState>();
                    if state.app.as_ref().is_some_and(|a| a.entity_id() == app_id) {
                        state.window = None;
                        state.app = None;
                    }
                }
            }
        })
        .detach();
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
        #[cfg(feature = "plugin-pet")]
        let drop_target = drop_target_holder
            .borrow_mut()
            .take()
            .expect("GitHunk drop target was created");
        let timings = build_timings.get();
        #[cfg(feature = "plugin-pet")]
        let initial_pet_parts = pet_parts.borrow_mut().take();
        cx.update(|cx| {
            #[cfg(feature = "plugin-pet")]
            let (pet_window_manager, pet_lifecycle_sub) = {
                let pet_window_manager =
                    initial_pet_parts.map(|(pet_controller, pet_overlay, context_menu_host)| {
                        pet_window::PetFloatingWindowManager::install(
                            handle,
                            pet_controller,
                            pet_overlay,
                            context_menu_host,
                            cx,
                        )
                    });
                let app_id = app.entity_id();
                let drop_target_weak = drop_target.downgrade();
                let pet_lifecycle_sub = cx.observe(&app, move |app, cx| {
                    let Some(drop_target) = drop_target_weak.upgrade() else {
                        return;
                    };
                    let next_pet = app
                        .read(cx)
                        .plugins
                        .services()
                        .get::<githunk_pet::PetRuntimeServiceKey>()
                        .map(|pet| (pet.controller.clone(), pet.roam_overlay.clone()));
                    let next_id = next_pet.as_ref().map(|(ctrl, _)| ctrl.entity_id());
                    if drop_target.read(cx).pet_controller_id() == next_id {
                        return;
                    }
                    let old_manager = if cx.has_global::<MainWindowState>() {
                        let state = cx.global_mut::<MainWindowState>();
                        if state.app.as_ref().is_some_and(|a| a.entity_id() == app_id) {
                            state._pet_window_manager.take()
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some(mgr) = old_manager {
                        mgr.update(cx, |mgr, cx| mgr.close_and_detach(cx));
                    }
                    match next_pet {
                        Some((pet_controller, pet_overlay)) => {
                            let context_menu_host = cx.new(|_| {
                                pet_window::PetContextMenuHost::new(pet_controller.clone())
                            });
                            drop_target.update(cx, |dt, cx| {
                                dt.attach_pet(
                                    pet_controller.clone(),
                                    pet_overlay.clone(),
                                    context_menu_host.clone(),
                                    cx,
                                );
                            });
                            let new_manager = pet_window::PetFloatingWindowManager::install(
                                handle,
                                pet_controller,
                                pet_overlay,
                                context_menu_host,
                                cx,
                            );
                            if cx.has_global::<MainWindowState>() {
                                let state = cx.global_mut::<MainWindowState>();
                                if state.app.as_ref().is_some_and(|a| a.entity_id() == app_id) {
                                    state._pet_window_manager = Some(new_manager);
                                }
                            }
                        }
                        None => {
                            drop_target.update(cx, |dt, cx| dt.detach_pet(cx));
                        }
                    }
                });
                (pet_window_manager, pet_lifecycle_sub)
            };
            let pending = if cx.has_global::<MainWindowState>() {
                std::mem::take(&mut cx.global_mut::<MainWindowState>().pending)
            } else {
                Vec::new()
            };
            cx.set_global(MainWindowState {
                window: Some(handle),
                app: Some(app.clone()),
                opening: false,
                pending,
                #[cfg(feature = "plugin-pet")]
                _pet_window_manager: pet_window_manager,
                #[cfg(feature = "plugin-pet")]
                _pet_lifecycle_sub: Some(pet_lifecycle_sub),
            });
        });
        Ok((handle, app, timings))
    })
}

fn finish_opening_main_window(
    result: MainWindowOpenResult,
    cx: &mut App,
) -> Option<(
    WindowHandle<gpui_kit::base::Root>,
    Entity<GitHunk>,
    WindowBuildTimings,
)> {
    match result {
        Ok((handle, app, timings)) => {
            app.update(cx, |app, cx| app.start_session(cx));
            let pending = if cx.has_global::<MainWindowState>() {
                let state = cx.global_mut::<MainWindowState>();
                state.opening = false;
                std::mem::take(&mut state.pending)
            } else {
                Vec::new()
            };
            for callback in pending {
                callback(handle, app.clone(), cx);
            }
            Some((handle, app, timings))
        }
        Err(error) => {
            if cx.has_global::<MainWindowState>() {
                let state = cx.global_mut::<MainWindowState>();
                state.opening = false;
                state.pending.clear();
            }
            log::error!("failed to open GitHunk window: {error}");
            None
        }
    }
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
    if cx
        .try_global::<MainWindowState>()
        .is_some_and(|state| state.opening)
    {
        cx.global_mut::<MainWindowState>()
            .pending
            .push(Box::new(on_ready));
        return;
    }
    if cx.try_global::<MainWindowState>().is_none() {
        cx.set_global(MainWindowState::default());
    }
    {
        #[cfg(feature = "plugin-pet")]
        let old_manager = {
            let state = cx.global_mut::<MainWindowState>();
            state.window = None;
            state.app = None;
            state._pet_lifecycle_sub = None;
            state.opening = true;
            state.pending.push(Box::new(on_ready));
            state._pet_window_manager.take()
        };
        #[cfg(feature = "plugin-pet")]
        if let Some(mgr) = old_manager {
            mgr.update(cx, |mgr, cx| mgr.close_and_detach(cx));
        }
        #[cfg(not(feature = "plugin-pet"))]
        {
            let state = cx.global_mut::<MainWindowState>();
            state.window = None;
            state.app = None;
            state.opening = true;
            state.pending.push(Box::new(on_ready));
        }
    }
    let open_task = create_main_window(None, cx);
    cx.spawn(async move |cx| {
        let res = open_task.await;
        cx.update(|cx| {
            let _ = finish_opening_main_window(res, cx);
        });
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

fn execute_cli_invocation_in_main_window(
    invocation: githunk_workbench::CliInvocation,
    reply: std::sync::mpsc::SyncSender<cli::IpcResponse>,
    cx: &mut App,
) {
    with_main_window(cx, move |handle, app, cx| {
        let response = match handle.update(cx, |_, window, cx| {
            GitHunk::dispatch_cli_invocation(&app, &invocation, window, cx)
        }) {
            Ok(outcome) => cli::IpcResponse::from_outcome(&outcome),
            Err(error) => cli::IpcResponse::error(1, format!("failed to access window: {error}")),
        };
        let _ = reply.send(response);
    });
}

fn emit_ipc_response_and_exit(response: cli::IpcResponse) -> ! {
    if let Some(stdout) = response.stdout
        && !stdout.is_empty()
    {
        print!("{stdout}");
        if !stdout.ends_with('\n') {
            println!();
        }
    }
    if let Some(stderr) = response.stderr
        && !stderr.is_empty()
    {
        eprint!("{stderr}");
        if !stderr.ends_with('\n') {
            eprintln!();
        }
    }
    std::process::exit(response.exit_code);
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

fn request_quit_app(cx: &mut App) {
    let target = cx
        .try_global::<MainWindowState>()
        .and_then(|state| state.window.zip(state.app.clone()));
    if let Some((handle, app)) = target {
        let updated = handle.update(cx, |_, window, cx| {
            window.activate_window();
            app.update(cx, |app, cx| app.request_quit_app(window, cx));
        });
        if updated.is_ok() {
            return;
        }
    }
    cx.quit();
}

fn main() {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let cli_env_set = std::env::var_os(cli::CLI_ENV_FLAG).is_some();
    let known_commands = platform_host::desktop_cli_commands();
    let (cli_paths, cli_invocation, cli_silent) = match cli::parse_cli_args(
        std::env::args_os().skip(1),
        &cwd,
        cli_env_set,
        &known_commands,
    ) {
        cli::CliAction::PrintVersion => {
            println!("{}", cli::version_text());
            return;
        }
        cli::CliAction::PrintHelp => {
            print!("{}", cli::help_text(&known_commands));
            return;
        }
        cli::CliAction::PrintCommandHelp(spec) => {
            print!("{}", cli::command_help_text(&spec));
            return;
        }
        cli::CliAction::Launch {
            paths,
            detach,
            silent,
            ..
        } => {
            if cli::try_forward_to_running_instance(&paths).is_some() {
                return;
            }
            if detach && cli::spawn_detached_gui(&paths, silent).is_ok() {
                return;
            }
            (paths, None, silent)
        }
        cli::CliAction::RunCommand {
            invocation, detach, ..
        } => {
            if let Some(response) = cli::try_forward_command_to_running_instance(&invocation) {
                emit_ipc_response_and_exit(response);
            }
            if detach && cli::spawn_detached_gui_for_command(&invocation).is_ok() {
                return;
            }
            (Vec::new(), Some(invocation), false)
        }
    };

    // Raise the soft file-descriptor limit before worker pools or child Git
    // processes start so multi-repository sessions do not exhaust macOS's
    // default 256-FD soft limit.
    let fd_headroom = githunk_git_core::ensure_file_descriptor_headroom();
    // Initialize the subprocess spawner and isolated Git worker pools on the
    // main thread (unmasked signal mask) before GPUI dispatches background work
    // onto macOS GCD queues, which block `SIGCHLD` and would otherwise hang
    // .NET credential helpers like GCM.
    githunk_git_core::init_process_spawner();
    githunk_executor::init_git_executor();
    let app_started = Instant::now();
    // Preload small JSON config files in parallel while Cocoa/GPUI bootstraps
    // so startup reads each file only once off the main thread.
    let preload_config = std::thread::spawn(platform_host::load_startup_config);
    let (events, receiver) = events::install();
    global_hotkey::install(events.clone());
    let events_for_urls = events.clone();
    let events_for_ipc = events.clone();
    let ipc_guard = cli::start_ipc_server(move |request| {
        if let Some(invocation) = request.invocation {
            let (reply_tx, reply_rx) = std::sync::mpsc::sync_channel(1);
            events_for_ipc.send(events::AppEvent::CliInvocation {
                invocation,
                reply: reply_tx,
            });
            return reply_rx.recv().unwrap_or_else(|_| {
                cli::IpcResponse::error(1, "failed to deliver command to running instance")
            });
        }
        if !request.paths.is_empty() {
            events_for_ipc.send(events::AppEvent::OpenPaths(request.paths));
        } else if request.activate {
            events_for_ipc.send(events::AppEvent::Action(events::AppAction::ActivateWindow));
        }
        cli::IpcResponse::ok()
    });

    let application = gpui_kit::application().with_assets(githunk_ui::assets::GitHunkAssets(
        gpui_kit::assets::AllAssets,
    ));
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
            .unwrap_or_else(|_| platform_host::load_startup_config());
        let startup_theme = startup_config.settings.theme;
        let startup_zoom = settings::sanitize_ui_zoom(startup_config.settings.ui_zoom);
        cx.set_global(CurrentUiZoom(startup_zoom));
        let startup_code_font_size =
            settings::sanitize_code_diff_font_size(startup_config.settings.code_diff_font_size);
        cx.set_global(app::CurrentCodeDiffFontSize(startup_code_font_size));
        let startup_recent_paths = startup_config.workspaces.repository_paths();
        i18n::apply(startup_config.settings.language);
        let oplog_enable_err = settings::default_path().parent().and_then(|directory| {
            githunk_git_core::oplog::enable_with_retention(
                directory.join("logs"),
                startup_config.settings.log_retention_days,
            )
            .err()
        });
        app_log::install_logger();
        if let Some(err) = oplog_enable_err {
            app_log::warn("oplog", "enable", format!("failed to enable oplog: {err}"));
        }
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
        cx.on_action(|_: &CheckUpdates, cx| updater_host::check(true, cx));
        cx.on_action(|_: &QuitApp, cx| request_quit_app(cx));

        events::set_action_handler(cx, |action, cx| match action {
            events::AppAction::ActivateWindow => ensure_main_window(cx),
            events::AppAction::OpenRepository => open_repository_picker_in_main_window(cx),
            events::AppAction::OpenRecentRepository(path) => {
                open_paths_in_main_window(vec![path.clone()], cx);
            }
            events::AppAction::OpenSettings => open_settings_in_main_window(cx),
            events::AppAction::Refresh => refresh_in_main_window(cx),
            events::AppAction::QuitApp => request_quit_app(cx),
        });
        events::set_open_paths_handler(cx, open_paths_in_main_window);
        events::set_cli_invocation_handler(cx, execute_cli_invocation_in_main_window);
        events::set_tray_menu_handler(cx, tray::dispatch_menu);
        events::listen(receiver, cx);

        dock::refresh_with_store(&startup_config.workspaces, cx);
        tray::init_with_recent(startup_recent_paths, cx);
        global_hotkey::init(startup_config.settings.global_hotkey.as_deref(), cx);
        updater_host::init(cx, updater_host::default_check_path());
        updater_host::set_open_window_handler(cx, update_view::open_first);
        let dock_tray_ms = dock_tray_started.elapsed().as_millis() as u64;

        let start_silently = (cli_silent || startup_config.settings.silent_start)
            && cli_paths.is_empty()
            && cli_invocation.is_none();
        if start_silently {
            updater_host::schedule_automatic_check(cx);
            app_log::timed(
                "app",
                "startup-silent",
                format!(
                    "locale={}, theme={:?} (gpui_boot={}ms, kit_init={}ms, config={}ms, fonts_theme={}ms, dock_tray={}ms)",
                    i18n::current(),
                    startup_theme,
                    gpui_boot_ms,
                    kit_init_ms,
                    config_ms,
                    fonts_theme_ms,
                    dock_tray_ms,
                ),
                app_started,
            );
            return;
        }

        let window_started = Instant::now();
        cx.set_global(MainWindowState {
            opening: true,
            ..Default::default()
        });
        let open_task = create_main_window(Some(startup_config), cx);
        cx.spawn(async move |cx| {
            let open_res = open_task.await;
            let window_ms = window_started.elapsed().as_millis() as u64;
            cx.update(|cx| {
                let Some((handle, app, window_timings)) = finish_opening_main_window(open_res, cx)
                else {
                    log::error!("failed to open GitHunk window");
                    cx.quit();
                    return;
                };
                updater_host::schedule_automatic_check(cx);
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
                if !cli_paths.is_empty() {
                    app.update(cx, |app, cx| app.open_repositories(cli_paths, cx));
                }
                if let Some(invocation) = cli_invocation {
                    let _ = handle.update(cx, |_, window, cx| {
                        let outcome =
                            GitHunk::dispatch_cli_invocation(&app, &invocation, window, cx);
                        if let githunk_workbench::CliOutcome::Failed { message, .. } = outcome {
                            log::warn!(
                                "CLI command '{}' failed on cold start: {message}",
                                invocation.command
                            );
                        }
                    });
                }
            });
        })
        .detach();
    });
}
