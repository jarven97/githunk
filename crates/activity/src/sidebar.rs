use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use githunk_git_types::{
    ActivityRepoEntry, ActivityRepoStatus, CompiledSearchQuery, SearchOptions,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::{ElementExt as _, HandleEdge};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::resizable::resize_handle;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Axis, Bounds, Context, Element, ElementId, Empty, Entity, GlobalElementId,
    InspectorElementId, LayoutId, MouseMoveEvent, MouseUpEvent, Pixels, Render, Style,
    UniformListScrollHandle, Window, div, px, rems,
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
    pub sidebar_collapsed: bool,
    pub sidebar_expanded_width: Pixels,
    pub drag: Rc<RefCell<ActivitySidebarDragState>>,
    pub repo_list_scroll: &'a UniformListScrollHandle,
    pub author_list_scroll: &'a UniformListScrollHandle,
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
    cx: &App,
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
            let panel_title = match props.dimension {
                ActivityDimension::AllRepositories | ActivityDimension::Repository => {
                    props.labels.nav_all_repos.clone()
                }
                ActivityDimension::Author => props.labels.nav_author.clone(),
                ActivityDimension::MonthlyReport => props.labels.nav_monthly.clone(),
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
                        .py_2p5()
                        .gap_2()
                        .child(
                            div()
                                .px_3p5()
                                .text_xs()
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(colors.muted_foreground)
                                .truncate()
                                .child(panel_title),
                        )
                        .child({
                            let options = props.search_options;
                            let regex_error =
                                CompiledSearchQuery::compile(props.search_query, options).err();
                            let has_error = regex_error.is_some();
                            let on_toggle_case = callbacks.on_set_search_options.clone();
                            let on_toggle_word = callbacks.on_set_search_options.clone();
                            let on_toggle_regex = callbacks.on_set_search_options.clone();
                            h_flex()
                                .px_2p5()
                                .items_center()
                                .gap_1()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .when(has_error, |el| {
                                            el.rounded_md().border_1().border_color(colors.danger)
                                        })
                                        .child(
                                            Input::new(props.search_input)
                                                .id("activity-sidebar-search")
                                                .small()
                                                .aria_label(search_placeholder)
                                                .w_full(),
                                        ),
                                )
                                .child(
                                    Button::new("activity-sidebar-search-case")
                                        .label("Aa")
                                        .xsmall()
                                        .when(options.case_sensitive, |b| b.secondary())
                                        .when(!options.case_sensitive, |b| b.ghost())
                                        .toggled(options.case_sensitive)
                                        .tooltip(props.labels.search_match_case.clone())
                                        .on_click(move |_, window, cx| {
                                            let mut next = options;
                                            next.case_sensitive = !next.case_sensitive;
                                            on_toggle_case(next, window, cx);
                                        }),
                                )
                                .child(
                                    Button::new("activity-sidebar-search-word")
                                        .label("ab")
                                        .xsmall()
                                        .when(options.whole_word, |b| b.secondary())
                                        .when(!options.whole_word, |b| b.ghost())
                                        .toggled(options.whole_word)
                                        .tooltip(props.labels.search_whole_word.clone())
                                        .on_click(move |_, window, cx| {
                                            let mut next = options;
                                            next.whole_word = !next.whole_word;
                                            on_toggle_word(next, window, cx);
                                        }),
                                )
                                .child(
                                    Button::new("activity-sidebar-search-regex")
                                        .label(".*")
                                        .xsmall()
                                        .when(options.regex, |b| b.secondary())
                                        .when(!options.regex, |b| b.ghost())
                                        .toggled(options.regex)
                                        .tooltip(regex_error.unwrap_or_else(|| {
                                            props.labels.search_regex.to_string()
                                        }))
                                        .on_click(move |_, window, cx| {
                                            let mut next = options;
                                            next.regex = !next.regex;
                                            on_toggle_regex(next, window, cx);
                                        }),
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

pub fn render_navigation_rail(
    hub_active: bool,
    active_dimension: ActivityDimension,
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
                        .small()
                        .tooltip(labels.nav_hub.clone())
                        .accessibility_label(labels.nav_hub.clone())
                        .when(hub_active, |btn| btn.text_color(colors.primary))
                        .when(!hub_active, |btn| btn.text_color(colors.muted_foreground))
                        .on_click(move |_, window, cx| on_open_hub(window, cx)),
                ),
        );

    for (id, dim, icon, tooltip) in items {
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

const REPO_ROW_HEIGHT_REMS: f32 = 1.75;
const AUTHOR_ROW_HEIGHT_REMS: f32 = 2.625;

#[derive(Clone, Debug, PartialEq, Eq)]
struct FilteredRepoRow {
    common_dir: PathBuf,
    name: String,
    available: bool,
    checked: bool,
    commit_count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FilteredAuthorRow {
    canonical_id: String,
    display_name: String,
    subtitle: String,
    is_me: bool,
    checked: bool,
    commit_count: u64,
}

fn filter_repo_rows(
    repos: &[ActivityRepoEntry],
    repo_commit_counts: &HashMap<PathBuf, u64>,
    selected_repos: &Option<HashSet<PathBuf>>,
    query: &str,
    options: SearchOptions,
) -> Vec<FilteredRepoRow> {
    let compiled = if !query.trim().is_empty() && !options.is_default() {
        match CompiledSearchQuery::compile(query, options) {
            Ok(c) => c,
            Err(_) => return Vec::new(),
        }
    } else {
        None
    };
    repos
        .iter()
        .filter_map(|entry| {
            let (common_dir, name, available) = match &entry.status {
                ActivityRepoStatus::Ready {
                    context,
                    display_name,
                    ..
                } => (context.common_dir.clone(), display_name.clone(), true),
                ActivityRepoStatus::Missing => {
                    let name = entry
                        .input_path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("missing")
                        .to_owned();
                    (entry.input_path.clone(), name, false)
                }
                ActivityRepoStatus::Invalid(_) => {
                    let name = entry
                        .input_path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("invalid")
                        .to_owned();
                    (entry.input_path.clone(), name, false)
                }
            };
            if !query.is_empty() {
                let matched = if let Some(compiled) = &compiled {
                    compiled.matches(&name)
                } else {
                    contains_case_insensitive(&name, query)
                };
                if !matched {
                    return None;
                }
            }
            let checked = selected_repos
                .as_ref()
                .is_none_or(|set| set.contains(&common_dir));
            let commit_count = repo_commit_counts.get(&common_dir).copied().unwrap_or(0);
            Some(FilteredRepoRow {
                common_dir,
                name,
                available,
                checked,
                commit_count,
            })
        })
        .collect()
}

fn filter_author_rows(
    all_authors: &[CanonicalAuthorInfo],
    selected_authors: &HashSet<String>,
    query: &str,
    options: SearchOptions,
) -> Vec<FilteredAuthorRow> {
    let compiled = if !query.trim().is_empty() && !options.is_default() {
        match CompiledSearchQuery::compile(query, options) {
            Ok(c) => c,
            Err(_) => return Vec::new(),
        }
    } else {
        None
    };
    all_authors
        .iter()
        .filter(|author| {
            if query.is_empty() {
                return true;
            }
            if let Some(compiled) = &compiled {
                compiled.matches(&author.display_name)
                    || author.emails.iter().any(|email| compiled.matches(email))
            } else {
                contains_case_insensitive(&author.display_name, query)
                    || author
                        .emails
                        .iter()
                        .any(|email| contains_case_insensitive(email, query))
            }
        })
        .map(|author| FilteredAuthorRow {
            canonical_id: author.canonical_id.clone(),
            display_name: author.display_name.clone(),
            subtitle: author.emails.first().cloned().unwrap_or_default(),
            is_me: author.is_me,
            checked: selected_authors.contains(&author.canonical_id),
            commit_count: author.commit_count,
        })
        .collect()
}

fn render_repo_multi_list(
    props: &SidebarProps<'_>,
    callbacks: &SidebarCallbacks,
    query: &str,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let on_toggle_all = callbacks.on_select_all_repos.clone();
    let ready_count = props
        .repos
        .iter()
        .filter(|entry| matches!(entry.status, ActivityRepoStatus::Ready { .. }))
        .count();
    let selected_count = match props.selected_repos {
        None => ready_count,
        Some(set) => props
            .repos
            .iter()
            .filter(|entry| match &entry.status {
                ActivityRepoStatus::Ready { context, .. } => set.contains(&context.common_dir),
                _ => false,
            })
            .count(),
    };
    let all_selected = ready_count > 0 && selected_count >= ready_count;
    let some_selected = selected_count > 0 && selected_count < ready_count;

    let filtered_rows = filter_repo_rows(
        props.repos,
        props.repo_commit_counts,
        props.selected_repos,
        query,
        props.search_options,
    );
    let row_count = filtered_rows.len();
    let on_toggle_repo = callbacks.on_toggle_repo.clone();
    let missing_repo_badge = props.labels.missing_repo_badge.clone();
    let repo_scroll = props.repo_list_scroll;

    v_flex()
        .flex_1()
        .min_h_0()
        .gap_1p5()
        .child(
            h_flex()
                .pl_4()
                .pr_3p5()
                .items_center()
                .justify_between()
                .gap_1()
                .child(
                    Checkbox::new("activity-repos-toggle-all")
                        .small()
                        .checked(all_selected)
                        .indeterminate(some_selected)
                        .disabled(ready_count == 0)
                        .label(props.labels.select_all.clone())
                        .on_change(move |_, window, cx| {
                            on_toggle_all(!all_selected, window, cx);
                        }),
                ),
        )
        .child(
            div()
                .id("activity-repo-multi-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .relative()
                .overflow_hidden()
                .child(
                    gpui_kit::uniform_list(
                        "activity-repo-multi-list",
                        row_count,
                        move |range, _, _| {
                            range
                                .map(|ix| {
                                    let item = &filtered_rows[ix];
                                    let common_dir = item.common_dir.clone();
                                    let name = item.name.clone();
                                    let available = item.available;
                                    let checked = item.checked;
                                    let count = item.commit_count;
                                    let on_toggle = on_toggle_repo.clone();
                                    let missing_badge = missing_repo_badge.clone();
                                    let row_id = ElementId::Name(
                                        format!("activity-repo-check:{}", common_dir.display())
                                            .into(),
                                    );
                                    let cb_id = ElementId::Name(
                                        format!("activity-repo-cb:{}", common_dir.display()).into(),
                                    );
                                    let label_id = ElementId::Name(
                                        format!("activity-repo-label:{}", common_dir.display())
                                            .into(),
                                    );

                                    div()
                                        .w_full()
                                        .h(rems(REPO_ROW_HEIGHT_REMS))
                                        .pl_2p5()
                                        .pr_3p5()
                                        .py(px(1.0))
                                        .child(
                                            h_flex()
                                                .id(row_id)
                                                .size_full()
                                                .min_w_0()
                                                .items_center()
                                                .justify_between()
                                                .gap_1p5()
                                                .px_1p5()
                                                .rounded_sm()
                                                .hover(|s| s.bg(colors.list_hover))
                                                .child(
                                                    h_flex()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .overflow_hidden()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .when(available, |row| {
                                                            let toggle_dir_cb = common_dir.clone();
                                                            let on_toggle_cb = on_toggle.clone();
                                                            let toggle_dir_label =
                                                                common_dir.clone();
                                                            let on_toggle_label = on_toggle.clone();
                                                            row.child(
                                                                Checkbox::new(cb_id)
                                                                    .small()
                                                                    .flex_shrink_0()
                                                                    .checked(checked)
                                                                    .accessibility_label(
                                                                        name.clone(),
                                                                    )
                                                                    .on_click(
                                                                        move |next, window, cx| {
                                                                            on_toggle_cb(
                                                                                toggle_dir_cb
                                                                                    .clone(),
                                                                                *next,
                                                                                window,
                                                                                cx,
                                                                            );
                                                                        },
                                                                    ),
                                                            )
                                                            .child(
                                                                div()
                                                                    .id(label_id)
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .text_xs()
                                                                    .truncate()
                                                                    .cursor_pointer()
                                                                    .on_click(
                                                                        move |_, window, cx| {
                                                                            on_toggle_label(
                                                                                toggle_dir_label
                                                                                    .clone(),
                                                                                !checked,
                                                                                window,
                                                                                cx,
                                                                            );
                                                                        },
                                                                    )
                                                                    .child(name.clone()),
                                                            )
                                                        })
                                                        .when(!available, |row| {
                                                            row.child(
                                                                div()
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .text_xs()
                                                                    .text_color(
                                                                        colors.muted_foreground,
                                                                    )
                                                                    .truncate()
                                                                    .child(name.clone()),
                                                            )
                                                            .child(
                                                                Tag::warning()
                                                                    .small()
                                                                    .flex_shrink_0()
                                                                    .child(missing_badge),
                                                            )
                                                        }),
                                                )
                                                .when(available && count > 0, |row| {
                                                    row.child(
                                                        div()
                                                            .text_xs()
                                                            .flex_shrink_0()
                                                            .text_color(colors.muted_foreground)
                                                            .child(count.to_string()),
                                                    )
                                                }),
                                        )
                                        .into_any_element()
                                })
                                .collect()
                        },
                    )
                    .size_full()
                    .track_scroll(repo_scroll),
                )
                .vertical_scrollbar(repo_scroll),
        )
        .into_any_element()
}

fn render_author_multi_list(
    props: &SidebarProps<'_>,
    callbacks: &SidebarCallbacks,
    query: &str,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let me_available = !props.me_canonical_ids.is_empty();
    let me_selected = me_available
        && props
            .me_canonical_ids
            .iter()
            .all(|id| props.selected_authors.contains(id))
        && props.selected_authors.len() == props.me_canonical_ids.len();
    let on_toggle_me = callbacks.on_toggle_me.clone();

    let filtered_rows = filter_author_rows(
        props.all_authors,
        props.selected_authors,
        query,
        props.search_options,
    );
    let row_count = filtered_rows.len();
    let on_toggle_author = callbacks.on_toggle_author.clone();
    let me_chip_label = props.labels.me_chip.clone();
    let author_scroll = props.author_list_scroll;

    let total_authors = props.all_authors.len();
    let selected_author_count = props
        .all_authors
        .iter()
        .filter(|author| props.selected_authors.contains(&author.canonical_id))
        .count();
    let all_authors_selected = total_authors > 0 && selected_author_count >= total_authors;
    let some_authors_selected = selected_author_count > 0 && selected_author_count < total_authors;
    let on_toggle_all_authors = callbacks.on_select_all_authors.clone();
    let can_merge = props.selected_authors.len() >= 2;
    let has_selection = !props.selected_authors.is_empty();
    let on_merge = callbacks.on_merge_selected_authors.clone();
    let on_clear = callbacks.on_clear_authors.clone();

    v_flex()
        .flex_1()
        .min_h_0()
        .gap_1p5()
        .child(
            h_flex()
                .pl_4()
                .pr_3p5()
                .items_center()
                .justify_between()
                .gap_1()
                .child(
                    Checkbox::new("activity-authors-toggle-all")
                        .small()
                        .checked(all_authors_selected)
                        .indeterminate(some_authors_selected)
                        .disabled(total_authors == 0)
                        .label(props.labels.select_all.clone())
                        .on_change(move |_, window, cx| {
                            on_toggle_all_authors(!all_authors_selected, window, cx);
                        }),
                )
                .when(me_available, |row| {
                    row.child(
                        Button::new("activity-author-me-chip")
                            .icon(Icon::new(AssetIconName::User).size_3p5())
                            .label(props.labels.me_chip.clone())
                            .small()
                            .when(me_selected, |b| b.primary())
                            .when(!me_selected, |b| b.outline())
                            .selected(me_selected)
                            .toggled(me_selected)
                            .on_click(move |_, window, cx| on_toggle_me(window, cx)),
                    )
                }),
        )
        .child(
            div()
                .id("activity-author-multi-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .relative()
                .overflow_hidden()
                .child(
                    gpui_kit::uniform_list(
                        "activity-author-multi-list",
                        row_count,
                        move |range, _, _| {
                            range
                                .map(|ix| {
                                    let author = &filtered_rows[ix];
                                    let id = author.canonical_id.clone();
                                    let toggle_id = id.clone();
                                    let on_toggle = on_toggle_author.clone();
                                    let display_name = author.display_name.clone();
                                    let subtitle = author.subtitle.clone();
                                    let is_me = author.is_me;
                                    let checked = author.checked;
                                    let commit_count = author.commit_count;
                                    let me_chip = me_chip_label.clone();

                                    div()
                                        .w_full()
                                        .h(rems(AUTHOR_ROW_HEIGHT_REMS))
                                        .pl_2p5()
                                        .pr_3p5()
                                        .py(px(1.0))
                                        .child(
                                            h_flex()
                                                .id(ElementId::Name(
                                                    format!("activity-author-row:{id}").into(),
                                                ))
                                                .size_full()
                                                .min_w_0()
                                                .items_center()
                                                .justify_between()
                                                .gap_1p5()
                                                .px_1p5()
                                                .rounded_sm()
                                                .hover(|s| s.bg(colors.list_hover))
                                                .child(
                                                    h_flex()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .overflow_hidden()
                                                        .items_center()
                                                        .gap_1p5()
                                                        .child(
                                                            Checkbox::new(ElementId::Name(
                                                                format!("activity-author-cb:{id}")
                                                                    .into(),
                                                            ))
                                                            .small()
                                                            .flex_shrink_0()
                                                            .checked(checked)
                                                            .accessibility_label(
                                                                display_name.clone(),
                                                            )
                                                            .on_click(move |next, window, cx| {
                                                                on_toggle(
                                                                    toggle_id.clone(),
                                                                    *next,
                                                                    window,
                                                                    cx,
                                                                );
                                                            }),
                                                        )
                                                        .child(
                                                            v_flex()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .overflow_hidden()
                                                                .justify_center()
                                                                .child(
                                                                    h_flex()
                                                                        .min_w_0()
                                                                        .overflow_hidden()
                                                                        .items_center()
                                                                        .gap_1()
                                                                        .child(
                                                                            div()
                                                                                .flex_1()
                                                                                .min_w_0()
                                                                                .text_xs()
                                                                                .font_weight(
                                                                                    gpui_kit::FontWeight::MEDIUM,
                                                                                )
                                                                                .truncate()
                                                                                .child(display_name),
                                                                        )
                                                                        .when(is_me, |row| {
                                                                            row.child(
                                                                                Tag::primary()
                                                                                    .small()
                                                                                    .flex_shrink_0()
                                                                                    .child(me_chip),
                                                                            )
                                                                        }),
                                                                )
                                                                .when(!subtitle.is_empty(), |col| {
                                                                    col.child(
                                                                        div()
                                                                            .min_w_0()
                                                                            .text_xs()
                                                                            .text_color(
                                                                                colors.muted_foreground,
                                                                            )
                                                                            .truncate()
                                                                            .child(subtitle),
                                                                    )
                                                                }),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .flex_shrink_0()
                                                        .text_color(colors.muted_foreground)
                                                        .child(commit_count.to_string()),
                                                ),
                                        )
                                        .into_any_element()
                                })
                                .collect()
                        },
                    )
                    .size_full()
                    .track_scroll(author_scroll),
                )
                .vertical_scrollbar(author_scroll),
        )
        .when(has_selection, |col| {
            col.child(
                v_flex()
                    .px_2p5()
                    .pt_1p5()
                    .border_t_1()
                    .border_color(colors.border)
                    .gap_1()
                    .when(can_merge, |actions| {
                        actions.child(
                            Button::new("activity-author-merge")
                                .label(props.labels.merge_alias_action.clone())
                                .secondary()
                                .small()
                                .w_full()
                                .on_click(move |_, window, cx| on_merge(window, cx)),
                        )
                    })
                    .child(
                        Button::new("activity-author-clear")
                            .label(props.labels.clear_selection.clone())
                            .ghost()
                            .small()
                            .w_full()
                            .on_click(move |_, window, cx| on_clear(window, cx)),
                    ),
            )
        })
        .into_any_element()
}

fn contains_case_insensitive(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    if haystack.is_ascii() && needle_lower.is_ascii() {
        let hay = haystack.as_bytes();
        let needle = needle_lower.as_bytes();
        return hay
            .windows(needle.len())
            .any(|window| window.eq_ignore_ascii_case(needle));
    }
    haystack.to_lowercase().contains(needle_lower)
}

#[cfg(test)]
mod tests {
    use super::*;
    use githunk_git_types::{ActivityRepoEntry, ActivityRepoStatus, RepoContext};

    #[test]
    fn ascii_and_unicode_case_insensitive_search() {
        assert!(contains_case_insensitive("GitHunk", ""));
        assert!(contains_case_insensitive("GitHunk", "hunk"));
        assert!(contains_case_insensitive("Alice@Example.COM", "example"));
        assert!(!contains_case_insensitive("GitHunk", "snapit"));
        assert!(!contains_case_insensitive("hi", "hello"));
        assert!(contains_case_insensitive("张三-Dev", "张三"));
        assert!(contains_case_insensitive("Über", "über"));
    }

    #[test]
    fn filter_repo_rows_filters_and_preserves_counts_and_selection() {
        let ready_dir = PathBuf::from("/tmp/githunk/.git");
        let missing_dir = PathBuf::from("/tmp/snapit");
        let repos = vec![
            ActivityRepoEntry {
                input_path: PathBuf::from("/tmp/githunk"),
                status: ActivityRepoStatus::Ready {
                    context: RepoContext {
                        work_dir: PathBuf::from("/tmp/githunk"),
                        git_dir: ready_dir.clone(),
                        common_dir: ready_dir.clone(),
                        parent_stack: Vec::new(),
                    },
                    display_name: "GitHunk".to_owned(),
                    local_branches: Vec::new(),
                },
            },
            ActivityRepoEntry {
                input_path: missing_dir.clone(),
                status: ActivityRepoStatus::Missing,
            },
        ];
        let mut counts = HashMap::new();
        counts.insert(ready_dir.clone(), 42);
        let selected = Some(HashSet::from([ready_dir.clone()]));

        let all = filter_repo_rows(&repos, &counts, &selected, "", SearchOptions::default());
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].name, "GitHunk");
        assert!(all[0].available);
        assert!(all[0].checked);
        assert_eq!(all[0].commit_count, 42);
        assert_eq!(all[1].name, "snapit");
        assert!(!all[1].available);
        assert!(!all[1].checked);

        let filtered =
            filter_repo_rows(&repos, &counts, &selected, "hunk", SearchOptions::default());
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].name, "GitHunk");

        let case_miss = filter_repo_rows(
            &repos,
            &counts,
            &selected,
            "hunk",
            SearchOptions {
                case_sensitive: true,
                whole_word: false,
                regex: false,
            },
        );
        assert!(case_miss.is_empty());

        let regex_hit = filter_repo_rows(
            &repos,
            &counts,
            &selected,
            "^Git.*$",
            SearchOptions {
                case_sensitive: true,
                whole_word: false,
                regex: true,
            },
        );
        assert_eq!(regex_hit.len(), 1);
        assert_eq!(regex_hit[0].name, "GitHunk");
    }

    #[test]
    fn filter_author_rows_matches_name_and_email_for_virtual_list() {
        let authors = vec![
            CanonicalAuthorInfo {
                canonical_id: "alice".to_owned(),
                display_name: "Alice".to_owned(),
                emails: vec!["alice@example.com".to_owned()],
                is_me: true,
                alias_group_id: None,
                commit_count: 15,
            },
            CanonicalAuthorInfo {
                canonical_id: "bob".to_owned(),
                display_name: "Bob".to_owned(),
                emails: vec!["bob@corp.dev".to_owned()],
                is_me: false,
                alias_group_id: None,
                commit_count: 7,
            },
        ];
        let selected = HashSet::from(["bob".to_owned()]);

        let by_email =
            filter_author_rows(&authors, &selected, "corp.dev", SearchOptions::default());
        assert_eq!(by_email.len(), 1);
        assert_eq!(by_email[0].canonical_id, "bob");
        assert!(by_email[0].checked);
        assert_eq!(by_email[0].subtitle, "bob@corp.dev");

        let whole_word = filter_author_rows(
            &authors,
            &selected,
            "Ali",
            SearchOptions {
                case_sensitive: false,
                whole_word: true,
                regex: false,
            },
        );
        assert!(whole_word.is_empty());

        let all = filter_author_rows(&authors, &selected, "", SearchOptions::default());
        assert_eq!(all.len(), 2);
        assert!(all[0].is_me);
        assert!(!all[0].checked);
        assert_eq!(all[0].commit_count, 15);
    }
}
