use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

use gpui_kit::SharedString;

fn extra_icons() -> &'static RwLock<HashMap<&'static str, &'static [u8]>> {
    static ICONS: OnceLock<RwLock<HashMap<&'static str, &'static [u8]>>> = OnceLock::new();
    ICONS.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Registers an extra static SVG icon asset (such as a plugin-specific brand icon)
/// under `path` so [`load_extra_icon`] and host [`gpui_kit::AssetSource`]
/// wrappers can serve it without bundling plugin assets in `githunk-ui`.
pub fn register_extra_icon(path: &'static str, bytes: &'static [u8]) {
    if let Ok(mut map) = extra_icons().write() {
        map.insert(path, bytes);
    }
}

/// Resolves an extra static plugin-registered SVG icon asset by path.
pub fn load_extra_icon(path: &str) -> Option<&'static [u8]> {
    extra_icons()
        .read()
        .ok()
        .and_then(|map| map.get(path).copied())
}

/// Lists all registered extra static SVG icon asset paths matching `prefix`.
pub fn list_extra_icons(prefix: &str) -> Vec<SharedString> {
    let mut paths: Vec<&'static str> = extra_icons()
        .read()
        .ok()
        .map(|map| {
            map.keys()
                .copied()
                .filter(|path| prefix.is_empty() || path.starts_with(prefix))
                .collect()
        })
        .unwrap_or_default();
    paths.sort_unstable();
    paths.into_iter().map(SharedString::from).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_and_lists_extra_icons_by_prefix() {
        const TEST_PATH: &str = "icons/plugin-api-test.svg";
        const TEST_SVG: &[u8] = br#"<svg viewBox="0 0 24 24"><path d="M0 0h24v24H0z"/></svg>"#;

        register_extra_icon(TEST_PATH, TEST_SVG);
        assert_eq!(load_extra_icon(TEST_PATH), Some(TEST_SVG));
        assert!(load_extra_icon("icons/nonexistent-plugin-icon.svg").is_none());
        assert!(
            list_extra_icons("icons/")
                .iter()
                .any(|p| p.as_ref() == TEST_PATH)
        );
    }
}
