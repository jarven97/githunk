//! Cross-platform path normalization, Windows verbatim (`\\?\`) stripping,
//! canonicalization, and path comparison helpers.
//!
//! # Why this module exists
//! On Windows, `std::fs::canonicalize` returns Win32 verbatim paths such as
//! `\\?\C:\Users\dev\repo` or `\\?\UNC\server\share\repo`, while Git CLI,
//! `notify`, `explorer.exe`, `cmd.exe`, PowerShell 5.1, ConPTY, and user input
//! frequently produce non-verbatim, 8.3 short (`RUNNER~1`), forward-slash
//! (`C:/...`), or differently-cased paths.
//!
//! Stripping safe verbatim prefixes at canonicalization boundaries and using
//! component-wise comparison helpers prevents cascading path mismatches across
//! Windows, macOS (`/var` vs `/private/var`), Linux, and remote Unix repos.

use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};

/// Maximum UTF-16 code units allowed in a standard (non-verbatim) Windows
/// `MAX_PATH` path excluding the terminating NUL character (260 - 1 = 259).
const WINDOWS_MAX_PATH_UTF16: usize = 259;

/// Returns `true` if `segment` is a Windows reserved DOS device name
/// (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`), either bare or
/// with an extension (`CON.txt`, `nul.rs`).
fn is_windows_reserved_device_name(segment: &str) -> bool {
    let stem = segment
        .split('.')
        .next()
        .unwrap_or(segment)
        .trim_end_matches(' ');
    if stem.len() == 3 {
        stem.eq_ignore_ascii_case("CON")
            || stem.eq_ignore_ascii_case("PRN")
            || stem.eq_ignore_ascii_case("AUX")
            || stem.eq_ignore_ascii_case("NUL")
    } else if stem.len() == 4 {
        let bytes = stem.as_bytes();
        matches!(bytes[3], b'1'..=b'9')
            && (bytes[..3].eq_ignore_ascii_case(b"COM") || bytes[..3].eq_ignore_ascii_case(b"LPT"))
    } else {
        false
    }
}

/// Validates that all path segments after the root/share prefix can safely be
/// represented as a standard Win32 path without `\\?\`.
fn is_safe_non_verbatim_tail(tail: &str) -> bool {
    if tail.contains('/') {
        return false;
    }
    if tail.is_empty() {
        return true;
    }
    // Reject trailing backslash on non-root paths or double backslashes.
    let trimmed = tail.strip_suffix('\\').unwrap_or(tail);
    if trimmed.is_empty() {
        return true;
    }
    for segment in trimmed.split('\\') {
        if segment.is_empty()
            || segment == "."
            || segment == ".."
            || segment.ends_with('.')
            || segment.ends_with(' ')
            || is_windows_reserved_device_name(segment)
        {
            return false;
        }
    }
    true
}

/// Safely strips a Windows verbatim prefix (`\\?\C:\...` -> `C:\...`,
/// `\\?\UNC\server\share\...` -> `\\server\share\...`) following `dunce`-style
/// Win32 safety rules.
///
/// The verbatim prefix is **preserved** when stripping it would change path
/// resolution or fail Win32 APIs:
/// - Volume GUID / device paths (`\\?\Volume{...}\`, `\\?\GLOBALROOT\...`)
/// - Paths reaching or exceeding `MAX_PATH` (259 UTF-16 code units)
/// - Paths containing `.` / `..`, forward slashes, trailing dots/spaces, or
///   reserved DOS device names (`CON`, `NUL`, `AUX`, `PRN`, `COM1`–`9`, `LPT1`–`9`)
/// - Drive-only verbatim paths without a root slash (`\\?\C:`)
pub fn strip_windows_verbatim_str(raw: &str) -> Cow<'_, str> {
    let Some(rest) = raw.strip_prefix(r"\\?\") else {
        return Cow::Borrowed(raw);
    };

    // Case 1: \\?\UNC\server\share[\...]
    if let Some(unc_tail) = rest
        .get(..4)
        .filter(|prefix| prefix.eq_ignore_ascii_case(r"UNC\"))
        .map(|_| &rest[4..])
    {
        if unc_tail.contains('/') {
            return Cow::Borrowed(raw);
        }
        let mut parts = unc_tail.splitn(3, '\\');
        let server = parts.next().unwrap_or("");
        let share = parts.next().unwrap_or("");
        let remainder = parts.next().unwrap_or("");
        if server.is_empty()
            || share.is_empty()
            || !is_safe_non_verbatim_tail(server)
            || !is_safe_non_verbatim_tail(share)
            || !is_safe_non_verbatim_tail(remainder)
        {
            return Cow::Borrowed(raw);
        }
        let candidate = format!(r"\\{unc_tail}");
        if candidate.encode_utf16().count() >= WINDOWS_MAX_PATH_UTF16 {
            return Cow::Borrowed(raw);
        }
        return Cow::Owned(candidate);
    }

    // Case 2: \\?\X:\[...]
    let bytes = rest.as_bytes();
    if bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\' {
        let tail = &rest[3..];
        if !is_safe_non_verbatim_tail(tail) {
            return Cow::Borrowed(raw);
        }
        if rest.encode_utf16().count() >= WINDOWS_MAX_PATH_UTF16 {
            return Cow::Borrowed(raw);
        }
        return Cow::Borrowed(rest);
    }

    Cow::Borrowed(raw)
}

/// Safely strips a Windows verbatim prefix (`\\?\` / `\\?\UNC\`) from `path`,
/// returning a cleaned `PathBuf`. Non-UTF-8 paths are returned unchanged.
pub fn strip_windows_verbatim_prefix(path: &Path) -> PathBuf {
    match path.to_str() {
        Some(raw) => match strip_windows_verbatim_str(raw) {
            Cow::Borrowed(s) if s.len() == raw.len() => path.to_path_buf(),
            Cow::Borrowed(s) => PathBuf::from(s),
            Cow::Owned(s) => PathBuf::from(s),
        },
        None => path.to_path_buf(),
    }
}

/// Canonicalizes `path` on the local filesystem and strips any safe Windows
/// verbatim prefix (`\\?\` / `\\?\UNC\`) so the returned path is compatible
/// with Git CLI, shells, PowerShell 5.1, ConPTY, Explorer, and display strings.
#[cfg(not(target_family = "wasm"))]
pub fn canonicalize_path(path: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(path).map(|p| strip_windows_verbatim_prefix(&p))
}

/// Best-effort canonicalization that resolves the deepest existing ancestor on
/// the local filesystem (expanding Windows 8.3 short paths, symlinks, and
/// macOS firmlinks) and re-attaches any non-existent trailing segments.
///
/// Always strips safe Windows verbatim prefixes. On `wasm32`, falls back to
/// [`normalize_lexical_path`].
pub fn canonicalize_best_effort(path: &Path) -> PathBuf {
    #[cfg(not(target_family = "wasm"))]
    {
        let mut cursor = path;
        let mut suffix: Vec<std::ffi::OsString> = Vec::new();
        loop {
            if let Ok(canon) = canonicalize_path(cursor) {
                let mut full = canon;
                for part in suffix.into_iter().rev() {
                    full.push(part);
                }
                return strip_windows_verbatim_prefix(&full);
            }
            let Some(name) = cursor.file_name() else {
                return strip_windows_verbatim_prefix(&normalize_lexical_path(path));
            };
            suffix.push(name.to_os_string());
            let Some(parent) = cursor.parent() else {
                return strip_windows_verbatim_prefix(&normalize_lexical_path(path));
            };
            cursor = parent;
        }
    }
    #[cfg(target_family = "wasm")]
    {
        normalize_lexical_path(path)
    }
}

/// Pure lexical POSIX path normalization using `/` separators only.
///
/// Collapses `.`, `..`, and redundant `/` without converting separators to `\`
/// on Windows, making it safe for remote Unix paths and virtual repository paths.
pub fn normalize_posix_path(raw: &str) -> String {
    let rooted = raw.starts_with('/');
    let mut stack: Vec<&str> = Vec::new();
    for segment in raw.split('/') {
        match segment {
            "" | "." => {}
            ".." => match stack.last().copied() {
                Some(last) if last != ".." => {
                    stack.pop();
                }
                None if rooted => {}
                _ => stack.push(".."),
            },
            other => stack.push(other),
        }
    }
    if rooted {
        if stack.is_empty() {
            "/".to_owned()
        } else {
            format!("/{}", stack.join("/"))
        }
    } else {
        stack.join("/")
    }
}

/// Pure lexical path normalization (collapses `.` and `..` without touching
/// the local filesystem), safe on WASM and remote paths.
///
/// - Preserves `/` separators for POSIX-rooted paths (`/srv/repo`) even on Windows
///   instead of rewriting them to `\srv\repo`.
/// - Strips safe Windows verbatim prefixes (`\\?\C:\...` -> `C:\...`).
pub fn normalize_lexical_path(path: &Path) -> PathBuf {
    if let Some(raw) = path.to_str() {
        if raw.starts_with('/') && !raw.starts_with("//") && !raw.contains('\\') {
            return PathBuf::from(normalize_posix_path(raw));
        }
        let stripped = strip_windows_verbatim_str(raw);
        return normalize_lexical_components(Path::new(stripped.as_ref()));
    }
    normalize_lexical_components(path)
}

fn normalize_lexical_components(path: &Path) -> PathBuf {
    let mut stack: Vec<Component<'_>> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match stack.last() {
                Some(Component::Normal(_)) => {
                    stack.pop();
                }
                Some(Component::RootDir | Component::Prefix(_)) => {}
                _ => stack.push(component),
            },
            other => stack.push(other),
        }
    }
    let mut out = PathBuf::new();
    for component in stack {
        out.push(component.as_os_str());
    }
    out
}

/// Converts Windows `\` path separators to POSIX `/` separators.
pub fn to_posix_str(raw: &str) -> Cow<'_, str> {
    if raw.contains('\\') {
        Cow::Owned(raw.replace('\\', "/"))
    } else {
        Cow::Borrowed(raw)
    }
}

/// Converts a `Path` to a UTF-8 lossy string using POSIX `/` separators.
pub fn to_posix_path_string(path: &Path) -> String {
    let raw = path.to_string_lossy();
    match to_posix_str(&raw) {
        Cow::Borrowed(s) => s.to_owned(),
        Cow::Owned(s) => s,
    }
}

/// Returns `true` if `raw` looks like a Windows drive path (`C:\...`, `C:/...`,
/// `C:rel`, or `\\?\C:\...`) or UNC path (`\\server\share`).
///
/// Used to ensure URL validators (such as SCP-style `host:path` checks) never
/// misclassify a local Windows drive path as a remote network URL.
pub fn is_windows_drive_path(raw: &str) -> bool {
    let stripped = strip_windows_verbatim_str(raw);
    let s = stripped.as_ref();
    let bytes = s.as_bytes();
    (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || raw.starts_with(r"\\")
}

/// Formats a Windows path string for external native tools (`explorer.exe`,
/// `cmd.exe`, `powershell.exe`, ConPTY `working_directory`, `rundll32`):
/// strips safe `\\?\` / `\\?\UNC\` prefixes and normalizes `/` to `\`.
pub fn format_windows_shell_path_str(raw: &str) -> String {
    let stripped = strip_windows_verbatim_str(raw);
    if stripped.starts_with(r"\\?\") {
        // Long or reserved verbatim path: keep verbatim form intact.
        stripped.into_owned()
    } else if stripped.contains('/') {
        stripped.replace('/', "\\")
    } else {
        stripped.into_owned()
    }
}

/// Prepares `path` for passing to OS shells, file managers, terminals, or
/// external processes.
///
/// - On Windows: strips safe `\\?\` / `\\?\UNC\` prefixes and uses native `\`.
/// - On non-Windows: strips any stray `\\?\` prefix (no-op for Unix paths).
pub fn windows_shell_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        match path.to_str() {
            Some(raw) => PathBuf::from(format_windows_shell_path_str(raw)),
            None => path.to_path_buf(),
        }
    }
    #[cfg(not(windows))]
    {
        strip_windows_verbatim_prefix(path)
    }
}

/// Returns `true` if `path` has a Markdown file extension (`.md`, `.markdown`, or `.mdx`, ASCII case-insensitive).
pub fn is_markdown_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("md")
                || ext.eq_ignore_ascii_case("markdown")
                || ext.eq_ignore_ascii_case("mdx")
        })
}

/// Resolves the current user's home directory from standard environment
/// variables (`USERPROFILE`, `HOME`, or `HOMEDRIVE`+`HOMEPATH` on Windows;
/// `HOME` on Unix).
pub fn home_dir_from_env() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
            return Some(strip_windows_verbatim_prefix(Path::new(&profile)));
        }
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return Some(strip_windows_verbatim_prefix(Path::new(&home)));
        }
        let drive = std::env::var_os("HOMEDRIVE").filter(|v| !v.is_empty())?;
        let path = std::env::var_os("HOMEPATH").filter(|v| !v.is_empty())?;
        let mut combined = drive;
        combined.push(path);
        Some(strip_windows_verbatim_prefix(Path::new(&combined)))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    }
}

/// Parses `path` into two parallel segment lists `(raw_segments, cmp_segments)`:
/// - `raw_segments` preserves original filename case (for returning relative paths).
/// - `cmp_segments` normalizes case on Windows (for case-insensitive comparisons).
fn split_normalized_components_for_os(
    path: &Path,
    windows_semantics: bool,
    strip_macos_private: bool,
) -> (Vec<String>, Vec<String>) {
    let raw = path.to_string_lossy();
    let mut raw_parts: Vec<String> = Vec::new();
    let mut cmp_parts: Vec<String> = Vec::new();

    if windows_semantics {
        let (root_marker, rest) = if let Some(unc) = raw
            .get(..8)
            .filter(|p| p.eq_ignore_ascii_case(r"\\?\UNC\"))
            .map(|_| &raw[8..])
        {
            (Some("//"), unc)
        } else if let Some(stripped) = raw.strip_prefix(r"\\?\") {
            (None, stripped)
        } else if let Some(unc) = raw.strip_prefix(r"\\").or_else(|| raw.strip_prefix("//")) {
            (Some("//"), unc)
        } else if let Some(stripped) = raw.strip_prefix('/').or_else(|| raw.strip_prefix('\\')) {
            (Some("/"), stripped)
        } else {
            (None, raw.as_ref())
        };

        if let Some(marker) = root_marker {
            raw_parts.push(marker.to_owned());
            cmp_parts.push(marker.to_owned());
        }

        let has_root_marker = root_marker.is_some();
        for segment in rest.split(['/', '\\']) {
            match segment {
                "" | "." => {}
                ".." => {
                    let has_drive_prefix = !has_root_marker
                        && cmp_parts.first().is_some_and(|p| {
                            let b = p.as_bytes();
                            b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
                        });
                    let floor = usize::from(has_root_marker || has_drive_prefix);
                    if cmp_parts.len() > floor && cmp_parts.last().map(String::as_str) != Some("..")
                    {
                        raw_parts.pop();
                        cmp_parts.pop();
                    } else if floor == 0 {
                        raw_parts.push("..".to_owned());
                        cmp_parts.push("..".to_owned());
                    }
                }
                seg => {
                    raw_parts.push(seg.to_owned());
                    cmp_parts.push(seg.to_lowercase());
                }
            }
        }
    } else {
        let rooted = raw.starts_with('/');
        if rooted {
            raw_parts.push("/".to_owned());
            cmp_parts.push("/".to_owned());
        }
        let floor = usize::from(rooted);
        for segment in raw.split('/') {
            match segment {
                "" | "." => {}
                ".." => {
                    if cmp_parts.len() > floor && cmp_parts.last().map(String::as_str) != Some("..")
                    {
                        raw_parts.pop();
                        cmp_parts.pop();
                    } else if !rooted {
                        raw_parts.push("..".to_owned());
                        cmp_parts.push("..".to_owned());
                    }
                }
                seg => {
                    raw_parts.push(seg.to_owned());
                    cmp_parts.push(seg.to_owned());
                }
            }
        }
        if strip_macos_private
            && cmp_parts.len() >= 3
            && cmp_parts[0] == "/"
            && cmp_parts[1] == "private"
            && matches!(cmp_parts[2].as_str(), "var" | "tmp" | "etc")
        {
            raw_parts.remove(1);
            cmp_parts.remove(1);
        }
    }

    (raw_parts, cmp_parts)
}

/// Breaks `path` into normalized comparison components under the specified OS
/// semantics (`windows_semantics` handles `\\?\`, `\\?\UNC\`, `\` vs `/`, and
/// case-folding; `strip_macos_private` maps `/private/{var,tmp,etc}` to
/// `/{var,tmp,etc}`).
pub fn normalized_path_components_for_os(
    path: &Path,
    windows_semantics: bool,
    strip_macos_private: bool,
) -> Vec<String> {
    split_normalized_components_for_os(path, windows_semantics, strip_macos_private).1
}

/// Breaks `path` into normalized comparison components for the current host OS.
pub fn normalized_path_components(path: &Path) -> Vec<String> {
    normalized_path_components_for_os(path, cfg!(windows), cfg!(target_os = "macos"))
}

fn join_normalized_key(parts: &[String]) -> String {
    match parts.first().map(String::as_str) {
        None => String::new(),
        Some("/") => {
            if parts.len() == 1 {
                "/".to_owned()
            } else {
                format!("/{}", parts[1..].join("/"))
            }
        }
        Some("//") => {
            if parts.len() == 1 {
                "//".to_owned()
            } else {
                format!("//{}", parts[1..].join("/"))
            }
        }
        Some(first) if first.len() == 2 && first.ends_with(':') => {
            if parts.len() == 1 {
                format!("{first}/")
            } else {
                parts.join("/")
            }
        }
        Some(_) => parts.join("/"),
    }
}

/// Pure lexical normalized string key for maps/sets under explicit OS semantics
/// (zero filesystem syscalls).
pub fn normalize_path_key_for_os(
    path: &Path,
    windows_semantics: bool,
    strip_macos_private: bool,
) -> String {
    let parts = normalized_path_components_for_os(path, windows_semantics, strip_macos_private);
    join_normalized_key(&parts)
}

/// Pure lexical normalized string key for the current host OS (zero filesystem
/// syscalls; safe in hot render loops, WASM, and already-canonicalized paths).
pub fn normalize_path_key_lexical(path: &Path) -> String {
    normalize_path_key_for_os(path, cfg!(windows), cfg!(target_os = "macos"))
}

/// Filesystem-aware normalized string key for local paths (resolves Windows
/// 8.3 short paths, symlinks, `\\?\`, `/` vs `\`, and case).
pub fn normalize_path_key(path: &Path) -> String {
    let resolved = canonicalize_best_effort(path);
    normalize_path_key_lexical(&resolved)
}

/// Pure lexical path equivalence for the current host OS (handles `\\?\`,
/// `/` vs `\`, `.`/`..`, Windows case, and macOS `/private/{var,tmp,etc}`
/// without touching the filesystem).
pub fn paths_equivalent_lexical(a: &Path, b: &Path) -> bool {
    normalized_path_components(a) == normalized_path_components(b)
}

/// Filesystem-aware path equivalence for local paths.
///
/// Fast-paths pure lexical equivalence with zero syscalls; only falls back to
/// [`canonicalize_best_effort`] when lexical components differ (e.g. Windows
/// 8.3 `RUNNER~1` vs `runneradmin`, or symlinks/junctions).
pub fn paths_equivalent(a: &Path, b: &Path) -> bool {
    #[cfg(not(target_family = "wasm"))]
    {
        paths_equivalent_lexical(a, b)
            || paths_equivalent_lexical(&canonicalize_best_effort(a), &canonicalize_best_effort(b))
    }
    #[cfg(target_family = "wasm")]
    {
        paths_equivalent_lexical(a, b)
    }
}

/// Pure lexical component-wise prefix check for the current host OS.
pub fn path_starts_with_lexical(path: &Path, base: &Path) -> bool {
    let base_parts = normalized_path_components(base);
    if base_parts.is_empty() {
        return false;
    }
    normalized_path_components(path).starts_with(&base_parts)
}

/// Filesystem-aware component-wise prefix check for local paths.
///
/// Fast-paths lexical prefix matching with zero syscalls; falls back to
/// [`canonicalize_best_effort`] on mismatch to handle 8.3 short paths and symlinks.
pub fn path_starts_with(path: &Path, base: &Path) -> bool {
    #[cfg(not(target_family = "wasm"))]
    {
        path_starts_with_lexical(path, base)
            || path_starts_with_lexical(
                &canonicalize_best_effort(path),
                &canonicalize_best_effort(base),
            )
    }
    #[cfg(target_family = "wasm")]
    {
        path_starts_with_lexical(path, base)
    }
}

/// Strips `base` from `path` under the specified OS semantics and returns the
/// remaining relative path joined with POSIX `/` separators while preserving
/// the original casing of the relative segments.
///
/// Returns `Some("")` when `path` and `base` refer to the same directory.
pub fn strip_path_prefix_posix_for_os(
    path: &Path,
    base: &Path,
    windows_semantics: bool,
    strip_macos_private: bool,
) -> Option<String> {
    let (raw_path, cmp_path) =
        split_normalized_components_for_os(path, windows_semantics, strip_macos_private);
    let (_, cmp_base) =
        split_normalized_components_for_os(base, windows_semantics, strip_macos_private);
    if cmp_base.is_empty() || !cmp_path.starts_with(&cmp_base) {
        return None;
    }
    Some(raw_path[cmp_base.len()..].join("/"))
}

/// Pure lexical prefix strip returning a case-preserved POSIX relative path.
pub fn strip_path_prefix_posix_lexical(path: &Path, base: &Path) -> Option<String> {
    strip_path_prefix_posix_for_os(path, base, cfg!(windows), cfg!(target_os = "macos"))
}

/// Filesystem-aware prefix strip returning a case-preserved POSIX relative path.
///
/// Fast-paths lexical stripping with zero syscalls; falls back to
/// [`canonicalize_best_effort`] on mismatch to handle 8.3 short paths and symlinks.
pub fn strip_path_prefix_posix(path: &Path, base: &Path) -> Option<String> {
    if let Some(rel) = strip_path_prefix_posix_lexical(path, base) {
        return Some(rel);
    }
    #[cfg(not(target_family = "wasm"))]
    {
        strip_path_prefix_posix_lexical(
            &canonicalize_best_effort(path),
            &canonicalize_best_effort(base),
        )
    }
    #[cfg(target_family = "wasm")]
    {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_windows_verbatim_strips_safe_drive_and_unc_paths() {
        assert_eq!(
            strip_windows_verbatim_str(r"\\?\C:\Users\dev\repo"),
            r"C:\Users\dev\repo"
        );
        assert_eq!(strip_windows_verbatim_str(r"\\?\c:\"), r"c:\");
        assert_eq!(
            strip_windows_verbatim_str(r"\\?\UNC\server\share\repo"),
            r"\\server\share\repo"
        );
        assert_eq!(
            strip_windows_verbatim_str(r"\\?\unc\FileSrv\Git\App"),
            r"\\FileSrv\Git\App"
        );
        assert_eq!(
            strip_windows_verbatim_str(r"C:\Users\dev\repo"),
            r"C:\Users\dev\repo"
        );
        assert_eq!(
            strip_windows_verbatim_str("/Users/dev/repo"),
            "/Users/dev/repo"
        );
    }

    #[test]
    fn strip_windows_verbatim_preserves_unsafe_or_long_paths() {
        // Volume GUID / device paths
        let vol = r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\repo";
        assert_eq!(strip_windows_verbatim_str(vol), vol);

        // Drive without root slash
        assert_eq!(strip_windows_verbatim_str(r"\\?\C:"), r"\\?\C:");

        // Reserved DOS device names
        for reserved in [
            r"\\?\C:\repo\CON",
            r"\\?\C:\repo\nul.txt",
            r"\\?\C:\repo\COM1",
            r"\\?\C:\repo\lpt9.log",
            r"\\?\C:\repo\AUX .rs",
        ] {
            assert_eq!(strip_windows_verbatim_str(reserved), reserved);
        }

        // Trailing dot or space
        assert_eq!(
            strip_windows_verbatim_str(r"\\?\C:\repo\name."),
            r"\\?\C:\repo\name."
        );
        assert_eq!(
            strip_windows_verbatim_str(r"\\?\C:\repo\name "),
            r"\\?\C:\repo\name "
        );

        // Dot segments or forward slash
        assert_eq!(
            strip_windows_verbatim_str(r"\\?\C:\repo\..\other"),
            r"\\?\C:\repo\..\other"
        );
        assert_eq!(
            strip_windows_verbatim_str(r"\\?\C:\repo/sub"),
            r"\\?\C:\repo/sub"
        );

        // MAX_PATH (>= 259 UTF-16 code units)
        let long = format!(r"\\?\C:\{}", "a".repeat(256));
        assert_eq!(strip_windows_verbatim_str(&long), long);

        // Incomplete UNC without share
        assert_eq!(
            strip_windows_verbatim_str(r"\\?\UNC\server"),
            r"\\?\UNC\server"
        );
    }

    #[test]
    fn normalize_lexical_path_preserves_posix_roots_and_strips_verbatim() {
        assert_eq!(
            normalize_lexical_path(Path::new("/srv/./app/../repo")).to_string_lossy(),
            "/srv/repo"
        );
        assert_eq!(
            normalize_lexical_path(Path::new("/../../x/y")).to_string_lossy(),
            "/x/y"
        );
        assert_eq!(
            normalize_lexical_path(Path::new("/")).to_string_lossy(),
            "/"
        );
        assert_eq!(normalize_posix_path("../a/./b/../c"), "../a/c");
        assert_eq!(
            normalize_lexical_path(Path::new(r"\\?\C:\Users\dev\repo")).to_string_lossy(),
            r"C:\Users\dev\repo"
        );
    }

    #[test]
    fn is_windows_drive_path_detects_drives_and_unc_only() {
        assert!(is_windows_drive_path(r"C:\secret\repo"));
        assert!(is_windows_drive_path("C:/secret/repo"));
        assert!(is_windows_drive_path("c:relative"));
        assert!(is_windows_drive_path(r"\\?\D:\secret\repo"));
        assert!(is_windows_drive_path(r"\\server\share\repo"));

        assert!(!is_windows_drive_path("git@github.com:org/repo.git"));
        assert!(!is_windows_drive_path("https://github.com/org/repo.git"));
        assert!(!is_windows_drive_path("ssh://host/org/repo.git"));
        assert!(!is_windows_drive_path("myhost:org/repo.git"));
        assert!(!is_windows_drive_path("/srv/repo"));
    }

    #[test]
    fn format_windows_shell_path_normalizes_separators_and_verbatim() {
        assert_eq!(
            format_windows_shell_path_str(r"\\?\C:\Users\dev\repo"),
            r"C:\Users\dev\repo"
        );
        assert_eq!(
            format_windows_shell_path_str("C:/Users/dev/repo"),
            r"C:\Users\dev\repo"
        );
        assert_eq!(
            format_windows_shell_path_str(r"\\?\UNC\srv\share\repo"),
            r"\\srv\share\repo"
        );
        let long = format!(r"\\?\C:\{}", "a".repeat(256));
        assert_eq!(format_windows_shell_path_str(&long), long);
    }

    #[test]
    fn windows_semantics_components_keys_and_prefix_stripping() {
        let verbatim = Path::new(r"\\?\C:\Users\RUNNER~1\AppData\Local\Temp\Repo");
        let slash = Path::new("c:/users/runner~1/appdata/local/temp/repo/Vendor/Sub");
        let sibling = Path::new(r"C:\Users\RUNNER~1\AppData\Local\Temp\Repo2\Vendor\Sub");

        let p_key = normalize_path_key_for_os(verbatim, true, false);
        assert_eq!(p_key, "c:/users/runner~1/appdata/local/temp/repo");

        let rel = strip_path_prefix_posix_for_os(slash, verbatim, true, false);
        assert_eq!(rel.as_deref(), Some("Vendor/Sub"));

        assert_eq!(
            strip_path_prefix_posix_for_os(sibling, verbatim, true, false),
            None
        );
        assert_eq!(
            strip_path_prefix_posix_for_os(verbatim, verbatim, true, false).as_deref(),
            Some("")
        );

        // UNC equivalence across verbatim, backslash, and MSYS forward-slash forms
        let unc_v = Path::new(r"\\?\UNC\Server\Share\Repo");
        let unc_bs = Path::new(r"\\server\share\repo\Src\Lib.rs");
        let unc_fs = Path::new("//SERVER/SHARE/REPO/Src/Lib.rs");
        assert_eq!(
            strip_path_prefix_posix_for_os(unc_bs, unc_v, true, false).as_deref(),
            Some("Src/Lib.rs")
        );
        assert_eq!(
            normalize_path_key_for_os(unc_bs, true, false),
            normalize_path_key_for_os(unc_fs, true, false)
        );
    }

    #[test]
    fn macos_private_firmlink_and_relative_parent_components() {
        let mac_priv = Path::new("/private/var/tmp/repo/Src/Main.rs");
        let mac_plain = Path::new("/var/tmp/repo");
        assert_eq!(
            strip_path_prefix_posix_for_os(mac_priv, mac_plain, false, true).as_deref(),
            Some("Src/Main.rs")
        );
        // Non-firmlink `/private/app` is not stripped
        assert_eq!(
            normalize_path_key_for_os(Path::new("/private/app"), false, true),
            "/private/app"
        );
        // Relative leading `..` is preserved
        assert_ne!(
            normalized_path_components_for_os(Path::new("../foo"), false, false),
            normalized_path_components_for_os(Path::new("foo"), false, false)
        );
        assert_ne!(
            normalized_path_components_for_os(Path::new(r"..\foo"), true, false),
            normalized_path_components_for_os(Path::new("foo"), true, false)
        );
    }
}
