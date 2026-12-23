use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, Window, px};

pub type RedrawCallback = Rc<dyn Fn(&mut App)>;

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

/// Matches the diff row height calculation (`font_size * 1.6`).
pub fn diff_row_height(window: &Window, cx: &App) -> Pixels {
    let rem = window.rem_size();
    let font_size = rem * (f32::from(cx.theme().mono_font_size) / 16.0);
    font_size * 1.6
}

/// VS Code `editor.scrollBeyondLastLine` spacing: viewport height minus one row.
pub fn compute_bottom_spacer_height(viewport_height: Pixels, row_height: Pixels) -> Pixels {
    (viewport_height - row_height).max(px(0.0))
}

/// VS Code-style blank trailing row count for uniform-height lists (Blame / Conflict view).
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
    on_change: Option<&RedrawCallback>,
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

/// Non-interactive observer that tracks a container's viewport height for
/// dynamic `viewport_height - row_height` bottom scroll space.
pub fn render_viewport_height_observer(
    key: &'static str,
    on_change: Option<RedrawCallback>,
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
