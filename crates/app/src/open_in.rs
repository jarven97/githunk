use std::path::Path;

pub(crate) use githunk_external_apps::{
    DetectedExternalApp, ExternalAppKind, installed_apps, open_directory_in_app,
    resolve_selected_app, resolve_selected_app_nonblocking, try_installed_apps,
    warm_icon_cache_sync,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::Icon;
use gpui_kit::{AnyElement, IntoElement, Pixels, Styled, img};

pub(crate) fn display_label(app: &DetectedExternalApp) -> String {
    match app.id {
        "finder" => crate::t!("open_in.finder").to_string(),
        "terminal" => crate::t!("open_in.terminal").to_string(),
        _ => app.default_label.to_owned(),
    }
}

pub(crate) fn render_app_icon(app: &DetectedExternalApp, size: Pixels) -> AnyElement {
    let icon_path = app.cached_icon_path();
    if icon_path.is_file() {
        return img(icon_path)
            .size(size)
            .rounded_xs()
            .flex_shrink_0()
            .into_any_element();
    }
    let fallback = match app.kind {
        ExternalAppKind::Editor => AssetIconName::Code,
        ExternalAppKind::FileManager => AssetIconName::FolderOpen,
        ExternalAppKind::Terminal => AssetIconName::Terminal,
    };
    Icon::new(fallback)
        .size(size)
        .flex_shrink_0()
        .into_any_element()
}

#[allow(dead_code)]
pub(crate) fn open_dir(app: &DetectedExternalApp, dir: &Path) -> std::io::Result<()> {
    open_directory_in_app(app, dir)
}
