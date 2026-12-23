//! Resident tray icon. Native menu callbacks are forwarded through `events`.

use std::path::PathBuf;

use anyhow::{Context as _, Result};
use gpui_kit::{App, Global};
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuItem, PredefinedMenuItem, Submenu},
};

use crate::dock::{self, RecentMenuEntry};
use crate::events::{self, AppAction};

#[cfg(target_os = "macos")]
const ICON_SIZE: u32 = 44;
#[cfg(not(target_os = "macos"))]
const ICON_SIZE: u32 = 32;
const RECENT_REPO_ID_PREFIX: &str = "recent-repo:";
#[cfg(target_os = "macos")]
const ICON_BYTES: &[u8] = include_bytes!("../../../assets/githunk-tray.png");
#[cfg(not(target_os = "macos"))]
const ICON_BYTES: &[u8] = include_bytes!("../../../assets/githunk-icon.png");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrayCommand {
    ShowWindow,
    OpenRepository,
    Refresh,
    Settings,
    CheckUpdates,
    Quit,
}

impl TrayCommand {
    const ITEMS: [(Self, &str); 6] = [
        (Self::ShowWindow, "show-window"),
        (Self::OpenRepository, "open-repository"),
        (Self::Refresh, "refresh"),
        (Self::Settings, "settings"),
        (Self::CheckUpdates, "check-updates"),
        (Self::Quit, "quit"),
    ];

    pub(crate) fn from_id(id: &str) -> Option<Self> {
        Self::ITEMS
            .iter()
            .find(|(_, candidate)| *candidate == id)
            .map(|(command, _)| *command)
    }

    fn label(self) -> String {
        match self {
            Self::ShowWindow => crate::t!("tray.show_window").to_string(),
            Self::OpenRepository => crate::t!("tray.open_repository").to_string(),
            Self::Refresh => crate::t!("tray.refresh").to_string(),
            Self::Settings => crate::t!("tray.settings").to_string(),
            Self::CheckUpdates => crate::t!("tray.check_updates").to_string(),
            Self::Quit => crate::t!("tray.quit").to_string(),
        }
    }
}

#[derive(Default)]
struct TrayService {
    _icon: Option<TrayIcon>,
    recent_paths: Vec<PathBuf>,
}

impl Global for TrayService {}

/// Create the resident icon on the GPUI main thread after decoding its PNG
/// bytes on a background thread, reusing an already-loaded list of recent
/// repository paths. `events::install()` must already have registered the
/// native menu callback before this is called.
pub(crate) fn init_with_recent(recent_paths: Vec<PathBuf>, cx: &mut App) {
    let bg = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        let decoded = bg.spawn(async { tray_icon_rgba() }).await;
        cx.update(|cx| {
            let recent_entries = dock::recent_menu_entries(&recent_paths);
            let recent_paths = recent_entries
                .iter()
                .map(|entry| entry.path.clone())
                .collect();
            match decoded.and_then(|rgba| attach(&recent_entries, rgba)) {
                Ok(icon) => {
                    cx.set_global(TrayService {
                        _icon: Some(icon),
                        recent_paths,
                    });
                    log::info!("Tray icon ready");
                }
                Err(error) => log::error!("Tray icon unavailable: {error:#}"),
            }
        });
    })
    .detach();
}

/// Resolve a native menu id. Updater-owned commands work without application
/// wiring; repository and settings commands are dispatched to the caller-installed
/// handler so they can reopen the main window when needed.
pub(crate) fn dispatch_menu(id: &str, cx: &mut App) {
    if let Some(index) = parse_recent_repo_id(id) {
        let path = cx
            .try_global::<TrayService>()
            .and_then(|service| service.recent_paths.get(index).cloned());
        if let Some(path) = path {
            events::perform_action(&AppAction::OpenRecentRepository(path), cx);
        }
        return;
    }

    let Some(command) = TrayCommand::from_id(id) else {
        return;
    };
    match command {
        TrayCommand::ShowWindow => events::perform_action(&AppAction::ActivateWindow, cx),
        TrayCommand::OpenRepository => events::perform_action(&AppAction::OpenRepository, cx),
        TrayCommand::Refresh => events::perform_action(&AppAction::Refresh, cx),
        TrayCommand::Settings => events::perform_action(&AppAction::OpenSettings, cx),
        TrayCommand::CheckUpdates => crate::updater_host::check(true, cx),
        TrayCommand::Quit => events::perform_action(&AppAction::QuitApp, cx),
    }
}

pub(crate) fn refresh_with_recent(paths: &[PathBuf], cx: &mut App) {
    refresh_with_aliases(paths, &std::collections::HashMap::new(), cx);
}

pub(crate) fn refresh_with_aliases(
    paths: &[PathBuf],
    aliases: &std::collections::HashMap<PathBuf, String>,
    cx: &mut App,
) {
    let entries = dock::recent_menu_entries_with_aliases(paths, aliases);
    if cx.has_global::<TrayService>() {
        let service = cx.global_mut::<TrayService>();
        service.recent_paths = entries.iter().map(|entry| entry.path.clone()).collect();
        if let Some(icon) = &service._icon {
            match build_menu(&entries) {
                Ok(menu) => icon.set_menu(Some(Box::new(menu))),
                Err(error) => log::error!("Could not refresh tray menu: {error:#}"),
            }
        }
    }
}

fn recent_repo_menu_id(index: usize) -> String {
    format!("{RECENT_REPO_ID_PREFIX}{index}")
}

fn parse_recent_repo_id(id: &str) -> Option<usize> {
    id.strip_prefix(RECENT_REPO_ID_PREFIX)?.parse().ok()
}

fn build_menu(recent: &[RecentMenuEntry]) -> Result<Menu> {
    let menu = Menu::new();

    let show_item = MenuItem::with_id("show-window", TrayCommand::ShowWindow.label(), true, None);
    menu.append(&show_item)
        .context("Could not add show window tray menu item")?;

    let open_item = MenuItem::with_id(
        "open-repository",
        TrayCommand::OpenRepository.label(),
        true,
        None,
    );
    menu.append(&open_item)
        .context("Could not add open repository tray menu item")?;

    let recent_submenu = Submenu::new(&*crate::t!("tray.recent_repositories"), true);
    if recent.is_empty() {
        let empty = MenuItem::with_id(
            "recent-repo-empty",
            &*crate::t!("tray.no_recent_repositories"),
            false,
            None,
        );
        recent_submenu
            .append(&empty)
            .context("Could not add empty recent placeholder")?;
    } else {
        for (index, entry) in recent.iter().enumerate() {
            let item = MenuItem::with_id(recent_repo_menu_id(index), &entry.label, true, None);
            recent_submenu
                .append(&item)
                .context("Could not add recent repository tray item")?;
        }
    }
    menu.append(&recent_submenu)
        .context("Could not add recent repositories tray submenu")?;

    menu.append(&PredefinedMenuItem::separator())
        .context("Could not add tray separator")?;

    for (command, id) in [
        (TrayCommand::Refresh, "refresh"),
        (TrayCommand::Settings, "settings"),
        (TrayCommand::CheckUpdates, "check-updates"),
    ] {
        let item = MenuItem::with_id(id, command.label(), true, None);
        menu.append(&item).context("Could not add tray menu item")?;
    }

    menu.append(&PredefinedMenuItem::separator())
        .context("Could not add tray separator")?;

    let quit_item = MenuItem::with_id("quit", TrayCommand::Quit.label(), true, None);
    menu.append(&quit_item)
        .context("Could not add quit tray menu item")?;

    Ok(menu)
}

fn attach(recent: &[RecentMenuEntry], decoded: (Vec<u8>, u32, u32)) -> Result<TrayIcon> {
    let menu = build_menu(recent)?;
    let (rgba, width, height) = decoded;
    let icon = Icon::from_rgba(rgba, width, height).context("Invalid tray icon")?;
    let builder = TrayIconBuilder::new()
        .with_tooltip("GitHunk")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(true)
        .with_autosave_name("dev.githunk.tray");
    #[cfg(target_os = "macos")]
    let builder = builder.with_icon_templated(icon);
    #[cfg(not(target_os = "macos"))]
    let builder = builder.with_icon(icon);
    builder.build().context("Could not create tray icon")
}

fn tray_icon_rgba() -> Result<(Vec<u8>, u32, u32)> {
    decode_tray_icon_rgba(ICON_BYTES)
}

fn decode_tray_icon_rgba(bytes: &[u8]) -> Result<(Vec<u8>, u32, u32)> {
    let image = image::load_from_memory(bytes).context("Could not decode GitHunk icon")?;
    let image = if image.width() == ICON_SIZE && image.height() == ICON_SIZE {
        image.to_rgba8()
    } else {
        image
            .resize_exact(ICON_SIZE, ICON_SIZE, image::imageops::FilterType::Lanczos3)
            .to_rgba8()
    };
    Ok((image.into_raw(), ICON_SIZE, ICON_SIZE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_icon_decodes_at_native_size() {
        let (rgba, width, height) = tray_icon_rgba().unwrap();
        assert_eq!((width, height), (ICON_SIZE, ICON_SIZE));
        assert_eq!(rgba.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        assert!(rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0));
        assert!(Icon::from_rgba(rgba, width, height).is_ok());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_tray_icon_is_monochrome_with_transparency() {
        let (rgba, _, _) = tray_icon_rgba().unwrap();
        assert!(rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] == 0));
        assert!(
            rgba.as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| { pixel[3] == 0 || pixel[0] == 0 && pixel[1] == 0 && pixel[2] == 0 })
        );
    }

    #[test]
    fn tray_icon_preserves_brand_colors() {
        let (rgba, _, _) =
            decode_tray_icon_rgba(include_bytes!("../../../assets/githunk-icon.png")).unwrap();
        let pixels = rgba.as_chunks::<4>().0;
        // Rounded squircle icon keeps transparent corners and an opaque dark navy interior.
        assert_eq!(pixels[0][3], 0);
        assert!(
            pixels
                .iter()
                .any(|p| p[3] == 255 && p[0] < 40 && p[1] < 40 && p[2] < 60)
        );
        // Left branch purple/magenta accent.
        assert!(
            pixels.iter().any(|p| {
                p[3] > 200 && p[0] > 100 && p[0] > p[1].saturating_add(40) && p[2] > 180
            })
        );
        // Right branch cyan/teal accent.
        assert!(
            pixels.iter().any(|p| {
                p[3] > 200 && p[1] > 140 && p[2] > 180 && p[2] > p[0].saturating_add(40)
            })
        );
    }

    #[test]
    fn tray_ids_are_stable_and_complete() {
        for (command, id) in TrayCommand::ITEMS {
            assert_eq!(TrayCommand::from_id(id), Some(command));
        }
        assert_eq!(TrayCommand::from_id("unknown"), None);
        assert_eq!(TrayCommand::ITEMS.len(), 6);
        assert_eq!(parse_recent_repo_id(&recent_repo_menu_id(3)), Some(3));
        assert_eq!(parse_recent_repo_id("recent-repo:bad"), None);
    }
}
