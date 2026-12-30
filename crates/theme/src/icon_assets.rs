use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use gpui_kit::{Image, ImageFormat, SharedString};

struct DynamicIconAsset {
    bytes: Arc<[u8]>,
    /// Pre-built full-color GPUI `Image` for polychrome SVG/PNG/WebP icons.
    /// `None` for monochrome `currentColor`-only SVGs so they render via
    /// `gpui::svg()` and inherit the active theme foreground color.
    color_image: Option<Arc<Image>>,
}

fn dynamic_icons() -> &'static RwLock<HashMap<String, DynamicIconAsset>> {
    static ICONS: OnceLock<RwLock<HashMap<String, DynamicIconAsset>>> = OnceLock::new();
    ICONS.get_or_init(|| RwLock::new(HashMap::new()))
}

fn infer_image_format(path: &str) -> ImageFormat {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".png") {
        ImageFormat::Png
    } else if lower.ends_with(".webp") {
        ImageFormat::Webp
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        ImageFormat::Jpeg
    } else if lower.ends_with(".gif") {
        ImageFormat::Gif
    } else if lower.ends_with(".ico") {
        ImageFormat::Ico
    } else {
        ImageFormat::Svg
    }
}

/// Returns `true` when an SVG document relies exclusively on `currentColor`
/// (with no explicit hex/rgb/hsl color literals) and therefore should be tinted
/// by GPUI's monochrome `svg()` renderer rather than rasterized as black.
fn is_monochrome_current_color_svg(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let lower = text.to_ascii_lowercase();
    if !lower.contains("currentcolor") {
        return false;
    }
    !lower.contains('#') && !lower.contains("rgb(") && !lower.contains("hsl(")
}

/// Registers a runtime-loaded SVG/raster icon asset (built-in or imported
/// VS Code / Zed icon pack) under `path` so host [`gpui_kit::AssetSource`]
/// wrappers and the full-color file tree renderer can serve it.
pub fn register_dynamic_icon(path: impl Into<String>, bytes: impl Into<Arc<[u8]>>) {
    let path = path.into();
    let bytes: Arc<[u8]> = bytes.into();
    let format = infer_image_format(&path);
    let color_image = if format == ImageFormat::Svg && is_monochrome_current_color_svg(&bytes) {
        None
    } else {
        Some(Arc::new(Image::from_bytes(format, bytes.as_ref().to_vec())))
    };
    if let Ok(mut map) = dynamic_icons().write() {
        map.insert(path, DynamicIconAsset { bytes, color_image });
    }
}

/// Removes all runtime-loaded icon assets whose keys start with `prefix`.
pub fn unregister_dynamic_icons_with_prefix(prefix: &str) {
    if let Ok(mut map) = dynamic_icons().write() {
        map.retain(|key, _| !key.starts_with(prefix));
    }
}

/// Resolves a runtime-loaded theme SVG/raster icon asset as raw bytes.
pub fn load_dynamic_icon_bytes(path: &str) -> Option<Cow<'static, [u8]>> {
    dynamic_icons().read().ok().and_then(|map| {
        map.get(path)
            .map(|asset| Cow::Owned(asset.bytes.as_ref().to_vec()))
    })
}

/// Resolves a cached full-color GPUI [`Image`] for a runtime-loaded icon asset.
/// Returns `None` for monochrome `currentColor`-only SVGs or unknown paths.
pub fn load_dynamic_icon_image(path: &str) -> Option<Arc<Image>> {
    dynamic_icons()
        .read()
        .ok()
        .and_then(|map| map.get(path).and_then(|asset| asset.color_image.clone()))
}

/// Lists all runtime-loaded theme SVG icon asset paths matching `prefix`.
pub fn list_dynamic_icons(prefix: &str) -> Vec<SharedString> {
    let mut paths: Vec<String> = Vec::new();
    if let Ok(map) = dynamic_icons().read() {
        paths.extend(
            map.keys()
                .filter(|path| prefix.is_empty() || path.starts_with(prefix))
                .cloned(),
        );
    }
    paths.sort_unstable();
    paths.into_iter().map(SharedString::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_loads_and_unregisters_dynamic_icons() {
        let prefix = "icon-theme://theme-unit-test-pack/";
        let color_path = format!("{prefix}rust.svg");
        let color_svg =
            b"<svg viewBox=\"0 0 16 16\"><circle r=\"5\" fill=\"#dea584\"/></svg>".to_vec();
        let mono_path = format!("{prefix}mono.svg");
        let mono_svg =
            b"<svg viewBox=\"0 0 16 16\"><circle r=\"5\" fill=\"currentColor\"/></svg>".to_vec();

        register_dynamic_icon(color_path.clone(), color_svg.clone());
        register_dynamic_icon(mono_path.clone(), mono_svg.clone());

        assert_eq!(
            load_dynamic_icon_bytes(&color_path).as_deref(),
            Some(color_svg.as_slice())
        );
        let img1 = load_dynamic_icon_image(&color_path).expect("colored SVG should expose Image");
        let img2 = load_dynamic_icon_image(&color_path).expect("cached Image should reuse Arc");
        assert!(Arc::ptr_eq(&img1, &img2));
        assert_eq!(img1.format(), ImageFormat::Svg);

        assert!(
            load_dynamic_icon_image(&mono_path).is_none(),
            "currentColor-only SVG should stay on monochrome svg() path"
        );
        assert!(
            list_dynamic_icons(prefix)
                .iter()
                .any(|p| p.as_ref() == color_path)
        );

        unregister_dynamic_icons_with_prefix(prefix);
        assert!(load_dynamic_icon_bytes(&color_path).is_none());
        assert!(load_dynamic_icon_image(&color_path).is_none());
    }
}
