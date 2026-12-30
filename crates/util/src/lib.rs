pub mod hex;
pub mod markdown;
pub mod order;
pub mod path;
pub mod search;
pub mod text;
pub mod url;

pub use order::{compare_file_names, compare_naturally, compare_paths};
#[cfg(not(target_family = "wasm"))]
pub use path::canonicalize_path;
pub use path::{
    canonicalize_best_effort, format_windows_shell_path_str, home_dir_from_env, is_markdown_path,
    is_windows_drive_path, normalize_lexical_path, normalize_path_key, normalize_path_key_for_os,
    normalize_path_key_lexical, normalize_posix_path, normalized_path_components,
    normalized_path_components_for_os, path_starts_with, path_starts_with_lexical,
    paths_equivalent, paths_equivalent_lexical, strip_path_prefix_posix,
    strip_path_prefix_posix_for_os, strip_path_prefix_posix_lexical, strip_windows_verbatim_prefix,
    strip_windows_verbatim_str, to_posix_path_string, to_posix_str, windows_shell_path,
};
pub use search::{
    CompiledLineQuery, CompiledSearchQuery, ParsedFuzzyQuery, ParsedSubstringQuery, SearchOptions,
    SubstringToken, contains_ascii_case_insensitive, find_case_insensitive_substring,
    fuzzy_match_ranges, fuzzy_match_score_and_ranges, fuzzy_matches, has_word_boundaries,
    is_word_char, merge_ranges, search_match_ranges, substring_match_ranges,
};
pub use text::{
    MAX_DISPLAY_LINE_BYTES, TextLineReplaceError, clamp_char_boundary, format_bytes_human,
    format_line_range_label, format_line_reference, format_optional_line_range_label,
    replace_lines_in_text, sanitize_filename_segment, truncate_display_line, word_range,
};

/// Constant-time byte-slice equality comparison without short-circuiting on the
/// first differing byte.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let mut diff = a.len() ^ b.len();
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= usize::from(x ^ y);
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn constant_time_eq_handles_equal_unequal_and_different_lengths() {
        assert!(constant_time_eq(b"", b""));
        assert!(constant_time_eq(b"secret-token", b"secret-token"));
        assert!(!constant_time_eq(b"secret-token", b"secret-tokeN"));
        assert!(!constant_time_eq(b"short", b"longer"));
    }

    #[test]
    fn is_markdown_path_matches_case_insensitive_extensions() {
        assert!(is_markdown_path(Path::new("README.md")));
        assert!(is_markdown_path(Path::new("docs/GUIDE.MARKDOWN")));
        assert!(is_markdown_path(Path::new("page.Mdx")));
        assert!(!is_markdown_path(Path::new("main.rs")));
        assert!(!is_markdown_path(Path::new("README")));
    }
}
