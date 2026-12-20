use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

/// Custom bundled icon path for GitLab (monochrome 24x24 single-path SVG,
/// matching `gpui-kit-assets`'s `icons/github.svg` so GPUI `Icon` tints it
/// cleanly in both light and dark themes).
pub const GITLAB_ICON_PATH: &str = "icons/gitlab.svg";

const GITLAB_SVG: &[u8] = br#"<svg viewBox="0 0 24 24" fill="currentColor"><path d="M23.955 13.587l-1.342-4.135-2.664-8.189a.455.455 0 0 0-.867 0L16.418 9.45H7.582L4.918 1.263a.455.455 0 0 0-.867 0L1.387 9.452.045 13.587a.924.924 0 0 0 .331 1.023L12 23.054l11.624-8.443a.92.92 0 0 0 .331-1.024"/></svg>"#;

/// Resolves extra GitHunk-bundled SVG icon assets not shipped in `gpui-kit-assets`.
pub fn load_extra_icon(path: &str) -> Option<&'static [u8]> {
    match path {
        GITLAB_ICON_PATH => Some(GITLAB_SVG),
        _ => None,
    }
}

/// Lists extra GitHunk-bundled SVG icon asset paths under `prefix`.
pub fn list_extra_icons(prefix: &str) -> Vec<SharedString> {
    if prefix.is_empty() || GITLAB_ICON_PATH.starts_with(prefix) {
        vec![SharedString::from(GITLAB_ICON_PATH)]
    } else {
        Vec::new()
    }
}

/// [`AssetSource`] wrapper that serves GitHunk's extra bundled icons before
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
    fn loads_bundled_gitlab_svg() {
        let bytes = load_extra_icon(GITLAB_ICON_PATH).expect("gitlab icon should be bundled");
        let svg = std::str::from_utf8(bytes).expect("valid utf-8 svg");
        assert!(svg.contains("<svg"));
        assert!(svg.contains("<path"));
        assert!(load_extra_icon("icons/nonexistent.svg").is_none());
    }
}
