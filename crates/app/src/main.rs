macro_rules! t {
    ($($tokens:tt)*) => {
        rust_i18n::t!($($tokens)*)
    };
}
pub(crate) use t;

pub(crate) use githunk_logger::app_log;
mod custom_commands;
mod drag_drop;
mod events;
mod i18n;
mod open_in;
mod recent_repositories;
mod resource_limits;
mod settings;
#[cfg_attr(windows, allow(dead_code))]
mod shell_environment;
mod state;
mod themes;
mod tray;
mod ui;
mod update_view;

mod actions;
mod app;

use std::time::Instant;

use gpui_kit::component::TitleBar;
use gpui_kit::*;

rust_i18n::i18n!("locales", fallback = "en");

pub(crate) use actions::*;
pub(crate) use app::*;
#[cfg(test)]
use recent_repositories::RecentRepositories;
use settings::AppSettings;
#[cfg(test)]
use state::repo_tab::{ActiveDiff, RepoTab};

#[cfg(target_os = "macos")]
fn register_system_fonts(cx: &mut App) {
    use std::borrow::Cow;

    use gpui_kit::component::Theme;

    let fonts = [
        "/System/Library/Fonts/Helvetica.ttc",
        "/System/Library/Fonts/Menlo.ttc",
    ]
    .into_iter()
    .filter_map(|path| std::fs::read(path).ok().map(Cow::Owned))
    .collect::<Vec<_>>();
    cx.text_system()
        .add_fonts(fonts)
        .expect("failed to register macOS system fonts");
    Theme::update(cx, |theme| {
        theme.font_family = "Helvetica".into();
        theme.mono_font_family = "Menlo".into();
    });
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

fn main() {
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
    let (events, receiver) = events::install();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            let _events = events;
            gpui_kit::init(cx);
            #[cfg(target_os = "macos")]
            cx.set_activation_policy(gpui_kit::ActivationPolicy::Regular);
            let startup_settings = AppSettings::load(&settings::default_path());
            i18n::apply(startup_settings.language);
            if let Some(directory) = settings::default_path().parent() {
                let _ = githunk_git_core::oplog::enable_with_retention(
                    directory.join("logs"),
                    startup_settings.log_retention_days,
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
            #[cfg(target_os = "macos")]
            register_system_fonts(cx);
            apply_theme(startup_settings.theme, None, cx);
            events::set_action_handler(cx, |action, cx| match action {
                events::AppAction::OpenRepository => cx.dispatch_action(&OpenRepository),
                events::AppAction::Refresh => cx.dispatch_action(&Refresh),
            });
            events::set_tray_menu_handler(cx, tray::dispatch_menu);
            events::listen(receiver, cx);
            tray::init(cx);
            githunk_updater::init(cx, githunk_updater::default_check_path());
            githunk_updater::set_open_window_handler(cx, update_view::open_first);
            let initial_size = default_window_size(
                cx.primary_display()
                    .map(|display| display.visible_bounds().size),
            );
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    initial_size,
                    cx,
                ))),
                window_min_size: Some(size(px(960.), px(640.))),
                ..TitleBar::window_options()
            };
            let mut app_view = None;
            cx.open_window(options, |window, cx| {
                let app = cx.new(|cx| GitHunk::new(window, cx));
                let app_for_drop = app.downgrade();
                let drop_target = drag_drop::install(app.clone(), window, cx, move |paths, cx| {
                    if let Some(app) = app_for_drop.upgrade() {
                        app.update(cx, |app, cx| app.open_repositories(paths.to_vec(), cx));
                    }
                });
                app_view = Some(app);
                let root = cx.new(|cx| gpui_kit::base::Root::new(drop_target, window, cx));
                window.activate_window();
                root
            })
            .expect("failed to open GitHunk window");
            githunk_updater::schedule_automatic_check(cx);
            let app = app_view.expect("GitHunk window content was created");
            app_log::timed(
                "app",
                "startup",
                format!(
                    "locale={}, theme={:?}",
                    i18n::current(),
                    startup_settings.theme
                ),
                app_started,
            );
            app.update(cx, |app, cx| app.start_session(cx));
        });
}

#[cfg(test)]
mod tests;
