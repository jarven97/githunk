//! Resident tray icon. Native menu callbacks are forwarded through `events`.

use anyhow::{Context as _, Result};
use gpui_kit::{App, Global};
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuItem, PredefinedMenuItem},
};

use crate::events::{self, AppAction};

const ICON_SIZE: u32 = 32;
#[cfg(target_os = "macos")]
const ICON_BYTES: &[u8] = include_bytes!("../../../assets/githunk-tray.png");
#[cfg(not(target_os = "macos"))]
const ICON_BYTES: &[u8] = include_bytes!("../../../assets/githunk-icon.png");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrayCommand {
    OpenRepository,
    Refresh,
    CheckUpdates,
    Quit,
}

impl TrayCommand {
    const ITEMS: [(Self, &str); 4] = [
        (Self::OpenRepository, "open-repository"),
        (Self::Refresh, "refresh"),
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
            Self::OpenRepository => crate::t!("tray.open_repository").to_string(),
            Self::Refresh => crate::t!("tray.refresh").to_string(),
            Self::CheckUpdates => crate::t!("tray.check_updates").to_string(),
            Self::Quit => crate::t!("tray.quit").to_string(),
        }
    }
}

#[derive(Default)]
struct TrayService {
    _icon: Option<TrayIcon>,
}

impl Global for TrayService {}

/// Create the resident icon on the GPUI main thread. `events::install()` must
/// already have registered the native menu callback before this is called.
pub(crate) fn init(cx: &mut App) {
    cx.defer(|cx| match attach() {
        Ok(icon) => {
            cx.set_global(TrayService { _icon: Some(icon) });
            log::info!("Tray icon ready");
        }
        Err(error) => log::error!("Tray icon unavailable: {error:#}"),
    });
}

/// Resolve a native menu id. Updater-owned commands work without application
/// wiring; repository commands are dispatched to the caller-installed handler.
pub(crate) fn dispatch_menu(id: &str, cx: &mut App) {
    let Some(command) = TrayCommand::from_id(id) else {
        return;
    };
    match command {
        TrayCommand::OpenRepository => events::perform_action(&AppAction::OpenRepository, cx),
        TrayCommand::Refresh => events::perform_action(&AppAction::Refresh, cx),
        TrayCommand::CheckUpdates => githunk_updater::check(true, cx),
        TrayCommand::Quit => cx.quit(),
    }
}

pub(crate) fn refresh(cx: &mut App) {
    if let Some(service) = cx.try_global::<TrayService>()
        && let Some(icon) = &service._icon
    {
        match build_menu() {
            Ok(menu) => icon.set_menu(Some(Box::new(menu))),
            Err(error) => log::error!("Could not refresh tray menu: {error:#}"),
        }
    }
}

fn build_menu() -> Result<Menu> {
    let menu = Menu::new();
    for (index, (command, id)) in TrayCommand::ITEMS.into_iter().enumerate() {
        if index == 3 {
            menu.append(&PredefinedMenuItem::separator())
                .context("Could not add tray separator")?;
        }
        let item = MenuItem::with_id(id, command.label(), true, None);
        menu.append(&item).context("Could not add tray menu item")?;
    }
    Ok(menu)
}

fn attach() -> Result<TrayIcon> {
    let menu = build_menu()?;
    let (rgba, width, height) = tray_icon_rgba()?;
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
    let image = image::load_from_memory(ICON_BYTES).context("Could not decode GitHunk icon")?;
    let image = image
        .resize_exact(ICON_SIZE, ICON_SIZE, image::imageops::FilterType::Triangle)
        .to_rgba8();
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

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn tray_icon_preserves_brand_colors() {
        let (rgba, _, _) = tray_icon_rgba().unwrap();
        assert!(rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));
        assert_eq!(&rgba[..4], &[0x14, 0x14, 0x22, 0xFF]);
        assert!(rgba.as_chunks::<4>().0.iter().any(|pixel| {
            pixel[3] > 200 && pixel[0] > 100 && pixel[0] > pixel[1] + 40 && pixel[2] > 180
        }));
        assert!(rgba.as_chunks::<4>().0.iter().any(|pixel| {
            let [red, green, blue, alpha] = *pixel;
            alpha > 200
                && i16::from(green) > i16::from(red) + 30
                && i16::from(green) > i16::from(blue) + 20
        }));
    }

    #[test]
    fn tray_ids_are_stable_and_complete() {
        for (command, id) in TrayCommand::ITEMS {
            assert_eq!(TrayCommand::from_id(id), Some(command));
        }
        assert_eq!(TrayCommand::from_id("unknown"), None);
        assert_eq!(TrayCommand::ITEMS.len(), 4);
    }
}
