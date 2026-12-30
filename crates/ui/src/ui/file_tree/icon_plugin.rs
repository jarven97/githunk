//! File Tree Icon rendering helper (`render_tree_item_icon`) plus re-exports
//! of `githunk-theme`'s built-in file icon theme and GPUI global registry.

use std::borrow::Cow;
use std::path::Path;

use githunk_file_tree::file_icon_for_path;
use githunk_theme::{FileIconTint, ResolvedFileIcon};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Hsla, ObjectFit, img, svg};

pub use githunk_theme::{
    BUILTIN_FILE_ICON_THEME_ID, FileIconRegistryGlobal, builtin_file_icon_theme,
    set_global_file_icon_registry,
};

#[inline]
fn resolve_icon_tint(tint: Option<FileIconTint>, is_folder: bool, colors: ThemeColor) -> Hsla {
    match tint {
        Some(FileIconTint::Fixed(hsla)) => hsla,
        Some(FileIconTint::Muted) => colors.muted_foreground,
        Some(FileIconTint::Foreground) => colors.foreground,
        Some(FileIconTint::Info) => colors.info,
        Some(FileIconTint::Warning) => colors.warning,
        Some(FileIconTint::Danger) => colors.danger,
        Some(FileIconTint::Success) => colors.success,
        None if is_folder => colors.muted_foreground,
        None => colors.foreground,
    }
}

/// Renders a file or folder icon using the active [`FileIconRegistryGlobal`]
/// table if installed, falling back seamlessly to [`file_icon_for_path`] and
/// built-in folder icons when no theme is active.
pub fn render_tree_item_icon(
    path: Option<&Path>,
    is_folder: bool,
    is_expanded: bool,
    colors: ThemeColor,
    is_dark: bool,
    cx: &App,
) -> AnyElement {
    if let Some(global) = cx.try_global::<FileIconRegistryGlobal>()
        && let Some(p) = path
    {
        let rel_str: Cow<'_, str> = match p.to_str() {
            Some(s) => Cow::Borrowed(s),
            None => p.to_string_lossy(),
        };
        let file_name: Cow<'_, str> = match p.file_name() {
            Some(n) => match n.to_str() {
                Some(s) => Cow::Borrowed(s),
                None => n.to_string_lossy(),
            },
            None => Cow::Borrowed(rel_str.as_ref()),
        };

        if let Some(resolved) = global.registry.resolve(
            rel_str.as_ref(),
            file_name.as_ref(),
            is_folder,
            is_expanded,
            is_dark,
        ) {
            return match resolved {
                ResolvedFileIcon::Builtin { icon, tint } => Icon::new(*icon)
                    .size_4()
                    .text_color(resolve_icon_tint(*tint, is_folder, colors))
                    .into_any_element(),
                ResolvedFileIcon::SvgAsset {
                    path: svg_path,
                    tint,
                } => {
                    if tint.is_none()
                        && let Some(color_image) =
                            githunk_theme::load_dynamic_icon_image(svg_path.as_ref())
                    {
                        return img(color_image)
                            .size_4()
                            .flex_shrink_0()
                            .object_fit(ObjectFit::Contain)
                            .into_any_element();
                    }
                    svg()
                        .path(svg_path.clone())
                        .size_4()
                        .text_color(resolve_icon_tint(*tint, is_folder, colors))
                        .into_any_element()
                }
            };
        }
    }

    if is_folder {
        Icon::new(if is_expanded {
            IconName::FolderOpen
        } else {
            IconName::FolderClosed
        })
        .size_4()
        .text_color(colors.muted_foreground)
        .into_any_element()
    } else if let Some(p) = path {
        let spec = file_icon_for_path(p);
        Icon::new(spec.icon)
            .size_4()
            .text_color(spec.accent.color(colors))
            .into_any_element()
    } else {
        Icon::new(IconName::File)
            .size_4()
            .text_color(colors.muted_foreground)
            .into_any_element()
    }
}
