use std::cell::RefCell;
use std::sync::Arc;

use crate::ui::native_diff::NativeDiffState as DiffState;
use githunk_core::{DiffDocumentFile as DiffFile, DiffLinePosition, DiffSide};
use gpui_kit::component::ThemeColor;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, MouseButton, div, px, relative};

use super::viewport::bottom_spacer_fractional_rows_for;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiffOverviewKind {
    Added,
    Removed,
    Modified,
}

#[derive(Clone, Debug)]
struct DiffOverviewMarker {
    start_row: usize,
    end_row: usize,
    kind: DiffOverviewKind,
    jump_pos: DiffLinePosition,
}

struct CachedDiffOverview {
    patch_hash: u64,
    patch_len: usize,
    total_rows: usize,
    markers: Arc<Vec<DiffOverviewMarker>>,
}

thread_local! {
    static DIFF_OVERVIEW_CACHE: RefCell<Option<CachedDiffOverview>> = const { RefCell::new(None) };
}

fn parse_hunk_starts(line: &str) -> Option<(usize, usize)> {
    let rest = line.strip_prefix("@@ -")?;
    let end = rest.find(" @@")?;
    let (old_part, new_part) = rest[..end].split_once(" +")?;
    let old_start = old_part.split(',').next()?.parse::<usize>().ok()?;
    let new_start = new_part.split(',').next()?.parse::<usize>().ok()?;
    Some((old_start, new_start))
}

fn extract_diff_overview_markers(
    patch: &str,
    files: &[DiffFile],
) -> (usize, Vec<DiffOverviewMarker>) {
    if patch.is_empty() || files.is_empty() {
        return (0, Vec::new());
    }

    let mut sections: Vec<&str> = Vec::new();
    let mut current_start: Option<usize> = None;
    let mut offset = 0usize;
    for line in patch.split_inclusive('\n') {
        if line.starts_with("diff --git ") {
            if let Some(start) = current_start {
                sections.push(&patch[start..offset]);
            }
            current_start = Some(offset);
        }
        offset += line.len();
    }
    if let Some(start) = current_start {
        sections.push(&patch[start..]);
    } else {
        sections.push(patch);
    }

    let mut total_rows = 0usize;
    let mut markers: Vec<DiffOverviewMarker> = Vec::new();

    for (file_ix, section) in sections.into_iter().enumerate() {
        let Some(file) = files.get(file_ix) else {
            break;
        };
        let path = file.path().to_owned();
        let mut old_line = 0usize;
        let mut new_line = 0usize;
        let mut in_hunk = false;

        let mut run_start: Option<usize> = None;
        let mut run_has_add = false;
        let mut run_has_del = false;
        let mut run_jump: Option<DiffLinePosition> = None;

        let flush_run = |markers: &mut Vec<DiffOverviewMarker>,
                         run_start: &mut Option<usize>,
                         run_has_add: &mut bool,
                         run_has_del: &mut bool,
                         run_jump: &mut Option<DiffLinePosition>,
                         end_row: usize| {
            if let (Some(start), Some(jump_pos)) = (run_start.take(), run_jump.take()) {
                let kind = match (*run_has_add, *run_has_del) {
                    (true, true) => DiffOverviewKind::Modified,
                    (true, false) => DiffOverviewKind::Added,
                    _ => DiffOverviewKind::Removed,
                };
                markers.push(DiffOverviewMarker {
                    start_row: start,
                    end_row: end_row.max(start + 1),
                    kind,
                    jump_pos,
                });
            }
            *run_has_add = false;
            *run_has_del = false;
        };

        for raw_line in section.lines() {
            let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
            if let Some((o_start, n_start)) = parse_hunk_starts(line) {
                flush_run(
                    &mut markers,
                    &mut run_start,
                    &mut run_has_add,
                    &mut run_has_del,
                    &mut run_jump,
                    total_rows,
                );
                old_line = o_start;
                new_line = n_start;
                in_hunk = true;
                continue;
            }
            if !in_hunk {
                continue;
            }
            if line.starts_with(' ') {
                flush_run(
                    &mut markers,
                    &mut run_start,
                    &mut run_has_add,
                    &mut run_has_del,
                    &mut run_jump,
                    total_rows,
                );
                if old_line > 0 {
                    old_line += 1;
                }
                if new_line > 0 {
                    new_line += 1;
                }
                total_rows += 1;
            } else if line.starts_with('-') {
                if run_start.is_none() {
                    run_start = Some(total_rows);
                    run_jump = Some(DiffLinePosition::new(
                        path.clone(),
                        DiffSide::Original,
                        old_line.max(1),
                    ));
                }
                run_has_del = true;
                if old_line > 0 {
                    old_line += 1;
                }
                total_rows += 1;
            } else if line.starts_with('+') {
                if run_start.is_none() {
                    run_start = Some(total_rows);
                    run_jump = Some(DiffLinePosition::new(
                        path.clone(),
                        DiffSide::Modified,
                        new_line.max(1),
                    ));
                }
                run_has_add = true;
                if new_line > 0 {
                    new_line += 1;
                }
                total_rows += 1;
            }
        }
        flush_run(
            &mut markers,
            &mut run_start,
            &mut run_has_add,
            &mut run_has_del,
            &mut run_jump,
            total_rows,
        );
    }

    (total_rows, markers)
}

struct CachedParsedPatch {
    ptr: usize,
    len: usize,
    sample_hash: u64,
    parsed: Option<Arc<githunk_core::ParsedPatch>>,
}

thread_local! {
    static PARSED_PATCH_CACHE: RefCell<Option<CachedParsedPatch>> = const { RefCell::new(None) };
}

fn patch_sample_hash(patch: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let bytes = patch.as_bytes();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

pub(super) fn cached_parsed_single_file_patch(
    patch: &str,
) -> Option<Arc<githunk_core::ParsedPatch>> {
    let ptr = patch.as_ptr() as usize;
    let len = patch.len();
    let sample_hash = patch_sample_hash(patch);
    PARSED_PATCH_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(entry) = cache.as_ref()
            && entry.ptr == ptr
            && entry.len == len
            && entry.sample_hash == sample_hash
        {
            return entry.parsed.clone();
        }
        let parsed = githunk_core::parse_single_file_patch(patch).map(Arc::new);
        *cache = Some(CachedParsedPatch {
            ptr,
            len,
            sample_hash,
            parsed: parsed.clone(),
        });
        parsed
    })
}

fn cached_diff_overview(patch: &str, files: &[DiffFile]) -> (usize, Arc<Vec<DiffOverviewMarker>>) {
    let patch_len = patch.len();
    let patch_hash = patch_sample_hash(patch) ^ (files.len() as u64).rotate_left(17);

    DIFF_OVERVIEW_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(entry) = cache.as_ref()
            && entry.patch_hash == patch_hash
            && entry.patch_len == patch_len
        {
            return (entry.total_rows, Arc::clone(&entry.markers));
        }
        let (total_rows, markers) = extract_diff_overview_markers(patch, files);
        let markers = Arc::new(markers);
        *cache = Some(CachedDiffOverview {
            patch_hash,
            patch_len,
            total_rows,
            markers: Arc::clone(&markers),
        });
        (total_rows, markers)
    })
}

pub fn first_diff_change_position(patch: &str, files: &[DiffFile]) -> Option<DiffLinePosition> {
    let (_, markers) = extract_diff_overview_markers(patch, files);
    markers.into_iter().next().map(|m| m.jump_pos)
}

pub const DIFF_OVERVIEW_MARKER_OPACITY: f32 = 0.4;

pub fn compute_overview_marker_fractions(
    start_row: usize,
    end_row: usize,
    total_rows: usize,
    bottom_spacer_rows: f32,
) -> (f32, f32) {
    let denom = total_rows as f32 + bottom_spacer_rows.max(0.0);
    if denom <= 0.0 {
        return (0.0, 0.0);
    }
    let top_frac = (start_row as f32 / denom).clamp(0.0, 0.99);
    let height_frac =
        ((end_row.saturating_sub(start_row)) as f32 / denom).clamp(0.0, 1.0 - top_frac);
    (top_frac, height_frac)
}

pub(super) fn render_diff_overview_strip(
    patch: &str,
    diff_state: &Entity<DiffState>,
    colors: ThemeColor,
    cx: &App,
) -> Option<AnyElement> {
    let files = diff_state.read(cx).files();
    let (total_rows, markers) = cached_diff_overview(patch, files);
    if total_rows == 0 || markers.is_empty() {
        return None;
    }
    let bottom_spacer_rows = if !files.is_empty() {
        bottom_spacer_fractional_rows_for("diff", cx)
    } else {
        0.0
    };
    let state = diff_state.clone();

    Some(
        div()
            .debug_selector(|| "diff-overview-ruler".into())
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(4.0))
            .w(px(6.0))
            .children(markers.iter().map(|marker| {
                let (top_frac, height_frac) = compute_overview_marker_fractions(
                    marker.start_row,
                    marker.end_row,
                    total_rows,
                    bottom_spacer_rows,
                );
                let color = match marker.kind {
                    DiffOverviewKind::Added => colors.success,
                    DiffOverviewKind::Removed => colors.danger,
                    DiffOverviewKind::Modified => colors.warning,
                };
                let state = state.clone();
                let jump_pos = marker.jump_pos.clone();
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(relative(top_frac))
                    .h(relative(height_frac))
                    .min_h(px(3.0))
                    .rounded_xs()
                    .bg(color.opacity(DIFF_OVERVIEW_MARKER_OPACITY))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        state.update(cx, |s, cx| s.scroll_to_line(jump_pos.clone(), cx));
                    })
            }))
            .into_any_element(),
    )
}

pub(super) fn clear_overview_caches() {
    PARSED_PATCH_CACHE.with(|cache| {
        *cache.borrow_mut() = None;
    });
    DIFF_OVERVIEW_CACHE.with(|cache| {
        *cache.borrow_mut() = None;
    });
}
