use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;

use githunk_diff::{DiffLinePosition, DiffLineRange, DiffSide, NativeDiffState as DiffState};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable, Icon, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, div};

use super::types::{DiffPatchCallback, DiffSelectHunkCallback};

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
    bytes.len().hash(&mut hasher);
    if bytes.len() <= 4096 {
        bytes.hash(&mut hasher);
    } else {
        const SAMPLE: usize = 128;
        let mid = bytes.len() / 2 - SAMPLE / 2;
        bytes[..SAMPLE].hash(&mut hasher);
        bytes[mid..mid + SAMPLE].hash(&mut hasher);
        bytes[bytes.len() - SAMPLE..].hash(&mut hasher);
    }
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

pub(super) fn clear_parsed_patch_cache() {
    PARSED_PATCH_CACHE.with(|cache| {
        *cache.borrow_mut() = None;
    });
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_hunk_action_bar(
    patch: Option<&str>,
    selected_path: Option<&Path>,
    active_hunk_index: usize,
    change_is_staged: bool,
    busy: bool,
    diff_state: &Entity<DiffState>,
    selected_range_override: Option<&DiffLineRange>,
    on_select_hunk: &DiffSelectHunkCallback,
    on_stage_patch: &DiffPatchCallback,
    on_unstage_patch: &DiffPatchCallback,
    on_discard_patch: &DiffPatchCallback,
    colors: ThemeColor,
    cx: &App,
) -> Option<AnyElement> {
    let patch_str = patch?;
    let parsed = cached_parsed_single_file_patch(patch_str)?;
    let total_hunks = parsed.hunks.len();
    if total_hunks == 0 {
        return None;
    }
    let hunk_ix = active_hunk_index.min(total_hunks - 1);
    let active_hunk = &parsed.hunks[hunk_ix];

    let path_str = selected_path
        .map(|p| p.display().to_string())
        .or_else(|| {
            diff_state
                .read(cx)
                .files()
                .first()
                .map(|f| f.path().to_owned())
        })
        .unwrap_or_default();

    let jump_to_hunk = |target_ix: usize| {
        let target = &parsed.hunks[target_ix];
        let (side, line) = if let Some(l) = target.first_new_change {
            (DiffSide::Modified, l)
        } else if let Some(l) = target.first_old_change {
            (DiffSide::Original, l)
        } else {
            (DiffSide::Modified, target.new_start.max(1))
        };
        DiffLinePosition::new(path_str.clone(), side, line)
    };

    let prev_ix = if hunk_ix == 0 {
        total_hunks - 1
    } else {
        hunk_ix - 1
    };
    let next_ix = (hunk_ix + 1) % total_hunks;
    let prev_pos = jump_to_hunk(prev_ix);
    let next_pos = jump_to_hunk(next_ix);

    let selected_range = selected_range_override
        .cloned()
        .or_else(|| diff_state.read(cx).selected_lines());
    let line_selection = selected_range.and_then(|range| {
        let side = match range.side() {
            DiffSide::Original => githunk_core::PatchSelectionSide::Original,
            DiffSide::Modified => githunk_core::PatchSelectionSide::Modified,
        };
        let lo = range.start().min(range.end());
        let hi = range.start().max(range.end());
        githunk_core::has_line_selection_changes(&parsed, side, lo, hi).then_some((side, lo, hi))
    });

    let on_select_prev = on_select_hunk.clone();
    let on_select_next = on_select_hunk.clone();
    let state_prev = diff_state.clone();
    let state_next = diff_state.clone();
    let on_stage_hunk = on_stage_patch.clone();
    let on_unstage_hunk = on_unstage_patch.clone();
    let on_discard_hunk = on_discard_patch.clone();
    let on_stage_lines = on_stage_patch.clone();
    let on_unstage_lines = on_unstage_patch.clone();
    let on_discard_lines = on_discard_patch.clone();
    let heading = active_hunk.heading.clone();

    Some(
        div()
            .debug_selector(|| "diff-hunk-bar".into())
            .flex_shrink_0()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(colors.border)
            .bg(colors.sidebar.opacity(0.65))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .text_xs()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .when(total_hunks > 1, |row| {
                        row.child(
                            Button::new("diff-hunk-prev")
                                .debug_selector(|| "diff-hunk-prev".into())
                                .icon(Icon::new(AssetIconName::ChevronUp).size_3())
                                .ghost()
                                .compact()
                                .disabled(busy)
                                .on_click(move |_, window, cx| {
                                    on_select_prev(prev_ix, window, cx);
                                    state_prev
                                        .update(cx, |s, cx| s.scroll_to_line(prev_pos.clone(), cx));
                                }),
                        )
                    })
                    .child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .bg(colors.accent.opacity(0.14))
                            .border_1()
                            .border_color(colors.accent.opacity(0.35))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(colors.foreground)
                            .child(
                                crate::t!(
                                    "diff.hunk_counter",
                                    current = hunk_ix + 1,
                                    total = total_hunks
                                )
                                .to_string(),
                            ),
                    )
                    .when(total_hunks > 1, |row| {
                        row.child(
                            Button::new("diff-hunk-next")
                                .debug_selector(|| "diff-hunk-next".into())
                                .icon(Icon::new(AssetIconName::ChevronDown).size_3())
                                .ghost()
                                .compact()
                                .disabled(busy)
                                .on_click(move |_, window, cx| {
                                    on_select_next(next_ix, window, cx);
                                    state_next
                                        .update(cx, |s, cx| s.scroll_to_line(next_pos.clone(), cx));
                                }),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .text_color(colors.success)
                            .child(format!("+{}", active_hunk.added)),
                    )
                    .child(
                        div()
                            .text_color(colors.danger)
                            .child(format!("−{}", active_hunk.removed)),
                    ),
            )
            .when(!heading.is_empty(), |bar| {
                bar.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(colors.muted_foreground)
                        .child(heading),
                )
            })
            .when(active_hunk.heading.is_empty(), |bar| {
                bar.child(div().flex_1())
            })
            .when(change_is_staged, |bar| {
                let parsed_unstage = Arc::clone(&parsed);
                bar.child(
                    Button::new("diff-unstage-hunk")
                        .debug_selector(|| "diff-unstage-hunk".into())
                        .label(crate::t!("diff.unstage_hunk").to_string())
                        .secondary()
                        .compact()
                        .disabled(busy)
                        .on_click(move |_, window, cx| {
                            if let Some(p) =
                                githunk_core::build_hunk_patch(&parsed_unstage, hunk_ix)
                            {
                                on_unstage_hunk(p, window, cx);
                            }
                        }),
                )
            })
            .when(!change_is_staged, |bar| {
                let parsed_stage = Arc::clone(&parsed);
                let parsed_discard = Arc::clone(&parsed);
                bar.child(
                    Button::new("diff-stage-hunk")
                        .debug_selector(|| "diff-stage-hunk".into())
                        .label(crate::t!("diff.stage_hunk").to_string())
                        .secondary()
                        .compact()
                        .disabled(busy)
                        .on_click(move |_, window, cx| {
                            if let Some(p) = githunk_core::build_hunk_patch(&parsed_stage, hunk_ix)
                            {
                                on_stage_hunk(p, window, cx);
                            }
                        }),
                )
                .child(
                    Button::new("diff-discard-hunk")
                        .debug_selector(|| "diff-discard-hunk".into())
                        .label(crate::t!("diff.discard_hunk").to_string())
                        .ghost()
                        .compact()
                        .disabled(busy)
                        .on_click(move |_, window, cx| {
                            if let Some(p) =
                                githunk_core::build_hunk_patch(&parsed_discard, hunk_ix)
                            {
                                on_discard_hunk(p, window, cx);
                            }
                        }),
                )
            })
            .when_some(line_selection, |bar, (side, lo, hi)| {
                if change_is_staged {
                    let parsed_unstage = Arc::clone(&parsed);
                    bar.child(
                        Button::new("diff-unstage-lines")
                            .debug_selector(|| "diff-unstage-lines".into())
                            .label(
                                crate::t!("diff.unstage_lines", start = lo, end = hi).to_string(),
                            )
                            .primary()
                            .compact()
                            .disabled(busy)
                            .on_click(move |_, window, cx| {
                                if let Some(p) = githunk_core::build_line_selection_patch(
                                    &parsed_unstage,
                                    side,
                                    lo,
                                    hi,
                                    githunk_core::PartialPatchMode::Reverse,
                                ) {
                                    on_unstage_lines(p, window, cx);
                                }
                            }),
                    )
                } else {
                    let parsed_stage = Arc::clone(&parsed);
                    let parsed_discard = Arc::clone(&parsed);
                    bar.child(
                        Button::new("diff-stage-lines")
                            .debug_selector(|| "diff-stage-lines".into())
                            .label(crate::t!("diff.stage_lines", start = lo, end = hi).to_string())
                            .primary()
                            .compact()
                            .disabled(busy)
                            .on_click(move |_, window, cx| {
                                if let Some(p) = githunk_core::build_line_selection_patch(
                                    &parsed_stage,
                                    side,
                                    lo,
                                    hi,
                                    githunk_core::PartialPatchMode::Forward,
                                ) {
                                    on_stage_lines(p, window, cx);
                                }
                            }),
                    )
                    .child(
                        Button::new("diff-discard-lines")
                            .debug_selector(|| "diff-discard-lines".into())
                            .label(
                                crate::t!("diff.discard_lines", start = lo, end = hi).to_string(),
                            )
                            .ghost()
                            .compact()
                            .disabled(busy)
                            .on_click(move |_, window, cx| {
                                if let Some(p) = githunk_core::build_line_selection_patch(
                                    &parsed_discard,
                                    side,
                                    lo,
                                    hi,
                                    githunk_core::PartialPatchMode::Reverse,
                                ) {
                                    on_discard_lines(p, window, cx);
                                }
                            }),
                    )
                }
            })
            .into_any_element(),
    )
}
