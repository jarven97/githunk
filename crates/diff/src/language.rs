use std::path::Path;
use std::sync::OnceLock;

static EXTRA_LANGUAGES_HOOK: OnceLock<fn()> = OnceLock::new();

/// Registers an optional host hook invoked before syntax-highlighting `vue` or
/// `scss` files (for example, registering extra Tree-sitter grammars on native
/// desktop builds).
pub fn set_extra_languages_hook(hook: fn()) {
    let _ = EXTRA_LANGUAGES_HOOK.set(hook);
}

pub(crate) fn register_extra_languages() {
    if let Some(hook) = EXTRA_LANGUAGES_HOOK.get() {
        hook();
    }
}

/// Detects a syntax-highlighter language identifier from a file path extension.
///
/// Returns `None` for files without an extension or whose resolved language is
/// plain text / unknown.
pub fn detect_language(path: &Path) -> Option<String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())?
        .to_ascii_lowercase();
    match ext.as_str() {
        "vue" => return Some("vue".to_owned()),
        "scss" | "sass" => return Some("scss".to_owned()),
        // Route `.jsx` through `tsx` so unpatched `gpui-component 1.1.0`
        // (whose `javascript` query omits JSX rules) still highlights JSX tags
        // and attributes.
        "jsx" | "tsx" => return Some("tsx".to_owned()),
        "mjs" | "cjs" => return Some("javascript".to_owned()),
        "mts" | "cts" => return Some("typescript".to_owned()),
        _ => {}
    }
    let lang = gpui_kit::component::highlighter::Language::from_str(&ext);
    let name = lang.name();
    if name != "plain" && name != "text" && name != "unknown" {
        return Some(name.to_owned());
    }
    if name == "unknown" {
        return canonical_extension_language(&ext).map(str::to_owned);
    }
    None
}

/// Fallback mapping used when `gpui_component::highlighter::Language` is the
/// WASM stub (returns `"unknown"` even with `syntect` enabled).
fn canonical_extension_language(ext: &str) -> Option<&'static str> {
    match ext {
        "js" => Some("javascript"),
        "ts" => Some("typescript"),
        "rs" => Some("rust"),
        "py" | "pyi" => Some("python"),
        "go" => Some("go"),
        "json" | "jsonc" => Some("json"),
        "yaml" | "yml" => Some("yaml"),
        "toml" => Some("toml"),
        "md" | "mdx" => Some("markdown"),
        "html" | "htm" => Some("html"),
        "css" => Some("css"),
        "sh" | "bash" | "zsh" => Some("bash"),
        "c" | "h" => Some("c"),
        "cpp" | "cc" | "cxx" | "hpp" => Some("cpp"),
        "cs" => Some("csharp"),
        "java" => Some("java"),
        "kt" | "kts" => Some("kotlin"),
        "swift" => Some("swift"),
        "rb" => Some("ruby"),
        "php" => Some("php"),
        "sql" => Some("sql"),
        "lua" => Some("lua"),
        "zig" => Some("zig"),
        "ex" | "exs" => Some("elixir"),
        "scala" => Some("scala"),
        "proto" => Some("proto"),
        "graphql" | "gql" => Some("graphql"),
        "astro" => Some("astro"),
        "svelte" => Some("svelte"),
        "diff" | "patch" => Some("diff"),
        "xml" => Some("xml"),
        "cmake" => Some("cmake"),
        _ => None,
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
        assert_eq!(
            detect_language(Path::new("src/Card.jsx")).as_deref(),
            Some("tsx")
        );
        assert_eq!(
            detect_language(Path::new("src/Card.JSX")).as_deref(),
            Some("tsx")
        );
        assert_eq!(
            detect_language(Path::new("src/Card.tsx")).as_deref(),
            Some("tsx")
        );
        assert_eq!(
            detect_language(Path::new("src/Card.TSX")).as_deref(),
            Some("tsx")
        );
        assert_eq!(
            detect_language(Path::new("scripts/build.mjs")).as_deref(),
            Some("javascript")
        );
        assert_eq!(
            detect_language(Path::new("scripts/build.CJS")).as_deref(),
            Some("javascript")
        );
        assert_eq!(
            detect_language(Path::new("src/types.mts")).as_deref(),
            Some("typescript")
        );
        assert_eq!(
            detect_language(Path::new("src/types.CTS")).as_deref(),
            Some("typescript")
        );
    }

    #[test]
    fn detect_language_returns_none_for_plain_or_missing_extension() {
        assert_eq!(detect_language(Path::new("README")), None);
        assert_eq!(detect_language(Path::new("notes.txt")), None);
        assert_eq!(detect_language(Path::new("archive.unknownext123")), None);
    }
}
