use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::component::diff::{DiffAnnotation, DiffFile, DiffFileStatus, DiffMode};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Pixels, Window, div, point, px, size};

use super::types::SplitEmptySide;

pub const DIFF_BOTTOM_SPACER_ID: &str = "diff-bottom-spacer";
pub const DIFF_BOTTOM_SCROLL_SPACE_FALLBACK: f32 = 320.0;
const BLAME_BOTTOM_SPACER_ROWS_FALLBACK: usize = 12;

#[derive(Clone, Copy)]
struct ViewportMetrics {
    height: Pixels,
    row_height: Pixels,
}

thread_local! {
    static VIEWPORT_METRICS: RefCell<HashMap<&'static str, ViewportMetrics>> = RefCell::new(HashMap::new());
}

/// Matches `gpui-component`'s Diff row height calculation (`font_size * 1.6`).
pub fn diff_row_height(window: &Window, cx: &App) -> Pixels {
    let rem = window.rem_size();
    let font_size = rem * (f32::from(cx.theme().mono_font_size) / 16.0);
    font_size * 1.6
}

/// VS Code `editor.scrollBeyondLastLine` spacing: viewport height minus one row.
pub fn compute_bottom_spacer_height(viewport_height: Pixels, row_height: Pixels) -> Pixels {
    (viewport_height - row_height).max(px(0.0))
}

/// VS Code-style blank trailing row count for uniform-height lists (Blame view).
pub fn compute_bottom_spacer_rows(viewport_height: Pixels, row_height: Pixels) -> usize {
    if row_height <= px(0.0) || viewport_height <= row_height {
        return 0;
    }
    ((f32::from(viewport_height) / f32::from(row_height)).floor() as usize).saturating_sub(1)
}

fn record_viewport_metrics(
    key: &'static str,
    height: Pixels,
    row_height: Pixels,
    on_change: Option<&super::super::RedrawCallback>,
    window: &mut Window,
    cx: &mut App,
) {
    if height <= px(0.0) {
        return;
    }
    let changed = VIEWPORT_METRICS.with(|map| {
        let mut map = map.borrow_mut();
        let prev = map.get(key).copied();
        if prev.is_some_and(|p| {
            (p.height - height).abs() <= px(1.0) && (p.row_height - row_height).abs() <= px(0.5)
        }) {
            false
        } else {
            map.insert(key, ViewportMetrics { height, row_height });
            true
        }
    });
    if changed {
        if let Some(cb) = on_change {
            cb(cx);
        } else {
            window.refresh();
        }
    }
}

pub fn bottom_spacer_height_for(key: &'static str) -> Pixels {
    VIEWPORT_METRICS.with(|map| {
        map.borrow()
            .get(key)
            .map(|m| compute_bottom_spacer_height(m.height, m.row_height))
            .unwrap_or_else(|| px(DIFF_BOTTOM_SCROLL_SPACE_FALLBACK))
    })
}

pub fn bottom_spacer_rows_for(key: &'static str) -> usize {
    VIEWPORT_METRICS.with(|map| {
        map.borrow()
            .get(key)
            .map(|m| compute_bottom_spacer_rows(m.height, m.row_height))
            .unwrap_or(BLAME_BOTTOM_SPACER_ROWS_FALLBACK)
    })
}

pub(super) fn bottom_spacer_fractional_rows_for(key: &'static str, cx: &App) -> f32 {
    VIEWPORT_METRICS.with(|map| {
        if let Some(m) = map.borrow().get(key).copied()
            && m.row_height > px(0.0)
        {
            return f32::from(compute_bottom_spacer_height(m.height, m.row_height))
                / f32::from(m.row_height);
        }
        let row_height = (crate::app::current_code_diff_font_size_f32(cx) * 1.6).max(1.0);
        (DIFF_BOTTOM_SCROLL_SPACE_FALLBACK / row_height).max(0.0)
    })
}

/// Non-interactive observer that tracks a container's viewport height for
/// dynamic `viewport_height - row_height` bottom scroll space.
pub fn render_viewport_height_observer(
    key: &'static str,
    on_change: Option<super::super::RedrawCallback>,
) -> AnyElement {
    gpui_kit::canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let row_height = diff_row_height(window, cx);
            record_viewport_metrics(
                key,
                bounds.size.height,
                row_height,
                on_change.as_ref(),
                window,
                cx,
            );
        },
    )
    .absolute()
    .size_full()
    .into_any_element()
}

pub fn bottom_spacer_annotation(files: &[DiffFile]) -> Option<DiffAnnotation> {
    let last_file = files.last()?;
    if let Some((pos, _)) = last_file.source_lines().last() {
        Some(DiffAnnotation::line(DIFF_BOTTOM_SPACER_ID, pos))
    } else {
        Some(DiffAnnotation::file(
            DIFF_BOTTOM_SPACER_ID,
            last_file.path().clone(),
        ))
    }
}

pub type BottomSpacerBounds = Rc<std::cell::Cell<Option<Bounds<Pixels>>>>;

pub fn new_bottom_spacer_bounds() -> BottomSpacerBounds {
    Rc::new(std::cell::Cell::new(None))
}

pub fn render_bottom_spacer(
    surface_key: &'static str,
    background: gpui_kit::Hsla,
    bounds_slot: BottomSpacerBounds,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let pad = gpui_kit::rems(0.75).to_pixels(window.rem_size());
    let v_bleed = pad + px(1.0);
    let row_height = diff_row_height(window, cx);
    let spacer_height = VIEWPORT_METRICS.with(|map| {
        map.borrow()
            .get(surface_key)
            .map(|m| compute_bottom_spacer_height(m.height, row_height))
            .unwrap_or_else(|| px(DIFF_BOTTOM_SCROLL_SPACE_FALLBACK))
    });
    div()
        .relative()
        .ml(-pad)
        .mr(-pad)
        .mt(-v_bleed)
        .mb(-v_bleed)
        .h(spacer_height)
        .bg(background)
        .child(
            gpui_kit::canvas(
                |_, _, _| {},
                move |bounds, _, _, _| {
                    bounds_slot.set(Some(bounds));
                },
            )
            .absolute()
            .size_full(),
        )
        .into_any_element()
}

/// Computes the horizontal span `[left, right]` to mask `DiffAnnotation`'s
/// 1px top/bottom borders without painting over `Diff`'s right-edge vertical
/// scrollbar track and thumb.
pub fn bottom_spacer_border_mask_x_range(
    spacer_left: Pixels,
    spacer_right: Pixels,
    clip_left: Pixels,
    clip_right: Pixels,
    scrollbar_width: Pixels,
) -> Option<(Pixels, Pixels)> {
    let left = spacer_left.max(clip_left);
    let right = spacer_right.min(clip_right - scrollbar_width);
    (right > left).then_some((left, right))
}

pub fn split_divider_seam_x(
    clip_left: Pixels,
    clip_width: Pixels,
    split_ratio: f32,
) -> Option<Pixels> {
    (clip_width > px(1.0)).then(|| clip_left + clip_width * split_ratio - px(1.0))
}

/// Covers the 1px top and bottom borders painted by `gpui-component`'s
/// `DiffAnnotation` wrapper after its children, masks any stretched empty
/// opposite pane beside the bottom spacer in split mode, extends the
/// split-view center divider edge-to-edge during macOS rubber-band overscroll
/// (or on short files), and measures the viewport height for VS Code-style
/// `viewport_height - row_height` scroll space.
pub fn render_bottom_spacer_border_mask(
    surface_key: &'static str,
    bounds_slot: BottomSpacerBounds,
    background: gpui_kit::Hsla,
    split_divider: Option<(f32, gpui_kit::Hsla)>,
    full_height_split_divider: bool,
    opposite_empty_side: Option<SplitEmptySide>,
    on_change: Option<super::super::RedrawCallback>,
) -> AnyElement {
    gpui_kit::canvas(
        |_, _, _| {},
        move |clip_bounds, _, window, cx| {
            let row_height = diff_row_height(window, cx);
            record_viewport_metrics(
                surface_key,
                clip_bounds.size.height,
                row_height,
                on_change.as_ref(),
                window,
                cx,
            );
            let spacer = bounds_slot.get();
            let scrollbar_width = gpui_kit::component::scroll::Scrollbar::width();
            if let Some(spacer) = spacer {
                if let Some((left, right)) = bottom_spacer_border_mask_x_range(
                    spacer.left(),
                    spacer.right(),
                    clip_bounds.left(),
                    clip_bounds.right(),
                    scrollbar_width,
                ) {
                    let paint_strip = |y_start: Pixels, y_end: Pixels, window: &mut Window| {
                        let top = y_start.max(clip_bounds.top());
                        let bottom = y_end.min(clip_bounds.bottom());
                        if bottom > top {
                            window.paint_quad(gpui_kit::fill(
                                Bounds::new(point(left, top), size(right - left, bottom - top)),
                                background,
                            ));
                        }
                    };
                    paint_strip(spacer.top(), spacer.top() + px(2.0), window);
                    paint_strip(spacer.bottom() - px(2.0), spacer.bottom(), window);
                }
            }
            if let Some((split_ratio, border_color)) = split_divider
                && let Some(seam_x) =
                    split_divider_seam_x(clip_bounds.left(), clip_bounds.size.width, split_ratio)
            {
                if let (Some(spacer), Some(side)) = (spacer, opposite_empty_side)
                    && let Some((opp_left, opp_right)) = bottom_spacer_opposite_pane_x_range(
                        side,
                        seam_x,
                        clip_bounds.left(),
                        clip_bounds.right(),
                        scrollbar_width,
                    )
                {
                    let top = spacer.top().max(clip_bounds.top());
                    let bottom = spacer.bottom().min(clip_bounds.bottom());
                    if bottom > top {
                        window.paint_quad(gpui_kit::fill(
                            Bounds::new(
                                point(opp_left, top),
                                size(opp_right - opp_left, bottom - top),
                            ),
                            background,
                        ));
                    }
                }
                let paint_seam = |y_start: Pixels, y_end: Pixels, window: &mut Window| {
                    let top = y_start.max(clip_bounds.top());
                    let bottom = y_end.min(clip_bounds.bottom());
                    if bottom > top {
                        window.paint_quad(gpui_kit::fill(
                            Bounds::new(point(seam_x, top), size(px(1.0), bottom - top)),
                            border_color,
                        ));
                    }
                };
                if full_height_split_divider {
                    // Single-file split diffs have no file headers, so keep the
                    // center vertical seam flush against both top and bottom
                    // viewport edges at rest and throughout macOS ScrollBounce.
                    paint_seam(clip_bounds.top(), clip_bounds.bottom(), window);
                } else if let Some(spacer) = spacer {
                    paint_seam(spacer.top(), spacer.top() + px(2.0), window);
                    paint_seam(spacer.bottom() - px(2.0), clip_bounds.bottom(), window);
                }
            }
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

/// Horizontal bounds of the empty opposite pane beside the split bottom spacer,
/// excluding the 1px center divider seam and the right vertical scrollbar.
pub fn bottom_spacer_opposite_pane_x_range(
    side: SplitEmptySide,
    seam_x: Pixels,
    clip_left: Pixels,
    clip_right: Pixels,
    scrollbar_width: Pixels,
) -> Option<(Pixels, Pixels)> {
    let (left, right) = match side {
        SplitEmptySide::Left => (clip_left, seam_x),
        SplitEmptySide::Right => (seam_x + px(1.0), clip_right - scrollbar_width),
    };
    (right > left).then_some((left, right))
}

/// Determines whether the last source line (which hosts the bottom spacer
/// annotation) is paired with an empty opposite cell in split mode, causing
/// `gpui-component`'s stretched row to paint the opposite pane muted gray over
/// the entire bottom spacer height.
pub fn split_bottom_spacer_empty_opposite_side(
    mode: DiffMode,
    files: &[DiffFile],
    patch: Option<&str>,
) -> Option<SplitEmptySide> {
    if mode != DiffMode::Split {
        return None;
    }
    let last_file = files.last()?;
    if matches!(
        last_file.status(),
        DiffFileStatus::Unchanged | DiffFileStatus::Conflicted
    ) || last_file.source_lines().next().is_none()
    {
        return None;
    }
    if let Some(patch) = patch {
        let last_section = patch.rsplit("diff --git ").next().unwrap_or(patch);
        let mut last_hunk_lines = None;
        let mut lines = last_section.lines();
        while let Some(line) = lines.next() {
            if line.starts_with("@@ ") {
                last_hunk_lines = Some(lines.clone());
            }
        }
        if let Some(hunk_lines) = last_hunk_lines {
            let mut deletions = 0usize;
            let mut additions = 0usize;
            for line in hunk_lines {
                if line.starts_with('\\') {
                    continue;
                } else if line.starts_with('-') {
                    if additions > 0 {
                        deletions = 0;
                        additions = 0;
                    }
                    deletions += 1;
                } else if line.starts_with('+') {
                    additions += 1;
                } else if line.starts_with(' ') {
                    deletions = 0;
                    additions = 0;
                }
            }
            if additions > deletions {
                return Some(SplitEmptySide::Left);
            }
            if deletions > 0 && additions == 0 {
                return Some(SplitEmptySide::Right);
            }
            return None;
        }
    }
    match last_file.status() {
        DiffFileStatus::Added => Some(SplitEmptySide::Left),
        DiffFileStatus::Deleted => Some(SplitEmptySide::Right),
        _ => None,
    }
}
