use std::path::Path;

/// Detects a syntax-highlighter language identifier from a file path name or
/// extension, returning `None` for plain text or unrecognized files.
pub fn detect_language(path: &Path) -> Option<String> {
    if let Some(file_name) = path.file_name().and_then(|n| n.to_str()) {
        match file_name.to_ascii_lowercase().as_str() {
            "makefile" | "gnumakefile" => return Some("make".to_owned()),
            "cmakelists.txt" => return Some("cmake".to_owned()),
            "dockerfile" => return Some("dockerfile".to_owned()),
            _ => {}
        }
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())?
        .to_ascii_lowercase();
    canonical_extension_language(&ext).map(str::to_owned)
}

fn canonical_extension_language(ext: &str) -> Option<&'static str> {
    match ext {
        "vue" => Some("vue"),
        "scss" | "sass" => Some("scss"),
        "jsx" | "tsx" => Some("tsx"),
        "js" | "mjs" | "cjs" => Some("javascript"),
        "ts" | "mts" | "cts" => Some("typescript"),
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
        "cpp" | "cc" | "cxx" | "hpp" | "hxx" => Some("cpp"),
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
        "xml" | "svg" => Some("xml"),
        "cmake" => Some("cmake"),
        "dockerfile" => Some("dockerfile"),
        "ini" | "cfg" => Some("ini"),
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
        assert_eq!(
            detect_language(Path::new("Dockerfile")).as_deref(),
            Some("dockerfile")
        );
        assert_eq!(
            detect_language(Path::new("Makefile")).as_deref(),
            Some("make")
        );
    }

    #[test]
    fn detect_language_returns_none_for_plain_or_missing_extension() {
        assert_eq!(detect_language(Path::new("README")), None);
        assert_eq!(detect_language(Path::new("notes.txt")), None);
        assert_eq!(detect_language(Path::new("archive.unknownext123")), None);
    }
}
