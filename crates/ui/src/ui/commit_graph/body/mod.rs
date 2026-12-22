mod render;

use super::*;

pub type GraphBoolQueryFn = Rc<dyn Fn(&gpui_kit::App) -> bool>;
pub type GraphActionFn = Rc<dyn Fn(&mut gpui_kit::App)>;
pub type GraphWindowActionFn = Rc<dyn Fn(&mut gpui_kit::Window, &mut gpui_kit::App)>;
pub type GraphBranchFn = Rc<dyn Fn(String, &mut gpui_kit::App)>;
pub type GraphWindowBranchFn = Rc<dyn Fn(String, &mut gpui_kit::Window, &mut gpui_kit::App)>;
pub type GraphOidFn = Rc<dyn Fn([u8; 20], &mut gpui_kit::App)>;
pub type GraphWindowOidFn = Rc<dyn Fn([u8; 20], &mut gpui_kit::Window, &mut gpui_kit::App)>;
pub type GraphOffsetYFn = Rc<dyn Fn(f32, &mut gpui_kit::App)>;

#[derive(Clone)]
pub struct CommitGraphBodyHost {
    pub is_resizing: GraphBoolQueryFn,
    pub on_select_working_tree: GraphActionFn,
    pub on_toggle_working_tree_selection: GraphWindowActionFn,
    pub on_checkout_local_branch: GraphBranchFn,
    pub on_checkout_remote_branch: GraphWindowBranchFn,
    pub on_toggle_commit_selection: GraphWindowOidFn,
    pub on_select_commit: GraphOidFn,
    pub on_scroll_offset_y: GraphOffsetYFn,
    pub on_load_more: GraphActionFn,
    pub on_stash_changes: GraphActionFn,
    pub on_stage_all: GraphActionFn,
    pub on_unstage_all: GraphActionFn,
    pub on_discard_all: GraphWindowActionFn,
    pub on_decorate_text: Option<crate::ui::commit_detail::TextDecoratorCallback>,
    pub on_open_url: Option<crate::ui::commit_detail::OpenUrlCallback>,
    pub sidebar_host: crate::ui::sidebar::SidebarHost,
}

pub(super) const GRAPH_TOOLTIP_SHOW_DELAY: Duration = Duration::from_millis(500);
pub(super) const GRAPH_TOOLTIP_HIDE_DELAY: Duration = Duration::from_millis(500);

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
    pub(super) commits: Arc<githunk_core::CommitHistory>,
    pub(super) layout: Arc<GraphLayout>,
    pub(super) selected_commits: SelectedCommits,
    pub(super) comparison_pair: Option<githunk_core::CommitPair>,
    pub(super) search_match: Option<[u8; 20]>,
    pub(super) search_query: SharedString,
    pub(super) search_options: githunk_core::SearchOptions,
    pub(super) author_filter_active: bool,
    pub(super) author_filter_matches: Arc<HashSet<[u8; 20]>>,
    pub(super) highlight_commit_chain: bool,
    pub(super) ref_metadata: Arc<RefSlotMetadata>,
    pub(super) working_tree_change_count: usize,
    pub(super) merge_head: Option<[u8; 20]>,
    pub(super) working_tree_selected: bool,
    pub(super) visible_columns: Vec<CommitGraphColumn>,
    pub(super) raw_column_widths: [f32; 6],
    pub(super) column_widths: [f32; 6],
    pub(super) history_loading: bool,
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
            && self.highlight_commit_chain == other.highlight_commit_chain
            && self.ref_metadata.fingerprint == other.ref_metadata.fingerprint
            && self.working_tree_change_count == other.working_tree_change_count
            && self.merge_head == other.merge_head
            && self.working_tree_selected == other.working_tree_selected
            && self.visible_columns == other.visible_columns
            && self.raw_column_widths.map(f32::to_bits) == other.raw_column_widths.map(f32::to_bits)
            && self.column_widths.map(f32::to_bits) == other.column_widths.map(f32::to_bits)
            && self.history_loading == other.history_loading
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HoveredSubjectLink {
    pub(crate) commit_index: usize,
    pub(crate) range: std::ops::Range<usize>,
    pub(crate) label: String,
    pub(crate) url: String,
}

pub struct CommitGraphBodyView {
    pub(super) host: Option<CommitGraphBodyHost>,
    pub(super) tab: Option<Entity<RepoTab>>,
    pub(super) state: Option<CommitGraphBodyState>,
    pub(super) scroll_handle: ScrollHandle,
    pub(super) horizontal_scroll: ScrollHandle,
    pub(super) hover: CommitGraphHover,
    pub(super) hovered_subject_link: Option<HoveredSubjectLink>,
    pub(super) tooltip_pending_target: Option<CommitGraphTooltipTarget>,
    pub(super) tooltip_visible_target: Option<CommitGraphTooltipTarget>,
    pub(super) tooltip_popup_hovered: bool,
    pub(super) tooltip_show_task: Option<gpui_kit::Task<()>>,
    pub(super) tooltip_hide_task: Option<gpui_kit::Task<()>>,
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
    pub fn new(scroll_handle: ScrollHandle, horizontal_scroll: ScrollHandle) -> Self {
        Self {
            host: None,
            tab: None,
            state: None,
            scroll_handle,
            horizontal_scroll,
            hover: CommitGraphHover::default(),
            hovered_subject_link: None,
            tooltip_pending_target: None,
            tooltip_visible_target: None,
            tooltip_popup_hovered: false,
            tooltip_show_task: None,
            tooltip_hide_task: None,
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

    pub fn is_empty(&self) -> bool {
        self.state.is_none() && self.tab.is_none()
    }

    pub(super) fn clear_tooltip_state(&mut self) -> bool {
        let had_visible = self.tooltip_visible_target.take().is_some();
        self.tooltip_pending_target = None;
        self.tooltip_popup_hovered = false;
        self.tooltip_show_task = None;
        self.tooltip_hide_task = None;
        had_visible
    }

    pub(super) fn schedule_tooltip_hide(&mut self, cx: &mut Context<Self>) {
        if self.tooltip_visible_target.is_none()
            || self.tooltip_popup_hovered
            || self.tooltip_hide_task.is_some()
        {
            return;
        }
        self.tooltip_hide_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(GRAPH_TOOLTIP_HIDE_DELAY)
                .await;
            let _ = this.update(cx, |view, cx| {
                view.tooltip_hide_task = None;
                if !view.tooltip_popup_hovered
                    && view.tooltip_pending_target.is_none()
                    && view.tooltip_visible_target.take().is_some()
                {
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn sync_tooltip_target(
        &mut self,
        raw_target: Option<CommitGraphTooltipTarget>,
        cx: &mut Context<Self>,
    ) -> bool {
        if raw_target == self.tooltip_visible_target {
            self.tooltip_hide_task = None;
            self.tooltip_show_task = None;
            self.tooltip_pending_target = None;
            return false;
        }
        if let Some(target) = raw_target {
            self.tooltip_hide_task = None;
            if self.tooltip_visible_target.is_some() {
                self.tooltip_show_task = None;
                self.tooltip_pending_target = None;
                self.tooltip_visible_target = Some(target);
                return true;
            }
            if self.tooltip_pending_target == Some(target) {
                return false;
            }
            self.tooltip_pending_target = Some(target);
            self.tooltip_show_task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(GRAPH_TOOLTIP_SHOW_DELAY)
                    .await;
                let _ = this.update(cx, |view, cx| {
                    view.tooltip_show_task = None;
                    if view.tooltip_pending_target == Some(target) {
                        view.tooltip_pending_target = None;
                        view.tooltip_visible_target = Some(target);
                        cx.notify();
                    }
                });
            }));
            return false;
        }
        self.tooltip_show_task = None;
        self.tooltip_pending_target = None;
        self.schedule_tooltip_hide(cx);
        false
    }

    pub(super) fn set_tooltip_popup_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        self.tooltip_popup_hovered = hovered;
        if hovered {
            self.tooltip_hide_task = None;
        } else {
            self.schedule_tooltip_hide(cx);
        }
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        let had_data = self.state.is_some() || self.tab.is_some();
        self.tab = None;
        self.state = None;
        self.hover = CommitGraphHover::default();
        self.hovered_subject_link = None;
        self.clear_tooltip_state();
        self.expanded_ref_stack = None;
        self.ref_stack_menu_open = false;
        self.ref_stack_menu_sub = None;
        self.text_cache.clear();
        if had_data {
            cx.notify();
        }
    }

    pub fn clear_if_tab(&mut self, tab_id: u64, cx: &mut Context<Self>) {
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
        commits: &githunk_core::CommitHistory,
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

    #[allow(clippy::too_many_arguments)]
    pub(super) fn update_hovered_subject_link(
        &mut self,
        position: Option<Point<Pixels>>,
        commits: &githunk_core::CommitHistory,
        wip_offset: usize,
        viewport: Bounds<Pixels>,
        offset_y: f32,
        row_height: Pixels,
        visible_columns: &[CommitGraphColumn],
        column_widths: [f32; 6],
    ) -> bool {
        let can_open = self
            .host
            .as_ref()
            .is_some_and(|host| host.on_open_url.is_some());
        let next = if can_open {
            position.and_then(|pos| {
                let desc_left = column_text_left_for(
                    viewport,
                    visible_columns,
                    column_widths,
                    CommitGraphColumn::Description,
                )?;
                let x_in_col = pos.x - desc_left;
                if x_in_col < px(0.0) {
                    return None;
                }
                let visual_index = commit_at_position(
                    pos,
                    viewport,
                    offset_y,
                    row_height,
                    commits.commits.len() + wip_offset,
                )?;
                let commit_index = visual_index.checked_sub(wip_offset)?;
                let span = self.text_cache.subject_link_at_x(commit_index, x_in_col)?;
                Some(HoveredSubjectLink {
                    commit_index,
                    range: span.range,
                    label: span.label,
                    url: span.url,
                })
            })
        } else {
            None
        };
        if self.hovered_subject_link == next {
            return false;
        }
        self.hovered_subject_link = next;
        true
    }
}

pub(super) fn snapped_row_height(window: &gpui_kit::Window) -> Pixels {
    px(snap_physical_pixels(
        f32::from(gpui_kit::rems(BASE_ROW_HEIGHT_REMS).to_pixels(window.rem_size())),
        window.scale_factor(),
    ))
}

pub(super) fn snapped_lane_step(window: &gpui_kit::Window) -> Pixels {
    px(snap_physical_pixels(
        f32::from(gpui_kit::rems(BASE_LANE_STEP / 16.0).to_pixels(window.rem_size())),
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
    *lane_step_out = f32::from(snapped_lane_step(window));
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
            view.hovered_subject_link = None;
            view.clear_tooltip_state();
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
pub fn reveal_commit_lane(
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

#[cfg(test)]
pub(super) fn horizontal_scrollbar_track(
    ref_width: gpui_kit::Pixels,
    graph_viewport_width: gpui_kit::Pixels,
) -> (gpui_kit::Pixels, gpui_kit::Pixels) {
    (ref_width, graph_viewport_width + px(COLUMN_GAP))
}
