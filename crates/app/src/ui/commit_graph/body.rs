use super::*;

pub(crate) type GraphBoolQueryFn = Rc<dyn Fn(&gpui_kit::App) -> bool>;
pub(crate) type GraphActionFn = Rc<dyn Fn(&mut gpui_kit::App)>;
pub(crate) type GraphWindowActionFn = Rc<dyn Fn(&mut gpui_kit::Window, &mut gpui_kit::App)>;
pub(crate) type GraphBranchFn = Rc<dyn Fn(String, &mut gpui_kit::App)>;
pub(crate) type GraphWindowBranchFn = Rc<dyn Fn(String, &mut gpui_kit::Window, &mut gpui_kit::App)>;
pub(crate) type GraphOidFn = Rc<dyn Fn([u8; 20], &mut gpui_kit::App)>;
pub(crate) type GraphWindowOidFn = Rc<dyn Fn([u8; 20], &mut gpui_kit::Window, &mut gpui_kit::App)>;
pub(crate) type GraphOffsetYFn = Rc<dyn Fn(f32, &mut gpui_kit::App)>;

#[derive(Clone)]
pub(crate) struct CommitGraphBodyHost {
    pub(crate) is_resizing: GraphBoolQueryFn,
    pub(crate) on_select_working_tree: GraphActionFn,
    pub(crate) on_toggle_working_tree_selection: GraphWindowActionFn,
    pub(crate) on_checkout_local_branch: GraphBranchFn,
    pub(crate) on_checkout_remote_branch: GraphWindowBranchFn,
    pub(crate) on_toggle_commit_selection: GraphWindowOidFn,
    pub(crate) on_select_commit: GraphOidFn,
    pub(crate) on_scroll_offset_y: GraphOffsetYFn,
    pub(crate) on_stash_changes: GraphActionFn,
    pub(crate) on_stage_all: GraphActionFn,
    pub(crate) on_unstage_all: GraphActionFn,
    pub(crate) on_discard_all: GraphWindowActionFn,
    pub(crate) sidebar_host: crate::ui::sidebar::SidebarHost,
}

pub(super) const SCROLL_GESTURE_TIMEOUT: Duration = Duration::from_millis(120);
pub(super) const SCROLL_AXIS_UNLOCK_RATIO: f32 = 1.9;
pub(super) const SCROLL_AXIS_UNLOCK_MIN_DELTA: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GraphScrollAxis {
    Horizontal,
    Vertical,
}

#[derive(Default)]
pub(super) struct GraphScrollGesture {
    pub(super) last_event: Option<Instant>,
    pub(super) axis: Option<GraphScrollAxis>,
}

impl GraphScrollGesture {
    pub(super) fn resolve(
        &mut self,
        delta: Point<Pixels>,
        precise: bool,
        touch_phase: TouchPhase,
        shift: bool,
        can_scroll_x: bool,
    ) -> Point<Pixels> {
        self.resolve_at(
            delta,
            precise,
            touch_phase,
            shift,
            can_scroll_x,
            Instant::now(),
        )
    }

    pub(super) fn resolve_at(
        &mut self,
        mut delta: Point<Pixels>,
        precise: bool,
        touch_phase: TouchPhase,
        shift: bool,
        can_scroll_x: bool,
        now: Instant,
    ) -> Point<Pixels> {
        if shift && delta.x == px(0.0) && delta.y != px(0.0) {
            delta = if can_scroll_x {
                point(delta.y, px(0.0))
            } else {
                point(px(0.0), px(0.0))
            };
        } else if !can_scroll_x {
            delta.x = px(0.0);
        }

        let abs_x = f32::from(delta.x).abs();
        let abs_y = f32::from(delta.y).abs();
        let lock = |axis: GraphScrollAxis| match axis {
            GraphScrollAxis::Horizontal => point(delta.x, px(0.0)),
            GraphScrollAxis::Vertical => point(px(0.0), delta.y),
        };
        let dominant = || {
            if abs_x > abs_y {
                GraphScrollAxis::Horizontal
            } else {
                GraphScrollAxis::Vertical
            }
        };

        if matches!(touch_phase, TouchPhase::Ended | TouchPhase::Cancelled) {
            let axis = self.axis.unwrap_or_else(dominant);
            self.last_event = None;
            self.axis = None;
            return if abs_x == 0.0 && abs_y == 0.0 {
                point(px(0.0), px(0.0))
            } else {
                lock(axis)
            };
        }

        if abs_x == 0.0 && abs_y == 0.0 {
            if touch_phase == TouchPhase::Started {
                self.last_event = None;
                self.axis = None;
            }
            return point(px(0.0), px(0.0));
        }

        if !precise {
            self.last_event = None;
            self.axis = None;
            return lock(dominant());
        }

        let starts_new_gesture = touch_phase == TouchPhase::Started
            || self
                .last_event
                .is_none_or(|last| now.duration_since(last) >= SCROLL_GESTURE_TIMEOUT);
        let mut axis = if starts_new_gesture {
            dominant()
        } else {
            self.axis.unwrap_or_else(dominant)
        };
        if !starts_new_gesture && abs_x.max(abs_y) >= SCROLL_AXIS_UNLOCK_MIN_DELTA {
            match axis {
                GraphScrollAxis::Vertical
                    if abs_x > abs_y && abs_x >= abs_y * SCROLL_AXIS_UNLOCK_RATIO =>
                {
                    axis = GraphScrollAxis::Horizontal;
                }
                GraphScrollAxis::Horizontal
                    if abs_y > abs_x && abs_y >= abs_x * SCROLL_AXIS_UNLOCK_RATIO =>
                {
                    axis = GraphScrollAxis::Vertical;
                }
                _ => {}
            }
        }

        self.last_event = Some(now);
        self.axis = Some(axis);
        lock(axis)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct CommitGraphThemeKey {
    pub(super) mode: ThemeMode,
    pub(super) radius_bits: u32,
    pub(super) colors_hash: u64,
}

impl CommitGraphThemeKey {
    pub(super) fn from_app(cx: &gpui_kit::App) -> Self {
        let theme = cx.theme();
        let colors = theme.colors;
        let mut hasher = DefaultHasher::new();
        for color in [
            colors.background,
            colors.foreground,
            colors.accent,
            colors.accent_foreground,
            colors.muted_foreground,
            colors.list_hover,
            colors.list_even,
            colors.list_active,
            colors.info,
            colors.success,
            colors.primary,
            colors.border,
        ] {
            hsla_bits(color).hash(&mut hasher);
        }
        lane_palette_hash(colors).hash(&mut hasher);
        Self {
            mode: theme.mode,
            radius_bits: f32::from(theme.radius).to_bits(),
            colors_hash: hasher.finish(),
        }
    }
}

#[derive(Clone)]
pub(super) struct CommitGraphBodyState {
    pub(super) tab_id: u64,
    pub(super) worktree: PathBuf,
    pub(super) commits: Arc<githunk_git_core::CommitHistory>,
    pub(super) layout: Arc<GraphLayout>,
    pub(super) selected_commits: SelectedCommits,
    pub(super) comparison_pair: Option<githunk_git_core::CommitPair>,
    pub(super) search_match: Option<[u8; 20]>,
    pub(super) search_query: SharedString,
    pub(super) search_options: githunk_git_core::SearchOptions,
    pub(super) author_filter_active: bool,
    pub(super) author_filter_matches: Arc<HashSet<[u8; 20]>>,
    pub(super) dim_non_current_branch: bool,
    pub(super) current_branch_commits: Arc<HashSet<[u8; 20]>>,
    pub(super) ref_metadata: Arc<RefSlotMetadata>,
    pub(super) working_tree_change_count: usize,
    pub(super) merge_head: Option<[u8; 20]>,
    pub(super) working_tree_selected: bool,
    pub(super) visible_columns: Vec<CommitGraphColumn>,
    pub(super) raw_column_widths: [f32; 6],
    pub(super) column_widths: [f32; 6],
}

impl CommitGraphBodyState {
    pub(super) fn matches(&self, other: &Self) -> bool {
        self.tab_id == other.tab_id
            && self.worktree == other.worktree
            && Arc::ptr_eq(&self.commits, &other.commits)
            && Arc::ptr_eq(&self.layout, &other.layout)
            && self.selected_commits == other.selected_commits
            && self.comparison_pair == other.comparison_pair
            && self.search_match == other.search_match
            && self.search_query == other.search_query
            && self.search_options == other.search_options
            && self.author_filter_active == other.author_filter_active
            && Arc::ptr_eq(&self.author_filter_matches, &other.author_filter_matches)
            && self.dim_non_current_branch == other.dim_non_current_branch
            && Arc::ptr_eq(&self.current_branch_commits, &other.current_branch_commits)
            && self.ref_metadata.fingerprint == other.ref_metadata.fingerprint
            && self.working_tree_change_count == other.working_tree_change_count
            && self.merge_head == other.merge_head
            && self.working_tree_selected == other.working_tree_selected
            && self.visible_columns == other.visible_columns
            && self.raw_column_widths.map(f32::to_bits) == other.raw_column_widths.map(f32::to_bits)
            && self.column_widths.map(f32::to_bits) == other.column_widths.map(f32::to_bits)
    }
}

const REF_STACK_ROW_HEIGHT_REMS: f32 = 22.0 / 16.0;
const REF_STACK_PADDING_Y: f32 = 2.0;

#[derive(Clone, Debug)]
pub(super) struct ExpandedRefStack {
    pub(super) oid: [u8; 20],
    pub(super) badges: Vec<RefSlotBadge>,
    pub(super) lane_color: gpui_kit::Hsla,
    pub(super) row_height: f32,
    /// Bounds in window coordinates.
    pub(super) bounds: Bounds<gpui_kit::Pixels>,
    pub(super) hovered_index: Option<usize>,
}

impl ExpandedRefStack {
    pub(super) fn contains(&self, pos: Point<Pixels>) -> bool {
        pos.x >= self.bounds.left()
            && pos.x <= self.bounds.right()
            && pos.y >= self.bounds.top()
            && pos.y <= self.bounds.bottom()
    }

    pub(super) fn badge_index_at(&self, pos: Point<Pixels>) -> Option<usize> {
        if !self.contains(pos) {
            return None;
        }
        let rel_y = f32::from(pos.y - self.bounds.origin.y) - REF_STACK_PADDING_Y;
        if rel_y < 0.0 {
            return None;
        }
        let idx = (rel_y / self.row_height.max(1.0)).floor() as usize;
        (idx < self.badges.len()).then_some(idx)
    }
}

pub(crate) struct CommitGraphBodyView {
    pub(super) host: Option<CommitGraphBodyHost>,
    pub(super) tab: Option<Entity<RepoTab>>,
    pub(super) state: Option<CommitGraphBodyState>,
    pub(super) scroll_handle: ScrollHandle,
    pub(super) horizontal_scroll: ScrollHandle,
    pub(super) hover: CommitGraphHover,
    pub(super) expanded_ref_stack: Option<ExpandedRefStack>,
    pub(super) ref_stack_menu_open: bool,
    pub(super) ref_stack_menu_sub: Option<gpui_kit::Subscription>,
    pub(super) text_cache: CommitTextCacheHandle,
    pub(super) scroll_gesture: GraphScrollGesture,
    pub(super) last_scroll_offset: Point<Pixels>,
    pub(super) last_horizontal_offset: Pixels,
    pub(super) last_rem_size: Pixels,
    pub(super) last_scale_factor: f32,
    pub(super) last_theme_key: Option<CommitGraphThemeKey>,
    pub(super) last_locale: String,
    #[cfg(test)]
    pub(super) render_count: usize,
}

impl CommitGraphBodyView {
    pub(crate) fn new(scroll_handle: ScrollHandle, horizontal_scroll: ScrollHandle) -> Self {
        Self {
            host: None,
            tab: None,
            state: None,
            scroll_handle,
            horizontal_scroll,
            hover: CommitGraphHover::default(),
            expanded_ref_stack: None,
            ref_stack_menu_open: false,
            ref_stack_menu_sub: None,
            text_cache: CommitTextCacheHandle::default(),
            scroll_gesture: GraphScrollGesture::default(),
            last_scroll_offset: point(px(0.0), px(0.0)),
            last_horizontal_offset: px(0.0),
            last_rem_size: px(0.0),
            last_scale_factor: 0.0,
            last_theme_key: None,
            last_locale: String::new(),
            #[cfg(test)]
            render_count: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.state.is_none() && self.tab.is_none()
    }

    pub(crate) fn clear(&mut self, cx: &mut Context<Self>) {
        let had_data = self.state.is_some() || self.tab.is_some();
        self.tab = None;
        self.state = None;
        self.hover = CommitGraphHover::default();
        self.expanded_ref_stack = None;
        self.ref_stack_menu_open = false;
        self.ref_stack_menu_sub = None;
        self.text_cache.clear();
        if had_data {
            cx.notify();
        }
    }

    pub(crate) fn clear_if_tab(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        let matches = self.state.as_ref().is_some_and(|s| s.tab_id == tab_id)
            || self.tab.as_ref().is_some_and(|t| t.read(cx).id == tab_id);
        if matches {
            self.clear(cx);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn update_expanded_ref_stack(
        &mut self,
        position: Option<Point<Pixels>>,
        commits: &githunk_git_core::CommitHistory,
        layout: &GraphLayout,
        ref_metadata: &RefSlotMetadata,
        wip_offset: usize,
        viewport: Bounds<Pixels>,
        offset_y: f32,
        row_height: Pixels,
        visible_columns: &[CommitGraphColumn],
        column_widths: [f32; 6],
        rem_size: Pixels,
        colors: ThemeColor,
    ) -> bool {
        let Some(pos) = position else {
            return self.expanded_ref_stack.take().is_some();
        };
        if let Some(stack) = self.expanded_ref_stack.as_mut()
            && stack.contains(pos)
        {
            let next_hover = stack.badge_index_at(pos);
            if stack.hovered_index != next_hover {
                stack.hovered_index = next_hover;
                return true;
            }
            return false;
        }
        let in_ref_col = column_text_left_for(
            viewport,
            visible_columns,
            column_widths,
            CommitGraphColumn::Ref,
        )
        .and_then(|col_left| {
            let left = col_left + refs_inset(rem_size);
            let width = column_text_width(column_widths, CommitGraphColumn::Ref, rem_size)
                + px(TAG_HORIZONTAL_PADDING * 2.0);
            (pos.x >= left && pos.x <= left + width).then_some((left, width))
        });
        let Some((pill_left, pill_width)) = in_ref_col else {
            return self.expanded_ref_stack.take().is_some();
        };
        let Some(visual_index) = commit_at_position(
            pos,
            viewport,
            offset_y,
            row_height,
            commits.commits.len() + wip_offset,
        ) else {
            return self.expanded_ref_stack.take().is_some();
        };
        let Some(commit_index) = visual_index.checked_sub(wip_offset) else {
            return self.expanded_ref_stack.take().is_some();
        };
        let Some(commit) = commits.commits.get(commit_index) else {
            return self.expanded_ref_stack.take().is_some();
        };
        let badges = build_ref_slot_badges(&commit.refs, ref_metadata);
        if badges.len() <= 1 {
            return self.expanded_ref_stack.take().is_some();
        }
        let stack_row_height = f32::from(rems(REF_STACK_ROW_HEIGHT_REMS).to_pixels(rem_size));
        let min_w = f32::from(rems(9.25).to_pixels(rem_size));
        let max_w = f32::from(rems(16.25).to_pixels(rem_size));
        let width = px(f32::from(pill_width).clamp(min_w, max_w));
        let height = px(badges.len() as f32 * stack_row_height + REF_STACK_PADDING_Y * 2.0);
        let ideal_top = viewport.top() + row_height * visual_index as f32 - px(offset_y)
            + (row_height - px(stack_row_height)) / 2.0;
        let max_top = (viewport.bottom() - height - px(4.0)).max(viewport.top() + px(2.0));
        let top = ideal_top.clamp(viewport.top() + px(2.0), max_top);
        let bounds = Bounds::new(point(pill_left, top), size(width, height));
        let palette = lane_palette(colors);
        let color = layout
            .rows
            .get(commit_index)
            .map(|row| lane_color(usize::from(row.color), &palette))
            .unwrap_or(colors.primary);
        let next = ExpandedRefStack {
            oid: commit.oid,
            badges,
            lane_color: color,
            row_height: stack_row_height,
            bounds,
            hovered_index: Some(0),
        };
        let changed = self.expanded_ref_stack.as_ref().is_none_or(|prev| {
            prev.oid != next.oid
                || prev.bounds != next.bounds
                || prev.hovered_index != next.hovered_index
        });
        self.expanded_ref_stack = Some(next);
        changed
    }
}

pub(super) fn snapped_row_height(window: &gpui_kit::Window) -> Pixels {
    px(snap_physical_pixels(
        f32::from(gpui_kit::rems(BASE_ROW_HEIGHT_REMS).to_pixels(window.rem_size())),
        window.scale_factor(),
    ))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn sync_body(
    view: &Entity<CommitGraphBodyView>,
    scroll_handle: &ScrollHandle,
    horizontal_scroll: &ScrollHandle,
    row_height_out: &mut f32,
    lane_step_out: &mut f32,
    offset_y_out: &mut f32,
    host: CommitGraphBodyHost,
    tab: &Entity<RepoTab>,
    next_state: CommitGraphBodyState,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> bool {
    let rem_size = window.rem_size();
    let scale_factor = window.scale_factor();
    let theme_key = CommitGraphThemeKey::from_app(cx);
    let scroll_offset = scroll_handle.offset();
    let horizontal_offset = horizontal_scroll.offset().x;
    let locale = crate::i18n::current();

    let unchanged = {
        let current = view.read(cx);
        let state_matches = current
            .state
            .as_ref()
            .is_some_and(|state| state.matches(&next_state));
        state_matches
            && current.host.is_some()
            && current.tab.as_ref().is_some_and(|t| t == tab)
            && current.last_scroll_offset == scroll_offset
            && current.last_horizontal_offset == horizontal_offset
            && current.last_rem_size == rem_size
            && current.last_scale_factor.to_bits() == scale_factor.to_bits()
            && current.last_theme_key == Some(theme_key)
            && current.last_locale == locale
    };

    *row_height_out = f32::from(snapped_row_height(window));
    *lane_step_out = f32::from(px(snap_physical_pixels(BASE_LANE_STEP, scale_factor)));
    *offset_y_out = f32::from((-scroll_offset.y).max(px(0.0)));

    if unchanged {
        return false;
    }

    let tab_entity = tab.clone();
    view.update(cx, |view, _| {
        let context_changed = view.state.as_ref().is_none_or(|prev| {
            prev.tab_id != next_state.tab_id || prev.worktree != next_state.worktree
        });
        if context_changed {
            view.hover = CommitGraphHover::default();
            view.expanded_ref_stack = None;
            view.ref_stack_menu_open = false;
            view.ref_stack_menu_sub = None;
            view.scroll_gesture = GraphScrollGesture::default();
        }
        view.host = Some(host);
        view.tab = Some(tab_entity);
        view.state = Some(next_state);
        view.last_scroll_offset = scroll_offset;
        view.last_horizontal_offset = horizontal_offset;
        view.last_rem_size = rem_size;
        view.last_scale_factor = scale_factor;
        view.last_theme_key = Some(theme_key);
        view.last_locale = locale;
    });
    true
}

/// Width of the graph column's scrollable content: every lane plus the insets
/// the paint pass puts around the nodes.
///
/// The scrollbar range and a horizontal reveal both read it, so they cannot
/// disagree about where the content ends.
pub(super) fn graph_content_width(
    lane_count: usize,
    lane_step: gpui_kit::Pixels,
    viewport_width: gpui_kit::Pixels,
) -> gpui_kit::Pixels {
    let lanes = lane_count.max(1) as f32 * f32::from(lane_step);
    // Three extra pixels past the trailing inset keep the last node's stroke
    // from sitting exactly on the content edge.
    let content = lanes + LANE_INSET_LEFT + LANE_INSET_RIGHT + 3.0;
    px(content.max(f32::from(viewport_width)))
}

/// Scrolls the graph horizontally so `lane`'s node is inside the column.
///
/// Revealing a commit used to stop at its row. A commit can be on screen
/// vertically and still be off to the side: the graph column only shows as
/// many lanes as fit, and the rest need the horizontal scrollbar. The node is
/// centered when it is outside and left alone when it is already visible,
/// mirroring what the vertical reveal does.
pub(crate) fn reveal_commit_lane(
    visible_columns: &[CommitGraphColumn],
    column_widths: [f32; 6],
    scroll_handle: &ScrollHandle,
    horizontal_scroll: &ScrollHandle,
    lane_step: f32,
    lane: LaneIndex,
    lane_count: usize,
) -> bool {
    let Some(graph_origin) =
        column_left_offset(visible_columns, column_widths, CommitGraphColumn::Graph)
    else {
        return false;
    };
    let graph_col_width = column_widths[CommitGraphColumn::Graph.index()];
    let scroll_width = f32::from(scroll_handle.bounds().size.width);
    let visible_graph_width = if scroll_width > 0.0 {
        graph_col_width.min((scroll_width - f32::from(graph_origin)).max(0.0))
    } else {
        graph_col_width
    };
    let lane_step = if lane_step > 0.0 {
        lane_step
    } else {
        BASE_LANE_STEP
    };
    if graph_col_width <= 0.0 || visible_graph_width <= 0.0 || lane_step <= 0.0 {
        return false;
    }
    let content_width = f32::from(graph_content_width(
        lane_count,
        px(lane_step),
        px(graph_col_width),
    ));
    let max_horizontal = (content_width - graph_col_width).max(0.0);
    if max_horizontal <= 0.0 {
        return false;
    }
    // `paint_history` draws lanes at `graph_column_left + COLUMN_GAP + LANE_INSET_LEFT + LANE_INSET_RIGHT + offset_x`.
    let graph_column_width = visible_graph_width + COLUMN_GAP;
    let lane_x_unscrolled =
        COLUMN_GAP + LANE_INSET_LEFT + LANE_INSET_RIGHT + lane_step * f32::from(lane);
    let offset = f32::from(horizontal_scroll.offset().x);
    let safe_margin = f32::from(commit_node_radius(px(lane_step))) + GRAPH_NODE_EDGE_GAP + 4.0;
    let on_screen = lane_x_unscrolled + offset;
    if on_screen >= safe_margin && on_screen <= graph_column_width - safe_margin {
        return false;
    }
    let target = (graph_column_width * 0.5 - lane_x_unscrolled).clamp(-max_horizontal, 0.0);
    if (target - offset).abs() < 0.5 {
        return false;
    }
    horizontal_scroll.set_offset(point(px(target), horizontal_scroll.offset().y));
    true
}

impl gpui_kit::Render for CommitGraphBodyView {
    fn render(
        &mut self,
        window: &mut gpui_kit::Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        #[cfg(test)]
        {
            self.render_count += 1;
        }
        let Some(state) = self.state.clone() else {
            return div().size_full().into_any_element();
        };
        if state.commits.commits.is_empty() {
            return div().size_full().into_any_element();
        }
        let Some(host) = self.host.clone() else {
            return div().size_full().into_any_element();
        };
        let Some(tab) = self.tab.clone() else {
            return div().size_full().into_any_element();
        };

        let commits = state.commits;
        let layout = state.layout;
        let selected_commits = state.selected_commits;
        let comparison_pair = state.comparison_pair;
        let search_match = state.search_match;
        let search_query = state.search_query;
        let search_options = state.search_options;
        let author_filter_active = state.author_filter_active;
        let author_filter_matches = state.author_filter_matches;
        let dim_non_current_branch = state.dim_non_current_branch;
        let current_branch_commits = state.current_branch_commits;
        let visible_columns = state.visible_columns;
        let raw_column_widths = state.raw_column_widths;
        let column_widths = state.column_widths;
        let colors = cx.theme().colors;

        let row_height = snapped_row_height(window);
        let lane_step = px(snap_physical_pixels(BASE_LANE_STEP, window.scale_factor()));
        let graph_visible = visible_columns.contains(&CommitGraphColumn::Graph);
        let graph_viewport_width = if graph_visible {
            px(column_widths[CommitGraphColumn::Graph.index()])
        } else {
            px(0.0)
        };
        let graph_width = if graph_visible {
            graph_content_width(layout.lane_count, lane_step, graph_viewport_width)
        } else {
            px(0.0)
        };
        let max_horizontal = (graph_width - graph_viewport_width).max(px(0.0));
        let clamped_x = self
            .horizontal_scroll
            .offset()
            .x
            .clamp(-max_horizontal, px(0.0));
        if clamped_x != self.horizontal_scroll.offset().x {
            self.horizontal_scroll.set_offset(point(clamped_x, px(0.0)));
        }
        self.last_scroll_offset = self.scroll_handle.offset();
        self.last_horizontal_offset = clamped_x;

        let viewport = self.scroll_handle.bounds();
        let paint_offset_y = f32::from((-self.scroll_handle.offset().y).max(px(0.0)));
        let wip_row = wip_row_for(
            &commits,
            &layout,
            state.working_tree_change_count,
            state.merge_head,
        );
        let wip_offset = usize::from(wip_row.is_some());
        let working_tree_selected = state.working_tree_selected;
        let paint_hovered_wip = self.hover.hovered_wip(
            wip_offset,
            viewport,
            paint_offset_y,
            row_height,
            commits.commits.len(),
        );
        let paint_hovered =
            self.hover
                .hovered_commit(&commits, wip_offset, viewport, paint_offset_y, row_height);
        let tooltip_target = self
            .hover
            .tooltip_target(
                &commits,
                wip_offset,
                viewport,
                paint_offset_y,
                row_height,
                &visible_columns,
                column_widths,
                window.rem_size(),
            )
            .filter(|target| {
                !(target.column == CommitGraphTooltipColumn::Ref
                    && self.expanded_ref_stack.is_some())
            });
        let tooltip_gutter = rems(1.0).to_pixels(window.rem_size());
        let tooltip_viewport_size = size(
            f32::from(viewport.size.width).min(f32::from(window.viewport_size().width)),
            f32::from(viewport.size.height).min(f32::from(window.viewport_size().height)),
        );
        let tooltip_max_width =
            px((tooltip_viewport_size.width - f32::from(tooltip_gutter) * 2.0).max(0.0));
        let tooltip_max_height =
            px((tooltip_viewport_size.height - f32::from(tooltip_gutter) * 2.0).max(0.0));
        let text_tooltip = tooltip_target.and_then(|target| {
            let commit = commits.commits.get(target.commit.index)?;
            let is_selected = selected_commits.contains(commit.oid);
            let is_search_match = search_match == Some(commit.oid);
            let is_author_dimmed = author_filter_active
                && !author_filter_matches.contains(&commit.oid)
                && !is_selected
                && !is_search_match;
            let is_branch_dimmed = !is_author_dimmed
                && dim_non_current_branch
                && !current_branch_commits.contains(&commit.oid)
                && !is_selected
                && !is_search_match;
            let is_dimmed = is_author_dimmed || is_branch_dimmed;
            let content_opacity = if is_author_dimmed {
                0.28
            } else if is_branch_dimmed {
                0.56
            } else {
                1.0
            };
            let lane_palette = lane_palette(colors);
            let fitted = self.text_cache.0.borrow_mut().get_or_fit(
                &commits,
                &layout,
                &state.ref_metadata,
                target.commit.index,
                column_widths,
                window.rem_size(),
                lane_color(
                    usize::from(layout.rows[target.commit.index].color),
                    &lane_palette,
                )
                .opacity(content_opacity),
                colors,
                is_selected,
                is_search_match,
                content_opacity,
                author_filter_active || dim_non_current_branch,
                is_dimmed,
                &search_query,
                search_options,
                window,
            );
            let text = fitted.tooltip_text(target.column)?.to_owned();
            let bounds = tooltip_target_bounds_for(
                viewport,
                target.visual_index,
                row_height,
                &visible_columns,
                column_widths,
                target.column,
                px(paint_offset_y),
                window.rem_size(),
            )?;
            Some(CommitGraphTooltip {
                target,
                text,
                bounds,
            })
        });
        let text_tooltip =
            text_tooltip.filter(|_| tooltip_max_width > px(0.0) && tooltip_max_height > px(0.0));

        let total_rows = commits.commits.len() + wip_offset;
        let content_height = row_height * total_rows as f32;
        let paint_commits = commits.clone();
        let paint_layout = layout.clone();
        let paint_search_query = search_query.clone();
        let paint_search_options = search_options;
        let paint_author_filter_matches = author_filter_matches.clone();
        let paint_current_branch_commits = current_branch_commits.clone();
        let paint_ref_metadata = state.ref_metadata.clone();
        let paint_horizontal_scroll = self.horizontal_scroll.clone();
        let paint_text_cache = self.text_cache.clone();
        let paint_visible_columns = visible_columns.clone();
        let rendered_viewport_width = f32::from(viewport.size.width);
        let resize_view = cx.entity().downgrade();
        let history_canvas = div()
            .absolute()
            .inset_0()
            .id("commit-history-canvas")
            .debug_selector(|| "commit-history-canvas".into())
            .test_support()
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let live_width = f32::from(bounds.size.width);
                        if rendered_viewport_width > 0.0
                            && (live_width - rendered_viewport_width).abs() > 0.5
                        {
                            let view = resize_view.clone();
                            cx.defer(move |cx| {
                                view.update(cx, |_, cx| cx.notify()).ok();
                            });
                        }
                    },
                    move |bounds, _, window, cx| {
                        let live_width = f32::from(bounds.size.width);
                        let paint_widths = if live_width > 0.0 {
                            resolved_column_widths_for(
                                raw_column_widths,
                                &paint_visible_columns,
                                available_table_width_for(live_width, paint_visible_columns.len()),
                            )
                        } else {
                            column_widths
                        };
                        window.with_content_mask(
                            Some(gpui_kit::ContentMask { bounds }),
                            |window| {
                                paint_history(
                                    bounds,
                                    &paint_commits,
                                    &paint_layout,
                                    wip_row,
                                    working_tree_selected,
                                    &selected_commits,
                                    paint_hovered_wip,
                                    paint_hovered,
                                    comparison_pair,
                                    search_match,
                                    &paint_search_query,
                                    paint_search_options,
                                    author_filter_active,
                                    &paint_author_filter_matches,
                                    dim_non_current_branch,
                                    &paint_current_branch_commits,
                                    &paint_ref_metadata,
                                    colors,
                                    paint_offset_y,
                                    paint_horizontal_scroll.clone(),
                                    row_height,
                                    &paint_visible_columns,
                                    paint_widths,
                                    lane_step,
                                    &paint_text_cache,
                                    window,
                                    cx,
                                );
                            },
                        );
                    },
                )
                .size_full(),
            )
            .into_any_element();

        let tooltip_trigger = text_tooltip
            .as_ref()
            .map(|tooltip| commit_graph_tooltip_trigger(tooltip, state.tab_id, viewport));
        let tooltip_overlay = text_tooltip.as_ref().map(|tooltip| {
            commit_graph_tooltip_overlay(
                tooltip,
                state.tab_id,
                tooltip_max_width,
                tooltip_max_height,
                window,
                cx,
            )
        });

        let click_commits = commits.clone();
        let click_ref_metadata = state.ref_metadata.clone();
        let click_visible_columns = visible_columns.clone();
        let click_column_widths = column_widths;
        let click_scroll = self.scroll_handle.clone();
        let click_host = host.clone();
        let hover_commits = commits.clone();
        let hover_layout = layout.clone();
        let hover_ref_metadata = state.ref_metadata.clone();
        let hover_visible_columns = visible_columns.clone();
        let hover_rem_size = window.rem_size();
        let move_commits = commits.clone();
        let move_layout = layout.clone();
        let move_ref_metadata = state.ref_metadata.clone();
        let move_visible_columns = visible_columns.clone();
        let context_commits = commits.clone();
        let context_ref_metadata = state.ref_metadata.clone();
        let context_visible_columns = visible_columns.clone();
        let context_host = host.clone();
        let context_tab = tab.clone();
        let context_scope = crate::ui::commit_menu::CommitMenuScope::new(tab.read(cx));
        let context_text_cache = self.text_cache.clone();
        let context_view = cx.entity();
        let on_scroll_offset_y = host.on_scroll_offset_y.clone();

        let history_scroll = div()
            .relative()
            .size_full()
            .min_h_0()
            .id("commit-history-scroll")
            .debug_selector(|| "commit-history-scroll".into())
            .test_support()
            .track_scroll(&self.scroll_handle)
            .overflow_hidden()
            .when(paint_hovered_wip || paint_hovered.is_some(), |el| {
                el.cursor_pointer()
            })
            .on_click(move |event, window, cx| {
                if (click_host.is_resizing)(cx) {
                    return;
                }
                let viewport = click_scroll.bounds();
                let offset_y = f32::from((-click_scroll.offset().y).max(px(0.0)));
                let Some(visual_index) = commit_at_position(
                    event.position(),
                    viewport,
                    offset_y,
                    row_height,
                    click_commits.commits.len() + wip_offset,
                ) else {
                    return;
                };
                if wip_offset > 0 && visual_index == 0 {
                    let modifiers = event.modifiers();
                    if modifiers.secondary(cx) || modifiers.control {
                        (click_host.on_toggle_working_tree_selection)(window, cx);
                    } else {
                        (click_host.on_select_working_tree)(cx);
                    }
                    return;
                }
                let commit = &click_commits.commits[visual_index - wip_offset];
                let oid = commit.oid;
                let modifiers = event.modifiers();
                let in_ref_column = column_left_offset(
                    &click_visible_columns,
                    click_column_widths,
                    CommitGraphColumn::Ref,
                )
                .is_some_and(|ref_left| {
                    let start = viewport.left() + ref_left;
                    let end = start
                        + px(click_column_widths[CommitGraphColumn::Ref.index()])
                        + px(COLUMN_GAP);
                    event.position().x >= start && event.position().x < end
                });
                if event.click_count() == 2
                    && in_ref_column
                    && !modifiers.secondary(cx)
                    && !modifiers.control
                    && !modifiers.shift
                    && let Some(target) = build_ref_slot_badges(&commit.refs, &click_ref_metadata)
                        .into_iter()
                        .next()
                        .and_then(|badge| badge.checkout_target)
                {
                    match target {
                        GraphBranchCheckout::Local(branch) => {
                            (click_host.on_checkout_local_branch)(branch, cx);
                        }
                        GraphBranchCheckout::Remote(remote_branch) => {
                            (click_host.on_checkout_remote_branch)(remote_branch, window, cx);
                        }
                    }
                    return;
                }
                // On macOS `secondary` is Command; also accept the
                // physical Control key for additive selection.
                if modifiers.secondary(cx) || modifiers.control {
                    (click_host.on_toggle_commit_selection)(oid, window, cx);
                } else {
                    (click_host.on_select_commit)(oid, cx);
                }
            })
            .on_scroll(
                cx.listener(move |view, event: &gpui_kit::ScrollEvent, window, cx| {
                    if event.modifiers.control || event.modifiers.platform {
                        return;
                    }
                    let viewport = view.scroll_handle.bounds();
                    let delta = event.delta.pixel_delta(window.line_height());
                    let can_scroll_x = graph_width > graph_viewport_width;
                    let resolved = view.scroll_gesture.resolve(
                        delta,
                        event.delta.precise(),
                        event.touch_phase,
                        event.modifiers.shift,
                        can_scroll_x,
                    );
                    if resolved.x != px(0.0) {
                        let max_offset = (graph_width - graph_viewport_width).max(px(0.0));
                        let current_x = view.horizontal_scroll.offset().x;
                        let next_x = scrolled_graph_offset(current_x, resolved.x, max_offset);
                        if next_x != current_x {
                            view.expanded_ref_stack = None;
                            view.horizontal_scroll.set_offset(point(next_x, px(0.0)));
                            view.last_horizontal_offset = next_x;
                            cx.notify();
                        }
                    } else if resolved.y != px(0.0) {
                        let max_offset = (content_height - viewport.size.height).max(px(0.0));
                        let current = view.scroll_handle.offset();
                        let next_y = scrolled_graph_offset(current.y, resolved.y, max_offset);
                        if next_y != current.y {
                            view.expanded_ref_stack = None;
                            view.scroll_handle.set_offset(point(current.x, next_y));
                            view.last_scroll_offset = view.scroll_handle.offset();
                            let offset_y = f32::from((-next_y).max(px(0.0)));
                            on_scroll_offset_y(offset_y, cx);
                            cx.notify();
                        }
                    } else {
                        return;
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .id("commit-history-content")
                    .debug_selector(|| "commit-history-content".into())
                    .test_support()
                    .w_full()
                    .h(content_height)
                    .when(wip_offset > 0, |content| {
                        content.child(
                            div()
                                .id("commit-history-wip-row")
                                .debug_selector(|| "commit-history-wip-row".into())
                                .test_support()
                                .w_full()
                                .h(row_height),
                        )
                    }),
            );

        let ref_stack_overlay = self.expanded_ref_stack.as_ref().map(|stack| {
            let stack_oid = stack.oid;
            let stack_color = stack.lane_color;
            let stack_left = stack.bounds.origin.x - viewport.origin.x;
            let stack_top = stack.bounds.origin.y - viewport.origin.y;
            let stack_width = stack.bounds.size.width;
            let stack_height = stack.bounds.size.height;
            let stack_row_height = stack.row_height;
            let hovered_idx = stack.hovered_index;
            let rows = stack
                .badges
                .iter()
                .enumerate()
                .map(|(idx, badge)| {
                    let is_hovered = hovered_idx == Some(idx);
                    let checkout_target = badge.checkout_target.clone();
                    let is_tag = matches!(
                        badge.menu_target,
                        Some(crate::ui::commit_menu::RefMenuTarget::Tag(_))
                    );
                    let row_host = host.clone();
                    div()
                        .id(gpui_kit::ElementId::Name(
                            format!("commit-graph-ref-stack-row-{idx}").into(),
                        ))
                        .debug_selector(move || format!("commit-graph-ref-stack-row-{idx}"))
                        .test_support()
                        .h(px(stack_row_height))
                        .w_full()
                        .px_2()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .rounded(px(4.0))
                        .cursor_pointer()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .when(is_hovered, |row| row.bg(stack_color.opacity(0.28)))
                        .when(badge.is_head, |row| {
                            row.child(
                                Icon::new(AssetIconName::Check)
                                    .size_3()
                                    .text_color(stack_color)
                                    .flex_none(),
                            )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(badge.label.clone()),
                        )
                        .when(badge.has_local, |row| {
                            row.child(
                                Icon::new(AssetIconName::Laptop)
                                    .size_3()
                                    .text_color(stack_color)
                                    .flex_none(),
                            )
                        })
                        .when(badge.has_remote, |row| {
                            row.child(
                                Icon::new(AssetIconName::Cloud)
                                    .size_3()
                                    .text_color(stack_color)
                                    .flex_none(),
                            )
                        })
                        .when(is_tag, |row| {
                            row.child(
                                Icon::new(AssetIconName::Tag)
                                    .size_3()
                                    .text_color(stack_color)
                                    .flex_none(),
                            )
                        })
                        .on_click(move |event, window, cx| {
                            cx.stop_propagation();
                            let modifiers = event.modifiers();
                            if event.click_count() == 2
                                && !modifiers.secondary(cx)
                                && !modifiers.control
                                && !modifiers.shift
                                && let Some(target) = checkout_target.clone()
                            {
                                match target {
                                    GraphBranchCheckout::Local(branch) => {
                                        (row_host.on_checkout_local_branch)(branch, cx);
                                    }
                                    GraphBranchCheckout::Remote(remote_branch) => {
                                        (row_host.on_checkout_remote_branch)(
                                            remote_branch,
                                            window,
                                            cx,
                                        );
                                    }
                                }
                                return;
                            }
                            (row_host.on_select_commit)(stack_oid, cx);
                        })
                })
                .collect::<Vec<_>>();

            div()
                .id("commit-graph-ref-stack-dropdown")
                .debug_selector(|| "commit-graph-ref-stack-dropdown".into())
                .test_support()
                .absolute()
                .left(stack_left)
                .top(stack_top)
                .w(stack_width)
                .h(stack_height)
                .rounded(px(6.0))
                .bg(colors.popover)
                .border_1()
                .border_color(stack_color.opacity(0.75))
                .shadow_md()
                .overflow_hidden()
                .child(
                    div()
                        .size_full()
                        .py(px(REF_STACK_PADDING_Y))
                        .px(px(2.0))
                        .bg(stack_color.opacity(0.18))
                        .flex()
                        .flex_col()
                        .children(rows),
                )
        });

        let horizontal_scrollbar = graph_scrollbar_track(&visible_columns, column_widths).map(
            |(track_left, track_width)| {
                let scrollbar_content_width = track_width + max_horizontal;
                div()
                    .absolute()
                    .left(track_left)
                    .bottom_0()
                    .w(track_width)
                    .h(Scrollbar::width())
                    .id("commit-graph-horizontal-scroll")
                    .debug_selector(|| "commit-graph-horizontal-scroll".into())
                    .test_support()
                    .child(
                        Scrollbar::horizontal(&self.horizontal_scroll)
                            .id("commit-graph-horizontal-scrollbar")
                            .scroll_size(size(scrollbar_content_width, px(0.0)))
                            .viewport_from_layout(),
                    )
            },
        );

        div()
            .id("commit-graph-body-root")
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .on_mouse_move(
                cx.listener(move |view, event: &gpui_kit::MouseMoveEvent, _, cx| {
                    let viewport = view.scroll_handle.bounds();
                    let offset_y = f32::from((-view.scroll_handle.offset().y).max(px(0.0)));
                    let hover_changed = view.hover.update_position(
                        Some(event.position),
                        &move_commits,
                        wip_offset,
                        viewport,
                        offset_y,
                        row_height,
                        &move_visible_columns,
                        column_widths,
                        hover_rem_size,
                    );
                    let stack_changed = if view.ref_stack_menu_open {
                        false
                    } else {
                        view.update_expanded_ref_stack(
                            Some(event.position),
                            &move_commits,
                            &move_layout,
                            &move_ref_metadata,
                            wip_offset,
                            viewport,
                            offset_y,
                            row_height,
                            &move_visible_columns,
                            column_widths,
                            hover_rem_size,
                            colors,
                        )
                    };
                    if hover_changed || stack_changed {
                        cx.notify();
                    }
                }),
            )
            .on_hover(cx.listener(move |view, hovered: &bool, window, cx| {
                let viewport = view.scroll_handle.bounds();
                let offset_y = f32::from((-view.scroll_handle.offset().y).max(px(0.0)));
                let pos = (*hovered).then_some(window.mouse_position());
                let hover_changed = view.hover.update_position(
                    pos,
                    &hover_commits,
                    wip_offset,
                    viewport,
                    offset_y,
                    row_height,
                    &hover_visible_columns,
                    column_widths,
                    hover_rem_size,
                );
                let stack_changed = if view.ref_stack_menu_open {
                    false
                } else {
                    view.update_expanded_ref_stack(
                        pos,
                        &hover_commits,
                        &hover_layout,
                        &hover_ref_metadata,
                        wip_offset,
                        viewport,
                        offset_y,
                        row_height,
                        &hover_visible_columns,
                        column_widths,
                        hover_rem_size,
                        colors,
                    )
                };
                if hover_changed || stack_changed {
                    cx.notify();
                }
            }))
            .child(history_scroll)
            .child(history_canvas)
            .when_some(ref_stack_overlay, |this, overlay| this.child(overlay))
            .when_some(tooltip_trigger, |this, tooltip| this.child(tooltip))
            .when_some(tooltip_overlay, |this, tooltip| this.child(tooltip))
            .when_some(horizontal_scrollbar, |this, scrollbar| {
                this.child(scrollbar)
            })
            .vertical_scrollbar(&self.scroll_handle)
            .context_menu(move |menu, window, cx| {
                let mouse_pos = window.mouse_position();
                let menu_entity = cx.entity();
                let dismiss_view = context_view.downgrade();
                let (viewport, offset_y, dropdown_hit) = context_view.update(cx, |view, cx| {
                    let hit = view.expanded_ref_stack.as_mut().and_then(|stack| {
                        let idx = stack.badge_index_at(mouse_pos)?;
                        stack.hovered_index = Some(idx);
                        let target = stack.badges.get(idx)?.menu_target.clone()?;
                        Some((stack.oid, target))
                    });
                    if hit.is_some() {
                        view.hover.position = None;
                        view.ref_stack_menu_open = true;
                        view.ref_stack_menu_sub = Some(window.subscribe(
                            &menu_entity,
                            cx,
                            move |_, _: &gpui_kit::DismissEvent, window, cx| {
                                let mouse = window.mouse_position();
                                let _ = dismiss_view.update(cx, |view, cx| {
                                    view.ref_stack_menu_open = false;
                                    view.ref_stack_menu_sub = None;
                                    if view
                                        .expanded_ref_stack
                                        .as_ref()
                                        .is_some_and(|stack| !stack.contains(mouse))
                                    {
                                        view.expanded_ref_stack = None;
                                    }
                                    cx.notify();
                                });
                            },
                        ));
                        cx.notify();
                    } else if view.hover.position.is_some() || view.expanded_ref_stack.is_some() {
                        view.hover.position = None;
                        view.expanded_ref_stack = None;
                        view.ref_stack_menu_open = false;
                        view.ref_stack_menu_sub = None;
                        cx.notify();
                    }
                    (
                        view.scroll_handle.bounds(),
                        f32::from((-view.scroll_handle.offset().y).max(px(0.0))),
                        hit,
                    )
                });
                if let Some((oid, ref_target)) = dropdown_hit {
                    return crate::ui::commit_menu::build_ref_menu(
                        menu,
                        context_host.sidebar_host.commit_menu_host.clone(),
                        context_tab.clone(),
                        context_scope.clone(),
                        Some(oid),
                        ref_target,
                        window,
                        cx,
                    );
                }
                let visual_index = commit_at_position(
                    mouse_pos,
                    viewport,
                    offset_y,
                    row_height,
                    context_commits.commits.len() + wip_offset,
                );
                if wip_offset > 0 && visual_index == Some(0) {
                    return working_tree_context_menu(
                        menu,
                        context_host.on_stash_changes.clone(),
                        context_host.on_stage_all.clone(),
                        context_host.on_unstage_all.clone(),
                        context_host.on_discard_all.clone(),
                        context_tab.clone(),
                        cx,
                    );
                }
                let commit = visual_index.and_then(|index| {
                    context_commits
                        .commits
                        .get(index.saturating_sub(wip_offset))
                });
                if let Some(commit) = commit
                    && let Some(stash_reference) =
                        stash_reference_for_commit(commit, context_tab.read(cx))
                {
                    let worktree = context_tab.read(cx).active_worktree.clone();
                    return crate::ui::sidebar::build_stash_context_menu(
                        menu,
                        context_host.sidebar_host.clone(),
                        context_tab.clone(),
                        worktree,
                        stash_reference,
                        window,
                        cx,
                    );
                }
                let in_ref_column = column_left_offset(
                    &context_visible_columns,
                    column_widths,
                    CommitGraphColumn::Ref,
                )
                .is_some_and(|ref_left| {
                    let start = viewport.left() + ref_left;
                    let end =
                        start + px(column_widths[CommitGraphColumn::Ref.index()]) + px(COLUMN_GAP);
                    mouse_pos.x >= start && mouse_pos.x < end
                });
                if in_ref_column
                    && let Some(commit) = commit
                    && let Some(ref_target) =
                        build_ref_slot_badges(&commit.refs, &context_ref_metadata)
                            .into_iter()
                            .next()
                            .and_then(|badge| badge.menu_target)
                {
                    return crate::ui::commit_menu::build_ref_menu(
                        menu,
                        context_host.sidebar_host.commit_menu_host.clone(),
                        context_tab.clone(),
                        context_scope.clone(),
                        Some(commit.oid),
                        ref_target,
                        window,
                        cx,
                    );
                }
                let commit_index = visual_index.and_then(|index| index.checked_sub(wip_offset));
                let oid = commit.map(|commit| commit.oid);
                let fallback_owner_oid = commit_index.and_then(|index| {
                    context_text_cache.owner_oid_for_commit(index, &context_commits)
                });
                crate::ui::commit_menu::build(
                    menu,
                    context_host.sidebar_host.commit_menu_host.clone(),
                    context_tab.clone(),
                    context_scope.clone(),
                    oid,
                    None,
                    fallback_owner_oid,
                    window,
                    cx,
                )
            })
            .occlude(true)
            .into_any_element()
    }
}

#[cfg(test)]
pub(super) fn horizontal_scrollbar_track(
    ref_width: gpui_kit::Pixels,
    graph_viewport_width: gpui_kit::Pixels,
) -> (gpui_kit::Pixels, gpui_kit::Pixels) {
    (ref_width, graph_viewport_width + px(COLUMN_GAP))
}
