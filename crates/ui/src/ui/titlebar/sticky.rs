use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::{AnyElement, App, Bounds, Pixels, Window, px, rems};

use crate::host::WindowChromeOptions;

pub const MACOS_TRAFFIC_LIGHT_X: f32 = 12.0;
pub const TITLEBAR_HEIGHT_REMS: f32 = 2.5;
const MACOS_TRAFFIC_LIGHT_BUTTON_HEIGHT: f32 = 14.0;
const TITLEBAR_BORDER_HEIGHT: f32 = 1.0;

/// Returns the macOS window control origin that vertically centers the 14pt
/// traffic lights inside the `h_10()` titlebar (excluding its 1px bottom border)
/// at the active UI zoom scale.
pub fn macos_traffic_light_position(ui_zoom: f32) -> gpui_kit::Point<Pixels> {
    let scale = crate::settings::sanitize_ui_zoom(ui_zoom);
    let titlebar_height = f32::from(crate::types::BASE_REM_SIZE) * scale * TITLEBAR_HEIGHT_REMS;
    let visual_height = titlebar_height - TITLEBAR_BORDER_HEIGHT;
    let raw_y = ((visual_height - MACOS_TRAFFIC_LIGHT_BUTTON_HEIGHT) * 0.5).max(6.0);
    let snapped_y = (raw_y * 2.0).round() * 0.5;
    gpui_kit::point(px(MACOS_TRAFFIC_LIGHT_X), px(snapped_y))
}

pub fn effective_titlebar_leading_inset(
    leading_inset: Option<Pixels>,
    window_chrome: WindowChromeOptions,
    is_macos: bool,
    is_fullscreen: bool,
) -> Option<Pixels> {
    if window_chrome.collapse_fullscreen_titlebar_inset && is_macos && is_fullscreen {
        Some(px(0.0))
    } else {
        leading_inset
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StickyEdge {
    Natural,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct StickyPillPlacement {
    pub(super) x: f32,
    pub(super) edge: StickyEdge,
}

pub(super) fn compute_sticky_workspace_pill_xs(
    natural_xs_and_widths: &[(f32, f32)],
    viewport_left: f32,
    viewport_right: f32,
    gap: f32,
) -> Vec<StickyPillPlacement> {
    let count = natural_xs_and_widths.len();
    if count == 0 {
        return Vec::new();
    }
    let mut left_prefix = vec![0.0f32; count];
    let mut acc = 0.0f32;
    for (i, &(_, w)) in natural_xs_and_widths.iter().enumerate() {
        left_prefix[i] = acc;
        acc += w + gap;
    }
    let mut right_suffix = vec![0.0f32; count];
    let mut acc = 0.0f32;
    for i in (0..count).rev() {
        right_suffix[i] = acc;
        acc += natural_xs_and_widths[i].1 + gap;
    }
    natural_xs_and_widths
        .iter()
        .enumerate()
        .map(|(i, &(nat_x, width))| {
            let min_x = viewport_left + left_prefix[i];
            let max_x = viewport_right - width - right_suffix[i];
            let x = if min_x <= max_x {
                nat_x.clamp(min_x, max_x)
            } else {
                min_x
            };
            let edge = if x > nat_x + 0.5 {
                StickyEdge::Left
            } else if x < nat_x - 0.5 {
                StickyEdge::Right
            } else {
                StickyEdge::Natural
            };
            StickyPillPlacement { x, edge }
        })
        .collect()
}

pub(super) fn compute_workspace_pill_jump_scroll_x(
    natural_xs_and_widths: &[(f32, f32)],
    target_idx: usize,
    viewport_left: f32,
    viewport_width: f32,
    content_width: f32,
    current_scroll_x: f32,
    gap: f32,
) -> Option<f32> {
    let &(nat_x, _) = natural_xs_and_widths.get(target_idx)?;
    if viewport_width <= 0.0 {
        return None;
    }
    let left_prefix: f32 = natural_xs_and_widths
        .iter()
        .take(target_idx)
        .map(|&(_, w)| w + gap)
        .sum();
    let target_left = viewport_left + left_prefix;
    let delta = target_left - nat_x;
    let max_offset = (content_width - viewport_width).max(0.0);
    let clamped_current = current_scroll_x.clamp(-max_offset, 0.0);
    Some((clamped_current + delta).clamp(-max_offset, 0.0))
}

pub(super) fn tab_bar_scroll_delta_x(
    delta: gpui_kit::ScrollDelta,
    line_height: Pixels,
    only_vertical_fallback: bool,
) -> Option<Pixels> {
    match delta {
        gpui_kit::ScrollDelta::Pixels(pixels) => {
            if pixels.x != px(0.0) {
                (!only_vertical_fallback).then_some(pixels.x)
            } else if pixels.y != px(0.0) {
                Some(pixels.y)
            } else {
                None
            }
        }
        gpui_kit::ScrollDelta::Lines(lines) => {
            if lines.x != 0.0 {
                (!only_vertical_fallback).then(|| line_height * lines.x)
            } else if lines.y != 0.0 {
                Some(line_height * lines.y)
            } else {
                None
            }
        }
    }
}

pub(super) fn compute_stuck_underline_span(
    edge: StickyEdge,
    pill_x: f32,
    pill_width: f32,
    group_x_range: Option<(f32, f32)>,
    left_rail_right: Option<f32>,
    right_rail_left: Option<f32>,
    is_innermost_on_edge: bool,
) -> (f32, f32) {
    let mut start = pill_x;
    let mut end = pill_x + pill_width;
    if !is_innermost_on_edge {
        return (start, end);
    }
    if let Some((group_left, group_right)) = group_x_range {
        match edge {
            StickyEdge::Left => {
                if let Some(rail_right) = left_rail_right
                    && group_right > end
                {
                    end = group_right.min(rail_right);
                }
            }
            StickyEdge::Right => {
                if let Some(rail_left) = right_rail_left
                    && group_left < start
                {
                    start = group_left.max(rail_left);
                }
            }
            StickyEdge::Natural => {}
        }
    }
    (start, end)
}

pub(super) struct StickyWorkspacePillItem {
    pub(super) element: AnyElement,
    pub(super) accent: gpui_kit::Hsla,
    pub(super) show_underline: bool,
}

pub(super) struct StickyWorkspaceTagsOverlay {
    pub(super) measured_bounds: Rc<RefCell<Vec<Option<Bounds<Pixels>>>>>,
    pub(super) measured_group_bounds: Rc<RefCell<Vec<Option<Bounds<Pixels>>>>>,
    pub(super) measured_edges: Rc<RefCell<Vec<StickyEdge>>>,
    pub(super) pills: Vec<StickyWorkspacePillItem>,
    pub(super) backdrop_color: gpui_kit::Hsla,
    pub(super) divider_color: gpui_kit::Hsla,
}

pub(super) struct StickyWorkspaceTagsPrepaint {
    pub(super) viewport_bounds: Bounds<Pixels>,
    pub(super) left_rail: Option<Bounds<Pixels>>,
    pub(super) right_rail: Option<Bounds<Pixels>>,
    pub(super) stuck_underlines: Vec<(Bounds<Pixels>, gpui_kit::Hsla)>,
    pub(super) painted_indices: Vec<usize>,
}

impl gpui_kit::Element for StickyWorkspaceTagsOverlay {
    type RequestLayoutState = ();
    type PrepaintState = Option<StickyWorkspaceTagsPrepaint>;

    fn id(&self) -> Option<gpui_kit::ElementId> {
        Some(gpui_kit::ElementId::Name(
            "tabbar-sticky-workspace-tags-overlay".into(),
        ))
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    #[allow(clippy::field_reassign_with_default)]
    fn request_layout(
        &mut self,
        _: Option<&gpui_kit::GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui_kit::LayoutId, Self::RequestLayoutState) {
        let mut style = gpui_kit::Style::default();
        style.position = gpui_kit::Position::Absolute;
        style.inset.top = px(0.0).into();
        style.inset.left = px(0.0).into();
        style.size = gpui_kit::size(
            gpui_kit::relative(1.0).into(),
            gpui_kit::relative(1.0).into(),
        );
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui_kit::GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if bounds.size.width <= px(0.0) || self.pills.is_empty() {
            return None;
        }
        let measured = self.measured_bounds.borrow();
        let mut active_indices = Vec::with_capacity(self.pills.len());
        let mut nat_bounds_list = Vec::with_capacity(self.pills.len());
        let mut nat_pairs = Vec::with_capacity(self.pills.len());
        for idx in 0..self.pills.len() {
            if let Some(nat) = measured.get(idx).and_then(|slot| *slot) {
                active_indices.push(idx);
                nat_bounds_list.push(nat);
                nat_pairs.push((f32::from(nat.origin.x), f32::from(nat.size.width)));
            }
        }
        drop(measured);
        if active_indices.is_empty() {
            return None;
        }

        let gap = f32::from(rems(0.25).to_pixels(window.rem_size()));
        let viewport_left = f32::from(bounds.left());
        let viewport_right = f32::from(bounds.right());
        let placements =
            compute_sticky_workspace_pill_xs(&nat_pairs, viewport_left, viewport_right, gap);

        let mut max_left_stuck_right: Option<f32> = None;
        let mut min_right_stuck_left: Option<f32> = None;
        for (&(_, width), placement) in nat_pairs.iter().zip(placements.iter()) {
            match placement.edge {
                StickyEdge::Left => {
                    let right = placement.x + width;
                    max_left_stuck_right = Some(match max_left_stuck_right {
                        Some(prev) => prev.max(right),
                        None => right,
                    });
                }
                StickyEdge::Right => {
                    min_right_stuck_left = Some(match min_right_stuck_left {
                        Some(prev) => prev.min(placement.x),
                        None => placement.x,
                    });
                }
                StickyEdge::Natural => {}
            }
        }

        let left_rail = max_left_stuck_right.and_then(|right_edge| {
            let rail_right = (right_edge + gap).min(viewport_right);
            let width = rail_right - viewport_left;
            (width > 0.0)
                .then(|| Bounds::new(bounds.origin, gpui_kit::size(px(width), bounds.size.height)))
        });
        let left_rail_right = left_rail
            .map(|r| f32::from(r.right()))
            .unwrap_or(viewport_left);
        let right_rail = min_right_stuck_left.and_then(|left_edge| {
            let rail_left = (left_edge - gap).max(left_rail_right);
            let width = viewport_right - rail_left;
            (width > 0.0).then(|| {
                Bounds::new(
                    gpui_kit::point(px(rail_left), bounds.origin.y),
                    gpui_kit::size(px(width), bounds.size.height),
                )
            })
        });

        let last_left_pos = placements.iter().rposition(|p| p.edge == StickyEdge::Left);
        let first_right_pos = placements.iter().position(|p| p.edge == StickyEdge::Right);
        let left_rail_right_opt = left_rail.map(|r| f32::from(r.right()));
        let right_rail_left_opt = right_rail.map(|r| f32::from(r.left()));
        let group_bounds_snapshot = self.measured_group_bounds.borrow();

        let mut stuck_underlines = Vec::new();
        window.with_content_mask(Some(gpui_kit::ContentMask { bounds }), |window| {
            if let Some(rail) = left_rail {
                window.insert_hitbox(rail, gpui_kit::HitboxBehavior::BlockMouse);
            }
            if let Some(rail) = right_rail {
                window.insert_hitbox(rail, gpui_kit::HitboxBehavior::BlockMouse);
            }
            {
                let mut edges = self.measured_edges.borrow_mut();
                edges.fill(StickyEdge::Natural);
                for (&pill_idx, &placement) in active_indices.iter().zip(placements.iter()) {
                    if let Some(slot) = edges.get_mut(pill_idx) {
                        *slot = placement.edge;
                    }
                }
            }
            for (pos, ((&pill_idx, &nat), &placement)) in active_indices
                .iter()
                .zip(nat_bounds_list.iter())
                .zip(placements.iter())
                .enumerate()
            {
                let item = &mut self.pills[pill_idx];
                let available = gpui_kit::size(
                    gpui_kit::AvailableSpace::Definite(nat.size.width),
                    gpui_kit::AvailableSpace::Definite(nat.size.height),
                );
                item.element.layout_as_root(available, window, cx);
                item.element.prepaint_at(
                    gpui_kit::point(px(placement.x), nat.origin.y),
                    window,
                    cx,
                );
                if placement.edge != StickyEdge::Natural && item.show_underline {
                    let group_bounds = group_bounds_snapshot.get(pill_idx).and_then(|slot| *slot);
                    let is_innermost = match placement.edge {
                        StickyEdge::Left => last_left_pos == Some(pos),
                        StickyEdge::Right => first_right_pos == Some(pos),
                        StickyEdge::Natural => false,
                    };
                    let group_x_range =
                        group_bounds.map(|g| (f32::from(g.left()), f32::from(g.right())));
                    let (u_start, u_end) = compute_stuck_underline_span(
                        placement.edge,
                        placement.x,
                        f32::from(nat.size.width),
                        group_x_range,
                        left_rail_right_opt,
                        right_rail_left_opt,
                        is_innermost,
                    );
                    let underline_bottom =
                        group_bounds.map(|g| g.bottom()).unwrap_or(bounds.bottom());
                    let underline_bounds = Bounds::new(
                        gpui_kit::point(px(u_start), underline_bottom - px(2.0)),
                        gpui_kit::size(px((u_end - u_start).max(0.0)), px(2.0)),
                    );
                    stuck_underlines.push((underline_bounds, item.accent));
                }
            }
        });
        drop(group_bounds_snapshot);

        Some(StickyWorkspaceTagsPrepaint {
            viewport_bounds: bounds,
            left_rail,
            right_rail,
            stuck_underlines,
            painted_indices: active_indices,
        })
    }

    fn paint(
        &mut self,
        _: Option<&gpui_kit::GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(state) = prepaint.as_ref() else {
            return;
        };
        let bounds = state.viewport_bounds;
        let divider_v_inset = px(6.0);
        let divider_height = (bounds.size.height - divider_v_inset * 2.0).max(px(0.0));
        window.with_content_mask(Some(gpui_kit::ContentMask { bounds }), |window| {
            if let Some(rail) = state.left_rail {
                window.paint_quad(gpui_kit::fill(rail, self.backdrop_color));
                if divider_height > px(0.0) && rail.right() < bounds.right() {
                    let divider = Bounds::new(
                        gpui_kit::point(rail.right() - px(1.0), bounds.origin.y + divider_v_inset),
                        gpui_kit::size(px(1.0), divider_height),
                    );
                    window.paint_quad(gpui_kit::fill(divider, self.divider_color));
                }
            }
            if let Some(rail) = state.right_rail {
                window.paint_quad(gpui_kit::fill(rail, self.backdrop_color));
                if divider_height > px(0.0) && rail.left() > bounds.left() {
                    let divider = Bounds::new(
                        gpui_kit::point(rail.left(), bounds.origin.y + divider_v_inset),
                        gpui_kit::size(px(1.0), divider_height),
                    );
                    window.paint_quad(gpui_kit::fill(divider, self.divider_color));
                }
            }
            for &(underline_bounds, accent) in &state.stuck_underlines {
                window.paint_quad(gpui_kit::fill(underline_bounds, accent));
            }
            for &pill_idx in &state.painted_indices {
                self.pills[pill_idx].element.paint(window, cx);
            }
        });
    }
}
