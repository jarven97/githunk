pub mod hex;
pub mod markdown;
pub mod order;
pub mod search;
pub mod text;
pub mod url;

pub use order::{compare_file_names, compare_naturally, compare_paths};
pub use search::{
    CompiledLineQuery, CompiledSearchQuery, ParsedFuzzyQuery, ParsedSubstringQuery, SearchOptions,
    SubstringToken, contains_ascii_case_insensitive, find_case_insensitive_substring,
    fuzzy_match_ranges, fuzzy_match_score_and_ranges, fuzzy_matches, has_word_boundaries,
    is_word_char, merge_ranges, search_match_ranges, substring_match_ranges,
};
pub use text::{
    MAX_DISPLAY_LINE_BYTES, TextLineReplaceError, clamp_char_boundary, format_bytes_human,
    format_line_range_label, format_line_reference, format_optional_line_range_label,
    normalize_lexical_path, replace_lines_in_text, sanitize_filename_segment,
    truncate_display_line, word_range,
};
