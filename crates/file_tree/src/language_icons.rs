//! VS Code-style file type and programming language icon recognition.

use std::path::Path;

use gpui_kit::Hsla;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::ThemeColor;

const STACK_LOWER_BUF_LEN: usize = 128;

/// Semantic color category for file type icons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileIconAccent {
    Default,
    Rust,
    TypeScript,
    JavaScript,
    Python,
    Go,
    WebHtml,
    WebCss,
    JsonConfig,
    MarkdownDocs,
    Shell,
    Database,
    ImageMedia,
    Archive,
    Git,
    Lock,
    Container,
}

impl FileIconAccent {
    pub fn color(self, colors: ThemeColor) -> Hsla {
        match self {
            Self::Default => colors.muted_foreground,
            Self::Rust => colors.warning,
            Self::TypeScript => colors.info,
            Self::JavaScript => colors.warning,
            Self::Python => colors.info,
            Self::Go => colors.info,
            Self::WebHtml => colors.danger,
            Self::WebCss => colors.info,
            Self::JsonConfig => colors.warning,
            Self::MarkdownDocs => colors.info,
            Self::Shell => colors.success,
            Self::Database => colors.info,
            Self::ImageMedia => colors.success,
            Self::Archive => colors.muted_foreground,
            Self::Git => colors.danger,
            Self::Lock => colors.muted_foreground,
            Self::Container => colors.info,
        }
    }
}

/// Visual icon specification for a file path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileIconSpec {
    pub icon: AssetIconName,
    pub language_id: &'static str,
    pub badge: Option<&'static str>,
    pub accent: FileIconAccent,
}

impl FileIconSpec {
    const fn new(
        icon: AssetIconName,
        language_id: &'static str,
        badge: Option<&'static str>,
        accent: FileIconAccent,
    ) -> Self {
        Self {
            icon,
            language_id,
            badge,
            accent,
        }
    }
}

#[inline]
fn with_ascii_lowercase<R>(input: &str, f: impl FnOnce(&str) -> R) -> R {
    if !input.bytes().any(|b| b.is_ascii_uppercase()) {
        return f(input);
    }
    if input.len() <= STACK_LOWER_BUF_LEN {
        let mut buf = [0u8; STACK_LOWER_BUF_LEN];
        for (dst, &src) in buf.iter_mut().zip(input.as_bytes()) {
            *dst = src.to_ascii_lowercase();
        }
        let lowered = std::str::from_utf8(&buf[..input.len()]).unwrap_or(input);
        return f(lowered);
    }
    let lowered = input.to_ascii_lowercase();
    f(&lowered)
}

/// Recognizes the file type, programming language, icon, and accent for `path`,
/// following VS Code's filename-first then extension-based matching rules with
/// zero heap allocations for standard filenames (<= 128 bytes or lowercase).
pub fn file_icon_for_path(path: &Path) -> FileIconSpec {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    file_icon_for_name(file_name)
}

/// Recognizes the file type, programming language, icon, and accent directly
/// from a file name with zero heap allocations for standard names.
pub fn file_icon_for_name(file_name: &str) -> FileIconSpec {
    with_ascii_lowercase(file_name, match_lowercase_file_name)
}

fn match_lowercase_file_name(lower_name: &str) -> FileIconSpec {
    match lower_name {
        "cargo.toml" => {
            return FileIconSpec::new(
                AssetIconName::Package,
                "toml",
                Some("RS"),
                FileIconAccent::Rust,
            );
        }
        "cargo.lock" | "package-lock.json" | "pnpm-lock.yaml" | "yarn.lock" | "bun.lock"
        | "bun.lockb" | "poetry.lock" | "gemfile.lock" | "go.sum" => {
            return FileIconSpec::new(AssetIconName::FileLock, "lock", None, FileIconAccent::Lock);
        }
        "package.json" | "tsconfig.json" | "jsconfig.json" | ".eslintrc.json"
        | ".prettierrc.json" => {
            return FileIconSpec::new(
                AssetIconName::FileBraces,
                "json",
                Some("{}"),
                FileIconAccent::JsonConfig,
            );
        }
        "dockerfile" | "docker-compose.yml" | "docker-compose.yaml" | ".dockerignore" => {
            return FileIconSpec::new(
                AssetIconName::FileBox,
                "dockerfile",
                Some("DK"),
                FileIconAccent::Container,
            );
        }
        "makefile" | "cmakelists.txt" | "justfile" => {
            return FileIconSpec::new(
                AssetIconName::FileCog,
                "makefile",
                None,
                FileIconAccent::Shell,
            );
        }
        ".gitignore" | ".gitattributes" | ".gitmodules" | ".gitkeep" => {
            return FileIconSpec::new(AssetIconName::GitBranch, "git", None, FileIconAccent::Git);
        }
        "readme" | "readme.md" | "changelog.md" | "contributing.md" => {
            return FileIconSpec::new(
                AssetIconName::BookOpen,
                "markdown",
                Some("MD"),
                FileIconAccent::MarkdownDocs,
            );
        }
        "license" | "license.md" | "license.txt" | "copying" => {
            return FileIconSpec::new(
                AssetIconName::FileKey,
                "plaintext",
                None,
                FileIconAccent::JsonConfig,
            );
        }
        _ => {}
    }

    if lower_name.starts_with(".env") {
        return FileIconSpec::new(
            AssetIconName::FileCog,
            "dotenv",
            Some("ENV"),
            FileIconAccent::JsonConfig,
        );
    }

    let ext = lower_name
        .rsplit_once('.')
        .and_then(|(stem, ext)| (!stem.is_empty() && !ext.is_empty()).then_some(ext));
    match ext {
        Some("rs") => FileIconSpec::new(
            AssetIconName::FileCode,
            "rust",
            Some("RS"),
            FileIconAccent::Rust,
        ),
        Some("ts" | "mts" | "cts") => FileIconSpec::new(
            AssetIconName::FileCode,
            "typescript",
            Some("TS"),
            FileIconAccent::TypeScript,
        ),
        Some("tsx") => FileIconSpec::new(
            AssetIconName::FileCode,
            "typescriptreact",
            Some("TX"),
            FileIconAccent::TypeScript,
        ),
        Some("js" | "mjs" | "cjs") => FileIconSpec::new(
            AssetIconName::FileCode,
            "javascript",
            Some("JS"),
            FileIconAccent::JavaScript,
        ),
        Some("jsx") => FileIconSpec::new(
            AssetIconName::FileCode,
            "javascriptreact",
            Some("JX"),
            FileIconAccent::JavaScript,
        ),
        Some("py" | "pyi" | "pyx") => FileIconSpec::new(
            AssetIconName::FileCode,
            "python",
            Some("PY"),
            FileIconAccent::Python,
        ),
        Some("go") => FileIconSpec::new(
            AssetIconName::FileCode,
            "go",
            Some("GO"),
            FileIconAccent::Go,
        ),
        Some("c" | "h") => FileIconSpec::new(
            AssetIconName::FileCode,
            "c",
            Some("C"),
            FileIconAccent::TypeScript,
        ),
        Some("cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx") => FileIconSpec::new(
            AssetIconName::FileCode,
            "cpp",
            Some("C+"),
            FileIconAccent::TypeScript,
        ),
        Some("java") => FileIconSpec::new(
            AssetIconName::FileCode,
            "java",
            Some("JV"),
            FileIconAccent::Rust,
        ),
        Some("kt" | "kts") => FileIconSpec::new(
            AssetIconName::FileCode,
            "kotlin",
            Some("KT"),
            FileIconAccent::TypeScript,
        ),
        Some("swift") => FileIconSpec::new(
            AssetIconName::FileCode,
            "swift",
            Some("SW"),
            FileIconAccent::Rust,
        ),
        Some("cs") => FileIconSpec::new(
            AssetIconName::FileCode,
            "csharp",
            Some("C#"),
            FileIconAccent::TypeScript,
        ),
        Some("rb") => FileIconSpec::new(
            AssetIconName::FileCode,
            "ruby",
            Some("RB"),
            FileIconAccent::Git,
        ),
        Some("php") => FileIconSpec::new(
            AssetIconName::FileCode,
            "php",
            Some("PH"),
            FileIconAccent::TypeScript,
        ),
        Some("lua") => FileIconSpec::new(
            AssetIconName::FileCode,
            "lua",
            Some("LU"),
            FileIconAccent::TypeScript,
        ),
        Some("html" | "htm") => FileIconSpec::new(
            AssetIconName::CodeXml,
            "html",
            Some("<>"),
            FileIconAccent::WebHtml,
        ),
        Some("css" | "scss" | "sass" | "less") => FileIconSpec::new(
            AssetIconName::Palette,
            "css",
            Some("#"),
            FileIconAccent::WebCss,
        ),
        Some("vue" | "svelte" | "astro") => FileIconSpec::new(
            AssetIconName::CodeXml,
            "component",
            None,
            FileIconAccent::WebHtml,
        ),
        Some("json" | "jsonc" | "json5") => FileIconSpec::new(
            AssetIconName::FileBraces,
            "json",
            Some("{}"),
            FileIconAccent::JsonConfig,
        ),
        Some("toml" | "yaml" | "yml" | "ini" | "conf" | "cfg") => FileIconSpec::new(
            AssetIconName::FileCog,
            "config",
            None,
            FileIconAccent::JsonConfig,
        ),
        Some("xml" | "plist") => {
            FileIconSpec::new(AssetIconName::CodeXml, "xml", None, FileIconAccent::WebHtml)
        }
        Some("md" | "markdown" | "mdx") => FileIconSpec::new(
            AssetIconName::BookOpen,
            "markdown",
            Some("MD"),
            FileIconAccent::MarkdownDocs,
        ),
        Some("txt" | "rst" | "adoc" | "log") => FileIconSpec::new(
            AssetIconName::FileText,
            "plaintext",
            None,
            FileIconAccent::Default,
        ),
        Some("sh" | "bash" | "zsh" | "fish" | "ps1" | "bat" | "cmd") => FileIconSpec::new(
            AssetIconName::FileTerminal,
            "shellscript",
            Some("$"),
            FileIconAccent::Shell,
        ),
        Some("sql" | "sqlite" | "db" | "prisma" | "graphql" | "gql") => FileIconSpec::new(
            AssetIconName::Database,
            "sql",
            Some("DB"),
            FileIconAccent::Database,
        ),
        Some("csv" | "tsv" | "xls" | "xlsx") => FileIconSpec::new(
            AssetIconName::FileSpreadsheet,
            "csv",
            None,
            FileIconAccent::Shell,
        ),
        Some("png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "ico" | "bmp" | "tiff" | "avif") => {
            FileIconSpec::new(
                AssetIconName::FileImage,
                "image",
                None,
                FileIconAccent::ImageMedia,
            )
        }
        Some("mp3" | "wav" | "flac" | "aac" | "ogg") => FileIconSpec::new(
            AssetIconName::FileMusic,
            "audio",
            None,
            FileIconAccent::ImageMedia,
        ),
        Some("mp4" | "mov" | "mkv" | "webm") => FileIconSpec::new(
            AssetIconName::FilePlay,
            "video",
            None,
            FileIconAccent::ImageMedia,
        ),
        Some("zip" | "tar" | "gz" | "tgz" | "7z" | "rar" | "xz" | "bz2") => FileIconSpec::new(
            AssetIconName::FileArchive,
            "archive",
            None,
            FileIconAccent::Archive,
        ),
        Some("diff" | "patch") => {
            FileIconSpec::new(AssetIconName::FileDiff, "diff", None, FileIconAccent::Git)
        }
        Some("lock" | "sum") => {
            FileIconSpec::new(AssetIconName::FileLock, "lock", None, FileIconAccent::Lock)
        }
        _ => FileIconSpec::new(
            AssetIconName::File,
            "plaintext",
            None,
            FileIconAccent::Default,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_special_filenames_before_extensions() {
        let cargo = file_icon_for_path(Path::new("crates/app/Cargo.toml"));
        assert_eq!(cargo.icon, AssetIconName::Package);
        assert_eq!(cargo.accent, FileIconAccent::Rust);

        let lock = file_icon_for_path(Path::new("Cargo.lock"));
        assert_eq!(lock.icon, AssetIconName::FileLock);
        assert_eq!(lock.language_id, "lock");

        let gitignore = file_icon_for_path(Path::new(".gitignore"));
        assert_eq!(gitignore.icon, AssetIconName::GitBranch);
        assert_eq!(gitignore.accent, FileIconAccent::Git);

        let docker = file_icon_for_path(Path::new("Dockerfile"));
        assert_eq!(docker.language_id, "dockerfile");
        assert_eq!(docker.icon, AssetIconName::FileBox);

        let env = file_icon_for_path(Path::new(".env.local"));
        assert_eq!(env.language_id, "dotenv");
    }

    #[test]
    fn recognizes_languages_and_media_extensions_case_insensitively() {
        assert_eq!(
            file_icon_for_path(Path::new("src/main.rs")).language_id,
            "rust"
        );
        assert_eq!(
            file_icon_for_path(Path::new("web/App.TSX")).language_id,
            "typescriptreact"
        );
        assert_eq!(
            file_icon_for_path(Path::new("scripts/build.py")).language_id,
            "python"
        );
        assert_eq!(
            file_icon_for_path(Path::new("cmd/server.go")).language_id,
            "go"
        );
        assert_eq!(
            file_icon_for_path(Path::new("docs/guide.MD")).language_id,
            "markdown"
        );
        assert_eq!(
            file_icon_for_path(Path::new("assets/logo.PNG")).language_id,
            "image"
        );
        assert_eq!(
            file_icon_for_path(Path::new("db/schema.sql")).language_id,
            "sql"
        );
        assert_eq!(
            file_icon_for_path(Path::new("scripts/run.sh")).language_id,
            "shellscript"
        );
        assert_eq!(
            file_icon_for_path(Path::new("unknown.xyz")).language_id,
            "plaintext"
        );
    }

    #[test]
    fn recognizes_long_mixed_case_filenames_beyond_stack_buffer() {
        let long_path = format!("dir/{}.RS", "A".repeat(160));
        let spec = file_icon_for_path(Path::new(&long_path));
        assert_eq!(spec.language_id, "rust");
        assert_eq!(spec.icon, AssetIconName::FileCode);
    }
}
