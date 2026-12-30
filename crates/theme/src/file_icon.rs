use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{Hsla, SharedString};

const STACK_LOWER_BUF_LEN: usize = 128;

/// Semantic or fixed tint color for a file tree icon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FileIconTint {
    /// Fixed explicit color (e.g. from a custom icon theme).
    Fixed(Hsla),
    /// Semantic color resolved against the active UI theme palette.
    Muted,
    Foreground,
    Info,
    Warning,
    Danger,
    Success,
}

/// Resolved icon definition stored inside a [`FileIconTheme`] lookup table.
#[derive(Clone, Debug, PartialEq)]
pub enum ResolvedFileIcon {
    /// Reuse a bundled GPUI Kit vector icon with optional tint color.
    Builtin {
        icon: IconName,
        tint: Option<FileIconTint>,
    },
    /// External or theme-packaged SVG asset path with optional tint color.
    SvgAsset {
        path: SharedString,
        tint: Option<FileIconTint>,
    },
}

impl ResolvedFileIcon {
    pub const fn builtin(icon: IconName) -> Self {
        Self::Builtin { icon, tint: None }
    }

    pub const fn builtin_tinted(icon: IconName, tint: FileIconTint) -> Self {
        Self::Builtin {
            icon,
            tint: Some(tint),
        }
    }

    pub fn svg(path: impl Into<SharedString>) -> Self {
        Self::SvgAsset {
            path: path.into(),
            tint: None,
        }
    }

    pub fn svg_tinted(path: impl Into<SharedString>, tint: FileIconTint) -> Self {
        Self::SvgAsset {
            path: path.into(),
            tint: Some(tint),
        }
    }
}

/// Declarative icon entry supporting an optional light-mode override
/// (analogous to VS Code's `icon-theme.json` `light` section).
#[derive(Clone, Debug, PartialEq)]
pub struct IconEntry {
    pub dark: ResolvedFileIcon,
    pub light: Option<ResolvedFileIcon>,
}

impl IconEntry {
    pub fn same(icon: ResolvedFileIcon) -> Self {
        Self {
            dark: icon,
            light: None,
        }
    }

    pub fn themed(dark: ResolvedFileIcon, light: ResolvedFileIcon) -> Self {
        Self {
            dark,
            light: Some(light),
        }
    }

    #[inline]
    pub fn resolve(&self, is_dark: bool) -> &ResolvedFileIcon {
        if is_dark {
            &self.dark
        } else {
            self.light.as_ref().unwrap_or(&self.dark)
        }
    }
}

impl From<ResolvedFileIcon> for IconEntry {
    fn from(icon: ResolvedFileIcon) -> Self {
        Self::same(icon)
    }
}

/// Declarative, data-driven file icon theme.
///
/// All keys are normalized to ASCII lowercase once when building the theme so
/// hot-path lookups run directly against hash tables with zero per-frame heap
/// allocation and no runtime cache.
#[derive(Clone, Debug)]
pub struct FileIconTheme {
    id: SharedString,
    display_name: SharedString,
    default_file: Option<IconEntry>,
    default_folder: Option<IconEntry>,
    default_folder_open: Option<IconEntry>,
    relative_paths: HashMap<String, IconEntry>,
    file_names: HashMap<String, IconEntry>,
    file_prefixes: Vec<(String, IconEntry)>,
    file_extensions: HashMap<String, IconEntry>,
    folder_names: HashMap<String, IconEntry>,
    folder_names_expanded: HashMap<String, IconEntry>,
}

impl FileIconTheme {
    pub fn new(id: impl Into<SharedString>, display_name: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            display_name: display_name.into(),
            default_file: None,
            default_folder: None,
            default_folder_open: None,
            relative_paths: HashMap::new(),
            file_names: HashMap::new(),
            file_prefixes: Vec::new(),
            file_extensions: HashMap::new(),
            folder_names: HashMap::new(),
            folder_names_expanded: HashMap::new(),
        }
    }

    pub fn id(&self) -> &str {
        self.id.as_ref()
    }

    pub fn display_name(&self) -> &str {
        self.display_name.as_ref()
    }

    pub fn with_display_name(mut self, display_name: impl Into<SharedString>) -> Self {
        self.display_name = display_name.into();
        self
    }

    pub fn with_default_file(mut self, entry: impl Into<IconEntry>) -> Self {
        self.default_file = Some(entry.into());
        self
    }

    pub fn with_default_folder(mut self, entry: impl Into<IconEntry>) -> Self {
        self.default_folder = Some(entry.into());
        self
    }

    pub fn with_default_folder_open(mut self, entry: impl Into<IconEntry>) -> Self {
        self.default_folder_open = Some(entry.into());
        self
    }

    pub fn with_relative_path(mut self, rel_path: &str, entry: impl Into<IconEntry>) -> Self {
        self.relative_paths
            .insert(rel_path.to_ascii_lowercase(), entry.into());
        self
    }

    pub fn with_file_name(mut self, name: &str, entry: impl Into<IconEntry>) -> Self {
        self.file_names
            .insert(name.to_ascii_lowercase(), entry.into());
        self
    }

    pub fn with_file_names(mut self, names: &[&str], entry: impl Into<IconEntry>) -> Self {
        let entry = entry.into();
        for name in names {
            self.file_names
                .insert(name.to_ascii_lowercase(), entry.clone());
        }
        self
    }

    pub fn with_file_prefix(mut self, prefix: &str, entry: impl Into<IconEntry>) -> Self {
        let lower = prefix.to_ascii_lowercase();
        let entry = entry.into();
        if let Some(existing) = self.file_prefixes.iter_mut().find(|(p, _)| p == &lower) {
            existing.1 = entry;
        } else {
            self.file_prefixes.push((lower, entry));
        }
        self
    }

    /// Registers a file extension without a leading dot (supports multi-segment
    /// extensions such as `"d.ts"` or `"test.ts"`, which take precedence over
    /// shorter suffixes like `"ts"`).
    pub fn with_extension(mut self, ext: &str, entry: impl Into<IconEntry>) -> Self {
        self.file_extensions.insert(
            ext.trim_start_matches('.').to_ascii_lowercase(),
            entry.into(),
        );
        self
    }

    pub fn with_extensions(mut self, exts: &[&str], entry: impl Into<IconEntry>) -> Self {
        let entry = entry.into();
        for ext in exts {
            self.file_extensions.insert(
                ext.trim_start_matches('.').to_ascii_lowercase(),
                entry.clone(),
            );
        }
        self
    }

    pub fn with_folder_name(mut self, name: &str, entry: impl Into<IconEntry>) -> Self {
        self.folder_names
            .insert(name.to_ascii_lowercase(), entry.into());
        self
    }

    pub fn with_folder_name_expanded(mut self, name: &str, entry: impl Into<IconEntry>) -> Self {
        self.folder_names_expanded
            .insert(name.to_ascii_lowercase(), entry.into());
        self
    }

    /// Resolves an icon directly from the compiled theme tables with zero heap
    /// allocation for standard paths (<= 128 bytes or already lowercase).
    ///
    /// Precedence mirrors VS Code:
    /// 1. Exact relative path (`relative_paths`)
    /// 2. For directories: `folder_names_expanded` (if expanded) -> `folder_names` -> `default_folder_open` / `default_folder`
    /// 3. For files: `file_names` -> `file_prefixes` -> `file_extensions` (longest multi-segment match first) -> `default_file`
    pub fn resolve(
        &self,
        rel_path: &str,
        file_name: &str,
        is_dir: bool,
        is_expanded: bool,
        is_dark: bool,
    ) -> Option<&ResolvedFileIcon> {
        if !self.relative_paths.is_empty()
            && !rel_path.is_empty()
            && let Some(entry) =
                with_ascii_lowercase(rel_path, |lower| self.relative_paths.get(lower))
        {
            return Some(entry.resolve(is_dark));
        }

        if is_dir {
            let entry = if !self.folder_names.is_empty()
                || (is_expanded && !self.folder_names_expanded.is_empty())
            {
                with_ascii_lowercase(file_name, |lower| {
                    if is_expanded {
                        self.folder_names_expanded
                            .get(lower)
                            .or_else(|| self.folder_names.get(lower))
                    } else {
                        self.folder_names.get(lower)
                    }
                })
            } else {
                None
            };
            let entry = entry.or_else(|| {
                if is_expanded {
                    self.default_folder_open
                        .as_ref()
                        .or(self.default_folder.as_ref())
                } else {
                    self.default_folder.as_ref()
                }
            });
            return entry.map(|e| e.resolve(is_dark));
        }

        let entry = with_ascii_lowercase(file_name, |lower| {
            if let Some(entry) = self.file_names.get(lower) {
                return Some(entry);
            }
            if !self.file_prefixes.is_empty()
                && let Some((_, entry)) = self
                    .file_prefixes
                    .iter()
                    .find(|(prefix, _)| lower.starts_with(prefix.as_str()))
            {
                return Some(entry);
            }
            if !self.file_extensions.is_empty() {
                for (idx, b) in lower.bytes().enumerate() {
                    if b == b'.'
                        && idx > 0
                        && idx + 1 < lower.len()
                        && let Some(entry) = self.file_extensions.get(&lower[idx + 1..])
                    {
                        return Some(entry);
                    }
                }
                if let Some(stripped) = lower.strip_prefix('.')
                    && !stripped.is_empty()
                    && let Some(entry) = self.file_extensions.get(stripped)
                {
                    return Some(entry);
                }
            }
            self.default_file.as_ref()
        });
        entry.map(|e| e.resolve(is_dark))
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

/// Registry managing installed declarative [`FileIconTheme`] tables.
///
/// Lookups read directly from the active theme's pre-compiled hash tables with
/// zero runtime cache and zero per-frame allocations.
#[derive(Clone, Default)]
pub struct FileIconRegistry {
    themes: Vec<Rc<FileIconTheme>>,
    active_theme_id: Option<String>,
}

impl FileIconRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, theme: Rc<FileIconTheme>) {
        let id = theme.id().to_owned();
        if let Some(existing) = self.themes.iter_mut().find(|t| t.id() == id) {
            *existing = theme;
        } else {
            self.themes.push(theme);
        }
        if self.active_theme_id.is_none() {
            self.active_theme_id = Some(id);
        }
    }

    /// Unregisters a single theme by `id`, falling back `active_theme_id` to
    /// the first remaining theme if needed.
    pub fn unregister(&mut self, id: &str) -> bool {
        let before = self.themes.len();
        self.themes.retain(|t| t.id() != id);
        let removed = self.themes.len() < before;
        if removed && self.active_theme_id.as_deref() == Some(id) {
            self.active_theme_id = self.themes.first().map(|t| t.id().to_owned());
        }
        removed
    }

    pub fn set_active_theme(&mut self, id: &str) -> bool {
        if self.themes.iter().any(|t| t.id() == id) {
            self.active_theme_id = Some(id.to_owned());
            true
        } else {
            false
        }
    }

    pub fn active_theme_id(&self) -> Option<&str> {
        self.active_theme_id.as_deref()
    }

    pub fn active_theme(&self) -> Option<&Rc<FileIconTheme>> {
        let active_id = self.active_theme_id.as_deref()?;
        self.themes.iter().find(|t| t.id() == active_id)
    }

    pub fn themes(&self) -> &[Rc<FileIconTheme>] {
        &self.themes
    }

    /// Resolves an icon by consulting the active theme first, then falling
    /// back through remaining themes in registration order.
    pub fn resolve(
        &self,
        rel_path: &str,
        file_name: &str,
        is_dir: bool,
        is_expanded: bool,
        is_dark: bool,
    ) -> Option<&ResolvedFileIcon> {
        if let Some(active_id) = self.active_theme_id.as_deref()
            && let Some(active) = self.themes.iter().find(|t| t.id() == active_id)
            && let Some(icon) = active.resolve(rel_path, file_name, is_dir, is_expanded, is_dark)
        {
            return Some(icon);
        }
        for theme in &self.themes {
            if self.active_theme_id.as_deref() == Some(theme.id()) {
                continue;
            }
            if let Some(icon) = theme.resolve(rel_path, file_name, is_dir, is_expanded, is_dark) {
                return Some(icon);
            }
        }
        None
    }

    pub fn resolve_file(&self, rel_path: &str, is_dark: bool) -> Option<&ResolvedFileIcon> {
        let file_name = rel_path.rsplit('/').next().unwrap_or(rel_path);
        self.resolve(rel_path, file_name, false, false, is_dark)
    }

    pub fn resolve_dir(
        &self,
        rel_path: &str,
        is_expanded: bool,
        is_dark: bool,
    ) -> Option<&ResolvedFileIcon> {
        let file_name = rel_path.rsplit('/').next().unwrap_or(rel_path);
        self.resolve(rel_path, file_name, true, is_expanded, is_dark)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_multi_segment_extensions_and_case_insensitive_names() {
        let theme = FileIconTheme::new("test.vscode", "Test VS Code")
            .with_default_file(ResolvedFileIcon::builtin(IconName::File))
            .with_file_name(
                "Cargo.toml",
                ResolvedFileIcon::builtin_tinted(IconName::Package, FileIconTint::Warning),
            )
            .with_file_prefix(
                ".env",
                ResolvedFileIcon::builtin_tinted(IconName::FileCog, FileIconTint::Warning),
            )
            .with_extension("ts", ResolvedFileIcon::svg("icons/ts.svg"))
            .with_extension("test.ts", ResolvedFileIcon::svg("icons/ts-test.svg"))
            .with_extension("d.ts", ResolvedFileIcon::svg("icons/ts-def.svg"));

        assert_eq!(
            theme.resolve("crates/app/CARGO.TOML", "CARGO.TOML", false, false, true),
            Some(&ResolvedFileIcon::builtin_tinted(
                IconName::Package,
                FileIconTint::Warning
            ))
        );
        assert_eq!(
            theme.resolve(".ENV.local", ".ENV.local", false, false, true),
            Some(&ResolvedFileIcon::builtin_tinted(
                IconName::FileCog,
                FileIconTint::Warning
            ))
        );
        assert_eq!(
            theme.resolve("src/app.TEST.TS", "app.TEST.TS", false, false, true),
            Some(&ResolvedFileIcon::svg("icons/ts-test.svg"))
        );
        assert_eq!(
            theme.resolve("types/global.d.ts", "global.d.ts", false, false, true),
            Some(&ResolvedFileIcon::svg("icons/ts-def.svg"))
        );
        assert_eq!(
            theme.resolve("src/index.ts", "index.ts", false, false, true),
            Some(&ResolvedFileIcon::svg("icons/ts.svg"))
        );
        assert_eq!(
            theme.resolve("unknown.bin", "unknown.bin", false, false, true),
            Some(&ResolvedFileIcon::builtin(IconName::File))
        );

        let dotfile_theme = FileIconTheme::new("test.dot", "Dotfile")
            .with_extension("gitignore", ResolvedFileIcon::svg("icons/git.svg"));
        assert_eq!(
            dotfile_theme.resolve(".gitignore", ".gitignore", false, false, true),
            Some(&ResolvedFileIcon::svg("icons/git.svg"))
        );
    }

    #[test]
    fn resolves_folder_expanded_states_and_dark_light_variants() {
        let theme = FileIconTheme::new("test.folders", "Folders")
            .with_default_folder(ResolvedFileIcon::builtin(IconName::FolderClosed))
            .with_default_folder_open(ResolvedFileIcon::builtin(IconName::FolderOpen))
            .with_folder_name(
                "src",
                IconEntry::themed(
                    ResolvedFileIcon::svg("icons/folder-src-dark.svg"),
                    ResolvedFileIcon::svg("icons/folder-src-light.svg"),
                ),
            )
            .with_folder_name_expanded("src", ResolvedFileIcon::svg("icons/folder-src-open.svg"));

        assert_eq!(
            theme.resolve("SRC", "SRC", true, false, true),
            Some(&ResolvedFileIcon::svg("icons/folder-src-dark.svg"))
        );
        assert_eq!(
            theme.resolve("SRC", "SRC", true, false, false),
            Some(&ResolvedFileIcon::svg("icons/folder-src-light.svg"))
        );
        assert_eq!(
            theme.resolve("src", "src", true, true, true),
            Some(&ResolvedFileIcon::svg("icons/folder-src-open.svg"))
        );
        assert_eq!(
            theme.resolve("docs", "docs", true, false, true),
            Some(&ResolvedFileIcon::builtin(IconName::FolderClosed))
        );
        assert_eq!(
            theme.resolve("docs", "docs", true, true, true),
            Some(&ResolvedFileIcon::builtin(IconName::FolderOpen))
        );
    }

    #[test]
    fn resolves_long_mixed_case_filename_beyond_stack_buffer() {
        let theme = FileIconTheme::new("test.long", "Long")
            .with_extension("rs", ResolvedFileIcon::svg("icons/rust.svg"));
        let long_name = format!("{}.RS", "A".repeat(160));
        assert_eq!(
            theme.resolve(&long_name, &long_name, false, false, true),
            Some(&ResolvedFileIcon::svg("icons/rust.svg"))
        );
    }

    #[test]
    fn file_icon_registry_resolves_and_falls_back_across_themes() {
        let path_theme = FileIconTheme::new("demo.path", "Demo Path")
            .with_relative_path(
                ".github/workflows/ci.yml",
                ResolvedFileIcon::svg("icons/ci.svg"),
            )
            .with_extension(
                "rs",
                IconEntry::themed(
                    ResolvedFileIcon::svg("icons/rust.svg"),
                    ResolvedFileIcon::svg("icons/rust-light.svg"),
                ),
            );

        let fallback_theme = FileIconTheme::new("demo.fallback", "Demo Fallback")
            .with_default_file(ResolvedFileIcon::builtin(IconName::File))
            .with_default_folder(ResolvedFileIcon::builtin(IconName::FolderClosed))
            .with_default_folder_open(ResolvedFileIcon::builtin(IconName::FolderOpen));

        let mut registry = FileIconRegistry::new();
        registry.register(Rc::new(path_theme));
        registry.register(Rc::new(fallback_theme));

        assert_eq!(
            registry.resolve_file(".github/workflows/ci.yml", true),
            Some(&ResolvedFileIcon::svg("icons/ci.svg"))
        );
        assert_eq!(
            registry.resolve_file("src/main.rs", true),
            Some(&ResolvedFileIcon::svg("icons/rust.svg"))
        );
        assert_eq!(
            registry.resolve_file("src/main.rs", false),
            Some(&ResolvedFileIcon::svg("icons/rust-light.svg"))
        );
        assert_eq!(
            registry.resolve_dir("src", false, true),
            Some(&ResolvedFileIcon::builtin(IconName::FolderClosed))
        );
        assert_eq!(
            registry.resolve_dir("src", true, true),
            Some(&ResolvedFileIcon::builtin(IconName::FolderOpen))
        );
    }

    #[test]
    fn unregister_by_id_removes_theme_and_falls_back_active_id() {
        let mut reg = FileIconRegistry::new();
        reg.register(Rc::new(FileIconTheme::new("builtin", "Built-in")));
        reg.register(Rc::new(FileIconTheme::new(
            "imported.seti",
            "Seti (Cursor)",
        )));
        assert!(reg.set_active_theme("imported.seti"));
        assert!(reg.unregister("imported.seti"));
        assert_eq!(reg.active_theme_id(), Some("builtin"));
        assert_eq!(reg.themes().len(), 1);
        assert!(!reg.unregister("missing"));
    }
}
