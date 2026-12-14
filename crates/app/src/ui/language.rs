use std::path::Path;

/// Detect a syntax-highlighter language identifier from a file path extension.
///
/// Returns `None` for files without an extension or whose resolved language is
/// plain text / unknown.
pub(crate) fn detect_language(path: &Path) -> Option<String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())?
        .to_ascii_lowercase();
    if ext == "vue" {
        return Some("vue".to_owned());
    }
    if ext == "scss" || ext == "sass" {
        return Some("scss".to_owned());
    }
    let lang = gpui_kit::component::highlighter::Language::from_str(&ext);
    let name = lang.name();
    if name == "plain" || name == "text" || name == "unknown" {
        None
    } else {
        Some(name.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_language_recognizes_common_and_special_extensions() {
        assert_eq!(
            detect_language(Path::new("src/main.rs")).as_deref(),
            Some("rust")
        );
        assert_eq!(
            detect_language(Path::new("src/App.VUE")).as_deref(),
            Some("vue")
        );
        assert_eq!(
            detect_language(Path::new("styles/theme.scss")).as_deref(),
            Some("scss")
        );
        assert_eq!(
            detect_language(Path::new("styles/theme.sass")).as_deref(),
            Some("scss")
        );
        assert_eq!(
            detect_language(Path::new("config.json")).as_deref(),
            Some("json")
        );
    }

    #[test]
    fn detect_language_returns_none_for_plain_or_missing_extension() {
        assert_eq!(detect_language(Path::new("README")), None);
        assert_eq!(detect_language(Path::new("notes.txt")), None);
        assert_eq!(detect_language(Path::new("archive.unknownext123")), None);
    }
}
