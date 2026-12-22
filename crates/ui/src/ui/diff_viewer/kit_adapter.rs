//! Temporary translation seam between GitHunk's GPUI-independent diff domain
//! types (`githunk_core` / `githunk_plugin_api`) and `gpui_kit::component::diff`.
//!
//! Will be removed once the native GitHunk diff viewer replaces
//! `gpui_kit::component::diff::Diff`.

use gpui_kit::component::diff as kit_diff;

pub fn to_kit_side(side: githunk_core::DiffSide) -> kit_diff::DiffSide {
    match side {
        githunk_core::DiffSide::Original => kit_diff::DiffSide::Original,
        githunk_core::DiffSide::Modified => kit_diff::DiffSide::Modified,
    }
}

pub fn from_kit_side(side: kit_diff::DiffSide) -> githunk_core::DiffSide {
    match side {
        kit_diff::DiffSide::Original => githunk_core::DiffSide::Original,
        kit_diff::DiffSide::Modified => githunk_core::DiffSide::Modified,
    }
}

pub fn to_kit_pos(pos: &githunk_core::DiffLinePosition) -> kit_diff::DiffLinePosition {
    kit_diff::DiffLinePosition::new(pos.path().to_owned(), to_kit_side(pos.side()), pos.line())
}

pub fn from_kit_pos(pos: &kit_diff::DiffLinePosition) -> githunk_core::DiffLinePosition {
    githunk_core::DiffLinePosition::new(pos.path().as_str(), from_kit_side(pos.side()), pos.line())
}

pub fn to_kit_range(range: &githunk_core::DiffLineRange) -> kit_diff::DiffLineRange {
    kit_diff::DiffLineRange::new(
        range.path().to_owned(),
        to_kit_side(range.side()),
        range.start_line(),
        range.end_line(),
    )
}

pub fn from_kit_range(range: &kit_diff::DiffLineRange) -> githunk_core::DiffLineRange {
    githunk_core::DiffLineRange::new(
        range.path().as_str(),
        from_kit_side(range.side()),
        range.start(),
        range.end(),
    )
}

pub fn to_kit_decoration(dec: &githunk_plugin_api::DiffDecoration) -> kit_diff::DiffDecoration {
    let mut out = kit_diff::DiffDecoration::new(to_kit_range(dec.range()));
    if let Some(bg) = dec.background() {
        out = out.with_background(bg);
    }
    out
}

pub fn extract_code_excerpt_from_diff_files(
    files: &[kit_diff::DiffFile],
    path: &str,
    side: Option<&str>,
    start_line: Option<u32>,
    end_line: Option<u32>,
) -> Option<String> {
    let file = files.iter().find(|f| f.path().as_str() == path)?;
    let source_lines: Vec<(githunk_core::DiffSide, usize, &str)> = file
        .source_lines()
        .map(|(pos, text)| (from_kit_side(pos.side()), pos.line(), text.as_ref()))
        .collect();
    githunk_core::extract_code_excerpt_from_source_lines(&source_lines, side, start_line, end_line)
}
