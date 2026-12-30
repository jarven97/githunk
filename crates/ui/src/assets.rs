use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

/// Resolves extra static plugin-registered SVG icon assets not shipped in `gpui-kit-assets`.
pub fn load_extra_icon(path: &str) -> Option<&'static [u8]> {
    githunk_plugin_api::load_extra_icon(path)
}

/// Resolves static plugin icons or runtime-loaded `githunk-theme` SVG icon assets.
pub fn load_extra_icon_bytes(path: &str) -> Option<Cow<'static, [u8]>> {
    if let Some(bytes) = githunk_plugin_api::load_extra_icon(path) {
        return Some(Cow::Borrowed(bytes));
    }
    githunk_theme::load_dynamic_icon_bytes(path)
}

/// Lists static plugin-registered and runtime-loaded theme SVG icon asset paths under `prefix`.
pub fn list_extra_icons(prefix: &str) -> Vec<SharedString> {
    let mut items = githunk_plugin_api::list_extra_icons(prefix);
    items.extend(githunk_theme::list_dynamic_icons(prefix));
    items.sort_unstable();
    items.dedup();
    items
}

/// [`AssetSource`] wrapper that serves static plugin and runtime-loaded theme SVG icon
/// assets before delegating to the underlying `gpui-kit` asset source.
pub struct GitHunkAssets<A>(pub A);

impl<A: AssetSource> AssetSource for GitHunkAssets<A> {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = load_extra_icon_bytes(path) {
            return Ok(Some(bytes));
        }
        self.0.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut items = list_extra_icons(path);
        items.extend(self.0.list(path)?);
        Ok(items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_registered_extra_svg_icons() {
        const TEST_ICON_PATH: &str = "icons/ui-assets-test.svg";
        const TEST_SVG: &[u8] = br#"<svg viewBox="0 0 24 24"><path d="M1 1h22v22H1z"/></svg>"#;

        githunk_plugin_api::register_extra_icon(TEST_ICON_PATH, TEST_SVG);
        let bytes = load_extra_icon(TEST_ICON_PATH).expect("registered icon should load");
        let svg = std::str::from_utf8(bytes).expect("valid utf-8 svg");
        assert!(svg.contains("<svg"));
        assert!(svg.contains("<path"));
        assert!(load_extra_icon("icons/nonexistent.svg").is_none());
    }
}
