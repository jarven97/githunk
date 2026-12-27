use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

/// Resolves extra plugin-registered SVG icon assets not shipped in `gpui-kit-assets`.
pub fn load_extra_icon(path: &str) -> Option<&'static [u8]> {
    githunk_plugin_api::load_extra_icon(path)
}

/// Lists extra plugin-registered SVG icon asset paths under `prefix`.
pub fn list_extra_icons(prefix: &str) -> Vec<SharedString> {
    githunk_plugin_api::list_extra_icons(prefix)
}

/// [`AssetSource`] wrapper that serves plugin-registered extra icons before
/// delegating to the underlying `gpui-kit` asset source.
pub struct GitHunkAssets<A>(pub A);

impl<A: AssetSource> AssetSource for GitHunkAssets<A> {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = load_extra_icon(path) {
            return Ok(Some(Cow::Borrowed(bytes)));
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
