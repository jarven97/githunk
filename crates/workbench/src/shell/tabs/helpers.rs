/// Computes the horizontal scroll offset delta for edge auto-scrolling a
/// horizontally scrollable tab bar while dragging a tab near (or past) its
/// left or right viewport edges.
pub fn horizontal_drag_scroll_delta(
    cursor_x: f32,
    viewport_left: f32,
    viewport_width: f32,
    content_width: f32,
) -> f32 {
    if content_width <= viewport_width || viewport_width <= 0.0 {
        return 0.0;
    }
    let edge_zone = (viewport_width * 0.15).clamp(24.0, 44.0);
    let left_edge = viewport_left + edge_zone;
    let right_edge = viewport_left + viewport_width - edge_zone;
    if cursor_x < left_edge {
        let depth = (left_edge - cursor_x).max(0.0);
        let ratio = (depth / edge_zone).clamp(0.15, 2.5);
        14.0 * ratio
    } else if cursor_x > right_edge {
        let depth = (cursor_x - right_edge).max(0.0);
        let ratio = (depth / edge_zone).clamp(0.15, 2.5);
        -14.0 * ratio
    } else {
        0.0
    }
}

/// Advances a horizontal `ScrollHandle` when `cursor_x` is in the left/right
/// auto-scroll hot-zone of its viewport. Returns `true` if the offset changed.
pub fn auto_scroll_horizontal_tab_bar(
    scroll: &gpui_kit::ScrollHandle,
    cursor_x: gpui_kit::Pixels,
) -> bool {
    let content = gpui_kit::base::ScrollbarHandle::content_size(scroll);
    let viewport = gpui_kit::base::ScrollbarHandle::viewport_bounds(scroll);
    let max_offset = (content.width - viewport.size.width).max(gpui_kit::px(0.0));
    if max_offset <= gpui_kit::px(0.0) || viewport.size.width <= gpui_kit::px(0.0) {
        return false;
    }
    let delta = horizontal_drag_scroll_delta(
        f32::from(cursor_x),
        f32::from(viewport.left()),
        f32::from(viewport.size.width),
        f32::from(content.width),
    );
    if delta == 0.0 {
        return false;
    }
    let current = scroll.offset().x.clamp(-max_offset, gpui_kit::px(0.0));
    let next = (current + gpui_kit::px(delta)).clamp(-max_offset, gpui_kit::px(0.0));
    if next != current {
        scroll.set_offset(gpui_kit::point(next, gpui_kit::px(0.0)));
        true
    } else {
        false
    }
}

/// Partitions inactive warm repository tabs into local (`!prefers_warm_cache`)
/// and remote (`prefers_warm_cache`) buckets, keeping up to `local_budget` and
/// `remote_budget` most-recently-used tabs in each bucket respectively, and
/// returns the tab IDs that should be parked.
pub(crate) fn select_tabs_to_park(
    inactive_warm: &[(u64, u64, bool)],
    local_budget: usize,
    remote_budget: usize,
) -> Vec<u64> {
    let mut local: Vec<(u64, u64)> = Vec::new();
    let mut remote: Vec<(u64, u64)> = Vec::new();
    for &(tab_id, seq, prefers_warm) in inactive_warm {
        if prefers_warm {
            remote.push((tab_id, seq));
        } else {
            local.push((tab_id, seq));
        }
    }
    let mut to_park = Vec::new();
    if local.len() > local_budget {
        local.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
        to_park.extend(local.into_iter().skip(local_budget).map(|(id, _)| id));
    }
    if remote.len() > remote_budget {
        remote.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| b.0.cmp(&a.0)));
        to_park.extend(remote.into_iter().skip(remote_budget).map(|(id, _)| id));
    }
    to_park
}
