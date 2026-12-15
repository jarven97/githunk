use super::*;
use crate::GitHunk;
use gpui_kit::InputEvent as _;
use gpui_kit::test::{TestEventExt as _, TestWindowExt as _};

#[test]
fn dashes_a_line_into_equal_spans() {
    // 40 px of line with a 4 px dash paints 4 px, skips 4 px, and repeats.
    let spans = dash_spans(0.0, 40.0, 4.0);
    assert_eq!(spans.len(), 5);
    assert!(spans.iter().all(|(top, bottom)| bottom - top == 4.0));
    assert_eq!(spans[0], (0.0, 4.0));
    assert_eq!(spans[4], (32.0, 36.0));
}

#[test]
fn a_dashed_polyline_keeps_its_rhythm_across_joints() {
    let points = [
        point(px(0.0), px(0.0)),
        point(px(10.0), px(0.0)),
        point(px(20.0), px(0.0)),
    ];
    let segments = dash_polyline(&points, px(4.0));

    // Twenty pixels of path at a four-on/four-off rhythm: three dashes, the
    // middle one straddling the joint instead of restarting there.
    assert_eq!(segments.len(), 3);
    assert_eq!(segments[0].0, point(px(0.0), px(0.0)));
    assert_eq!(segments[0].1, point(px(4.0), px(0.0)));
    assert_eq!(segments[1].0, point(px(8.0), px(0.0)));
    assert_eq!(segments[1].1, point(px(12.0), px(0.0)));
    assert_eq!(segments[2].0, point(px(16.0), px(0.0)));
    assert_eq!(segments[2].1, point(px(20.0), px(0.0)));
}

#[test]
fn a_dashed_run_never_merges_with_a_solid_one() {
    let mut runs = LaneRuns::new(1);
    let mut painted = Vec::new();
    let mut out = |run: LaneRun| painted.push(run);
    let color = gpui_kit::black();

    runs.push(&mut out, 0, 0, px(10.0), color, px(0.0), px(10.0), false);
    runs.push(&mut out, 1, 0, px(10.0), color, px(10.0), px(20.0), true);
    runs.push(&mut out, 2, 0, px(10.0), color, px(20.0), px(30.0), true);
    runs.finish(&mut out);

    assert_eq!(painted.len(), 2);
    assert!(!painted[0].dashed);
    assert!(
        painted[1].dashed,
        "the dash starts where the stash line does"
    );
    assert_eq!(painted[1].top, px(10.0));
    assert_eq!(painted[1].bottom, px(30.0));
}

fn test_history() -> githunk_git_core::CommitHistory {
    githunk_git_core::CommitHistory {
        commits: [[1; 20], [2; 20], [3; 20]]
            .into_iter()
            .map(|oid| githunk_git_core::CommitInfo {
                oid,
                parents: Default::default(),
                author: githunk_git_core::CompactAuthor::new("", ""),
                authored_at: Default::default(),
                subject: "".into(),
                body: Default::default(),
                refs: Default::default(),
            })
            .collect(),
        ..Default::default()
    }
}

struct ShapingWindow;

impl Render for ShapingWindow {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        div()
    }
}

fn with_shaping_window(
    cx: &mut gpui_kit::TestAppContext,
    test: impl FnOnce(&mut gpui_kit::Window),
) {
    cx.update(gpui_kit::init);
    let handle = cx.open_window(size(px(400.0), px(200.0)), |_, _| ShapingWindow);
    handle.update(cx, |_, window, _| test(window)).unwrap();
}

fn graph_history(count: usize) -> githunk_git_core::CommitHistory {
    githunk_git_core::CommitHistory {
        commits: (0..count)
            .map(|index| {
                let oid = [index as u8; 20];
                githunk_git_core::CommitInfo {
                    oid,
                    parents: if index + 1 < count {
                        vec![[index as u8 + 1; 20]]
                    } else {
                        Vec::new()
                    }
                    .into(),
                    author: githunk_git_core::CompactAuthor::new(
                        "A commit author whose complete name must remain available",
                        "author@example.com",
                    ),
                    authored_at: "2026-12-12T12:00:00Z".into(),
                    subject: format!(
                        "Commit {index} with a long subject that must truncate safely"
                    )
                    .into(),
                    body: Default::default(),
                    refs: if index == 0 {
                        vec!["refs/heads/a-very-long-branch-name".into()].into()
                    } else {
                        Default::default()
                    },
                }
            })
            .collect(),
        ..Default::default()
    }
}

pub(super) fn mount_graph(
    cx: &mut gpui_kit::TestAppContext,
) -> (gpui_kit::Entity<GitHunk>, &mut gpui_kit::VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let history = graph_history(80);
    let layout = githunk_review_model::layout_graph(history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    }));
    let (app, cx) = cx.add_window_view(move |window, cx| {
        let mut app = GitHunk::new(window, cx);
        let tab = cx.new(|_| RepoTab::new(1, PathBuf::from("/tmp/githunk-graph-test")));
        tab.update(cx, |tab, cx| {
            tab.loading = false;
            tab.apply_history(history, layout);
            cx.notify();
        });
        app.tab_state.tabs.push(crate::AppTab::repository(1, tab));
        app.tab_state.active_tab = Some(0);
        app
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    (app, cx)
}

fn move_graph_pointer(
    cx: &mut gpui_kit::VisualTestContext,
    position: gpui_kit::Point<gpui_kit::Pixels>,
) {
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: window.modifiers(),
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    });
    cx.run_until_parked();
}

fn assert_tooltip_popup_uses_trigger_bounds(
    cx: &mut gpui_kit::VisualTestContext,
    trigger: Bounds<gpui_kit::Pixels>,
) -> Bounds<gpui_kit::Pixels> {
    cx.update(|window, _| {
        let popup = window.find("commit-graph-text-tooltip-popup").bounds();
        let viewport = window.viewport_size();
        let margin = px(4.0);
        let expected_x = (trigger.center().x - popup.size.width / 2.0).clamp(
            margin,
            (viewport.width - popup.size.width - margin).max(margin),
        );
        let available_above = (trigger.top() - margin).max(px(0.0));
        let available_below = (viewport.height - margin - trigger.bottom()).max(px(0.0));
        let preferred_top = if popup.size.height <= available_above {
            trigger.top() - popup.size.height
        } else if popup.size.height <= available_below || available_below >= available_above {
            trigger.bottom()
        } else {
            trigger.top() - popup.size.height
        };
        let expected_top = preferred_top.clamp(
            margin,
            (viewport.height - popup.size.height - margin).max(margin),
        );
        let near = |actual: gpui_kit::Pixels, expected: gpui_kit::Pixels| {
            (f32::from(actual) - f32::from(expected)).abs() <= 0.51
        };
        assert!(
            near(popup.left(), expected_x),
            "trigger {trigger:?}, popup {popup:?}, expected x {expected_x:?}"
        );
        assert!(
            near(popup.top(), expected_top),
            "trigger {trigger:?}, popup {popup:?}, expected y {expected_top:?}"
        );
        assert!(popup.left() >= margin);
        assert!(popup.right() <= viewport.width - margin);
        assert!(popup.top() >= margin);
        assert!(popup.bottom() <= viewport.height - margin);
        popup
    })
}

fn graph_tooltip_trigger_id(index: usize, column: CommitGraphTooltipColumn) -> String {
    commit_graph_tooltip_trigger_id(
        1,
        CommitGraphTooltipTarget {
            commit: HoveredCommit {
                oid: [index as u8; 20],
                index,
            },
            visual_index: index,
            column,
        },
    )
}

fn shape_text(
    window: &mut gpui_kit::Window,
    text: &str,
    font_size: gpui_kit::Pixels,
) -> gpui_kit::ShapedLine {
    let run = TextRun {
        len: text.len(),
        font: gpui_kit::Font {
            weight: gpui_kit::FontWeight::MEDIUM,
            ..Default::default()
        },
        color: ThemeColor::default().foreground,
        ..Default::default()
    };
    window
        .text_system()
        .shape_line(text.into(), font_size, &[run], None)
}

#[test]
fn selected_commits_include_the_active_single_selection() {
    let first = [1; 20];
    let second = [2; 20];
    let third = [3; 20];

    let single = SelectedCommits::new(&[], Some(first));
    assert!(single.contains(first));
    assert!(!single.contains(second));
    let pair = SelectedCommits::new(&[first, second], Some(second));
    assert!(pair.contains(first));
    assert!(pair.contains(second));
    let with_active = SelectedCommits::new(&[first, second], Some(third));
    assert!(with_active.contains(first));
    assert!(with_active.contains(second));
    assert!(with_active.contains(third));
    assert!(!SelectedCommits::new(&[], None).contains(first));
}

#[test]
fn row_backgrounds_keep_search_comparison_selection_and_hover_priority() {
    let colors = ThemeColor::default();

    assert_eq!(
        history_row_background(1, Some(CommitHighlight::Target), true, true, colors),
        colors.list_active
    );
    assert_eq!(
        history_row_background(0, Some(CommitHighlight::Base), false, true, colors),
        colors.info.opacity(0.16)
    );
    assert_eq!(
        history_row_background(1, Some(CommitHighlight::Target), false, true, colors),
        colors.success.opacity(0.16)
    );
    assert_eq!(
        history_row_background(2, Some(CommitHighlight::Selected), false, true, colors),
        colors.accent
    );
    assert_eq!(
        history_row_background(0, None, false, true, colors),
        colors.list_hover.opacity(0.45)
    );
    assert_eq!(
        history_row_background(1, None, false, false, colors),
        colors.list_even.opacity(0.35)
    );
    assert_eq!(
        history_row_background(0, None, false, false, colors),
        colors.background
    );
}

#[test]
fn head_row_tint_only_applies_when_nothing_is_selected() {
    let colors = ThemeColor::default();
    let base = colors.background;
    let tint = colors.blue.opacity(0.11);

    // Initial state on a clean branch: no commit or WIP selected, HEAD gets its tint.
    assert_eq!(
        blend_head_tint(base, true, None, false, false, tint),
        base.blend(tint)
    );
    // Once any commit (or WIP row) is selected, HEAD drops its tint background.
    assert_eq!(blend_head_tint(base, true, None, false, true, tint), base);
    // Non-HEAD rows never get the HEAD tint.
    assert_eq!(blend_head_tint(base, false, None, false, false, tint), base);
    // Selected HEAD row keeps the selection background directly.
    assert_eq!(
        blend_head_tint(
            colors.accent,
            true,
            Some(CommitHighlight::Selected),
            false,
            true,
            tint
        ),
        colors.accent
    );
}

#[test]
fn lane_colors_wrap_within_the_semantic_palette() {
    let colors = ThemeColor::default();
    let palette = lane_palette(colors);
    assert_eq!(
        palette,
        [
            colors.blue,
            colors.red,
            colors.green,
            colors.yellow,
            colors.magenta,
            colors.cyan,
            colors.chart_1,
            colors.chart_2,
        ]
    );

    for color in [0, 1, 7, 8, 9, 31, usize::MAX] {
        assert_eq!(lane_color(color, &palette), palette[color % palette.len()]);
    }
}

#[test]
fn commit_nodes_are_solid_at_every_zoom_level() {
    for lane_step in [10.8, 18.0, 45.0] {
        let radius = commit_node_radius(px(lane_step));
        assert!(f32::from(radius) >= 7.0);
        assert!(f32::from(radius) <= 8.5);
    }
}

struct SolidCommitNode;

impl Render for SolidCommitNode {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        let colors = cx.theme().colors;
        let palette = lane_palette(colors);
        canvas(
            move |_, _, _| (),
            move |bounds, _, window, cx| {
                let metrics = GraphMetrics::new(px(36.0), px(18.0));
                paint_graph_row(
                    bounds,
                    bounds,
                    &GraphRow::default(),
                    &[],
                    px(18.0),
                    bounds.left(),
                    None,
                    1.0,
                    colors,
                    colors.background,
                    &palette,
                    metrics,
                    &mut CurveBuffers::new(1),
                    window,
                    cx,
                );
            },
        )
        .w(px(80.0))
        .h(px(36.0))
    }
}

#[gpui_kit::test]
fn commit_node_center_is_painted_with_the_lane_color(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let handle: gpui_kit::AnyWindowHandle = cx
        .open_window(size(px(80.0), px(36.0)), |_, _| SolidCommitNode)
        .into();
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        let viewport = window.viewport_size();
        let center = point(viewport.width / 2.0 - px(19.0), viewport.height / 2.0)
            .scale(window.scale_factor());
        let colors = cx.theme().colors;
        let node_color = lane_palette(colors)[0];
        let center_quad = window
            .painted_quads()
            .into_iter()
            .rfind(|quad| {
                quad.bounds.contains(&center) && quad.content_mask.bounds.contains(&center)
            })
            .expect("commit node paints its center");
        assert_eq!(
            center_quad.background,
            fill(window.bounds(), node_color).background
        );
        assert_ne!(
            center_quad.background,
            fill(window.bounds(), colors.background).background
        );
    })
    .unwrap();
}

#[test]
fn physical_pixel_snapping_handles_fractional_scales() {
    assert_eq!(snap_physical_pixels(36.0, 1.0), 36.0);
    assert_eq!(snap_physical_pixels(36.0, 2.0), 36.0);
    assert_eq!(snap_physical_pixels(35.3, 1.25), 35.2);
    assert_eq!(snap_physical_pixels(35.6, 0.0), 35.6);
}

/// Paints one row whose node sits above a viewport that starts mid-row.
struct RowCutByTheScrollEdge;

impl Render for RowCutByTheScrollEdge {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        let colors = cx.theme().colors;
        let palette = lane_palette(colors);
        canvas(
            move |_, _, _| (),
            move |bounds, _, window, cx| {
                let metrics = GraphMetrics::new(px(36.0), px(18.0));
                // The row starts above the visible strip, the way the first
                // row of the list does while the user scrolls: the viewport
                // edge lands one pixel above the node's centre.
                let (_, center_y, _) = graph_row_geometry(bounds, metrics, window.scale_factor());
                let viewport = Bounds::new(
                    point(bounds.left(), center_y - px(1.0)),
                    size(bounds.size.width, bounds.size.height),
                );
                paint_graph_row(
                    bounds,
                    viewport,
                    &GraphRow::default(),
                    &[],
                    px(18.0),
                    bounds.left(),
                    None,
                    1.0,
                    colors,
                    // A colour nothing else on the row uses, so the test can
                    // tell the halo apart from the window background.
                    colors.red,
                    &palette,
                    metrics,
                    &mut CurveBuffers::new(1),
                    window,
                    cx,
                );
            },
        )
        .w(px(80.0))
        .h(px(36.0))
    }
}

#[gpui_kit::test]
fn rows_cut_by_the_scroll_edge_keep_their_node_but_drop_its_halo(
    cx: &mut gpui_kit::TestAppContext,
) {
    // The node has to stay: the mask cuts it in half, and half a disc is
    // what a scrolled edge should look like. Its halo must go, otherwise the
    // part of the ring that survives the cut erases the lane under the node
    // and leaves a blank segment in the graph.
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
    });
    let handle: gpui_kit::AnyWindowHandle = cx
        .open_window(size(px(80.0), px(36.0)), |_, _| RowCutByTheScrollEdge)
        .into();
    cx.update_window(handle, |_, window, cx| {
        window.draw(cx).clear(cx);
        let colors = cx.theme().colors;
        let viewport = window.viewport_size();
        let center = point(viewport.width / 2.0 - px(19.0), viewport.height / 2.0)
            .scale(window.scale_factor());
        let quads = window.painted_quads();
        let node = fill(window.bounds(), lane_palette(colors)[0]).background;
        assert!(
            quads
                .iter()
                .any(|quad| quad.background == node && quad.bounds.contains(&center)),
            "the node cut by the scroll edge was not painted"
        );
        let halo = fill(window.bounds(), colors.red).background;
        assert!(
            quads.iter().all(|quad| quad.background != halo),
            "the halo of a node cut by the scroll edge was painted"
        );
    })
    .unwrap();
}

#[test]
fn halos_cut_by_a_scrolled_edge_are_skipped() {
    // Nodes are clipped by the viewport all the time — the list scrolls by
    // fractions of a row, and the graph column can be scrolled sideways. The
    // halo ring is the row's background colour, so a clipped one would erase
    // the lane beside the node; it is only painted when it fits whole.
    let viewport = Bounds::new(point(px(0.0), px(100.0)), size(px(80.0), px(60.0)));
    let halo = px(8.0);
    let inside = point(px(40.0), px(130.0));
    let cut_by_the_top = point(px(40.0), px(103.0));
    let cut_by_the_left = point(px(4.0), px(130.0));
    let cut_by_the_bottom = point(px(40.0), px(157.0));
    assert!(halo_fits_viewport(inside, halo, viewport));
    assert!(!halo_fits_viewport(cut_by_the_top, halo, viewport));
    assert!(!halo_fits_viewport(cut_by_the_left, halo, viewport));
    assert!(!halo_fits_viewport(cut_by_the_bottom, halo, viewport));
    // A ring that only just touches the edge still fits.
    assert!(halo_fits_viewport(
        point(px(40.0), px(108.0)),
        halo,
        viewport
    ));
}

#[test]
fn glyph_cull_shift_leaves_rows_inside_the_viewport_alone() {
    // Nothing to do while the line box already starts below the clip edge.
    assert_eq!(glyph_cull_shift(px(120.0), px(36.0), px(100.0)), px(0.0));
    assert_eq!(glyph_cull_shift(px(100.0), px(36.0), px(100.0)), px(0.0));
}

#[test]
fn glyph_cull_shift_pulls_a_half_scrolled_row_back_into_the_cull_box() {
    // The row is 24px past the top edge and 36px tall. Before the shift the
    // culling box in `ShapedLine::paint` sits entirely above the clip, so
    // every glyph is dropped even though the lower half of the text is on
    // screen. However far the shift reaches, that box — which is a font
    // bounding box tall, not a single pixel — has to reach the clip edge.
    // Only the rows whose text is still partly on screen are listed: a row
    // scrolled past its own glyphs has nothing to rescue.
    for (origin_y, line_height, clip_top) in
        [(76.0, 36.0, 100.0), (88.0, 41.0, 112.0), (25.0, 40.0, 36.0)]
    {
        let shift = glyph_cull_shift(px(origin_y), px(line_height), px(clip_top));
        let cull_box_top = px(origin_y) + shift;
        // A 14px font's bounding box is ~18px tall; allow for a much smaller
        // one so the assertion does not depend on the platform's font metrics.
        assert!(
            cull_box_top + px(12.0) > px(clip_top),
            "line at {origin_y} in a {line_height} row clipped at {clip_top} kept the cull box at {cull_box_top}"
        );
    }
}

#[test]
fn glyph_cull_shift_never_moves_the_baseline() {
    // The glyphs are centred in the line height, so the paint origin and the
    // line height can trade space without the text drifting inside its row.
    for (origin_y, line_height, clip_top) in [
        (76.0, 36.0, 100.0),
        (88.0, 41.0, 112.0),
        (60.0, 52.0, 100.0),
        (99.0, 36.0, 100.0),
        (-24.0, 40.0, 0.0),
    ] {
        let shift = glyph_cull_shift(px(origin_y), px(line_height), px(clip_top));
        let before = px(origin_y) + px(line_height) / 2.0;
        let after = px(origin_y) + shift + (px(line_height) - shift * 2.0) / 2.0;
        assert_eq!(before, after, "text moved for {origin_y} / {line_height}");
        assert!(px(line_height) - shift * 2.0 > px(0.0));
        assert!(shift >= px(0.0));
    }
}

#[test]
fn glyph_cull_shift_is_bounded_by_the_line_height() {
    // A row that is almost entirely above the viewport keeps at least a pixel
    // of line height, so the shift never inverts the centring maths.
    let shift = glyph_cull_shift(px(-400.0), px(40.0), px(0.0));
    assert_eq!(shift, px(19.5));
    assert_eq!(px(40.0) - shift * 2.0, px(1.0));
}

fn lane_runs_fixture(rows: &[(usize, bool, bool, f32)]) -> Vec<LaneRun> {
    let mut runs = LaneRuns::new(1);
    let mut painted = Vec::new();
    for (index, (lane, upper, lower, opacity)) in rows.iter().enumerate() {
        let top = px(index as f32 * 20.0);
        let center = top + px(10.0);
        let bottom = top + px(20.0);
        let color = gpui_kit::black().opacity(*opacity);
        let mut out = |run: LaneRun| painted.push(run);
        if *upper {
            runs.push(
                &mut out,
                index,
                *lane as LaneIndex,
                px(10.0),
                color,
                top,
                center,
                false,
            );
        }
        if *lower {
            runs.push(
                &mut out,
                index,
                *lane as LaneIndex,
                px(10.0),
                color,
                center,
                bottom,
                false,
            );
        }
        runs.end_row(index, &mut out);
    }
    runs.finish(&mut |run: LaneRun| painted.push(run));
    painted
}

#[test]
fn lane_runs_merge_across_consecutive_rows() {
    // Ten rows of the same lane must reach the painter as one quad, not ten
    // abutting ones: the seam at each row boundary is exactly what this pass
    // removes.
    let rows = vec![(0, true, true, 1.0); 10];
    let painted = lane_runs_fixture(&rows);
    assert_eq!(painted.len(), 1);
    assert_eq!(painted[0].top, px(0.0));
    assert_eq!(painted[0].bottom, px(200.0));
}

#[test]
fn lane_runs_split_where_the_lane_stops() {
    // A lane that is missing from the middle row cannot be drawn through it.
    let mut rows = vec![(0, true, true, 1.0); 2];
    rows.push((0, false, false, 1.0));
    rows.extend(vec![(0, true, true, 1.0); 2]);
    let painted = lane_runs_fixture(&rows);
    assert_eq!(painted.len(), 2);
    assert_eq!(painted[0].top, px(0.0));
    assert_eq!(painted[0].bottom, px(40.0));
    assert_eq!(painted[1].top, px(60.0));
    assert_eq!(painted[1].bottom, px(100.0));
}

#[test]
fn lane_runs_split_when_the_opacity_changes() {
    // The author filter dims individual rows, so a run crossing a dimmed row
    // has to break: one colour cannot carry two opacities.
    let mut rows = vec![(0, true, true, 1.0); 3];
    rows.push((0, true, true, 0.28));
    rows.extend(vec![(0, true, true, 1.0); 2]);
    let painted = lane_runs_fixture(&rows);
    assert_eq!(painted.len(), 3);
    assert_eq!(painted[1].top, px(60.0));
    assert_eq!(painted[1].bottom, px(80.0));
}

#[test]
fn lane_runs_ignore_the_duplicate_segment_of_the_node_lane() {
    // A node's lane arrives as a full-height through segment and again as
    // the node's own connectors; the second pair must not split the run.
    let mut runs = LaneRuns::new(2);
    let mut painted = Vec::new();
    let mut out = |run: LaneRun| painted.push(run);
    let color = gpui_kit::black();
    for index in 0..3 {
        let top = px(index as f32 * 20.0);
        let center = top + px(10.0);
        let bottom = top + px(20.0);
        runs.push(&mut out, index, 0, px(10.0), color, top, bottom, false);
        runs.push(&mut out, index, 0, px(10.0), color, top, center, false);
        runs.push(&mut out, index, 0, px(10.0), color, center, bottom, false);
        runs.end_row(index, &mut out);
    }
    runs.finish(&mut out);
    assert_eq!(painted.len(), 1);
    assert_eq!(painted[0].bottom, px(60.0));
}

#[test]
fn scrolled_rows_land_on_physical_pixels() {
    for scale_factor in [1.0, 1.25, 2.0] {
        let row_height = px(snap_physical_pixels(19.5, scale_factor));
        for offset in [0.0, 0.37, 7.5, 123.456, 2772.9] {
            // The canvas top is fractional too once the window is not on a
            // whole pixel, and a fractional *offset* is what a trackpad
            // produces mid-gesture.
            let canvas_top = px(68.3);
            let snapped = snapped_row_offset(canvas_top, px(offset), scale_factor);
            let grid_top = canvas_top - snapped;
            for index in [0usize, 1, 7, 40] {
                let top = grid_top + row_height * index as f32;
                let device = f32::from(top) * scale_factor;
                assert!(
                    (device - device.round()).abs() < 0.01,
                    "row {index} at offset {offset} scale {scale_factor} is not on a pixel: {device}"
                );
            }
            // Snapping only nudges the content by less than a device pixel.
            assert!((f32::from(snapped) - offset).abs() < 1.0 / scale_factor + 0.01);
        }
    }
}

#[test]
fn lane_origins_snap_to_physical_pixels() {
    for scale_factor in [1.0, 1.25, 2.0] {
        let lane_step = px(snap_physical_pixels(BASE_LANE_STEP * 0.57, scale_factor));
        let left = px(517.3);
        let origin = snapped_lane_origin(left, scale_factor);
        for lane in 0..12u16 {
            let x = origin + lane_step * f32::from(lane);
            let device = f32::from(x) * scale_factor;
            assert!(
                (device - device.round()).abs() < 0.01,
                "lane {lane} at scale {scale_factor} is not on a pixel: {device}"
            );
        }
    }
}

#[test]
fn graph_bends_keep_tangents_aligned_with_their_straight_segments() {
    let incoming = bend_geometry(
        point(px(10.0), px(0.0)),
        point(px(40.0), px(18.0)),
        GraphMetrics::new(px(36.0), px(36.0)),
        true,
    );
    assert_eq!(incoming.start, point(px(10.0), px(6.0)));
    assert_eq!(incoming.control, point(px(10.0), px(18.0)));
    assert_eq!(incoming.end, point(px(16.0), px(18.0)));

    let outgoing = bend_geometry(
        point(px(10.0), px(18.0)),
        point(px(40.0), px(36.0)),
        GraphMetrics::new(px(36.0), px(36.0)),
        false,
    );
    assert_eq!(outgoing.start, point(px(34.0), px(18.0)));
    assert_eq!(outgoing.control, point(px(40.0), px(18.0)));
    assert_eq!(outgoing.end, point(px(40.0), px(30.0)));
}

#[test]
fn graph_bends_shrink_to_fit_short_connections_in_both_directions() {
    for (from_x, to_x, expected_end_x) in [(10.0, 13.0, 13.0), (13.0, 10.0, 10.0)] {
        let bend = bend_geometry(
            point(px(from_x), px(0.0)),
            point(px(to_x), px(6.0)),
            GraphMetrics::new(px(36.0), px(36.0)),
            true,
        );
        assert_eq!(bend.start, point(px(from_x), px(0.0)));
        assert_eq!(bend.control, point(px(from_x), px(6.0)));
        assert_eq!(bend.end, point(px(expected_end_x), px(6.0)));
    }
}

#[test]
fn commit_hit_testing_uses_the_current_viewport_and_scroll_direction() {
    let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(400.0), px(72.0)));
    assert_eq!(
        commit_at_position(point(px(120.0), px(60.0)), viewport, 0.0, px(36.0), 4),
        Some(0)
    );
    assert_eq!(
        commit_at_position(point(px(120.0), px(85.999)), viewport, 0.0, px(36.0), 4),
        Some(0)
    );
    assert_eq!(
        commit_at_position(point(px(120.0), px(86.0)), viewport, 0.0, px(36.0), 4),
        Some(1)
    );
    assert_eq!(
        commit_at_position(point(px(120.0), px(121.999)), viewport, 0.0, px(36.0), 4),
        Some(1)
    );
    assert_eq!(
        commit_at_position(point(px(120.0), px(122.0)), viewport, 0.0, px(36.0), 4),
        None
    );
    assert_eq!(
        commit_at_position(point(px(500.0), px(60.0)), viewport, 0.0, px(36.0), 4),
        None
    );
    assert_eq!(
        commit_at_position(point(px(120.0), px(50.0)), viewport, 0.0, px(0.0), 4),
        None
    );
    assert_eq!(
        commit_at_position(point(px(120.0), px(60.0)), viewport, 0.0, px(36.0), 0),
        None
    );
    assert_eq!(
        commit_at_position(point(px(120.0), px(80.0)), viewport, 36.0, px(36.0), 4),
        Some(1)
    );
    assert_eq!(
        commit_at_position(point(px(120.0), px(122.0)), viewport, 0.0, px(36.0), 2),
        None
    );
    assert_eq!(
        commit_at_position(point(px(99.0), px(60.0)), viewport, 0.0, px(36.0), 4),
        None
    );
}

#[test]
fn hover_recomputes_the_row_after_scrolling_and_notifies_only_on_row_changes() {
    let commits = test_history();
    let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(400.0), px(72.0)));
    let row_height = px(36.0);
    let column_widths = DEFAULT_COLUMN_WIDTHS;
    let rem_size = px(16.0);
    let position = point(px(120.0), px(60.0));
    let mut hover = CommitGraphHover::default();

    assert!(hover.update_position(
        Some(position),
        &commits,
        0,
        viewport,
        0.0,
        row_height,
        &CommitGraphColumn::DEFAULT_ORDER,
        column_widths,
        rem_size,
    ));
    assert_eq!(
        hover.hovered_commit(&commits, 0, viewport, 0.0, row_height),
        Some(HoveredCommit {
            oid: commits.commits[0].oid,
            index: 0,
        })
    );
    assert!(!hover.update_position(
        Some(point(px(220.0), px(70.0))),
        &commits,
        0,
        viewport,
        0.0,
        row_height,
        &CommitGraphColumn::DEFAULT_ORDER,
        column_widths,
        rem_size,
    ));
    assert_eq!(
        hover.hovered_commit(&commits, 0, viewport, 36.0, row_height),
        Some(HoveredCommit {
            oid: commits.commits[1].oid,
            index: 1,
        })
    );
    assert!(!hover.update_position(
        Some(point(px(220.0), px(70.0))),
        &commits,
        0,
        viewport,
        36.0,
        row_height,
        &CommitGraphColumn::DEFAULT_ORDER,
        column_widths,
        rem_size,
    ));
    assert!(hover.update_position(
        Some(point(px(220.0), px(100.0))),
        &commits,
        0,
        viewport,
        36.0,
        row_height,
        &CommitGraphColumn::DEFAULT_ORDER,
        column_widths,
        rem_size,
    ));
    assert_eq!(
        hover.hovered_commit(&commits, 0, viewport, 36.0, row_height),
        Some(HoveredCommit {
            oid: commits.commits[2].oid,
            index: 2,
        })
    );
    assert!(hover.update_position(
        None,
        &commits,
        0,
        viewport,
        36.0,
        row_height,
        &CommitGraphColumn::DEFAULT_ORDER,
        column_widths,
        rem_size,
    ));
    assert!(!hover.update_position(
        None,
        &commits,
        0,
        viewport,
        36.0,
        row_height,
        &CommitGraphColumn::DEFAULT_ORDER,
        column_widths,
        rem_size,
    ));
}

#[test]
fn hover_notifies_when_moving_between_tooltip_columns() {
    let mut commits = test_history();
    commits.commits[0].refs.push("refs/heads/main".into());
    let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(800.0), px(72.0)));
    let widths = [176.0, 120.0, 300.0, 80.0, 100.0, 52.0];
    let rem_size = px(16.0);
    let mut hover = CommitGraphHover::default();

    assert!(hover.update_position(
        Some(point(px(120.0), px(60.0))),
        &commits,
        0,
        viewport,
        0.0,
        px(36.0),
        &CommitGraphColumn::DEFAULT_ORDER,
        DEFAULT_COLUMN_WIDTHS,
        rem_size,
    ));
    assert!(hover.update_position(
        Some(point(px(430.0), px(60.0))),
        &commits,
        0,
        viewport,
        0.0,
        px(36.0),
        &CommitGraphColumn::DEFAULT_ORDER,
        widths,
        rem_size,
    ));
    assert_eq!(
        hover
            .tooltip_target(
                &commits,
                0,
                viewport,
                0.0,
                px(36.0),
                &CommitGraphColumn::DEFAULT_ORDER,
                widths,
                rem_size,
            )
            .map(|target| target.column),
        Some(CommitGraphTooltipColumn::Subject)
    );
}

#[test]
fn tooltip_targets_all_five_text_columns_and_follow_scrolling() {
    let mut commits = test_history();
    commits.commits[0]
        .refs
        .push("refs/heads/very-long-branch-name".into());
    commits.commits[1].refs.push("refs/tags/v1.0.0".into());
    let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(888.0), px(72.0)));
    let widths = [176.0, 120.0, 300.0, 80.0, 100.0, 52.0];
    let columns = [
        (CommitGraphTooltipColumn::Ref, CommitGraphColumn::Ref),
        (
            CommitGraphTooltipColumn::Subject,
            CommitGraphColumn::Description,
        ),
        (CommitGraphTooltipColumn::Date, CommitGraphColumn::Date),
        (CommitGraphTooltipColumn::Author, CommitGraphColumn::Author),
        (CommitGraphTooltipColumn::Commit, CommitGraphColumn::Commit),
    ];
    let row_height = px(36.0);
    let rem_size = px(16.0);

    for (tooltip_column, _) in columns {
        let bounds = tooltip_target_bounds(
            viewport,
            1,
            row_height,
            widths,
            tooltip_column,
            px(36.0),
            rem_size,
        );
        let position = point(bounds.center().x, viewport.top() + row_height / 2.0);
        let target = tooltip_target_at_position(
            &commits, 0, position, viewport, 36.0, row_height, widths, rem_size,
        );
        assert_eq!(
            target,
            Some(CommitGraphTooltipTarget {
                commit: HoveredCommit {
                    oid: commits.commits[1].oid,
                    index: 1,
                },
                visual_index: 1,
                column: tooltip_column,
            }),
            "{tooltip_column:?}"
        );
        assert_eq!(bounds.top(), viewport.top());
        assert_eq!(bounds.bottom(), viewport.top() + row_height);
    }
    assert_eq!(
        tooltip_target_at_position(
            &commits,
            0,
            point(px(300.0), px(60.0)),
            viewport,
            0.0,
            row_height,
            widths,
            rem_size,
        ),
        None
    );
    assert_eq!(
        tooltip_target_at_position(
            &commits,
            0,
            point(px(120.0), px(60.0)),
            viewport,
            72.0,
            row_height,
            widths,
            rem_size,
        ),
        None
    );
}

#[test]
fn author_is_left_aligned_and_commit_text_and_header_share_the_right_inset() {
    let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(876.0), px(72.0)));
    let widths = [176.0, 120.0, 300.0, 80.0, 100.0, 52.0];
    let rem_size = px(20.0);
    let inset = refs_inset(rem_size);
    let author_left = column_text_left(viewport, widths, CommitGraphColumn::Author);
    let commit_left = column_text_left(viewport, widths, CommitGraphColumn::Commit);
    let table_right = table_right_from_widths(widths);
    let commit_width = column_text_width(widths, CommitGraphColumn::Commit, rem_size);

    assert_eq!(author_left, px(824.0));
    assert_eq!(commit_left, px(936.0));
    assert_eq!(table_right, px(888.0));
    assert_eq!(commit_width, px(52.0) - inset);
    assert_eq!(
        commit_left + commit_width,
        viewport.left() + table_right - inset
    );
    assert_eq!(
        tooltip_target_bounds(
            viewport,
            0,
            px(36.0),
            widths,
            CommitGraphTooltipColumn::Author,
            px(0.0),
            rem_size,
        )
        .left(),
        author_left
    );
    assert_eq!(
        tooltip_target_bounds(
            viewport,
            0,
            px(36.0),
            widths,
            CommitGraphTooltipColumn::Commit,
            px(0.0),
            rem_size,
        )
        .right(),
        viewport.left() + table_right - inset
    );
}

#[test]
fn five_tooltip_columns_share_the_paint_budget_and_apply_ref_padding_once() {
    let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(876.0), px(72.0)));
    let widths = [176.0, 120.0, 300.0, 80.0, 100.0, 52.0];
    for rem_size in [px(12.0), px(16.0), px(20.0)] {
        for column in [
            CommitGraphTooltipColumn::Ref,
            CommitGraphTooltipColumn::Subject,
            CommitGraphTooltipColumn::Date,
            CommitGraphTooltipColumn::Author,
            CommitGraphTooltipColumn::Commit,
        ] {
            let graph_column = match column {
                CommitGraphTooltipColumn::Ref => CommitGraphColumn::Ref,
                CommitGraphTooltipColumn::Subject => CommitGraphColumn::Description,
                CommitGraphTooltipColumn::Date => CommitGraphColumn::Date,
                CommitGraphTooltipColumn::Author => CommitGraphColumn::Author,
                CommitGraphTooltipColumn::Commit => CommitGraphColumn::Commit,
            };
            let text_width = column_text_width(widths, graph_column, rem_size);
            let trigger =
                tooltip_target_bounds(viewport, 2, px(40.0), widths, column, px(76.0), rem_size);
            if column == CommitGraphTooltipColumn::Ref {
                assert_eq!(
                    trigger.left(),
                    column_text_left(viewport, widths, graph_column) + refs_inset(rem_size)
                );
                assert_eq!(
                    trigger.size.width,
                    text_width + px(TAG_HORIZONTAL_PADDING * 2.0)
                );
                assert_eq!(
                    trigger.right() + px(COLUMN_GAP),
                    column_text_left(viewport, widths, graph_column)
                        + px(widths[graph_column.index()])
                );
            } else {
                assert_eq!(
                    trigger.left(),
                    column_text_left(viewport, widths, graph_column)
                );
                assert_eq!(trigger.size.width, text_width);
            }
            assert_eq!(trigger.top(), viewport.top() + px(4.0));
            assert_eq!(trigger.size.height, px(40.0));
        }
    }
}

#[test]
fn fixed_canvas_row_geometry_keeps_first_and_last_rows_at_large_offsets() {
    let viewport = Bounds::new(point(px(40.0), px(80.0)), size(px(600.0), px(108.0)));
    let row_height = px(36.0);
    for offset in [px(0.0), px(54.0), px(108.0), px(1000.0), px(2772.0)] {
        let visible = visible_row_range(offset, viewport.size.height, row_height, 80);
        assert!(!visible.is_empty());
        let first = history_row_bounds(viewport, visible.start, row_height, offset);
        let last = history_row_bounds(viewport, visible.end - 1, row_height, offset);
        assert!(first.top() < viewport.bottom());
        assert!(last.bottom() > viewport.top());
        assert_eq!(first.origin.x, viewport.left());
        assert_eq!(first.size, size(viewport.size.width, row_height));
        assert_eq!(
            last.origin.y - first.origin.y,
            row_height * (visible.end - visible.start - 1) as f32
        );
    }
    let bottom = history_row_bounds(viewport, 79, row_height, px(2772.0));
    assert_eq!(bottom.bottom(), viewport.bottom());
}

#[test]
fn display_subject_removes_comparison_prefixes() {
    for prefix in ["A: ", "B: ", "[A] ", "[B] "] {
        assert_eq!(display_subject(&format!("{prefix}完整信息")), "完整信息");
    }
    assert_eq!(display_subject("完整信息"), "完整信息");
}

#[gpui_kit::test]
fn text_fitting_uses_shaped_candidates_for_chinese_english_and_mixed_text(
    cx: &mut gpui_kit::TestAppContext,
) {
    with_shaping_window(cx, |window| {
        let font_size = px(14.0);
        for text in [
            "中文提交信息需要保持一致",
            "English commit messages use the same threshold",
            "中英混合 commit message 应该同步省略",
            "office ﬁ ligature 中文 👩‍💻 cafe\u{301}",
        ] {
            let full = shape_text(window, text, font_size);
            let exact = fit_text(
                text,
                full.width,
                font_size,
                ThemeColor::default().foreground,
                gpui_kit::FontWeight::MEDIUM,
                window,
            );
            assert!(!exact.truncated, "{text:?}");
            assert_eq!(exact.line.text, text);

            let max_width = full.width * 0.6;
            let fitted = fit_text(
                text,
                max_width,
                font_size,
                ThemeColor::default().foreground,
                gpui_kit::FontWeight::MEDIUM,
                window,
            );
            assert!(fitted.truncated, "{text:?}");
            assert!(fitted.line.width <= max_width, "{text:?}");
            assert_ne!(fitted.line.text, text, "{text:?}");
            assert!(fitted.line.text.ends_with('…'), "{text:?}");
        }
    });
}

#[gpui_kit::test]
fn text_fitting_handles_exact_fit_just_overflow_and_cells_narrower_than_ellipsis(
    cx: &mut gpui_kit::TestAppContext,
) {
    with_shaping_window(cx, |window| {
        let font_size = px(14.0);
        let text = "刚好放下的提交信息";
        let color = ThemeColor::default().foreground;
        let full = shape_text(window, text, font_size);
        let exact = fit_text(
            text,
            full.width,
            font_size,
            color,
            gpui_kit::FontWeight::MEDIUM,
            window,
        );
        assert!(!exact.truncated);
        assert_eq!(exact.line.text, text);

        let just_overflow = fit_text(
            text,
            full.width - px(0.01),
            font_size,
            color,
            gpui_kit::FontWeight::MEDIUM,
            window,
        );
        assert!(just_overflow.truncated);
        assert!(just_overflow.line.width <= full.width - px(0.01));
        assert_ne!(just_overflow.line.text, text);
        assert!(just_overflow.line.text.ends_with('…'));

        let ellipsis_width = shape_text(window, "…", font_size).width;
        let too_narrow = fit_text(
            text,
            ellipsis_width - px(0.01),
            font_size,
            color,
            gpui_kit::FontWeight::MEDIUM,
            window,
        );
        assert!(too_narrow.truncated);
        assert!(too_narrow.line.text.is_empty());
        assert_eq!(too_narrow.line.width, px(0.0));
        assert_eq!(too_narrow.tooltip_text(), Some(text));
        assert_eq!(
            fit_text(
                text,
                px(0.0),
                font_size,
                color,
                gpui_kit::FontWeight::MEDIUM,
                window,
            )
            .tooltip_text(),
            None
        );
        assert_eq!(exact.tooltip_text(), None);

        let ellipsis_only = fit_text(
            text,
            ellipsis_width,
            font_size,
            color,
            gpui_kit::FontWeight::MEDIUM,
            window,
        );
        assert!(ellipsis_only.truncated);
        assert_eq!(ellipsis_only.line.text, "…");
    });
}

#[gpui_kit::test]
fn text_fitting_tracks_column_width_and_window_rem_size_changes(cx: &mut gpui_kit::TestAppContext) {
    with_shaping_window(cx, |window| {
        let text = "Column width changes must move the truncation boundary";
        let font_size = px(14.0);
        let color = ThemeColor::default().foreground;
        let cell_widths = [60.0, 120.0, 240.0];
        let widths: Vec<_> = cell_widths
            .iter()
            .map(|width| {
                fit_text(
                    text,
                    column_text_width(
                        [176.0, 120.0, *width, 80.0, 100.0, 52.0],
                        CommitGraphColumn::Description,
                        px(16.0),
                    ),
                    font_size,
                    color,
                    gpui_kit::FontWeight::MEDIUM,
                    window,
                )
            })
            .collect();
        for (fitted, width) in widths.iter().zip(cell_widths) {
            assert!(fitted.line.width <= px(width));
        }
        assert!(widths[0].line.text.chars().count() <= widths[1].line.text.chars().count());
        assert!(widths[1].line.text.chars().count() <= widths[2].line.text.chars().count());

        window.set_rem_size(px(12.0));
        let small_rem = column_text_width(
            [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
            CommitGraphColumn::Commit,
            window.rem_size(),
        );
        let small_ref = column_text_width(
            [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
            CommitGraphColumn::Ref,
            window.rem_size(),
        );
        window.set_rem_size(px(20.0));
        let large_rem = column_text_width(
            [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
            CommitGraphColumn::Commit,
            window.rem_size(),
        );
        let large_ref = column_text_width(
            [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
            CommitGraphColumn::Ref,
            window.rem_size(),
        );
        assert_eq!(small_rem, px(43.0));
        assert_eq!(large_rem, px(37.0));
        assert_eq!(small_ref, px(143.0));
        assert_eq!(large_ref, px(137.0));
    });
}

#[gpui_kit::test]
fn prepared_text_and_utf8_prefix_fallback_keep_all_five_column_budgets(
    cx: &mut gpui_kit::TestAppContext,
) {
    with_shaping_window(cx, |window| {
        let commit = graph_history(1).commits[0].clone();
        let columns = [
            (CommitGraphTooltipColumn::Ref, CommitGraphColumn::Ref),
            (
                CommitGraphTooltipColumn::Subject,
                CommitGraphColumn::Description,
            ),
            (CommitGraphTooltipColumn::Date, CommitGraphColumn::Date),
            (CommitGraphTooltipColumn::Author, CommitGraphColumn::Author),
            (CommitGraphTooltipColumn::Commit, CommitGraphColumn::Commit),
        ];
        for rem_size in [px(12.0), px(20.0)] {
            window.set_rem_size(rem_size);
            let widths = [48.0, 120.0, 32.0, 32.0, 32.0, 32.0];
            let metadata = RefSlotMetadata::default();
            let prepared = fitted_commit_text(
                &commit,
                &metadata,
                widths,
                rem_size,
                ThemeColor::default().foreground,
                ThemeColor::default(),
                false,
                false,
                1.0,
                false,
                false,
                "",
                githunk_git_core::SearchOptions::default(),
                window,
            );
            let ref_slot = prepared.refs.as_ref().unwrap();
            let expected_ref = column_text_width(widths, CommitGraphColumn::Ref, rem_size);
            assert_eq!(ref_slot.outer_max_width, expected_ref);
            assert!(ref_slot.total_inner_width <= expected_ref);
            assert!(ref_slot.label.line.width <= expected_ref);
            assert!(ref_slot.label.truncated);
            assert_eq!(
                prepared.tooltip_text(CommitGraphTooltipColumn::Ref),
                Some(commit.refs[0].as_str())
            );
            for (tooltip_column, graph_column) in &columns[1..] {
                let fitted = match tooltip_column {
                    CommitGraphTooltipColumn::Subject => &prepared.subject,
                    CommitGraphTooltipColumn::Date => &prepared.date,
                    CommitGraphTooltipColumn::Author => &prepared.author,
                    CommitGraphTooltipColumn::Commit => &prepared.commit,
                    CommitGraphTooltipColumn::Ref => unreachable!(),
                };
                let expected = column_text_width(widths, *graph_column, rem_size);
                assert_eq!(fitted.max_width, expected, "{tooltip_column:?}");
                assert!(fitted.line.width <= expected, "{tooltip_column:?}");
                assert!(fitted.truncated, "{tooltip_column:?}");
                assert_eq!(fitted.tooltip_text(), Some(fitted.text.as_str()));
            }
        }

        let run = TextRun {
            len: "中英混合 👩‍💻 café".len(),
            font: gpui_kit::Font {
                weight: gpui_kit::FontWeight::MEDIUM,
                ..Default::default()
            },
            color: ThemeColor::default().foreground,
            ..Default::default()
        };
        let max_width = shape_text(window, "中…", px(14.0)).width;
        let prefix = fit_utf8_prefix("中英混合 👩‍💻 café", max_width, px(14.0), &run, window);
        if let Some(line) = prefix {
            assert!(line.width <= max_width);
            assert!(line.text.ends_with('…'));
        }
        assert!(
            fit_utf8_prefix(
                "中英混合 👩‍💻 café",
                shape_text(window, "…", px(14.0)).width - px(0.01),
                px(14.0),
                &run,
                window,
            )
            .is_none()
        );
    });
}

#[test]
fn visible_rows_include_partial_edges_and_clamp_to_history() {
    let viewport_height = px(72.0);
    let row_height = px(36.0);

    assert_eq!(
        visible_row_range(px(0.0), viewport_height, row_height, 4),
        0..2
    );
    assert_eq!(
        visible_row_range(px(18.0), viewport_height, row_height, 4),
        0..3
    );
    assert_eq!(
        visible_row_range(px(72.0), viewport_height, row_height, 4),
        2..4
    );
    assert_eq!(
        visible_row_range(px(144.0), viewport_height, row_height, 4),
        4..4
    );
    assert_eq!(
        visible_row_range(px(-18.0), viewport_height, row_height, 4),
        0..2
    );
    assert_eq!(visible_row_range(px(0.0), px(0.0), row_height, 4), 0..0);
    assert_eq!(
        visible_row_range(px(0.0), viewport_height, px(0.0), 4),
        0..0
    );
    assert_eq!(
        visible_row_range(px(0.0), viewport_height, row_height, 0),
        0..0
    );
}

#[test]
fn horizontal_scroll_indicator_stays_inside_the_graph_viewport() {
    assert_eq!(
        horizontal_scroll_indicator_geometry(px(120.0), px(120.0), px(-40.0)),
        (px(0.0), px(120.0))
    );
    assert_eq!(
        horizontal_scroll_indicator_geometry(px(120.0), px(240.0), px(0.0)),
        (px(0.0), px(60.0))
    );
    assert_eq!(
        horizontal_scroll_indicator_geometry(px(120.0), px(240.0), px(-120.0)),
        (px(60.0), px(60.0))
    );
}

#[test]
fn graph_scrolling_matches_the_vertical_owner_direction_and_clamps() {
    assert_eq!(
        scrolled_graph_offset(px(-40.0), px(15.0), px(100.0)),
        px(-25.0)
    );
    assert_eq!(
        scrolled_graph_offset(px(-40.0), px(-80.0), px(100.0)),
        px(-100.0)
    );
    assert_eq!(
        scrolled_graph_offset(px(-10.0), px(30.0), px(100.0)),
        px(0.0)
    );
    assert_eq!(
        scrolled_graph_offset(px(-10.0), px(-30.0), px(0.0)),
        px(0.0)
    );
}

#[gpui_kit::test]
fn fixed_canvas_paints_visible_rows_once_at_top_middle_bottom_and_beyond_a_viewport(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (app, cx) = mount_graph(cx);
    let (row_height, viewport, table_width) = cx.read(|cx| {
        let app = app.read(cx);
        let viewport = app.graph_ui.commit_graph_scroll.bounds();
        let widths = resolved_column_widths(
            app.graph_ui.commit_graph_column_widths,
            available_table_width(f32::from(viewport.size.width)),
        );
        (
            px(app.graph_ui.commit_graph_row_height),
            viewport,
            table_right_from_widths(widths),
        )
    });
    let max_offset = row_height * 80.0 - viewport.size.height;
    assert!(max_offset > viewport.size.height * 2.0);
    let offsets = [
        px(0.0),
        max_offset / 2.0,
        max_offset,
        viewport.size.height * 1.5 + row_height / 2.0,
    ];

    for offset in offsets {
        app.update(cx, |app, cx| {
            app.graph_ui
                .commit_graph_scroll
                .set_offset(point(px(0.0), -offset));
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
            let canvas = window.find("commit-history-canvas").bounds();
            let scroll = window.find("commit-history-scroll").bounds();
            let content = window.find("commit-history-content").bounds();
            assert_eq!(canvas, scroll);
            assert_eq!(content.origin.y, scroll.origin.y - offset);
            assert_eq!(content.size.height, row_height * 80.0);
            let visible = visible_row_range(offset, canvas.size.height, row_height, 80);
            let expected: Vec<_> = visible
                .clone()
                .map(|index| {
                    history_row_bounds(canvas, index, row_height, offset)
                        .origin
                        .y
                        + px(1.0)
                })
                .collect();
            let scale = window.scale_factor();
            let near = |actual: gpui_kit::ScaledPixels, expected: gpui_kit::Pixels| {
                (actual.as_f32() - f32::from(expected) * scale).abs() < 0.01
            };
            let row_quads: Vec<_> = window
                .painted_quads()
                .into_iter()
                .filter(|quad| {
                    near(quad.bounds.origin.x, canvas.left() + px(4.0))
                        && near(quad.bounds.size.height, row_height - px(2.0))
                        && quad.content_mask.bounds.size.width.as_f32()
                            > quad.bounds.size.width.as_f32() / 2.0
                        && quad.content_mask.bounds.size.height.as_f32() > 2.0
                })
                .collect();
            assert_eq!(row_quads.len(), expected.len(), "offset {offset:?}");
            for (quad, expected_y) in row_quads.iter().zip(expected) {
                assert!(near(quad.bounds.origin.y, expected_y));
                assert!(near(quad.bounds.size.width, table_width - px(8.0)));
                assert!(
                    quad.content_mask.bounds.size.width.as_f32() > 0.0
                        && quad.content_mask.bounds.size.height.as_f32() > 0.0
                );
            }
            assert!(
                row_quads
                    .iter()
                    .all(|quad| quad.content_mask.bounds.size.width.as_f32() > 0.0)
            );
        });
    }
}

#[gpui_kit::test]
fn fixed_canvas_keeps_click_hover_wheel_and_context_menu_on_the_scroll_owner(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (app, cx) = mount_graph(cx);
    let (row_height, viewport) = cx.read(|cx| {
        let app = app.read(cx);
        (
            px(app.graph_ui.commit_graph_row_height),
            app.graph_ui.commit_graph_scroll.bounds(),
        )
    });
    cx.update(|window, cx| {
        window.click_at(
            "commit-history-scroll",
            point(px(20.0), row_height / 2.0),
            cx,
        );
    });
    cx.run_until_parked();
    assert_eq!(
        cx.read(|cx| {
            app.read(cx)
                .active_tab()
                .and_then(|tab| tab.read(cx).selected_commit())
        }),
        Some([0; 20])
    );

    cx.update(|window, cx| window.hover("commit-history-scroll", cx));
    let hovered_index = cx.read(|cx| {
        let app = app.read(cx);
        let viewport = app.graph_ui.commit_graph_scroll.bounds();
        let offset = f32::from((-app.graph_ui.commit_graph_scroll.offset().y).max(px(0.0)));
        commit_at_position(
            viewport.center(),
            viewport,
            offset,
            px(app.graph_ui.commit_graph_row_height),
            80,
        )
        .expect("viewport center is over a commit")
    });
    let hover_y = viewport.top() + row_height * hovered_index as f32
        - px(f32::from(
            (-cx.read(|cx| app.read(cx).graph_ui.commit_graph_scroll.offset().y)).max(px(0.0)),
        ))
        + px(1.0);
    let hover_color = cx.read(|cx| cx.theme().colors.list_hover.opacity(0.45));
    assert!(cx.update(|window, _| {
        let scale = window.scale_factor();
        window.painted_quads().into_iter().any(|quad| {
            (quad.bounds.origin.y.as_f32() - f32::from(hover_y) * scale).abs() < 0.01
                && quad.background == fill(window.bounds(), hover_color).background
        })
    }));

    cx.update(|window, cx| {
        window.scroll(
            "commit-history-scroll",
            gpui_kit::ScrollDelta::Pixels(point(px(0.0), -row_height)),
            cx,
        );
    });
    assert_eq!(
        cx.read(|cx| app.read(cx).graph_ui.commit_graph_scroll.offset().y),
        -row_height
    );
    assert_eq!(
        cx.update(|window, _| {
            (
                window.find("commit-history-canvas").bounds(),
                window.find("commit-history-scroll").bounds(),
            )
        }),
        (viewport, viewport)
    );
    cx.update(|window, cx| {
        window.click_with_options(
            "commit-history-scroll",
            gpui_kit::test::ClickOptions::new()
                .with_offset(point(px(20.0), row_height * 1.5))
                .with_button(gpui_kit::MouseButton::Right),
            cx,
        );
    });
    assert!(cx.update(|window, _| window.try_find("popup-menu").is_some()));
    assert_eq!(
        cx.read(|cx| {
            app.read(cx)
                .active_tab()
                .and_then(|tab| tab.read(cx).selected_commit())
        }),
        Some([0; 20])
    );
}

#[gpui_kit::test]
fn overflowing_tooltip_trigger_tracks_its_row_and_disappears_when_text_fits(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (app, cx) = mount_graph(cx);
    app.update(cx, |app, cx| {
        app.graph_ui.commit_graph_column_widths = [176.0, 120.0, 120.0, 80.0, 100.0, 52.0];
        cx.notify();
    });
    cx.run_until_parked();
    let (row_height, viewport) = cx.read(|cx| {
        let app = app.read(cx);
        (
            px(app.graph_ui.commit_graph_row_height),
            app.graph_ui.commit_graph_scroll.bounds(),
        )
    });
    let widths = [176.0, 120.0, 120.0, 80.0, 100.0, 52.0];
    let subject_offset = point(
        column_text_left(viewport, widths, CommitGraphColumn::Description) - viewport.left()
            + px(10.0),
        row_height / 2.0,
    );
    let first_id = concat!(
        "commit-graph-text-tooltip:1:",
        "[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]",
        ":subject"
    );
    cx.update(|window, cx| {
        window.click_at("commit-history-scroll", subject_offset, cx);
    });
    let first_bounds = cx.update(|window, _| window.find(first_id).bounds());
    assert_eq!(
        first_bounds,
        tooltip_target_bounds(
            viewport,
            0,
            row_height,
            widths,
            CommitGraphTooltipColumn::Subject,
            px(0.0),
            px(16.0),
        )
    );
    assert_tooltip_popup_uses_trigger_bounds(cx, first_bounds);

    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::ScrollEvent {
                position: first_bounds.center(),
                delta: gpui_kit::ScrollDelta::Pixels(point(px(0.0), -row_height)),
                modifiers: window.modifiers(),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            gpui_kit::MouseMoveEvent {
                position: first_bounds.center(),
                pressed_button: None,
                modifiers: window.modifiers(),
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    });
    let second_id = concat!(
        "commit-graph-text-tooltip:1:",
        "[1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]",
        ":subject"
    );
    let second_bounds = cx.update(|window, _| window.find(second_id).bounds());
    assert_eq!(
        second_bounds,
        tooltip_target_bounds(
            viewport,
            1,
            row_height,
            widths,
            CommitGraphTooltipColumn::Subject,
            row_height,
            px(16.0),
        )
    );
    assert_tooltip_popup_uses_trigger_bounds(cx, second_bounds);

    app.update(cx, |app, cx| {
        app.graph_ui.commit_graph_column_widths = [176.0, 120.0, 2000.0, 80.0, 100.0, 52.0];
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.click_at(
            "commit-history-scroll",
            point(px(330.0), row_height / 2.0),
            cx,
        );
    });
    assert!(cx.update(|window, _| window.try_find(second_id).is_none()));
    assert!(cx.update(|window, _| window.try_find("commit-graph-text-tooltip-popup").is_none()));
}

#[gpui_kit::test]
fn overflowing_tooltips_anchor_all_five_columns_to_their_trigger_bounds(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (app, cx) = mount_graph(cx);
    let widths = [96.0, 120.0, 120.0, 64.0, 80.0, 48.0];
    app.update(cx, |app, cx| {
        app.graph_ui.commit_graph_column_widths = widths;
        cx.notify();
    });
    cx.run_until_parked();
    let rem_size = cx.update(|window, _| window.rem_size());
    let (row_height, viewport) = cx.read(|cx| {
        let app = app.read(cx);
        (
            px(app.graph_ui.commit_graph_row_height),
            app.graph_ui.commit_graph_scroll.bounds(),
        )
    });
    let columns = [
        CommitGraphTooltipColumn::Ref,
        CommitGraphTooltipColumn::Subject,
        CommitGraphTooltipColumn::Date,
        CommitGraphTooltipColumn::Author,
        CommitGraphTooltipColumn::Commit,
    ];

    for column in columns {
        let expected =
            tooltip_target_bounds(viewport, 0, row_height, widths, column, px(0.0), rem_size);
        move_graph_pointer(cx, expected.center());
        let trigger =
            cx.update(|window, _| window.find(graph_tooltip_trigger_id(0, column)).bounds());
        assert_eq!(trigger, expected, "{column:?}");
        let popup = assert_tooltip_popup_uses_trigger_bounds(cx, trigger);
        assert!(popup.size.width <= viewport.size.width - rems(2.0).to_pixels(rem_size));
    }

    let commit_bounds = tooltip_target_bounds(
        viewport,
        0,
        row_height,
        widths,
        CommitGraphTooltipColumn::Commit,
        px(0.0),
        rem_size,
    );
    cx.update(|window, cx| {
        window.click_at(
            "commit-history-scroll",
            commit_bounds.center() - viewport.origin,
            cx,
        );
    });
    assert_eq!(
        cx.read(|cx| {
            app.read(cx)
                .active_tab()
                .and_then(|tab| tab.read(cx).selected_commit())
        }),
        Some([0; 20])
    );
}

#[gpui_kit::test]
fn overflowing_tooltip_is_height_constrained_and_scrollable_in_a_small_viewport(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (app, cx) = mount_graph(cx);
    let window_handle = cx.windows()[0];
    cx.simulate_window_resize(window_handle, size(px(960.0), px(320.0)));
    cx.run_until_parked();

    let subject = format!(
        "{} complete-subject-tail",
        "Long tooltip subject that must remain complete ".repeat(400)
    );
    let widths = [96.0, 120.0, 120.0, 64.0, 80.0, 48.0];
    app.update(cx, |app, cx| {
        app.graph_ui.commit_graph_column_widths = widths;
        let tab = app
            .active_tab()
            .expect("graph test has an active repository");
        tab.update(cx, |tab, cx| {
            let mut history = (**tab.history().expect("graph history is loaded")).clone();
            history.commits[0].subject = subject.clone().into();
            let layout = (**tab.graph_layout().expect("graph layout is loaded")).clone();
            tab.apply_history(history, layout);
            cx.notify();
        });
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.render_frame(cx));

    let (row_height, viewport) = cx.read(|cx| {
        let app = app.read(cx);
        (
            px(app.graph_ui.commit_graph_row_height),
            app.graph_ui.commit_graph_scroll.bounds(),
        )
    });
    let (rem_size, window_viewport_height) =
        cx.update(|window, _| (window.rem_size(), window.viewport_size().height));
    let trigger = tooltip_target_bounds(
        viewport,
        0,
        row_height,
        widths,
        CommitGraphTooltipColumn::Subject,
        px(0.0),
        rem_size,
    );
    move_graph_pointer(cx, trigger.center());

    let (popup, content, label) = cx.update(|window, _| {
        (
            window.find("commit-graph-text-tooltip-popup").bounds(),
            window.find("commit-graph-text-tooltip-content").bounds(),
            window
                .find("commit-graph-text-tooltip-popup")
                .label()
                .map(str::to_owned),
        )
    });
    assert_eq!(label.as_deref(), Some(subject.as_str()));
    let gutter = rems(1.0).to_pixels(rem_size);
    let max_height = px(
        (f32::from(viewport.size.height).min(f32::from(window_viewport_height))
            - f32::from(gutter) * 2.0)
            .max(0.0),
    );
    assert!(popup.size.height <= max_height);
    assert!(content.size.height > popup.size.height);
    assert_tooltip_popup_uses_trigger_bounds(cx, trigger);

    // Scroll where the popup extends past the graph body, so only the tooltip consumes it.
    let scroll_position = point(popup.right() - px(4.0), popup.center().y);
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::ScrollEvent {
                position: scroll_position,
                delta: gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-80.0))),
                modifiers: window.modifiers(),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            gpui_kit::MouseMoveEvent {
                position: trigger.center(),
                pressed_button: None,
                modifiers: window.modifiers(),
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    });
    let (scrolled_popup, scrolled_content, scrolled_label) = cx.update(|window, _| {
        (
            window.find("commit-graph-text-tooltip-popup").bounds(),
            window.find("commit-graph-text-tooltip-content").bounds(),
            window
                .find("commit-graph-text-tooltip-popup")
                .label()
                .map(str::to_owned),
        )
    });
    assert_eq!(scrolled_popup, popup);
    assert!(scrolled_content.top() < content.top());
    assert!(scrolled_content.bottom() > scrolled_popup.bottom());
    assert_eq!(scrolled_label.as_deref(), Some(subject.as_str()));
    assert_tooltip_popup_uses_trigger_bounds(cx, trigger);
}

#[gpui_kit::test]
fn overflowing_tooltip_anchor_tracks_column_width_rem_and_hover_changes(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (app, cx) = mount_graph(cx);
    let widths = [176.0, 120.0, 120.0, 80.0, 100.0, 48.0];
    app.update(cx, |app, cx| {
        app.graph_ui.commit_graph_column_widths = widths;
        cx.notify();
    });
    cx.run_until_parked();
    let rem_size = cx.update(|window, _| window.rem_size());
    let (row_height, viewport) = cx.read(|cx| {
        let app = app.read(cx);
        (
            px(app.graph_ui.commit_graph_row_height),
            app.graph_ui.commit_graph_scroll.bounds(),
        )
    });
    let pointer = point(
        column_text_left(viewport, widths, CommitGraphColumn::Commit) + px(10.0),
        viewport.center().y,
    );
    let index = commit_at_position(pointer, viewport, 0.0, row_height, 80).unwrap();
    move_graph_pointer(cx, pointer);
    let first_trigger = cx.update(|window, _| {
        window
            .find(graph_tooltip_trigger_id(
                index,
                CommitGraphTooltipColumn::Commit,
            ))
            .bounds()
    });
    assert_tooltip_popup_uses_trigger_bounds(cx, first_trigger);

    let expanded_widths = [176.0, 120.0, 120.0, 80.0, 100.0, 52.0];
    app.update(cx, |app, cx| {
        app.graph_ui.commit_graph_column_widths = expanded_widths;
        cx.notify();
    });
    cx.run_until_parked();
    let expanded_trigger = cx.update(|window, _| {
        window
            .find(graph_tooltip_trigger_id(
                index,
                CommitGraphTooltipColumn::Commit,
            ))
            .bounds()
    });
    assert_eq!(
        expanded_trigger,
        tooltip_target_bounds(
            viewport,
            index,
            row_height,
            expanded_widths,
            CommitGraphTooltipColumn::Commit,
            px(0.0),
            rem_size,
        )
    );
    assert_ne!(expanded_trigger.size.width, first_trigger.size.width);
    assert_tooltip_popup_uses_trigger_bounds(cx, expanded_trigger);

    cx.update(|window, cx| {
        window.set_rem_size(px(20.0));
        window.render_frame(cx);
    });
    cx.run_until_parked();
    let new_rem_size = cx.update(|window, _| window.rem_size());
    let (new_row_height, new_viewport) = cx.read(|cx| {
        let app = app.read(cx);
        (
            px(app.graph_ui.commit_graph_row_height),
            app.graph_ui.commit_graph_scroll.bounds(),
        )
    });
    let new_pointer = point(
        column_text_left(new_viewport, expanded_widths, CommitGraphColumn::Commit) + px(10.0),
        pointer.y,
    );
    let new_index = commit_at_position(new_pointer, new_viewport, 0.0, new_row_height, 80)
        .expect("pointer remains over the commit graph after rem changes");
    move_graph_pointer(cx, new_pointer);
    let rem_trigger = cx.update(|window, _| {
        window
            .find(graph_tooltip_trigger_id(
                new_index,
                CommitGraphTooltipColumn::Commit,
            ))
            .bounds()
    });
    assert_eq!(
        rem_trigger,
        tooltip_target_bounds(
            new_viewport,
            new_index,
            new_row_height,
            expanded_widths,
            CommitGraphTooltipColumn::Commit,
            px(0.0),
            new_rem_size,
        )
    );
    assert_ne!(rem_trigger.size.height, expanded_trigger.size.height);
    assert_tooltip_popup_uses_trigger_bounds(cx, rem_trigger);

    cx.update(|window, cx| window.hover("commit-graph-column-header", cx));
    cx.run_until_parked();
    assert!(cx.update(|window, _| window.try_find("commit-graph-text-tooltip-popup").is_none()));
}

#[test]
fn graph_bottom_keeps_the_last_row_flush_with_the_viewport() {
    let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(400.0), px(100.0)));
    let row_height = px(36.0);
    let content_height = row_height * 4.0;
    let max_offset = content_height - viewport.size.height;
    let offset = scrolled_graph_offset(px(0.0), px(-1000.0), max_offset);
    assert_eq!(offset, px(-44.0));
    assert_eq!(
        visible_row_range(-offset, viewport.size.height, row_height, 4),
        1..4
    );

    let last_row = history_row_bounds(viewport, 3, row_height, -offset);
    assert_eq!(last_row.bottom(), viewport.bottom());
    let first_row = history_row_bounds(viewport, 1, row_height, -offset);
    assert_eq!(first_row.top(), viewport.top() - px(8.0));
}

#[test]
fn comparison_prefixes_are_not_part_of_the_description() {
    assert_eq!(display_subject("A: first side"), "first side");
    assert_eq!(display_subject("B: second side"), "second side");
    assert_eq!(display_subject("[A] first side"), "first side");
    assert_eq!(display_subject("Add graph lanes"), "Add graph lanes");
    assert_eq!(
        display_subject("A legitimate subject"),
        "A legitimate subject"
    );
}

#[test]
fn table_geometry_fills_the_viewport_without_reserving_an_overlay_scrollbar() {
    let viewport_width = 1000.0;
    let widths =
        resolved_column_widths(DEFAULT_COLUMN_WIDTHS, available_table_width(viewport_width));
    let table_right = table_right_from_widths(widths);

    assert_eq!(widths.iter().sum::<f32>(), 940.0);
    assert_eq!(f32::from(table_right), viewport_width);
}

#[test]
fn partial_first_row_graph_mask_is_clipped_to_the_body_viewport() {
    let viewport = Bounds::new(point(px(100.0), px(50.0)), size(px(400.0), px(72.0)));
    let row = Bounds::new(point(px(100.0), px(32.0)), size(px(400.0), px(36.0)));
    let mask = graph_row_mask(viewport, row, px(288.0), px(120.0));

    assert_eq!(
        mask.bounds,
        Bounds::new(point(px(288.0), px(50.0)), size(px(120.0), px(18.0)))
    );
}

#[test]
fn automatic_description_recomputes_with_the_available_width() {
    let widths = resolved_column_widths(DEFAULT_COLUMN_WIDTHS, 1000.0);
    assert_eq!(widths[CommitGraphColumn::Description.index()], 280.0);
    assert_eq!(widths.iter().sum::<f32>(), 1000.0);

    let shrunk = resolved_column_widths(DEFAULT_COLUMN_WIDTHS, 860.0);
    assert_eq!(shrunk[CommitGraphColumn::Description.index()], 140.0);
    assert_eq!(shrunk.iter().sum::<f32>(), 860.0);
}

#[test]
fn manual_description_keeps_its_width_until_the_table_must_shrink() {
    let manual = [176.0, 120.0, 500.0, 80.0, 100.0, 52.0];
    assert_eq!(resolved_column_widths(manual, 1100.0), manual);

    let shrunk = resolved_column_widths(manual, 800.0);
    assert_eq!(shrunk[CommitGraphColumn::Description.index()], 272.0);
    assert_eq!(shrunk.iter().sum::<f32>(), 800.0);
}

#[test]
fn narrow_viewports_keep_minimum_widths_and_overflow() {
    let widths = resolved_column_widths(DEFAULT_COLUMN_WIDTHS, 400.0);
    assert_eq!(widths[CommitGraphColumn::Description.index()], 120.0);
    assert_eq!(
        widths,
        [
            CommitGraphColumn::Ref.min_width(),
            CommitGraphColumn::Graph.min_width(),
            CommitGraphColumn::Description.min_width(),
            CommitGraphColumn::Date.min_width(),
            CommitGraphColumn::Author.min_width(),
            CommitGraphColumn::Commit.min_width(),
        ]
    );
    assert_eq!(resolved_column_widths(widths, f32::NEG_INFINITY), widths);
}

#[test]
fn wide_graph_column_shrinks_when_viewport_narrows_so_hash_stays_visible() {
    let wide = [160.0, 700.0, 0.0, 112.0, 120.0, 76.0];
    let narrowed = resolved_column_widths(wide, 820.0);
    assert_eq!(narrowed.iter().sum::<f32>(), 820.0);
    assert_eq!(
        narrowed[CommitGraphColumn::Commit.index()],
        wide[CommitGraphColumn::Commit.index()]
    );
    assert!(narrowed[CommitGraphColumn::Graph.index()] < wide[CommitGraphColumn::Graph.index()]);
    assert!(narrowed[CommitGraphColumn::Graph.index()] >= CommitGraphColumn::Graph.min_width());
}

#[test]
fn resizing_a_column_preserves_the_automatic_description_marker() {
    for column in [CommitGraphColumn::Ref, CommitGraphColumn::Graph] {
        let resized = resize_column_widths(DEFAULT_COLUMN_WIDTHS, column, 40.0, 900.0);
        assert_eq!(
            resized[column.index()],
            DEFAULT_COLUMN_WIDTHS[column.index()] + 40.0
        );
        assert_eq!(resized[CommitGraphColumn::Description.index()], 0.0);
        assert_eq!(
            resolved_column_widths(resized, 900.0).iter().sum::<f32>(),
            900.0
        );
    }
}

#[test]
fn resetting_a_column_preserves_the_automatic_description_marker() {
    let resized = resize_column_widths(DEFAULT_COLUMN_WIDTHS, CommitGraphColumn::Ref, 40.0, 900.0);
    let reset = reset_column_widths(resized, CommitGraphColumn::Ref, 900.0);
    assert_eq!(reset, DEFAULT_COLUMN_WIDTHS);
    assert_eq!(
        resolved_column_widths(reset, 900.0).iter().sum::<f32>(),
        900.0
    );
}

#[test]
fn refs_header_and_tags_share_the_same_rem_inset() {
    for rem_size in [16.0, 20.0] {
        let inset = refs_inset(px(rem_size));
        assert_eq!(inset, px(rem_size * 0.75));
        assert_eq!(rems(REFS_INSET_REMS).to_pixels(px(rem_size)), inset);
    }
}

#[gpui_kit::test]
fn narrow_commit_header_stays_inside_the_body_text_inset(cx: &mut gpui_kit::TestAppContext) {
    let (app, cx) = mount_graph(cx);
    let widths = [96.0, 120.0, 120.0, 64.0, 80.0, 48.0];
    app.update(cx, |app, cx| {
        app.graph_ui.commit_graph_column_widths = widths;
        cx.notify();
    });
    cx.run_until_parked();

    for rem_size in [px(16.0), px(20.0)] {
        cx.update(|window, cx| {
            window.set_rem_size(rem_size);
            window.render_frame(cx);
        });
        cx.run_until_parked();
        let (header, label, actual_rem) = cx.update(|window, _| {
            (
                window.find("commit-graph-column-header").bounds(),
                window.find("commit-graph-commit-header-label").bounds(),
                window.rem_size(),
            )
        });
        assert_eq!(actual_rem, rem_size);
        assert_eq!(
            label.size.width,
            column_text_width(widths, CommitGraphColumn::Commit, actual_rem)
        );
        assert_eq!(
            label.right(),
            header.left() + table_right_from_widths(widths) - refs_inset(actual_rem)
        );
    }
}

#[gpui_kit::test]
fn graph_lanes_stay_inside_the_body_and_never_repaint_the_column_header(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (app, cx) = mount_graph(cx);
    let (row_height, viewport, graph_offset, graph_width) = cx.read(|cx| {
        let app = app.read(cx);
        let viewport = app.graph_ui.commit_graph_scroll.bounds();
        let widths = resolved_column_widths(
            app.graph_ui.commit_graph_column_widths,
            available_table_width(f32::from(viewport.size.width)),
        );
        (
            px(app.graph_ui.commit_graph_row_height),
            viewport,
            px(widths[CommitGraphColumn::Ref.index()] + COLUMN_GAP),
            px(widths[CommitGraphColumn::Graph.index()]),
        )
    });
    let max_offset = row_height * 80.0 - viewport.size.height;
    let mut header_quads: Option<Vec<_>> = None;

    for offset in [px(0.0), row_height / 2.0, max_offset] {
        app.update(cx, |app, cx| {
            app.graph_ui
                .commit_graph_scroll
                .set_offset(point(px(0.0), -offset));
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
            let header = window.find("commit-graph-column-header").bounds();
            let body = window.find("commit-graph-body").bounds();
            let canvas = window.find("commit-history-canvas").bounds();
            assert!(window.try_find("commit-graph-header-lanes").is_none());
            assert_eq!(header.bottom(), body.top());
            assert_eq!(canvas, body);
            assert_eq!(canvas, window.find("commit-history-scroll").bounds());

            let quads = window.painted_quads();
            let scale = window.scale_factor();
            let to_pixels = |bounds: Bounds<gpui_kit::ScaledPixels>| {
                Bounds::new(
                    point(
                        px(bounds.origin.x.as_f32() / scale),
                        px(bounds.origin.y.as_f32() / scale),
                    ),
                    size(
                        px(bounds.size.width.as_f32() / scale),
                        px(bounds.size.height.as_f32() / scale),
                    ),
                )
            };
            let current_header_quads: Vec<_> = quads
                .iter()
                .filter(|quad| {
                    let overlap = header.intersect(&to_pixels(quad.content_mask.bounds));
                    overlap.size.width > px(0.0) && overlap.size.height > px(0.0)
                })
                .map(|quad| (quad.bounds, quad.background))
                .collect();
            if let Some(expected) = &header_quads {
                assert_eq!(&current_header_quads, expected, "offset {offset:?}");
            } else {
                header_quads = Some(current_header_quads);
            }

            let graph_left = canvas.left() + graph_offset;
            let graph_cell = Bounds::new(
                point(graph_left, canvas.top()),
                size(graph_width, canvas.size.height),
            );
            let lane_quads: Vec<_> = quads
                .iter()
                .filter(|quad| {
                    let mask = to_pixels(quad.content_mask.bounds);
                    mask.size.width <= graph_width && graph_cell.intersect(&mask) == mask
                })
                .collect();
            assert!(!lane_quads.is_empty(), "offset {offset:?}");
            for quad in lane_quads {
                let mask = to_pixels(quad.content_mask.bounds);
                assert_eq!(canvas.intersect(&mask), mask, "offset {offset:?}");
                let header_overlap = header.intersect(&mask);
                assert!(
                    header_overlap.size.width == px(0.0) || header_overlap.size.height == px(0.0),
                    "offset {offset:?}"
                );
            }
        });
    }
}

#[test]
fn resizing_handles_viewports_smaller_than_the_minimum_table_width() {
    let widths = [176.0, 120.0, 300.0, 80.0, 100.0, 52.0];

    for available_width in [f32::NEG_INFINITY, -100.0, 0.0, 400.0] {
        for delta in [-1000.0, 1000.0] {
            let resized =
                resize_column_widths(widths, CommitGraphColumn::Commit, delta, available_width);
            assert_eq!(
                resized[CommitGraphColumn::Commit.index()],
                CommitGraphColumn::Commit.min_width()
            );
            assert_eq!(
                resized[..CommitGraphColumn::Commit.index()],
                [96.0, 120.0, 120.0, 64.0, 80.0]
            );
        }
    }
}

#[test]
fn resizing_the_last_column_respects_both_viewport_and_column_limits() {
    let widths = [176.0, 120.0, 300.0, 80.0, 100.0, 52.0];
    let expanded = resize_column_widths(widths, CommitGraphColumn::Commit, 1000.0, 900.0);
    let viewport_limited = resize_column_widths(widths, CommitGraphColumn::Commit, 1000.0, 880.0);
    let shrunk = resize_column_widths(widths, CommitGraphColumn::Commit, -1000.0, 900.0);

    assert_eq!(expanded[CommitGraphColumn::Commit.index()], 120.0);
    assert_eq!(expanded.iter().sum::<f32>(), 896.0);
    assert_eq!(viewport_limited[CommitGraphColumn::Commit.index()], 104.0);
    assert_eq!(viewport_limited.iter().sum::<f32>(), 880.0);
    assert_eq!(shrunk[CommitGraphColumn::Commit.index()], 48.0);
    assert_eq!(shrunk.iter().sum::<f32>(), 824.0);
}

#[test]
fn frame_dates_reuse_formatted_text_for_repeated_values() {
    rust_i18n::set_locale("en");
    let first_date = String::from("2026-12-12T12:00:00Z");
    let second_date = String::from("2026-12-13T12:00:00Z");
    let mut dates = FrameDates::default();

    let first = dates.get(&first_date);
    assert_eq!(first, "2026-12-12 12:00:00");
    let first_ptr = first as *const str;
    let repeated = dates.get(&first_date) as *const str;
    let second = dates.get(&second_date);
    assert_eq!(second, "2026-12-13 12:00:00");
    let later_same_day = dates.get("2026-12-12T23:59:59Z");
    assert_eq!(later_same_day, "2026-12-12 23:59:59");

    assert_eq!(first_ptr, repeated);
    assert_ne!(first_ptr, later_same_day as *const str);
    assert_eq!(dates.entries.len(), 3);
}

#[test]
fn short_oids_match_the_full_hex_encoder_without_allocating() {
    let mut oid = [0; 20];
    for (index, byte) in oid.iter_mut().enumerate() {
        *byte = index as u8;
    }
    let mut buffer = [0; 7];
    assert_eq!(short_oid_text(&oid, &mut buffer), "0001020");
    assert_eq!(
        short_oid_text(&oid, &mut buffer),
        &githunk_git_core::oid_hex(&oid)[..7]
    );

    let oid = [0xab; 20];
    assert_eq!(short_oid_text(&oid, &mut buffer), "abababa");
    assert_eq!(
        short_oid_text(&oid, &mut buffer),
        &githunk_git_core::oid_hex(&oid)[..7]
    );
}

#[test]
fn curve_buffers_reuse_their_storage_between_rows() {
    let metrics = GraphMetrics::new(px(36.0), px(18.0));
    let mut curves = CurveBuffers::new(2);
    assert!(curves.paths.is_empty());

    push_incoming_bend(
        &mut curves,
        1,
        px(0.0),
        px(18.0),
        px(0.0),
        px(18.0),
        metrics,
    );

    let capacity = curves.paths.capacity();
    assert_eq!(curves.paths.len(), 2);
    assert!(curves.path_mut(1).take().is_some());
    assert!(curves.path_mut(1).is_none());
    assert_eq!(curves.paths.capacity(), capacity);
}

#[test]
fn date_formatting_handles_boundaries_without_slicing_inside_utf8() {
    rust_i18n::set_locale("en");
    for value in [
        "",
        "2024",
        "2026-12-1",
        "not-a-date",
        "2026-13-01",
        "2026-12-xé",
    ] {
        assert_eq!(format_date(value), value);
    }
    assert_eq!(format_date("2026-12-12"), "2026-12-12");
    assert_eq!(format_date("2026-12-31T23:59:59Z"), "2026-12-31 23:59:59");
    assert_eq!(
        format_date("2026-12-12T16:53:06+09:00"),
        "2026-12-12 16:53:06"
    );

    for index in 0..12 {
        let value = format!("2027-{:02}-02T09:08:07Z", index + 1);
        assert_eq!(
            format_date(&value),
            format!("2027-{:02}-02 09:08:07", index + 1)
        );
    }
}

#[test]
fn resizing_moves_only_the_adjacent_column() {
    let widths = resize_column_widths(
        [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
        CommitGraphColumn::Date,
        24.0,
        900.0,
    );
    assert_eq!(widths, [176.0, 120.0, 300.0, 100.0, 80.0, 52.0]);
}

#[test]
fn double_click_reset_restores_the_column_and_compensates_its_neighbor() {
    let base = [160.0, 200.0, 300.0, 164.0, 120.0, 76.0];
    let widths = resize_column_widths(base, CommitGraphColumn::Date, 24.0, 1020.0);
    assert_eq!(
        reset_column_widths(widths, CommitGraphColumn::Date, 1020.0),
        base
    );

    let widths = resize_column_widths(base, CommitGraphColumn::Commit, 28.0, 1020.0);
    assert_eq!(
        reset_column_widths(widths, CommitGraphColumn::Commit, 1020.0),
        base
    );
}

#[test]
fn double_click_reset_restores_automatic_description_width() {
    let widths = resize_column_widths(
        DEFAULT_COLUMN_WIDTHS,
        CommitGraphColumn::Description,
        180.0,
        900.0,
    );
    assert_eq!(
        reset_column_widths(widths, CommitGraphColumn::Description, 900.0),
        [160.0, 200.0, 0.0, 64.0, 120.0, 76.0]
    );
}

#[test]
fn resizing_clamps_both_columns_to_their_limits() {
    let widths = resize_column_widths(
        [176.0, 120.0, 300.0, 80.0, 100.0, 52.0],
        CommitGraphColumn::Author,
        -1000.0,
        900.0,
    );
    assert_eq!(widths[CommitGraphColumn::Author.index()], 80.0);
    assert_eq!(widths[CommitGraphColumn::Commit.index()], 72.0);

    let widths = resize_column_widths(widths, CommitGraphColumn::Author, 1000.0, 900.0);
    assert_eq!(widths[CommitGraphColumn::Author.index()], 104.0);
    assert_eq!(widths[CommitGraphColumn::Commit.index()], 48.0);
}

#[test]
fn graph_grows_into_description_without_changing_table_width() {
    let widths = [176.0, 120.0, 0.0, 80.0, 100.0, 52.0];
    let resized = resize_column_widths(widths, CommitGraphColumn::Graph, 36.0, 900.0);
    assert_eq!(resized[CommitGraphColumn::Graph.index()], 156.0);
    assert_eq!(resized[CommitGraphColumn::Description.index()], 0.0);
    assert_eq!(
        resolved_column_widths(resized, 900.0).iter().sum::<f32>(),
        900.0
    );
}

#[test]
fn lane_runs_window_handles_nonzero_base_lanes() {
    let mut runs = LaneRuns::new_window(500, 510);
    let mut painted = Vec::new();
    let mut out = |run: LaneRun| painted.push(run);
    let color = gpui_kit::black();
    for index in 0..4 {
        let top = px(index as f32 * 20.0);
        let bottom = top + px(20.0);
        runs.push(&mut out, index, 505, px(100.0), color, top, bottom, false);
        runs.end_row(index, &mut out);
    }
    runs.finish(&mut out);
    assert_eq!(painted.len(), 1);
    assert_eq!(painted[0].top, px(0.0));
    assert_eq!(painted[0].bottom, px(80.0));
}

#[gpui_kit::test]
fn fit_utf8_prefix_binary_search_truncates_ascii_and_cjk(cx: &mut gpui_kit::TestAppContext) {
    let (_app, cx) = mount_graph(cx);
    cx.update(|window, _| {
        let run = TextRun {
            len: 0,
            font: gpui_kit::Font::default(),
            color: gpui_kit::black(),
            ..Default::default()
        };
        for sample in [
            "Merge branch 'feature/very-long-branch-name-for-truncation-check'",
            "修复：超长中文提交说明在窄列宽下需要二分截断并在末尾保留省略号",
        ] {
            let max_width = px(110.0);
            let line = fit_utf8_prefix(sample, max_width, px(14.0), &run, window)
                .expect("prefix fits within 110px");
            assert!(line.width <= max_width);
            assert!(line.text.ends_with('…'));
            assert!(line.text.chars().count() > 1);
        }
    });
}

#[gpui_kit::test]
fn commit_text_cache_hits_and_invalidates_on_width_or_history_change(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (_app, cx) = mount_graph(cx);
    let history_a = Arc::new(test_history());
    let history_b = Arc::new(test_history());
    let layout_a = githunk_review_model::layout_graph(
        history_a
            .commits
            .iter()
            .map(|c| (&c.oid, c.parents.as_slice(), c.refs.as_slice())),
    );
    let layout_b = githunk_review_model::layout_graph(
        history_b
            .commits
            .iter()
            .map(|c| (&c.oid, c.parents.as_slice(), c.refs.as_slice())),
    );
    let mut cache = CommitTextCache::default();
    cx.update(|window, cx| {
        let colors = cx.theme().colors;
        let empty_query = SharedString::default();
        let metadata = RefSlotMetadata::default();
        let first = cache.get_or_fit(
            &history_a,
            &layout_a,
            &metadata,
            0,
            DEFAULT_COLUMN_WIDTHS,
            window.rem_size(),
            colors.primary,
            colors,
            false,
            false,
            1.0,
            false,
            false,
            &empty_query,
            githunk_git_core::SearchOptions::default(),
            window,
        );
        let second = cache.get_or_fit(
            &history_a,
            &layout_a,
            &metadata,
            0,
            DEFAULT_COLUMN_WIDTHS,
            window.rem_size(),
            colors.primary,
            colors,
            false,
            false,
            1.0,
            false,
            false,
            &empty_query,
            githunk_git_core::SearchOptions::default(),
            window,
        );
        assert!(Rc::ptr_eq(&first, &second));

        let mut narrower = DEFAULT_COLUMN_WIDTHS;
        narrower[CommitGraphColumn::Description.index()] = 180.0;
        let resized = cache.get_or_fit(
            &history_a,
            &layout_a,
            &metadata,
            0,
            narrower,
            window.rem_size(),
            colors.primary,
            colors,
            false,
            false,
            1.0,
            false,
            false,
            &empty_query,
            githunk_git_core::SearchOptions::default(),
            window,
        );
        assert!(!Rc::ptr_eq(&first, &resized));

        let reloaded = cache.get_or_fit(
            &history_b,
            &layout_b,
            &metadata,
            0,
            narrower,
            window.rem_size(),
            colors.primary,
            colors,
            false,
            false,
            1.0,
            false,
            false,
            &empty_query,
            githunk_git_core::SearchOptions::default(),
            window,
        );
        assert!(!Rc::ptr_eq(&resized, &reloaded));

        let search_query = SharedString::from("First");
        let highlighted = cache.get_or_fit(
            &history_b,
            &layout_b,
            &metadata,
            0,
            narrower,
            window.rem_size(),
            colors.primary,
            colors,
            false,
            false,
            1.0,
            false,
            false,
            &search_query,
            githunk_git_core::SearchOptions::default(),
            window,
        );
        assert!(!Rc::ptr_eq(&reloaded, &highlighted));
    });
}

#[test]
fn graph_scroll_gesture_locks_horizontal_axis_through_vertical_jitter_and_supports_shift_wheel() {
    let mut gesture = GraphScrollGesture::default();
    let t0 = Instant::now();

    // Trackpad starts predominantly horizontal, then emits vertical jitter: stays horizontal.
    assert_eq!(
        gesture.resolve_at(
            point(px(-14.0), px(0.8)),
            true,
            TouchPhase::Started,
            false,
            true,
            t0,
        ),
        point(px(-14.0), px(0.0))
    );
    assert_eq!(
        gesture.resolve_at(
            point(px(-10.0), px(1.5)),
            true,
            TouchPhase::Moved,
            false,
            true,
            t0 + Duration::from_millis(8),
        ),
        point(px(-10.0), px(0.0))
    );
    // Momentum tail with slightly larger vertical noise than tiny horizontal tail still stays locked.
    assert_eq!(
        gesture.resolve_at(
            point(px(-1.2), px(1.6)),
            true,
            TouchPhase::Moved,
            false,
            true,
            t0 + Duration::from_millis(16),
        ),
        point(px(-1.2), px(0.0))
    );
    assert_eq!(
        gesture.resolve_at(
            point(px(0.0), px(0.0)),
            true,
            TouchPhase::Ended,
            false,
            true,
            t0 + Duration::from_millis(24),
        ),
        point(px(0.0), px(0.0))
    );

    // Shift + vertical mouse wheel maps vertically to horizontal pan when overflow exists.
    assert_eq!(
        gesture.resolve_at(
            point(px(0.0), px(-36.0)),
            false,
            TouchPhase::Moved,
            true,
            true,
            t0 + Duration::from_millis(200),
        ),
        point(px(-36.0), px(0.0))
    );
    // Without horizontal overflow, horizontal deltas are suppressed cleanly.
    assert_eq!(
        gesture.resolve_at(
            point(px(-18.0), px(0.0)),
            true,
            TouchPhase::Started,
            false,
            false,
            t0 + Duration::from_millis(400),
        ),
        point(px(0.0), px(0.0))
    );
}

#[test]
fn plan_bend_draw_clamps_visible_corners_and_bridges_spanning_merges() {
    let metrics = GraphMetrics::new(px(36.0), px(18.0));
    let vis_left = px(100.0);
    let vis_right = px(300.0);

    // Merge coming from visible lane 150 to offscreen lane 800 clamps end X inside viewport.
    assert_eq!(
        plan_bend_draw(
            point(px(150.0), px(0.0)),
            point(px(800.0), px(18.0)),
            metrics,
            true,
            vis_left,
            vis_right,
        ),
        BendDraw::ClippedPath {
            from: point(px(150.0), px(0.0)),
            bend: bend_geometry(
                point(px(150.0), px(0.0)),
                point(px(800.0), px(18.0)),
                metrics,
                true,
            ),
            to: point(px(300.0), px(18.0)),
        }
    );

    // Merge spanning completely across the viewport [20..800] becomes a quad bridge [100..300].
    assert_eq!(
        plan_bend_draw(
            point(px(20.0), px(0.0)),
            point(px(800.0), px(18.0)),
            metrics,
            true,
            vis_left,
            vis_right,
        ),
        BendDraw::HorizontalBridge {
            left: px(100.0),
            right: px(300.0),
            y: px(18.0),
        }
    );

    // Completely offscreen to the left or right skips drawing.
    assert_eq!(
        plan_bend_draw(
            point(px(10.0), px(0.0)),
            point(px(80.0), px(18.0)),
            metrics,
            false,
            vis_left,
            vis_right,
        ),
        BendDraw::Skip
    );
}

fn mount_wide_graph(
    cx: &mut gpui_kit::TestAppContext,
    lane_count: usize,
) -> (gpui_kit::Entity<GitHunk>, &mut gpui_kit::VisualTestContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
        gpui_kit::component::Theme::set_scrollbar_mode(
            gpui_kit::component::scroll::ScrollbarMode::Hover,
            cx,
        );
    });
    let make_oid = |index: usize| {
        let mut oid = [0u8; 20];
        oid[..8].copy_from_slice(&(index as u64 + 1).to_le_bytes());
        oid
    };
    let parent_oids: Vec<[u8; 20]> = (1..=lane_count).map(make_oid).collect();
    let mut commits = Vec::with_capacity(lane_count + 1);
    commits.push(githunk_git_core::CommitInfo {
        oid: make_oid(0),
        parents: parent_oids.iter().copied().collect(),
        author: githunk_git_core::CompactAuthor::new("Ada", "ada@example.com"),
        authored_at: "2026-12-12T00:00:00Z".into(),
        subject: "Wide octopus merge".into(),
        body: Default::default(),
        refs: vec!["main".into()].into(),
    });
    for index in 1..=lane_count {
        commits.push(githunk_git_core::CommitInfo {
            oid: make_oid(index),
            parents: Default::default(),
            author: githunk_git_core::CompactAuthor::new("Grace", "grace@example.com"),
            authored_at: "2026-12-12T00:00:00Z".into(),
            subject: format!("Branch {index}").into(),
            body: Default::default(),
            refs: Default::default(),
        });
    }
    let history = githunk_git_core::CommitHistory {
        head: Some(make_oid(0)),
        commits,
        truncated: false,
    };
    let layout = githunk_review_model::layout_graph(history.commits.iter().map(|commit| {
        (
            &commit.oid,
            commit.parents.as_slice(),
            commit.refs.as_slice(),
        )
    }));
    assert!(layout.lane_count >= lane_count);
    let (app, cx) = cx.add_window_view(move |window, cx| {
        let mut app = GitHunk::new(window, cx);
        let tab = cx.new(|_| RepoTab::new(1, PathBuf::from("/tmp/githunk-wide-graph")));
        tab.update(cx, |tab, cx| {
            tab.loading = false;
            tab.apply_history(history, layout);
            cx.notify();
        });
        app.tab_state.tabs.push(crate::AppTab::repository(1, tab));
        app.tab_state.active_tab = Some(0);
        app
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    (app, cx)
}

#[gpui_kit::test]
fn horizontal_scroll_with_vertical_jitter_moves_graph_without_vertical_drift(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (app, cx) = mount_wide_graph(cx, 24);
    let scroll_bounds = cx
        .debug_bounds("commit-history-scroll")
        .expect("commit graph scroll is laid out");
    let target = scroll_bounds.center();

    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::ScrollEvent {
                position: target,
                delta: gpui_kit::ScrollDelta::Pixels(point(px(-30.0), px(-0.8))),
                touch_phase: TouchPhase::Started,
                modifiers: window.modifiers(),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            gpui_kit::ScrollEvent {
                position: target,
                delta: gpui_kit::ScrollDelta::Pixels(point(px(-20.0), px(1.4))),
                touch_phase: TouchPhase::Moved,
                modifiers: window.modifiers(),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    });

    let (offset_x, offset_y) = cx.read(|cx| {
        let app = app.read(cx);
        (
            app.graph_ui.commit_graph_horizontal_scroll.offset().x,
            app.graph_ui.commit_graph_scroll.offset().y,
        )
    });
    assert_eq!(offset_x, px(-50.0));
    assert_eq!(offset_y, px(0.0));

    // Shift + vertical wheel also scrolls horizontally.
    let shift = gpui_kit::Modifiers {
        shift: true,
        ..Default::default()
    };
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::ScrollEvent {
                position: target,
                delta: gpui_kit::ScrollDelta::Pixels(point(px(0.0), px(-24.0))),
                modifiers: shift,
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    });
    assert_eq!(
        cx.read(|cx| app
            .read(cx)
            .graph_ui
            .commit_graph_horizontal_scroll
            .offset()
            .x),
        px(-74.0)
    );
}

#[gpui_kit::test]
fn horizontal_scrollbar_click_and_drag_scrolls_wide_graph(cx: &mut gpui_kit::TestAppContext) {
    let (app, cx) = mount_wide_graph(cx, 24);
    let scrollbar_bounds = cx
        .debug_bounds("commit-graph-horizontal-scroll")
        .expect("horizontal scrollbar is laid out");
    let track_right = point(
        scrollbar_bounds.right() - px(8.0),
        scrollbar_bounds.center().y,
    );
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::MouseMoveEvent {
                position: track_right,
                pressed_button: None,
                modifiers: window.modifiers(),
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        window.pointer_down(track_right, gpui_kit::MouseButton::Left, cx);
        window.pointer_up(track_right, gpui_kit::MouseButton::Left, cx);
        window.render_frame(cx);
    });
    assert!(
        cx.read(|cx| app
            .read(cx)
            .graph_ui
            .commit_graph_horizontal_scroll
            .offset()
            .x)
            < px(0.0)
    );
}

#[gpui_kit::test]
fn reveal_commit_lane_scrolls_horizontally_only_when_node_is_outside_safe_viewport(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (app, cx) = mount_wide_graph(cx, 32);

    let reveal = |app: &mut GitHunk, lane: LaneIndex, count: usize| {
        reveal_commit_lane(
            &CommitGraphColumn::DEFAULT_ORDER,
            app.graph_ui.commit_graph_column_widths,
            &app.graph_ui.commit_graph_scroll,
            &app.graph_ui.commit_graph_horizontal_scroll,
            app.graph_ui.commit_graph_lane_step,
            lane,
            count,
        )
    };

    // Already visible lane 0 stays put.
    assert!(!app.update(cx, |app, _| reveal(app, 0, 32)));
    assert_eq!(
        cx.read(|cx| app
            .read(cx)
            .graph_ui
            .commit_graph_horizontal_scroll
            .offset()
            .x),
        px(0.0)
    );

    // Revealing far-right lane 24 scrolls horizontally negative to center it.
    assert!(app.update(cx, |app, _| reveal(app, 24, 32)));
    let after_right = cx.read(|cx| {
        app.read(cx)
            .graph_ui
            .commit_graph_horizontal_scroll
            .offset()
            .x
    });
    assert!(after_right < px(-100.0), "got {after_right:?}");

    // Already revealed lane 24 stays put on repeat reveal.
    assert!(!app.update(cx, |app, _| reveal(app, 24, 32)));

    // Now lane 0 is offscreen left; revealing lane 0 scrolls back toward 0.
    assert!(app.update(cx, |app, _| reveal(app, 0, 32)));
    let after_left = cx.read(|cx| {
        app.read(cx)
            .graph_ui
            .commit_graph_horizontal_scroll
            .offset()
            .x
    });
    assert!(
        after_left > after_right,
        "got {after_left:?} vs {after_right:?}"
    );
    assert_eq!(after_left, px(0.0));
}

#[gpui_kit::test]
fn reveal_sidebar_commit_scrolls_horizontally_to_offscreen_node(cx: &mut gpui_kit::TestAppContext) {
    let make_oid = |index: usize| {
        let mut oid = [0u8; 20];
        oid[..8].copy_from_slice(&(index as u64 + 1).to_le_bytes());
        oid
    };
    let (app, cx) = mount_wide_graph(cx, 32);

    // Reveal commit sitting on an offscreen-right lane (as happens on branch/tag sidebar click).
    app.update(cx, |app, cx| {
        app.reveal_sidebar_commit(1, make_oid(24), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let right_offset = cx.read(|cx| {
        app.read(cx)
            .graph_ui
            .commit_graph_horizontal_scroll
            .offset()
            .x
    });
    assert!(
        right_offset < px(-100.0),
        "expected reveal_sidebar_commit to scroll horizontally toward offscreen right node, got {right_offset:?}"
    );

    // Reveal commit on lane 0 back into viewport.
    app.update(cx, |app, cx| {
        app.reveal_sidebar_commit(1, make_oid(0), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let left_offset = cx.read(|cx| {
        app.read(cx)
            .graph_ui
            .commit_graph_horizontal_scroll
            .offset()
            .x
    });
    assert!(
        left_offset > right_offset,
        "expected reveal_sidebar_commit to scroll back left, got {left_offset:?} vs {right_offset:?}"
    );
    assert_eq!(left_offset, px(0.0));
}

#[gpui_kit::test]
fn select_commit_scrolls_horizontally_to_offscreen_node(cx: &mut gpui_kit::TestAppContext) {
    let make_oid = |index: usize| {
        let mut oid = [0u8; 20];
        oid[..8].copy_from_slice(&(index as u64 + 1).to_le_bytes());
        oid
    };
    let (app, cx) = mount_wide_graph(cx, 32);

    // Selecting a commit on an offscreen-right lane scrolls horizontally to center it.
    app.update(cx, |app, cx| {
        app.select_commit(make_oid(24), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let right_offset = cx.read(|cx| {
        app.read(cx)
            .graph_ui
            .commit_graph_horizontal_scroll
            .offset()
            .x
    });
    assert!(
        right_offset < px(-100.0),
        "expected select_commit to scroll horizontally toward offscreen right node, got {right_offset:?}"
    );

    // Selecting a commit on lane 0 scrolls back left into the viewport.
    app.update(cx, |app, cx| {
        app.select_commit(make_oid(0), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    let left_offset = cx.read(|cx| {
        app.read(cx)
            .graph_ui
            .commit_graph_horizontal_scroll
            .offset()
            .x
    });
    assert!(
        left_offset > right_offset,
        "expected select_commit to scroll back left, got {left_offset:?} vs {right_offset:?}"
    );
    assert_eq!(left_offset, px(0.0));
}

#[gpui_kit::test]
fn unrelated_app_notify_reuses_cached_commit_graph_body_view(cx: &mut gpui_kit::TestAppContext) {
    let (app, cx) = mount_graph(cx);
    // One extra draw populates GPUI's ViewElementState cache entry after mount.
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let body_view = cx.read(|cx| app.read(cx).graph_ui.commit_graph_view.clone());
    let invalidations = std::rc::Rc::new(std::cell::Cell::new(0usize));
    let count = invalidations.clone();
    let _observer = cx.update(|_, cx| {
        cx.observe(&body_view, move |_, _| {
            count.set(count.get() + 1);
        })
    });

    let baseline = invalidations.get();
    let renders_before = cx.read(|cx| body_view.read(cx).render_count);
    app.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(invalidations.get(), baseline);
    assert_eq!(
        cx.read(|cx| body_view.read(cx).render_count),
        renders_before
    );
}

#[gpui_kit::test]
fn horizontal_scrollbar_aligns_symmetrically_with_graph_column_dividers(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (_app, cx) = mount_wide_graph(cx, 24);
    let scrollbar_bounds = cx
        .debug_bounds("commit-graph-horizontal-scroll")
        .expect("horizontal scrollbar is laid out");
    let left_divider = cx
        .debug_bounds("commit-ref-resize-body")
        .expect("ref/graph divider is laid out");
    let right_divider = cx
        .debug_bounds("commit-graph-resize-body")
        .expect("graph/description divider is laid out");
    assert!(
        (f32::from(scrollbar_bounds.left()) - f32::from(left_divider.left())).abs() <= 0.5,
        "scrollbar left {:?} should match left divider {:?}",
        scrollbar_bounds.left(),
        left_divider.left(),
    );
    assert!(
        (f32::from(scrollbar_bounds.right()) - f32::from(right_divider.left())).abs() <= 0.5,
        "scrollbar right {:?} should match right divider {:?}",
        scrollbar_bounds.right(),
        right_divider.left(),
    );
}

#[gpui_kit::test]
fn ctrl_and_platform_scroll_do_not_zoom_commit_graph(cx: &mut gpui_kit::TestAppContext) {
    let (app, cx) = mount_graph(cx);
    let initial_row_height = cx.read(|cx| app.read(cx).graph_ui.commit_graph_row_height);
    let graph_bounds = cx
        .debug_bounds("commit-history-scroll")
        .expect("graph viewport is laid out");
    let center = graph_bounds.center();

    for modifiers in [
        gpui_kit::Modifiers {
            control: true,
            ..Default::default()
        },
        gpui_kit::Modifiers {
            platform: true,
            ..Default::default()
        },
    ] {
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::ScrollEvent {
                    position: center,
                    delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0.0, 3.0)),
                    modifiers,
                    touch_phase: TouchPhase::Moved,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
        });
        assert_eq!(
            cx.read(|cx| app.read(cx).graph_ui.commit_graph_row_height),
            initial_row_height
        );
    }
}

#[gpui_kit::test]
fn commit_graph_text_highlighting_shapes_matches_across_columns(cx: &mut gpui_kit::TestAppContext) {
    let (_app, cx) = mount_graph(cx);
    let mut commit = test_history().commits.remove(0);
    commit.refs = vec!["HEAD -> feat/login".into()].into();
    commit.subject = "Fix graph login flow".into();
    commit.author = githunk_git_core::CompactAuthor::new("Ada Lovelace", "");
    let short_oid = commit.short_oid();
    let widths = [176.0, 260.0, 260.0, 80.0, 120.0, 80.0];

    cx.update(|window, cx| {
        let colors = cx.theme().colors;
        let metadata = RefSlotMetadata::default();
        let subject_match = fitted_commit_text(
            &commit,
            &metadata,
            widths,
            window.rem_size(),
            colors.primary,
            colors,
            false,
            true,
            1.0,
            false,
            false,
            "login",
            githunk_git_core::SearchOptions::default(),
            window,
        );
        assert!(subject_match.subject.has_highlights);
        assert!(subject_match.refs.as_ref().unwrap().label.has_highlights);
        assert!(!subject_match.date.has_highlights);

        let author_match = fitted_commit_text(
            &commit,
            &metadata,
            widths,
            window.rem_size(),
            colors.primary,
            colors,
            false,
            false,
            1.0,
            false,
            false,
            "Ada",
            githunk_git_core::SearchOptions::default(),
            window,
        );
        assert!(author_match.author.has_highlights);

        let oid_match = fitted_commit_text(
            &commit,
            &metadata,
            widths,
            window.rem_size(),
            colors.primary,
            colors,
            false,
            false,
            1.0,
            false,
            false,
            &short_oid[..4],
            githunk_git_core::SearchOptions::default(),
            window,
        );
        assert!(oid_match.commit.has_highlights);

        let narrow_widths = [56.0, 120.0, 48.0, 40.0, 44.0, 44.0];
        let truncated_match = fitted_commit_text(
            &commit,
            &metadata,
            narrow_widths,
            window.rem_size(),
            colors.primary,
            colors,
            false,
            true,
            1.0,
            false,
            false,
            "Fix graph",
            githunk_git_core::SearchOptions::default(),
            window,
        );
        assert!(truncated_match.subject.truncated);
        assert!(truncated_match.subject.line.width <= truncated_match.subject.max_width);
        assert!(truncated_match.subject.has_highlights);
    });
}

#[test]
fn ref_slot_badges_pair_local_branches_with_linked_and_matching_remotes() {
    let metadata = RefSlotMetadata {
        branch_upstreams: [
            ("main".into(), "upstream/release".into()),
            ("feat/a".into(), "origin/feat/a".into()),
        ]
        .into_iter()
        .collect(),
        remote_names_longest_first: vec!["upstream".into(), "origin".into()],
        worktrees: std::collections::HashMap::new(),
        fingerprint: 1,
    };
    let badges = build_ref_slot_badges(
        &[
            "origin/HEAD".into(),
            "upstream/release".into(),
            "HEAD -> main".into(),
            "origin/other".into(),
            "tag: v1.0.0".into(),
        ],
        &metadata,
    );
    assert_eq!(badges.len(), 3);
    assert_eq!(badges[0].label, "main");
    assert!(badges[0].is_head);
    assert_eq!(badges[0].leading_icon, Some(AssetIconName::Check));
    assert!(badges[0].has_local);
    assert!(badges[0].has_remote);
    assert_eq!(badges[0].raw_refs, ["HEAD -> main", "upstream/release"]);

    assert_eq!(badges[1].label, "origin/other");
    assert!(!badges[1].has_local);
    assert!(badges[1].has_remote);

    assert_eq!(badges[2].label, "v1.0.0");
    assert_eq!(badges[2].leading_icon, Some(AssetIconName::Tag));

    let single_remote = RefSlotMetadata::default();
    let remote_only = build_ref_slot_badges(&["origin/topic".into()], &single_remote);
    assert_eq!(remote_only[0].label, "topic");
    assert!(!remote_only[0].has_local);
    assert!(remote_only[0].has_remote);
}

#[test]
fn author_initials_extract_single_and_two_letter_monograms() {
    assert_eq!(author_initials("gongjunfei"), "G");
    assert_eq!(author_initials("yuhao"), "Y");
    assert_eq!(author_initials("John Doe"), "JD");
    assert_eq!(author_initials("gongJunfei"), "GJ");
    assert_eq!(author_initials("jane_smith"), "JS");
    assert_eq!(author_initials("张三"), "张");
    assert_eq!(author_initials(""), "?");
}

#[test]
fn branch_owners_propagate_down_first_parents_and_merged_side_branches() {
    let mut history = test_history();
    // Topology: 0 (tip `HEAD -> main`, parent 2) -> merges 1 (no ref, parent 2) -> 2 (no ref)
    history.commits[0].refs = vec!["HEAD -> main".into()].into();
    history.commits[0].parents = vec![history.commits[2].oid, history.commits[1].oid].into();
    history.commits[1].refs = Default::default();
    history.commits[1].parents = vec![history.commits[2].oid].into();
    history.commits[2].refs = Default::default();
    history.head = Some(history.commits[0].oid);
    let layout = githunk_review_model::layout_graph_with_head(
        history
            .commits
            .iter()
            .map(|c| (&c.oid, c.parents.as_slice(), c.refs.as_slice())),
        history.head,
        false,
        false,
    );
    let owners = compute_commit_branch_owners(&history, &layout, &RefSlotMetadata::default());
    assert_eq!(owners, vec![Some(0), Some(0), Some(0)]);
}

#[test]
fn wip_row_tracks_head_lane_only_when_working_tree_has_changes() {
    let mut history = test_history();
    history.head = Some(history.commits[1].oid);
    let layout = githunk_review_model::layout_graph_with_head(
        history
            .commits
            .iter()
            .map(|c| (&c.oid, c.parents.as_slice(), c.refs.as_slice())),
        history.head,
        false,
        false,
    );
    assert_eq!(wip_row_for(&history, &layout, 0, None), None);
    let wip = wip_row_for(&history, &layout, 3, None).expect("wip row");
    assert_eq!(wip.head_commit_index, Some(1));
    assert_eq!(wip.lane, layout.rows[1].lane);
    assert_eq!(wip.change_count, 3);
    assert_eq!(wip.merge_parent, None);

    let merge_wip =
        wip_row_for(&history, &layout, 2, Some(history.commits[0].oid)).expect("merge wip row");
    assert_eq!(merge_wip.head_commit_index, Some(1));
    assert!(merge_wip.is_merging);
    assert_eq!(
        merge_wip.merge_parent,
        Some(MergeParentState {
            commit_index: 0,
            lane: layout.rows[0].lane,
            color: usize::from(layout.rows[0].color),
        })
    );

    // Even when MERGE_HEAD lies outside a truncated history window, `is_merging`
    // stays true so the WIP row still renders the warning color and "Merging" label.
    let unseen_merge_head = [0xEE; 20];
    let truncated_merge_wip =
        wip_row_for(&history, &layout, 2, Some(unseen_merge_head)).expect("truncated merge wip");
    assert!(truncated_merge_wip.is_merging);
    assert_eq!(truncated_merge_wip.merge_parent, None);
}

#[test]
fn wip_row_picks_unoccupied_lane_when_head_lane_is_busy_above_head() {
    let mut history = test_history();
    // Make commit[0] -> commit[1] so both sit on lane 0, with HEAD at commit[1].
    history.commits[0].parents = vec![history.commits[1].oid].into();
    history.head = Some(history.commits[1].oid);
    let layout = githunk_review_model::layout_graph(
        history
            .commits
            .iter()
            .map(|c| (&c.oid, c.parents.as_slice(), c.refs.as_slice())),
    );
    assert_eq!(layout.rows[0].lane, 0);
    assert_eq!(layout.rows[1].lane, 0);
    let wip = wip_row_for(&history, &layout, 2, None).expect("wip row");
    assert_eq!(wip.head_commit_index, Some(1));
    assert_eq!(wip.head_lane, 0);
    assert_ne!(
        wip.lane, 0,
        "WIP dashed line must move to an unoccupied lane instead of overlapping lane 0"
    );
}

#[test]
fn wip_connector_bend_enters_head_horizontally_at_head_center_y() {
    let metrics = GraphMetrics::new(px(36.0), px(16.0));
    let wip_x = px(80.0);
    let head_x = px(32.0);
    let head_top_y = px(180.0);
    let head_center_y = px(198.0);
    let bend_draw = plan_bend_draw(
        point(wip_x, head_top_y),
        point(head_x, head_center_y),
        metrics,
        true,
        px(0.0),
        px(300.0),
    );
    match bend_draw {
        BendDraw::ClippedPath { from, bend, to } => {
            assert_eq!(from, point(wip_x, head_top_y));
            assert_eq!(bend.start.x, wip_x);
            assert_eq!(bend.control, point(wip_x, head_center_y));
            assert_eq!(bend.end.y, head_center_y);
            assert_eq!(to, point(head_x, head_center_y));
        }
        other => panic!("expected ClippedPath, got {other:?}"),
    }
}

#[gpui_kit::test]
fn ref_slot_tooltip_deduplicates_same_name_remote_and_separates_multiple_branches_with_newlines(
    cx: &mut gpui_kit::TestAppContext,
) {
    with_shaping_window(cx, |window| {
        let metadata = RefSlotMetadata {
            branch_upstreams: [
                ("main".into(), "upstream/release".into()),
                ("feat/a".into(), "origin/feat/a".into()),
            ]
            .into_iter()
            .collect(),
            remote_names_longest_first: vec!["upstream".into(), "origin".into()],
            worktrees: std::collections::HashMap::new(),
            fingerprint: 1,
        };

        // Same-name associated remote (`feat/a` paired with `origin/feat/a`) must NOT
        // show both branches together and hides the tooltip when the pill fits.
        let same_name = prepare_ref_slot(
            &["feat/a".into(), "origin/feat/a".into()],
            &metadata,
            px(300.0),
            ThemeColor::default().foreground,
            ThemeColor::default().warning,
            "",
            githunk_git_core::SearchOptions::default(),
            None,
            window,
        )
        .expect("same-name paired badge");
        assert!(same_name.show_local_icon && same_name.show_remote_icon);
        assert_eq!(same_name.tooltip_text(), None);
        assert_eq!(same_name.tooltip_text, "feat/a");

        // Differently named upstream (`HEAD -> main` paired with `upstream/release`) and
        // multiple branches on one commit appear on separate lines.
        let multi = prepare_ref_slot(
            &[
                "HEAD -> main".into(),
                "upstream/release".into(),
                "tag: v1.0.0".into(),
            ],
            &metadata,
            px(300.0),
            ThemeColor::default().foreground,
            ThemeColor::default().warning,
            "",
            githunk_git_core::SearchOptions::default(),
            None,
            window,
        )
        .expect("multi badge");
        assert_eq!(
            multi.tooltip_text(),
            Some("HEAD -> main\nupstream/release\ntag: v1.0.0")
        );
    });
}

#[test]
fn horizontal_scroll_clamps_offscreen_nodes_to_left_and_right_edges_smoothly() {
    let viewport = Bounds::new(point(px(100.0), px(0.0)), size(px(120.0), px(200.0)));
    let node_radius = px(7.0);
    let lane_step = px(18.0);
    let min_x = px(100.0) + node_radius + px(GRAPH_NODE_EDGE_GAP);
    let max_x = px(220.0) - (node_radius + px(GRAPH_NODE_EDGE_GAP));

    // Inside the safe interior: un-clamped at exact X.
    let inside = clamped_graph_node_placement(px(160.0), viewport, node_radius, lane_step);
    assert_eq!(inside.x, px(160.0));
    assert_eq!(inside.edge, None);
    assert_eq!(inside.edge_progress, 0.0);

    // Just past the right edge vs deeper offscreen: clamps to max_x with smooth progress ramp.
    let slightly_right =
        clamped_graph_node_placement(max_x + px(9.0), viewport, node_radius, lane_step);
    let far_right =
        clamped_graph_node_placement(max_x + px(36.0), viewport, node_radius, lane_step);
    assert_eq!(slightly_right.x, max_x);
    assert_eq!(slightly_right.edge, Some(GraphNodeEdge::Right));
    assert!((slightly_right.edge_progress - 0.5).abs() < 0.01);
    assert_eq!(far_right.x, max_x);
    assert_eq!(far_right.edge, Some(GraphNodeEdge::Right));
    assert_eq!(far_right.edge_progress, 1.0);

    // Past the left edge: clamps to min_x with symmetric progress ramp.
    let left = clamped_graph_node_placement(min_x - px(9.0), viewport, node_radius, lane_step);
    assert_eq!(left.x, min_x);
    assert_eq!(left.edge, Some(GraphNodeEdge::Left));
    assert!((left.edge_progress - 0.5).abs() < 0.01);

    // Narrow graph column centers placeholders inside the column.
    let narrow = Bounds::new(point(px(100.0), px(0.0)), size(px(16.0), px(200.0)));
    let centered = clamped_graph_node_placement(px(150.0), narrow, node_radius, lane_step);
    assert_eq!(centered.x, px(108.0));
    assert_eq!(centered.edge, Some(GraphNodeEdge::Right));
}

#[test]
fn clamped_edge_rails_connect_offscreen_nodes_and_align_flush_with_dividers() {
    let ref_width = px(176.0);
    let graph_viewport_width = px(96.0);
    let (track_left, track_width) = horizontal_scrollbar_track(ref_width, graph_viewport_width);
    let graph_viewport = Bounds::new(point(track_left, px(0.0)), size(track_width, px(200.0)));
    let row_height = px(36.0);
    let lane_step = px(18.0);
    let metrics = GraphMetrics::new(row_height, lane_step);

    // Symmetric flush edge margins relative to Ref/Graph and Graph/Description dividers.
    let left_placed = clamped_graph_node_placement(
        graph_viewport.left() - px(40.0),
        graph_viewport,
        metrics.node_radius,
        lane_step,
    );
    let right_placed = clamped_graph_node_placement(
        graph_viewport.right() + px(40.0),
        graph_viewport,
        metrics.node_radius,
        lane_step,
    );
    let left_gap = (left_placed.x - metrics.node_radius) - graph_viewport.left();
    let right_gap = graph_viewport.right() - (right_placed.x + metrics.node_radius);
    assert!((f32::from(left_gap) - GRAPH_NODE_EDGE_GAP).abs() < 0.01);
    assert!((f32::from(right_gap) - GRAPH_NODE_EDGE_GAP).abs() < 0.01);

    // Lane 0 is offscreen left, lane 2 is offscreen right (viewport positioned around lane 1).
    // Row 0: stash on lane 0 (dashed left)
    // Row 1: tip on lane 2 (solid right)
    // Row 2: commit on visible lane 1 (both left through-lane 0 and right through-lane 2 pass through!)
    // Row 3: merge on lane 0 receiving lane 0 and lane 2
    let oid = |value: u8| [value; 20];
    let commits = [
        (oid(10), vec![oid(40)], vec!["refs/stash".to_owned()]),
        (oid(20), vec![oid(40)], vec!["side".to_owned()]),
        (oid(30), vec![oid(40)], vec!["mid".to_owned()]),
        (oid(40), vec![], vec!["main".to_owned()]),
    ];
    // Build with 4 parallel tips before base commit so lanes 0, 1, 2, 3 exist cleanly.
    let commits_wide = [
        (oid(10), vec![oid(50)], vec!["refs/stash".to_owned()]),
        (oid(20), vec![oid(50)], vec!["branch-1".to_owned()]),
        (oid(30), vec![oid(50)], vec!["branch-2".to_owned()]),
        (oid(40), vec![oid(50)], vec!["branch-3".to_owned()]),
        (oid(50), vec![], vec!["base".to_owned()]),
    ];
    let _ = commits;
    let layout = githunk_review_model::layout_graph(
        commits_wide
            .iter()
            .map(|(id, parents, refs)| (id, parents.as_slice(), refs.as_slice())),
    );
    assert_eq!(layout.rows[0].lane, 0);
    assert_eq!(layout.rows[3].lane, 3);

    // Scroll horizontally so lane 0 is offscreen left and lanes 2..3 are offscreen right.
    let lane_1_center = graph_viewport.center().x;
    let lane_origin = lane_1_center - lane_step;
    let tight_viewport = Bounds::new(
        point(lane_1_center - metrics.node_radius - px(4.0), px(0.0)),
        size((metrics.node_radius + px(4.0)) * 2.0, px(200.0)),
    );
    let palette = lane_palette(ThemeColor::default());
    let (left_runs, right_runs) = collect_clamped_edge_rails(
        &layout,
        0..layout.rows.len(),
        tight_viewport,
        metrics,
        lane_origin,
        lane_step,
        |index| {
            let top = row_height * index as f32;
            (top, top + row_height * 0.5, top + row_height)
        },
        |_| 1.0,
        &palette,
    );

    assert!(
        !left_runs.is_empty(),
        "left clamped commits need a vertical rail"
    );
    assert!(
        left_runs[0].dashed,
        "stash left rail must stay dashed down to base"
    );
    assert!(
        left_runs[0].top >= row_height * 0.5 - px(0.5),
        "left rail must not poke above row 0 tip center"
    );
    assert!(
        !right_runs.is_empty(),
        "right clamped commits need a continuous vertical rail"
    );
    assert!(
        right_runs
            .iter()
            .any(|run| !run.dashed && run.bottom > run.top + row_height),
        "adjacent rows on the right clamped rail should coalesce into vertical runs"
    );
}

#[test]
fn ref_slot_badges_derive_double_click_checkout_targets_for_local_and_remote_branches() {
    let metadata = RefSlotMetadata {
        remote_names_longest_first: vec!["origin".into()],
        ..RefSlotMetadata::default()
    };
    let head = build_ref_slot_badges(&["HEAD -> main".into(), "origin/main".into()], &metadata);
    assert_eq!(head[0].checkout_target, None);

    let local = build_ref_slot_badges(&["feature/a".into()], &metadata);
    assert_eq!(
        local[0].checkout_target,
        Some(GraphBranchCheckout::Local("feature/a".into()))
    );

    let remote = build_ref_slot_badges(&["origin/fix-bug".into()], &metadata);
    assert_eq!(
        remote[0].checkout_target,
        Some(GraphBranchCheckout::Remote("origin/fix-bug".into()))
    );

    let tag = build_ref_slot_badges(&["tag: v1.0.0".into()], &metadata);
    assert_eq!(tag[0].checkout_target, None);
}

#[gpui_kit::test]
fn graph_lines_stop_at_clamped_edges_when_scrolled_past_dots(cx: &mut gpui_kit::TestAppContext) {
    let (app, cx) = mount_wide_graph(cx, 24);
    // Scroll slightly past lane 0 so lane 0 is clamped on the left edge,
    // while its raw X is still inside the graph viewport's left margin.
    app.update(cx, |app, cx| {
        app.graph_ui
            .commit_graph_horizontal_scroll
            .set_offset(point(px(-14.0), px(0.0)));
        cx.notify();
    });
    cx.run_until_parked();

    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);

        let app_ref = app.read(cx);
        let viewport = app_ref.graph_ui.commit_graph_scroll.bounds();
        let widths = resolved_column_widths(
            app_ref.graph_ui.commit_graph_column_widths,
            available_table_width(f32::from(viewport.size.width)),
        );
        let ref_width = px(widths[CommitGraphColumn::Ref.index()]);
        let graph_viewport_width = px(widths[CommitGraphColumn::Graph.index()]);
        let (track_left_offset, track_width) =
            horizontal_scrollbar_track(ref_width, graph_viewport_width);
        let graph_left = viewport.left() + track_left_offset;
        let graph_right = graph_left + track_width;
        let row_height = px(app_ref.graph_ui.commit_graph_row_height);
        let lane_step = px(app_ref.graph_ui.commit_graph_lane_step);
        let metrics = GraphMetrics::new(row_height, lane_step);
        let edge_padding = metrics.node_radius + px(GRAPH_NODE_EDGE_GAP);
        let clamp_min_x = graph_left + edge_padding;
        let clamp_max_x = graph_right - edge_padding;
        let scale = window.scale_factor();

        // No 2px vertical graph lane quad should ever drift past clamp_min_x or clamp_max_x.
        for quad in window.painted_quads() {
            let w = quad.bounds.size.width.as_f32() / scale;
            let h = quad.bounds.size.height.as_f32() / scale;
            let mask_left = quad.content_mask.bounds.origin.x.as_f32() / scale;
            let mask_right = (quad.content_mask.bounds.origin.x.as_f32()
                + quad.content_mask.bounds.size.width.as_f32())
                / scale;
            let in_graph_mask = (mask_left - f32::from(graph_left)).abs() < 1.0
                && (mask_right - f32::from(graph_right)).abs() < 1.0;
            if in_graph_mask && (w - f32::from(metrics.line_width)).abs() < 0.25 && h >= 4.0 {
                let center_x = (quad.bounds.origin.x.as_f32()
                    + quad.bounds.size.width.as_f32() / 2.0)
                    / scale;
                assert!(
                    center_x >= f32::from(clamp_min_x) - 0.5
                        && center_x <= f32::from(clamp_max_x) + 0.5,
                    "vertical graph line at x={center_x} drifted outside clamped range [{clamp_min_x:?}, {clamp_max_x:?}]"
                );
            }
        }
    });
}

#[gpui_kit::test]
fn double_clicking_column_header_scrolls_commit_graph_to_top(cx: &mut gpui_kit::TestAppContext) {
    let (app, cx) = mount_graph(cx);
    app.update(cx, |app, cx| {
        app.graph_ui
            .commit_graph_scroll
            .set_offset(point(px(0.0), px(-360.0)));
        app.graph_ui.commit_graph_offset_y = 360.0;
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(
        cx.read(|cx| app.read(cx).graph_ui.commit_graph_scroll.offset().y) < px(0.0),
        "graph should start scrolled down"
    );

    let header_center =
        cx.update(|window, _| window.find("commit-graph-column-header").bounds().center());
    let modifiers = gpui_kit::Modifiers::default();
    cx.update(|window, cx| {
        for click_count in 1..=2 {
            window.dispatch_event(
                gpui_kit::MouseDownEvent {
                    position: header_center,
                    modifiers,
                    button: gpui_kit::MouseButton::Left,
                    click_count,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                gpui_kit::MouseUpEvent {
                    position: header_center,
                    modifiers,
                    button: gpui_kit::MouseButton::Left,
                    click_count,
                }
                .to_platform_input(),
                cx,
            );
        }
        window.render_frame(cx);
    });
    cx.run_until_parked();

    let (offset_y, handle_y) = cx.read(|cx| {
        let app = app.read(cx);
        (
            app.graph_ui.commit_graph_offset_y,
            app.graph_ui.commit_graph_scroll.offset().y,
        )
    });
    assert_eq!(offset_y, 0.0);
    assert_eq!(handle_y, px(0.0));
}

#[test]
fn commit_graph_columns_reorder_hide_and_resolve_dynamic_geometry() {
    use crate::DragInsertSide;

    let order = CommitGraphColumn::reorder(
        CommitGraphColumn::DEFAULT_ORDER,
        CommitGraphColumn::Author,
        CommitGraphColumn::Description,
        DragInsertSide::Before,
    );
    assert_eq!(
        order,
        [
            CommitGraphColumn::Ref,
            CommitGraphColumn::Graph,
            CommitGraphColumn::Author,
            CommitGraphColumn::Description,
            CommitGraphColumn::Date,
            CommitGraphColumn::Commit,
        ]
    );

    // Moving Ref after Commit puts Ref at the end.
    let order = CommitGraphColumn::reorder(
        order,
        CommitGraphColumn::Ref,
        CommitGraphColumn::Commit,
        DragInsertSide::After,
    );
    assert_eq!(order[5], CommitGraphColumn::Ref);

    // Description can never be hidden.
    let hidden = [
        CommitGraphColumn::Date,
        CommitGraphColumn::Description,
        CommitGraphColumn::Commit,
    ];
    let visible = CommitGraphColumn::visible_columns(order, &hidden);
    assert_eq!(
        visible,
        vec![
            CommitGraphColumn::Graph,
            CommitGraphColumn::Author,
            CommitGraphColumn::Description,
            CommitGraphColumn::Ref,
        ]
    );

    let available = available_table_width_for(1000.0, visible.len());
    let resolved = resolved_column_widths_for(DEFAULT_COLUMN_WIDTHS, &visible, available);
    assert!((visible_widths_sum(&visible, resolved) - available).abs() < 0.01);
    assert_eq!(
        column_left_offset(&visible, resolved, CommitGraphColumn::Graph),
        Some(px(0.0))
    );
    assert_eq!(
        column_left_offset(&visible, resolved, CommitGraphColumn::Author),
        Some(px(resolved[CommitGraphColumn::Graph.index()] + COLUMN_GAP))
    );
    assert_eq!(
        column_left_offset(&visible, resolved, CommitGraphColumn::Date),
        None
    );
}

#[gpui_kit::test]
fn single_click_after_resize_handle_released_outside_still_selects_commit(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (app, cx) = mount_graph(cx);
    let (row_height, handle_bounds, scroll_bounds) = cx.update(|window, cx| {
        (
            px(app.read(cx).graph_ui.commit_graph_row_height),
            window.find("commit-ref-resize-body").bounds(),
            window.find("commit-history-scroll").bounds(),
        )
    });
    let modifiers = gpui_kit::Modifiers::default();
    let press_pos = handle_bounds.center();
    let outside_pos = point(px(2.0), px(2.0));

    // Press on a column resize handle and release outside the graph without a drop.
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui_kit::MouseDownEvent {
                position: press_pos,
                modifiers,
                button: gpui_kit::MouseButton::Left,
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        window.dispatch_event(
            gpui_kit::MouseMoveEvent {
                position: outside_pos,
                pressed_button: Some(gpui_kit::MouseButton::Left),
                modifiers,
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            gpui_kit::MouseUpEvent {
                position: outside_pos,
                modifiers,
                button: gpui_kit::MouseButton::Left,
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    });
    cx.run_until_parked();

    // Now single-click commit row 1 in the commit graph.
    let click_pos = point(
        scroll_bounds.left() + px(20.0),
        scroll_bounds.top() + row_height * 1.5,
    );
    cx.update(|window, cx| {
        window.click_at(
            "commit-history-scroll",
            click_pos - scroll_bounds.origin,
            cx,
        );
    });
    cx.run_until_parked();

    assert_eq!(
        cx.read(|cx| {
            app.read(cx)
                .active_tab()
                .and_then(|tab| tab.read(cx).selected_commit())
        }),
        Some([1; 20]),
        "single-click must select commit even after a column resize ends outside the handle"
    );
}

#[gpui_kit::test]
fn single_click_selection_persists_visually_across_cached_redraws(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (app, cx) = mount_graph(cx);
    let (row_height, viewport) = cx.read(|cx| {
        let app = app.read(cx);
        (
            px(app.graph_ui.commit_graph_row_height),
            app.graph_ui.commit_graph_scroll.bounds(),
        )
    });

    for row in [0usize, 1usize] {
        cx.update(|window, cx| {
            window.click_at(
                "commit-history-scroll",
                point(px(20.0), row_height * (row as f32 + 0.5)),
                cx,
            );
        });
        cx.run_until_parked();
        // Simulate an unrelated app repaint (e.g., commit files finishing) so
        // `CommitGraphBodyView` takes the `.cached(...)` path.
        app.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();

        assert_eq!(
            cx.read(|cx| {
                app.read(cx)
                    .active_tab()
                    .and_then(|tab| tab.read(cx).selected_commit())
            }),
            Some([row as u8; 20])
        );
        let accent = cx.read(|cx| cx.theme().colors.accent);
        let expected_y = viewport.top() + row_height * row as f32 + px(1.0);
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let scale = window.scale_factor();
            let has_selected_row = window.painted_quads().into_iter().any(|quad| {
                (quad.bounds.origin.y.as_f32() - f32::from(expected_y) * scale).abs() < 0.5
                    && quad.background == fill(window.bounds(), accent).background
            });
            assert!(
                has_selected_row,
                "row {row} must remain visually selected after cached redraw"
            );
        });
    }
}

#[test]
fn wip_row_for_uses_unified_layout_wip_row_on_straight_lane() {
    let mut history = test_history();
    // Commit 0 sits above HEAD (commit 1); unified layout treats WIP as a commit
    // before commit 0 so WIP and HEAD share lane 0 in a straight vertical line.
    history.commits[0].parents = vec![history.commits[1].oid].into();
    history.head = Some(history.commits[1].oid);
    let layout = crate::app::layout_history_graph_with_colors(&history, true, true, None, None);

    let wip = wip_row_for(&history, &layout, 2, None).expect("wip row");
    assert_eq!(wip.head_commit_index, Some(1));
    assert_eq!(wip.lane, 0);
    assert_eq!(wip.head_lane, 0);
    assert_eq!(
        wip.lane, wip.head_lane,
        "WIP dashed line must go straight up on the same lane as HEAD"
    );
    assert_ne!(
        layout.rows[0].lane, 0,
        "commit above HEAD must not collide with WIP's straight lane"
    );
}

#[test]
fn wip_row_stays_visible_when_head_is_outside_truncated_history_window() {
    let mut history = test_history();
    history.commits[0].parents = vec![history.commits[1].oid].into();
    history.commits[1].parents = vec![history.commits[2].oid].into();
    // HEAD points to an older commit outside the loaded truncated window.
    history.head = Some([99; 20]);
    history.truncated = true;

    let layout = crate::app::layout_history_graph_with_colors(&history, false, true, None, None);
    let wip_graph_row = layout
        .wip_row
        .as_ref()
        .expect("truncated window must still emit a unified WIP row when HEAD is unloaded");
    assert!(
        wip_graph_row
            .dashed_outgoing_lanes()
            .contains(&wip_graph_row.lane),
        "WIP outgoing lane toward unloaded HEAD must be dashed"
    );
    for row in &layout.rows {
        assert!(
            row.dashed_lanes().contains(&wip_graph_row.lane),
            "WIP dashed lane must continue straight down through the truncated window"
        );
    }

    let wip = wip_row_for(&history, &layout, 1, None).expect("wip row visible in truncated window");
    assert_eq!(wip.head_commit_index, None);
    assert_eq!(wip.lane, wip_graph_row.lane);
    assert_eq!(wip.head_lane, wip_graph_row.lane);
    assert_eq!(wip.change_count, 1);

    // Fallback path when unified WIP layout has not been computed yet.
    let plain_layout =
        crate::app::layout_history_graph_with_colors(&history, false, false, None, None);
    assert!(plain_layout.wip_row.is_none());
    let fallback_wip =
        wip_row_for(&history, &plain_layout, 1, None).expect("fallback wip row visible");
    assert_eq!(fallback_wip.head_commit_index, None);
    assert_eq!(fallback_wip.change_count, 1);
}

#[test]
fn wip_row_stays_hidden_when_head_is_filtered_out_of_complete_history() {
    let mut history = test_history();
    // Complete history (truncated = false) where HEAD is absent (e.g. Solo/Hide filter).
    history.head = Some([99; 20]);
    history.truncated = false;

    let layout = crate::app::layout_history_graph_with_colors(&history, true, true, None, None);
    assert!(layout.wip_row.is_none());
    assert_eq!(wip_row_for(&history, &layout, 1, None), None);
}

#[test]
fn ref_slot_badges_mark_worktree_branches_and_uncommitted_changes() {
    let main_path = std::path::PathBuf::from("/tmp/repo-main");
    let linked_current_path = std::path::PathBuf::from("/tmp/repo-wt-current");
    let linked_other_path = std::path::PathBuf::from("/tmp/repo-wt-other");
    let mut snapshot = githunk_git_core::RepoSnapshot {
        context: githunk_git_core::RepoContext {
            work_dir: linked_current_path.clone(),
            git_dir: linked_current_path.join(".git"),
            common_dir: main_path.join(".git"),
            parent_stack: Vec::new(),
        },
        branch: "feat/current".into(),
        head: None,
        merge_head: None,
        cherry_pick_head: None,
        revert_head: None,
        rebase_in_progress: false,
        bisect_in_progress: false,
        branches: vec![
            "main".into(),
            "feat/current".into(),
            "feat/other-wt".into(),
            "other".into(),
        ],
        remote_branches: Vec::new(),
        tags: Vec::new(),
        branch_tips: Vec::new(),
        tag_tips: Vec::new(),
        branch_upstreams: Vec::new(),
        remotes: Vec::new(),
        remote_url: None,
        refs_fingerprint: 1,
        sidebar_fingerprint: 1,
        remote_and_tag_refs_stamp: None,
        stashes: Vec::new(),
        worktrees: vec![
            githunk_git_core::WorktreeInfo {
                path: main_path.clone(),
                branch: Some("main".into()),
                is_current: false,
                is_main: true,
                uncommitted_changes: 3,
                ahead: 0,
                behind: 0,
            },
            githunk_git_core::WorktreeInfo {
                path: linked_current_path.clone(),
                branch: Some("feat/current".into()),
                is_current: true,
                is_main: false,
                uncommitted_changes: 7,
                ahead: 0,
                behind: 0,
            },
            githunk_git_core::WorktreeInfo {
                path: linked_other_path.clone(),
                branch: Some("feat/other-wt".into()),
                is_current: false,
                is_main: false,
                uncommitted_changes: 120,
                ahead: 0,
                behind: 0,
            },
        ],
        submodules: Vec::new(),
        changes: Vec::new(),
    };

    let meta = RefSlotMetadata::from_snapshot(Some(&snapshot));

    // Current HEAD worktree is excluded from branch badge worktree/uncommitted decorations
    // because its uncommitted changes are already shown on the WIP row.
    let head_badges = build_ref_slot_badges(&["HEAD -> feat/current".into()], &meta);
    assert_eq!(head_badges.len(), 1);
    assert_eq!(head_badges[0].leading_icon, Some(AssetIconName::Check));
    assert_eq!(head_badges[0].uncommitted_changes, 0);
    assert!(
        !head_badges[0]
            .tooltip_lines
            .iter()
            .any(|line| line.contains(&linked_current_path.display().to_string()))
    );

    // Non-current main worktree: House leading icon + 3 uncommitted.
    let main_badges = build_ref_slot_badges(&["main".into()], &meta);
    assert_eq!(main_badges.len(), 1);
    assert_eq!(main_badges[0].leading_icon, Some(AssetIconName::House));
    assert_eq!(main_badges[0].uncommitted_changes, 3);
    assert!(
        main_badges[0]
            .tooltip_lines
            .iter()
            .any(|line| line.contains(&main_path.display().to_string()))
    );

    // Non-current linked worktree: FolderGit2 leading icon + 120 uncommitted.
    let other_wt_badges = build_ref_slot_badges(&["feat/other-wt".into()], &meta);
    assert_eq!(other_wt_badges.len(), 1);
    assert_eq!(
        other_wt_badges[0].leading_icon,
        Some(AssetIconName::FolderGit2)
    );
    assert_eq!(other_wt_badges[0].uncommitted_changes, 120);
    assert!(
        other_wt_badges[0]
            .tooltip_lines
            .iter()
            .any(|line| line.contains(&linked_other_path.display().to_string()))
    );
    assert!(
        other_wt_badges[0]
            .tooltip_lines
            .iter()
            .any(|line| line.contains("120"))
    );

    // Non-worktree local branch has no worktree icon or uncommitted changes.
    let other_badges = build_ref_slot_badges(&["other".into()], &meta);
    assert_eq!(other_badges.len(), 1);
    assert_eq!(other_badges[0].leading_icon, None);
    assert_eq!(other_badges[0].uncommitted_changes, 0);

    // Changing another worktree's uncommitted_changes updates fingerprint so CommitTextCache invalidates.
    snapshot.worktrees[0].uncommitted_changes = 4;
    let meta_updated = RefSlotMetadata::from_snapshot(Some(&snapshot));
    assert_ne!(meta.fingerprint, meta_updated.fingerprint);

    // Single-worktree repository produces no worktree badge metadata at all.
    let mut single_wt = snapshot.clone();
    single_wt.worktrees.retain(|wt| wt.is_current);
    let single_meta = RefSlotMetadata::from_snapshot(Some(&single_wt));
    assert!(single_meta.worktrees.is_empty());
    let single_head = build_ref_slot_badges(&["HEAD -> feat/current".into()], &single_meta);
    assert_eq!(single_head[0].leading_icon, Some(AssetIconName::Check));
    assert_eq!(single_head[0].uncommitted_changes, 0);
}

#[gpui_kit::test]
fn prepare_ref_slot_renders_worktree_icon_and_capped_uncommitted_count(
    cx: &mut gpui_kit::TestAppContext,
) {
    let main_path = std::path::PathBuf::from("/tmp/repo-main");
    let linked_path = std::path::PathBuf::from("/tmp/repo-wt");
    let metadata = RefSlotMetadata {
        branch_upstreams: std::collections::HashMap::new(),
        remote_names_longest_first: Vec::new(),
        worktrees: [
            (
                "main".to_owned(),
                WorktreeBranchMeta {
                    is_main: true,
                    uncommitted_changes: 3,
                    path: main_path,
                },
            ),
            (
                "feat/wt".to_owned(),
                WorktreeBranchMeta {
                    is_main: false,
                    uncommitted_changes: 120,
                    path: linked_path,
                },
            ),
        ]
        .into_iter()
        .collect(),
        fingerprint: 1,
    };

    with_shaping_window(cx, |window| {
        // HEAD badge never shows worktree icon or uncommitted count.
        let head_slot = prepare_ref_slot(
            &["HEAD -> feat/wt".into()],
            &metadata,
            px(300.0),
            ThemeColor::default().foreground,
            ThemeColor::default().warning,
            "",
            githunk_git_core::SearchOptions::default(),
            None,
            window,
        )
        .expect("HEAD slot");
        assert_eq!(head_slot.leading_icon, Some(AssetIconName::Check));
        assert!(head_slot.uncommitted_label.is_none());

        // Non-HEAD linked worktree branch shows FolderGit2 + capped "99+".
        let linked_slot = prepare_ref_slot(
            &["feat/wt".into()],
            &metadata,
            px(300.0),
            ThemeColor::default().foreground,
            ThemeColor::default().warning,
            "",
            githunk_git_core::SearchOptions::default(),
            None,
            window,
        )
        .expect("linked worktree slot");
        assert_eq!(linked_slot.leading_icon, Some(AssetIconName::FolderGit2));
        assert_eq!(
            linked_slot
                .uncommitted_label
                .as_ref()
                .map(|label| label.text.as_str()),
            Some("99+")
        );

        // Non-HEAD main worktree branch shows House + "3".
        let main_slot = prepare_ref_slot(
            &["main".into()],
            &metadata,
            px(300.0),
            ThemeColor::default().foreground,
            ThemeColor::default().warning,
            "",
            githunk_git_core::SearchOptions::default(),
            None,
            window,
        )
        .expect("main worktree slot");
        assert_eq!(main_slot.leading_icon, Some(AssetIconName::House));
        assert_eq!(
            main_slot
                .uncommitted_label
                .as_ref()
                .map(|label| label.text.as_str()),
            Some("3")
        );
    });
}
