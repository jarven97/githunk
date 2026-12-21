use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct HoveredCommit {
    pub(super) oid: [u8; 20],
    pub(super) index: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CommitGraphTooltipColumn {
    Ref,
    Subject,
    Date,
    Author,
    Commit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CommitGraphTooltipTarget {
    pub(super) commit: HoveredCommit,
    pub(super) visual_index: usize,
    pub(super) column: CommitGraphTooltipColumn,
}

pub(super) struct CommitGraphTooltip {
    pub(super) target: CommitGraphTooltipTarget,
    pub(super) text: String,
    pub(super) bounds: Bounds<gpui_kit::Pixels>,
}

#[derive(Default)]
pub(super) struct CommitGraphHover {
    pub(super) position: Option<gpui_kit::Point<gpui_kit::Pixels>>,
}

impl CommitGraphHover {
    pub(super) fn hovered_wip(
        &self,
        wip_offset: usize,
        viewport: Bounds<gpui_kit::Pixels>,
        offset_y: f32,
        row_height: gpui_kit::Pixels,
        commit_count: usize,
    ) -> bool {
        if wip_offset == 0 {
            return false;
        }
        self.position.is_some_and(|position| {
            commit_at_position(
                position,
                viewport,
                offset_y,
                row_height,
                commit_count + wip_offset,
            ) == Some(0)
        })
    }

    pub(super) fn hovered_commit(
        &self,
        commits: &githunk_core::CommitHistory,
        wip_offset: usize,
        viewport: Bounds<gpui_kit::Pixels>,
        offset_y: f32,
        row_height: gpui_kit::Pixels,
    ) -> Option<HoveredCommit> {
        hovered_commit_at_position(
            commits,
            wip_offset,
            self.position?,
            viewport,
            offset_y,
            row_height,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn tooltip_target(
        &self,
        commits: &githunk_core::CommitHistory,
        wip_offset: usize,
        viewport: Bounds<gpui_kit::Pixels>,
        offset_y: f32,
        row_height: gpui_kit::Pixels,
        visible_columns: &[CommitGraphColumn],
        column_widths: [f32; 6],
        rem_size: gpui_kit::Pixels,
    ) -> Option<CommitGraphTooltipTarget> {
        tooltip_target_at_position_for(
            commits,
            wip_offset,
            self.position?,
            viewport,
            offset_y,
            row_height,
            visible_columns,
            column_widths,
            rem_size,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn update_position(
        &mut self,
        position: Option<gpui_kit::Point<gpui_kit::Pixels>>,
        commits: &githunk_core::CommitHistory,
        wip_offset: usize,
        viewport: Bounds<gpui_kit::Pixels>,
        offset_y: f32,
        row_height: gpui_kit::Pixels,
        visible_columns: &[CommitGraphColumn],
        column_widths: [f32; 6],
        rem_size: gpui_kit::Pixels,
    ) -> bool {
        let previous = (
            self.hovered_wip(
                wip_offset,
                viewport,
                offset_y,
                row_height,
                commits.commits.len(),
            ),
            self.hovered_commit(commits, wip_offset, viewport, offset_y, row_height),
            self.tooltip_target(
                commits,
                wip_offset,
                viewport,
                offset_y,
                row_height,
                visible_columns,
                column_widths,
                rem_size,
            ),
        );
        self.position = position;
        let next = (
            self.hovered_wip(
                wip_offset,
                viewport,
                offset_y,
                row_height,
                commits.commits.len(),
            ),
            self.hovered_commit(commits, wip_offset, viewport, offset_y, row_height),
            self.tooltip_target(
                commits,
                wip_offset,
                viewport,
                offset_y,
                row_height,
                visible_columns,
                column_widths,
                rem_size,
            ),
        );
        previous != next
    }
}

pub(super) fn hovered_commit_at_position(
    commits: &githunk_core::CommitHistory,
    wip_offset: usize,
    position: gpui_kit::Point<gpui_kit::Pixels>,
    viewport: Bounds<gpui_kit::Pixels>,
    offset_y: f32,
    row_height: gpui_kit::Pixels,
) -> Option<HoveredCommit> {
    let visual_index = commit_at_position(
        position,
        viewport,
        offset_y,
        row_height,
        commits.commits.len() + wip_offset,
    )?;
    let index = visual_index.checked_sub(wip_offset)?;
    Some(HoveredCommit {
        oid: commits.commits.get(index)?.oid,
        index,
    })
}

pub(super) fn commit_graph_tooltip_trigger_id(
    tab_id: u64,
    target: CommitGraphTooltipTarget,
) -> String {
    let column = match target.column {
        CommitGraphTooltipColumn::Ref => "ref",
        CommitGraphTooltipColumn::Subject => "subject",
        CommitGraphTooltipColumn::Date => "date",
        CommitGraphTooltipColumn::Author => "author",
        CommitGraphTooltipColumn::Commit => "commit",
    };
    format!(
        "commit-graph-text-tooltip:{tab_id}:{:?}:{column}",
        target.commit.oid
    )
}

pub(super) fn commit_graph_tooltip_trigger(
    tooltip: &CommitGraphTooltip,
    tab_id: u64,
    viewport: Bounds<gpui_kit::Pixels>,
) -> AnyElement {
    div()
        .absolute()
        .left(tooltip.bounds.origin.x - viewport.origin.x)
        .top(tooltip.bounds.origin.y - viewport.origin.y)
        .w(tooltip.bounds.size.width)
        .h(tooltip.bounds.size.height)
        .id(commit_graph_tooltip_trigger_id(tab_id, tooltip.target))
        .test_support()
        .debug_selector(|| "commit-graph-text-tooltip".into())
        .into_any_element()
}

struct CommitGraphTooltipState {
    text: String,
    max_width: gpui_kit::Pixels,
}

pub(super) type TooltipHoverCallback = Rc<dyn Fn(bool, &mut gpui_kit::App)>;

pub(super) fn commit_graph_tooltip_overlay(
    tooltip: &CommitGraphTooltip,
    tab_id: u64,
    max_width: gpui_kit::Pixels,
    max_height: gpui_kit::Pixels,
    on_popup_hover: TooltipHoverCallback,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> AnyElement {
    let state = window.use_keyed_state(
        gpui_kit::ElementId::from(("commit-graph-tooltip-state", tab_id)),
        cx,
        |_, _| CommitGraphTooltipState {
            text: tooltip.text.clone(),
            max_width,
        },
    );
    let text_changed = {
        let current = state.read(cx);
        current.text != tooltip.text || current.max_width != max_width
    };
    if text_changed {
        let next_text = tooltip.text.clone();
        state.update(cx, |s, _| {
            s.text = next_text;
            s.max_width = max_width;
        });
    }
    let state_for_tooltip = state.clone();
    let content = window.use_keyed_state(
        gpui_kit::ElementId::from(("commit-graph-tooltip-content", tab_id)),
        cx,
        |_, _| {
            Tooltip::element(move |_, cx| {
                let current = state_for_tooltip.read(cx);
                let container = div()
                    .id("commit-graph-text-tooltip-content")
                    .test_support()
                    .debug_selector(|| "commit-graph-text-tooltip-content".into())
                    .max_w(current.max_width)
                    .whitespace_normal();
                if current.text.contains('\n') {
                    container.flex().flex_col().gap_0p5().children(
                        current
                            .text
                            .split('\n')
                            .map(|line| div().child(line.to_owned())),
                    )
                } else {
                    container.child(current.text.clone())
                }
            })
            .max_w(max_width)
            .whitespace_normal()
        },
    );
    deferred(
        TooltipPositioner::new(tooltip.bounds).child(
            div()
                .id("commit-graph-text-tooltip-popup")
                .test_support()
                .debug_selector(|| "commit-graph-text-tooltip-popup".into())
                .aria_label(tooltip.text.clone())
                .max_h(max_height)
                .overflow_y_scroll()
                .on_hover(move |hovered, _, cx| {
                    on_popup_hover(*hovered, cx);
                })
                .child(content),
        ),
    )
    .with_priority(COMMIT_GRAPH_TOOLTIP_PRIORITY)
    .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn tooltip_target_bounds_for(
    viewport: Bounds<gpui_kit::Pixels>,
    index: usize,
    row_height: gpui_kit::Pixels,
    visible_columns: &[CommitGraphColumn],
    column_widths: [f32; 6],
    column: CommitGraphTooltipColumn,
    offset_y: gpui_kit::Pixels,
    rem_size: gpui_kit::Pixels,
) -> Option<Bounds<gpui_kit::Pixels>> {
    let graph_column = match column {
        CommitGraphTooltipColumn::Ref => CommitGraphColumn::Ref,
        CommitGraphTooltipColumn::Subject => CommitGraphColumn::Description,
        CommitGraphTooltipColumn::Date => CommitGraphColumn::Date,
        CommitGraphTooltipColumn::Author => CommitGraphColumn::Author,
        CommitGraphTooltipColumn::Commit => CommitGraphColumn::Commit,
    };
    let col_left = column_text_left_for(viewport, visible_columns, column_widths, graph_column)?;
    let text_width = column_text_width(column_widths, graph_column, rem_size);
    let (left, width) = if column == CommitGraphTooltipColumn::Ref {
        (
            col_left + refs_inset(rem_size),
            text_width + px(TAG_HORIZONTAL_PADDING * 2.0),
        )
    } else {
        (col_left, text_width)
    };
    Some(Bounds::new(
        point(left, viewport.top() + row_height * index as f32 - offset_y),
        size(width, row_height),
    ))
}

#[cfg(test)]
pub(super) fn tooltip_target_bounds(
    viewport: Bounds<gpui_kit::Pixels>,
    index: usize,
    row_height: gpui_kit::Pixels,
    column_widths: [f32; 6],
    column: CommitGraphTooltipColumn,
    offset_y: gpui_kit::Pixels,
    rem_size: gpui_kit::Pixels,
) -> Bounds<gpui_kit::Pixels> {
    tooltip_target_bounds_for(
        viewport,
        index,
        row_height,
        &CommitGraphColumn::DEFAULT_ORDER,
        column_widths,
        column,
        offset_y,
        rem_size,
    )
    .expect("default columns include all tooltip columns")
}

#[allow(clippy::too_many_arguments)]
pub(super) fn tooltip_target_at_position_for(
    commits: &githunk_core::CommitHistory,
    wip_offset: usize,
    position: gpui_kit::Point<gpui_kit::Pixels>,
    viewport: Bounds<gpui_kit::Pixels>,
    offset_y: f32,
    row_height: gpui_kit::Pixels,
    visible_columns: &[CommitGraphColumn],
    column_widths: [f32; 6],
    rem_size: gpui_kit::Pixels,
) -> Option<CommitGraphTooltipTarget> {
    let visual_index = commit_at_position(
        position,
        viewport,
        offset_y,
        row_height,
        commits.commits.len() + wip_offset,
    )?;
    let index = visual_index.checked_sub(wip_offset)?;
    let commit = commits.commits.get(index)?;
    [
        CommitGraphTooltipColumn::Ref,
        CommitGraphTooltipColumn::Subject,
        CommitGraphTooltipColumn::Date,
        CommitGraphTooltipColumn::Author,
        CommitGraphTooltipColumn::Commit,
    ]
    .into_iter()
    .find_map(|column| {
        if column == CommitGraphTooltipColumn::Ref && commit.refs.is_empty() {
            return None;
        }
        let bounds = tooltip_target_bounds_for(
            viewport,
            visual_index,
            row_height,
            visible_columns,
            column_widths,
            column,
            px(offset_y),
            rem_size,
        )?;
        (position.x >= bounds.left()
            && position.x < bounds.right()
            && position.y >= bounds.top()
            && position.y < bounds.bottom())
        .then_some(CommitGraphTooltipTarget {
            commit: HoveredCommit {
                oid: commit.oid,
                index,
            },
            visual_index,
            column,
        })
    })
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(super) fn tooltip_target_at_position(
    commits: &githunk_core::CommitHistory,
    wip_offset: usize,
    position: gpui_kit::Point<gpui_kit::Pixels>,
    viewport: Bounds<gpui_kit::Pixels>,
    offset_y: f32,
    row_height: gpui_kit::Pixels,
    column_widths: [f32; 6],
    rem_size: gpui_kit::Pixels,
) -> Option<CommitGraphTooltipTarget> {
    tooltip_target_at_position_for(
        commits,
        wip_offset,
        position,
        viewport,
        offset_y,
        row_height,
        &CommitGraphColumn::DEFAULT_ORDER,
        column_widths,
        rem_size,
    )
}
