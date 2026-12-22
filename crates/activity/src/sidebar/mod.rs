mod lists;
pub use lists::{
    AuthorCheckableListState, CheckableListDelegate, CheckableRenderFn, CheckableToggleFn,
    FilteredAuthorRow, FilteredRepoRow, RepoCheckableListState, new_author_list_state,
    new_repo_list_state,
};
use lists::*;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use githunk_core::{ActivityRepoEntry, CompiledSearchQuery, SearchOptions};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::{ElementExt as _, HandleEdge};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{
    Input, InputGroup, InputGroupAddon, InputGroupAddonAlignment, InputGroupButton, InputState,
};
use gpui_kit::component::resizable::resize_handle;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{ActiveTheme, Icon, Selectable as _, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Axis, Bounds, Context, Element, ElementId, Empty, Entity, GlobalElementId,
    InspectorElementId, LayoutId, MouseMoveEvent, MouseUpEvent, Pixels, Render, Style, Window, div,
    px, rems,
};

use crate::model::{ActivityDimension, CanonicalAuthorInfo};
use crate::types::ActivityLabels;

pub const ACTIVITY_SIDEBAR_DEFAULT_WIDTH: f32 = 17.0;
pub const ACTIVITY_SIDEBAR_RAIL_WIDTH: f32 = 2.25;
pub const ACTIVITY_SIDEBAR_COLLAPSE_SLACK: f32 = 0.5;
pub const ACTIVITY_SIDEBAR_MAX_WIDTH: f32 = 24.0;
pub const ACTIVITY_SIDEBAR_COLLAPSE_THRESHOLD: f32 =
    ACTIVITY_SIDEBAR_RAIL_WIDTH + ACTIVITY_SIDEBAR_COLLAPSE_SLACK;

#[derive(Clone, Default)]
pub struct ActivitySidebarDragState {
    pub active: bool,
    pub origin_x: Pixels,
    pub live_width: Option<Pixels>,
}

#[derive(Clone)]
struct ActivitySidebarResizeDrag;

impl Render for ActivitySidebarResizeDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

pub struct SidebarProps<'a> {
    pub dimension: ActivityDimension,
    pub enabled_dimensions: &'a [ActivityDimension],
    pub sidebar_collapsed: bool,
    pub sidebar_expanded_width: Pixels,
    pub drag: Rc<RefCell<ActivitySidebarDragState>>,
    pub repo_list_state: &'a Entity<RepoCheckableListState>,
    pub author_list_state: &'a Entity<AuthorCheckableListState>,
    pub loading: bool,
    pub repos: &'a [ActivityRepoEntry],
    pub repo_commit_counts: &'a HashMap<PathBuf, u64>,
    pub selected_repos: &'a Option<HashSet<PathBuf>>,
    pub all_authors: &'a [CanonicalAuthorInfo],
    pub selected_authors: &'a HashSet<String>,
    pub me_canonical_ids: &'a HashSet<String>,
    pub search_input: &'a Entity<InputState>,
    pub search_query: &'a str,
    pub search_options: SearchOptions,
    pub labels: &'a ActivityLabels,
}

pub type SelectDimensionFn = Rc<dyn Fn(ActivityDimension, &mut Window, &mut App)>;
pub type ToggleRepoFn = Rc<dyn Fn(PathBuf, bool, &mut Window, &mut App)>;
pub type SelectAllReposFn = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub type ToggleAuthorFn = Rc<dyn Fn(String, bool, &mut Window, &mut App)>;
pub type SelectAllAuthorsFn = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub type SidebarActionFn = Rc<dyn Fn(&mut Window, &mut App)>;
pub type SidebarNotifyFn = Rc<dyn Fn(&mut App)>;
pub type CommitSidebarWidthFn = Rc<dyn Fn(Option<Pixels>, &mut Window, &mut App)>;
pub type SetSearchOptionsFn = Rc<dyn Fn(SearchOptions, &mut Window, &mut App)>;

pub struct SidebarCallbacks {
    pub on_open_hub: crate::types::WindowActionFn,
    pub on_select_dimension: SelectDimensionFn,
    pub on_notify: SidebarNotifyFn,
    pub on_commit_sidebar_width: CommitSidebarWidthFn,
    pub on_set_search_options: SetSearchOptionsFn,
    pub on_toggle_repo: ToggleRepoFn,
    pub on_select_all_repos: SelectAllReposFn,
    pub on_toggle_author: ToggleAuthorFn,
    pub on_select_all_authors: SelectAllAuthorsFn,
    pub on_toggle_me: SidebarActionFn,
    pub on_clear_authors: SidebarActionFn,
    pub on_merge_selected_authors: SidebarActionFn,
}

pub fn render_sidebar(
    props: SidebarProps<'_>,
    callbacks: SidebarCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let rem_size = window.rem_size();
    let rail_min = rems(ACTIVITY_SIDEBAR_RAIL_WIDTH).to_pixels(rem_size);
    let max_width = rems(ACTIVITY_SIDEBAR_MAX_WIDTH).to_pixels(rem_size);
    let threshold = rems(ACTIVITY_SIDEBAR_COLLAPSE_THRESHOLD).to_pixels(rem_size);
    let (drag_active, live_width) = {
        let drag = props.drag.borrow();
        (drag.active, drag.live_width)
    };
    let sidebar_rail = if drag_active {
        live_width.is_some_and(|width| width < threshold)
    } else {
        props.sidebar_collapsed
    };
    let sidebar_width = if drag_active {
        live_width
            .unwrap_or(if sidebar_rail {
                rail_min
            } else {
                props.sidebar_expanded_width
            })
            .clamp(rail_min, max_width)
    } else if sidebar_rail {
        rail_min
    } else {
        props.sidebar_expanded_width.clamp(threshold, max_width)
    };

    let activity_bar = render_navigation_rail(
        false,
        props.dimension,
        props.enabled_dimensions,
        sidebar_rail,
        props.labels,
        callbacks.on_open_hub.clone(),
        callbacks.on_select_dimension.clone(),
        cx,
    );

    let drag_prepaint = props.drag.clone();
    let drag_handle = props.drag.clone();

    let sidebar_slot =
        if sidebar_rail {
            div()
                .id("activity-sidebar-rail-slot")
                .relative()
                .flex_none()
                .h_full()
                .w_0()
                .on_prepaint(move |bounds, _, _| {
                    drag_prepaint.borrow_mut().origin_x = bounds.left();
                })
                .child(activity_sidebar_resize_handle(
                    "activity-sidebar-rail-handle",
                    drag_handle,
                ))
        } else {
            let query = props.search_query.trim().to_lowercase();
            let (panel_icon, panel_title) = match props.dimension {
                ActivityDimension::AllRepositories | ActivityDimension::Repository => (
                    AssetIconName::FolderGit2,
                    props.labels.nav_all_repos.clone(),
                ),
                ActivityDimension::Author => (
                    AssetIconName::Users,
                    props.labels.nav_author.clone(),
                ),
                ActivityDimension::MonthlyReport => (
                    AssetIconName::FileText,
                    props.labels.nav_monthly.clone(),
                ),
            };
            let search_placeholder = match props.dimension {
                ActivityDimension::Author => props.labels.search_authors.clone(),
                _ => props.labels.search_repos.clone(),
            };

            let filter_section: AnyElement = if props.loading && props.repos.is_empty() {
                v_flex()
                    .id("activity-sidebar-skeleton")
                    .flex_1()
                    .min_h_0()
                    .px_2p5()
                    .gap_2()
                    .pt_1()
                    .children((0..6).map(|_| {
                        h_flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .px_1p5()
                            .py_1()
                            .child(
                                Skeleton::new()
                                    .w(rems(9.5))
                                    .h_3p5()
                                    .rounded_sm()
                                    .secondary(),
                            )
                            .child(Skeleton::new().w(rems(2.0)).h_3().rounded_sm().secondary())
                    }))
                    .into_any_element()
            } else {
                match props.dimension {
                    ActivityDimension::AllRepositories
                    | ActivityDimension::Repository
                    | ActivityDimension::MonthlyReport => {
                        render_repo_multi_list(&props, &callbacks, &query, cx)
                    }
                    ActivityDimension::Author => {
                        render_author_multi_list(&props, &callbacks, &query, cx)
                    }
                }
            };

            div()
                .id("activity-sidebar-slot")
                .relative()
                .flex_none()
                .h_full()
                .w(sidebar_width)
                .overflow_hidden()
                .on_prepaint(move |bounds, _, _| {
                    drag_prepaint.borrow_mut().origin_x = bounds.left();
                })
                .child(
                    v_flex()
                        .id("activity-sidebar")
                        .size_full()
                        .min_h_0()
                        .bg(colors.sidebar)
                        .border_r_1()
                        .border_color(colors.border)
                        .child(
                            div()
                                .h_9()
                                .flex_shrink_0()
                                .px_3()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .border_b_1()
                                .border_color(colors.sidebar_border)
                                .child(
                                    Icon::new(panel_icon)
                                        .size_3p5()
                                        .flex_none()
                                        .text_color(colors.muted_foreground),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(colors.foreground)
                                        .child(panel_title),
                                ),
                        )
                        .child({
                            let options = props.search_options;
                            let regex_error =
                                CompiledSearchQuery::compile(props.search_query, options).err();
                            let has_error = regex_error.is_some();
                            let on_toggle_case = callbacks.on_set_search_options.clone();
                            let on_toggle_word = callbacks.on_set_search_options.clone();
                            let on_toggle_regex = callbacks.on_set_search_options.clone();
                            div()
                                .flex_shrink_0()
                                .w_full()
                                .min_w_0()
                                .px_2()
                                .py_1p5()
                                .border_b_1()
                                .border_color(colors.sidebar_border)
                                .child(
                                InputGroup::new("activity-sidebar-search-group")
                                    .invalid(has_error)
                                    .addon(
                                        InputGroupAddon::new("activity-sidebar-search-icon")
                                            .align(InputGroupAddonAlignment::InlineStart)
                                            .child(
                                                Icon::new(AssetIconName::Search)
                                                    .size_3p5()
                                                    .text_color(colors.muted_foreground),
                                            ),
                                    )
                                    .input(
                                        Input::new(props.search_input)
                                            .id("activity-sidebar-search")
                                            .cleanable(true)
                                            .aria_label(search_placeholder),
                                    )
                                    .addon(
                                        InputGroupAddon::new("activity-sidebar-search-options")
                                            .align(InputGroupAddonAlignment::InlineEnd)
                                            .gap_0p5()
                                            .child(
                                                InputGroupButton::new(
                                                    "activity-sidebar-search-case",
                                                )
                                                .label("Aa")
                                                .px_1p5()
                                                .when(options.case_sensitive, |b| b.secondary())
                                                .when(!options.case_sensitive, |b| b.ghost())
                                                .selected(options.case_sensitive)
                                                .tooltip(props.labels.search_match_case.clone())
                                                .on_click(move |_, window, cx| {
                                                    let mut next = options;
                                                    next.case_sensitive = !next.case_sensitive;
                                                    on_toggle_case(next, window, cx);
                                                }),
                                            )
                                            .child(
                                                InputGroupButton::new(
                                                    "activity-sidebar-search-word",
                                                )
                                                .label("ab")
                                                .px_1p5()
                                                .when(options.whole_word, |b| b.secondary())
                                                .when(!options.whole_word, |b| b.ghost())
                                                .selected(options.whole_word)
                                                .tooltip(props.labels.search_whole_word.clone())
                                                .on_click(move |_, window, cx| {
                                                    let mut next = options;
                                                    next.whole_word = !next.whole_word;
                                                    on_toggle_word(next, window, cx);
                                                }),
                                            )
                                            .child(
                                                InputGroupButton::new(
                                                    "activity-sidebar-search-regex",
                                                )
                                                .label(".*")
                                                .px_1p5()
                                                .when(options.regex, |b| b.secondary())
                                                .when(!options.regex, |b| b.ghost())
                                                .selected(options.regex)
                                                .tooltip(regex_error.unwrap_or_else(|| {
                                                    props.labels.search_regex.to_string()
                                                }))
                                                .on_click(move |_, window, cx| {
                                                    let mut next = options;
                                                    next.regex = !next.regex;
                                                    on_toggle_regex(next, window, cx);
                                                }),
                                            ),
                                    ),
                            )
                        })
                        .child(filter_section),
                )
                .child(activity_sidebar_resize_handle(
                    "activity-sidebar-resize-handle",
                    drag_handle,
                ))
        };

    h_flex()
        .id("activity-sidebar-shell")
        .flex_none()
        .h_full()
        .min_h_0()
        .child(activity_bar)
        .child(sidebar_slot)
        .child(ActivitySidebarResizeTracker {
            on_notify: callbacks.on_notify,
            on_commit_sidebar_width: callbacks.on_commit_sidebar_width,
            drag: props.drag,
        })
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub fn render_navigation_rail(
    hub_active: bool,
    active_dimension: ActivityDimension,
    enabled_dimensions: &[ActivityDimension],
    collapsed: bool,
    labels: &ActivityLabels,
    on_open_hub: crate::types::WindowActionFn,
    on_select: SelectDimensionFn,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let active_dimension = if active_dimension == ActivityDimension::Repository {
        ActivityDimension::AllRepositories
    } else {
        active_dimension
    };
    let items = [
        (
            "activity-nav-all",
            ActivityDimension::AllRepositories,
            AssetIconName::FolderGit2,
            labels.nav_all_repos.clone(),
        ),
        (
            "activity-nav-author",
            ActivityDimension::Author,
            AssetIconName::Users,
            labels.nav_author.clone(),
        ),
        (
            "activity-nav-monthly",
            ActivityDimension::MonthlyReport,
            AssetIconName::FileText,
            labels.nav_monthly.clone(),
        ),
    ];

    let mut bar = div()
        .id("activity-dimension-bar")
        .flex_none()
        .w(rems(2.5))
        .h_full()
        .bg(colors.sidebar)
        .border_r_1()
        .border_color(colors.sidebar_border)
        .flex()
        .flex_col()
        .items_center()
        .py_1()
        .gap_1()
        .child(
            div()
                .relative()
                .w_full()
                .h_9()
                .flex()
                .items_center()
                .justify_center()
                .when(hub_active, |slot| {
                    slot.child(
                        div()
                            .absolute()
                            .left_0()
                            .top_1p5()
                            .bottom_1p5()
                            .w(px(2.0))
                            .bg(colors.primary),
                    )
                })
                .child(
                    Button::new("activity-nav-hub")
                        .icon(Icon::new(AssetIconName::LayoutDashboard).size_4())
                        .ghost()
                        .tooltip(labels.nav_hub.clone())
                        .accessibility_label(labels.nav_hub.clone())
                        .when(hub_active, |btn| btn.text_color(colors.primary))
                        .when(!hub_active, |btn| btn.text_color(colors.muted_foreground))
                        .on_click(move |_, window, cx| on_open_hub(window, cx)),
                ),
        );

    for (id, dim, icon, tooltip) in items {
        if !enabled_dimensions.contains(&dim) {
            continue;
        }
        let is_active = !hub_active && !collapsed && active_dimension == dim;
        let on_select = on_select.clone();
        bar = bar.child(
            div()
                .relative()
                .w_full()
                .h_9()
                .flex()
                .items_center()
                .justify_center()
                .when(is_active, |slot| {
                    slot.child(
                        div()
                            .absolute()
                            .left_0()
                            .top_1p5()
                            .bottom_1p5()
                            .w(px(2.0))
                            .bg(colors.primary),
                    )
                })
                .child(
                    Button::new(id)
                        .icon(Icon::new(icon).size_4())
                        .ghost()
                        .tooltip(tooltip.clone())
                        .accessibility_label(tooltip)
                        .text_color(if is_active {
                            colors.foreground
                        } else {
                            colors.muted_foreground
                        })
                        .on_click(move |_, window, cx| on_select(dim, window, cx)),
                ),
        );
    }

    bar.into_any_element()
}

fn activity_sidebar_resize_handle(
    id: &'static str,
    drag: Rc<RefCell<ActivitySidebarDragState>>,
) -> impl IntoElement {
    resize_handle(id, Axis::Horizontal)
        .inside(HandleEdge::Trailing)
        .on_drag(ActivitySidebarResizeDrag, move |value, _, _, cx| {
            cx.stop_propagation();
            drag.borrow_mut().active = true;
            cx.new(|_| value.clone())
        })
}

struct ActivitySidebarResizeTracker {
    on_notify: SidebarNotifyFn,
    on_commit_sidebar_width: CommitSidebarWidthFn,
    drag: Rc<RefCell<ActivitySidebarDragState>>,
}

impl Element for ActivitySidebarResizeTracker {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (window.request_layout(Style::default(), None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Window,
        _: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        _: &mut App,
    ) {
        let drag = self.drag.clone();
        let on_notify = self.on_notify.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if !phase.bubble() || !drag.borrow().active {
                return;
            }
            let rem_size = window.rem_size();
            let min_width = rems(ACTIVITY_SIDEBAR_RAIL_WIDTH).to_pixels(rem_size);
            let max_width = rems(ACTIVITY_SIDEBAR_MAX_WIDTH).to_pixels(rem_size);
            {
                let mut state = drag.borrow_mut();
                let live = (event.position.x - state.origin_x).clamp(min_width, max_width);
                state.live_width = Some(live);
            }
            on_notify(cx);
        });

        let drag = self.drag.clone();
        let on_commit_sidebar_width = self.on_commit_sidebar_width.clone();
        window.on_mouse_event(move |_: &MouseUpEvent, phase, window, cx| {
            if !phase.bubble() || !drag.borrow().active {
                return;
            }
            let live = {
                let mut state = drag.borrow_mut();
                state.active = false;
                state.live_width.take()
            };
            on_commit_sidebar_width(live, window, cx);
        });
    }
}
