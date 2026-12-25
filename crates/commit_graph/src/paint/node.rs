use super::super::*;

/// Paints the parts of a row that cannot be shared across rows: the bends into
/// and out of the node, and the node itself. The straight lane runs are painted
/// once for the whole viewport by [`LaneRuns`].
///
/// Nodes are only painted when they fit inside `viewport`. Rows scroll
/// continuously, so the first and last visible rows are usually cut in half; a
/// node clipped by the edge becomes a stub, and the surviving sliver of its
/// background-coloured halo erases the lane beside it, which reads as a blank
/// segment in the graph at the edge of the list.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_graph_node(
    node_x: gpui_kit::Pixels,
    center_y: gpui_kit::Pixels,
    row: &GraphRow,
    highlight: Option<CommitHighlight>,
    is_head: bool,
    opacity: f32,
    colors: ThemeColor,
    background: gpui_kit::Hsla,
    lane_palette: &[gpui_kit::Hsla; 8],
    metrics: GraphMetrics,
    author_initial: Option<&gpui_kit::ShapedLine>,
    author_avatar: Option<Arc<gpui_kit::RenderImage>>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    let node_color = lane_color(usize::from(row.color), lane_palette).opacity(opacity);
    let node = metrics.node_radius;
    if let Some(highlight) = highlight {
        let color = match highlight {
            CommitHighlight::Selected => colors.accent_foreground,
            CommitHighlight::Base => colors.info,
            CommitHighlight::Target => colors.success,
        };
        paint_circle(
            window,
            node_x,
            center_y,
            node + px(3.0),
            color.opacity(0.45),
        );
        paint_circle(window, node_x, center_y, node + px(1.5), background);
    } else if is_head {
        paint_circle(
            window,
            node_x,
            center_y,
            node + px(2.5),
            node_color.opacity(0.45),
        );
        paint_circle(window, node_x, center_y, node + px(1.5), background);
    }
    if row.is_stash {
        let badge_half = node;
        let badge_bounds = Bounds::new(
            point(node_x - badge_half, center_y - badge_half),
            size(badge_half * 2.0, badge_half * 2.0),
        );
        let mut badge_quad = fill(badge_bounds, background).corner_radii(Corners::all(px(4.0)));
        badge_quad.border_widths = gpui_kit::Edges::all(px(1.5));
        badge_quad.border_color = node_color;
        window.paint_quad(badge_quad);
        let icon_size = node * 1.25;
        let icon_bounds = Bounds::new(
            point(node_x - icon_size / 2.0, center_y - icon_size / 2.0),
            size(icon_size, icon_size),
        );
        window
            .paint_svg(
                icon_bounds,
                AssetIconName::ArchiveRestore.path(),
                None,
                gpui_kit::TransformationMatrix::unit(),
                node_color,
                cx,
            )
            .ok();
        return;
    }

    paint_circle(window, node_x, center_y, node, node_color);
    if let Some(avatar) = author_avatar {
        let inner_radius = (node - px(1.5)).max(px(3.0));
        let avatar_bounds = Bounds::new(
            point(node_x - inner_radius, center_y - inner_radius),
            size(inner_radius * 2.0, inner_radius * 2.0),
        );
        let _ = window.paint_image(
            avatar_bounds,
            avatar_bounds,
            Corners::all(inner_radius),
            avatar,
            0,
            false,
        );
        if opacity < 0.99 {
            paint_circle(
                window,
                node_x,
                center_y,
                inner_radius,
                background.opacity((1.0 - opacity).clamp(0.0, 0.72)),
            );
        }
    } else if let Some(initial) = author_initial {
        let line_height = initial.font_size * 1.15;
        let cap_height = initial
            .runs
            .first()
            .map(|run| {
                window
                    .text_system()
                    .cap_height(run.font_id, initial.font_size)
            })
            .filter(|&h| h > px(0.0) && h <= initial.font_size)
            .unwrap_or(initial.font_size * 0.72);
        let origin = centered_cap_text_origin(
            node_x,
            center_y,
            initial.width,
            initial.ascent,
            initial.descent,
            cap_height,
            line_height,
            window.scale_factor(),
        );
        let _ = initial.paint(origin, line_height, TextAlign::Left, None, window, cx);
    }
}
