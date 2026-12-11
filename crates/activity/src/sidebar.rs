use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use githunk_git_core::{ActivityRepoEntry, ActivityRepoStatus};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Icon, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Window, div, rems};

use crate::model::{ActivityDimension, CanonicalAuthorInfo};
use crate::types::ActivityLabels;

pub struct SidebarProps<'a> {
    pub dimension: ActivityDimension,
    pub loading: bool,
    pub repos: &'a [ActivityRepoEntry],
    pub open_common_dirs: &'a HashSet<PathBuf>,
    pub repo_commit_counts: &'a HashMap<PathBuf, u64>,
    pub selected_repos: &'a Option<HashSet<PathBuf>>,
    pub active_repo: &'a Option<PathBuf>,
    pub all_authors: &'a [CanonicalAuthorInfo],
    pub selected_authors: &'a HashSet<String>,
    pub me_canonical_ids: &'a HashSet<String>,
    pub search_input: &'a Entity<InputState>,
    pub search_query: &'a str,
    pub labels: &'a ActivityLabels,
}

pub type SelectDimensionFn = Rc<dyn Fn(ActivityDimension, &mut Window, &mut App)>;
pub type ToggleRepoFn = Rc<dyn Fn(PathBuf, bool, &mut Window, &mut App)>;
pub type SelectAllReposFn = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub type ActivateRepoFn = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;
pub type ToggleAuthorFn = Rc<dyn Fn(String, bool, &mut Window, &mut App)>;
pub type SidebarActionFn = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct SidebarCallbacks {
    pub on_select_dimension: SelectDimensionFn,
    pub on_toggle_repo: ToggleRepoFn,
    pub on_select_all_repos: SelectAllReposFn,
    pub on_activate_repo: ActivateRepoFn,
    pub on_toggle_author: ToggleAuthorFn,
    pub on_toggle_me: SidebarActionFn,
    pub on_clear_authors: SidebarActionFn,
    pub on_merge_selected_authors: SidebarActionFn,
}

pub fn render_sidebar(
    props: SidebarProps<'_>,
    callbacks: SidebarCallbacks,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let query = props.search_query.trim().to_lowercase();

    let nav_items = [
        (
            "activity-nav-all",
            ActivityDimension::AllRepositories,
            AssetIconName::Layers,
            props.labels.nav_all_repos.clone(),
        ),
        (
            "activity-nav-repo",
            ActivityDimension::Repository,
            AssetIconName::FolderGit2,
            props.labels.nav_repository.clone(),
        ),
        (
            "activity-nav-author",
            ActivityDimension::Author,
            AssetIconName::Users,
            props.labels.nav_author.clone(),
        ),
        (
            "activity-nav-monthly",
            ActivityDimension::MonthlyReport,
            AssetIconName::Calendar,
            props.labels.nav_monthly.clone(),
        ),
    ];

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
                    .child(Skeleton::new().w(rems(9.5)).h_3p5().rounded_sm().secondary())
                    .child(Skeleton::new().w(rems(2.0)).h_3().rounded_sm().secondary())
            }))
            .into_any_element()
    } else {
        match props.dimension {
            ActivityDimension::AllRepositories | ActivityDimension::MonthlyReport => {
                render_repo_multi_list(&props, &callbacks, &query, cx)
            }
            ActivityDimension::Repository => render_repo_single_list(&props, &callbacks, &query, cx),
            ActivityDimension::Author => render_author_multi_list(&props, &callbacks, &query, cx),
        }
    };

    v_flex()
        .id("activity-sidebar")
        .w_full()
        .h_full()
        .min_h_0()
        .bg(colors.sidebar)
        .border_r_1()
        .border_color(colors.border)
        .py_2p5()
        .gap_2p5()
        .child(
            v_flex()
                .px_2p5()
                .gap_1()
                .children(nav_items.into_iter().map(|(id, dim, icon, label)| {
                    let selected = props.dimension == dim;
                    let on_select = callbacks.on_select_dimension.clone();
                    Button::new(id)
                        .icon(Icon::new(icon).size_4())
                        .label(label)
                        .small()
                        .w_full()
                        .justify_start()
                        .when(selected, |b| b.secondary())
                        .when(!selected, |b| b.ghost())
                        .selected(selected)
                        .toggled(selected)
                        .on_click(move |_, window, cx| on_select(dim, window, cx))
                })),
        )
        .child(div().mx_2p5().h_px().bg(colors.border))
        .child(
            div().px_2p5().child(
                Input::new(props.search_input)
                    .id("activity-sidebar-search")
                    .small()
                    .aria_label(search_placeholder)
                    .w_full(),
            ),
        )
        .child(filter_section)
        .into_any_element()
}

fn render_repo_multi_list(
    props: &SidebarProps<'_>,
    callbacks: &SidebarCallbacks,
    query: &str,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let on_all = callbacks.on_select_all_repos.clone();
    let on_none = callbacks.on_select_all_repos.clone();

    let rows = props
        .repos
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
            if !query.is_empty() && !name.to_lowercase().contains(query) {
                return None;
            }
            let checked = props
                .selected_repos
                .as_ref()
                .is_none_or(|set| set.contains(&common_dir));
            let count = props
                .repo_commit_counts
                .get(&common_dir)
                .copied()
                .unwrap_or(0);
            let toggle_dir = common_dir.clone();
            let on_toggle = callbacks.on_toggle_repo.clone();
            let row_id =
                ElementId::Name(format!("activity-repo-check:{}", common_dir.display()).into());
            let cb_id =
                ElementId::Name(format!("activity-repo-cb:{}", common_dir.display()).into());

            Some(
                h_flex()
                    .id(row_id)
                    .items_center()
                    .justify_between()
                    .gap_1p5()
                    .px_1p5()
                    .py_1()
                    .rounded_sm()
                    .hover(|s| s.bg(colors.list_hover))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .items_center()
                            .gap_1p5()
                            .when(available, |row| {
                                row.child(
                                    Checkbox::new(cb_id)
                                        .small()
                                        .checked(checked)
                                        .label(name.clone())
                                        .on_click(move |next, window, cx| {
                                            on_toggle(toggle_dir.clone(), *next, window, cx);
                                        }),
                                )
                            })
                            .when(!available, |row| {
                                row.child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .truncate()
                                        .child(name.clone()),
                                )
                                .child(
                                    Tag::warning()
                                        .small()
                                        .child(props.labels.missing_repo_badge.clone()),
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
        })
        .collect::<Vec<_>>();

    v_flex()
        .flex_1()
        .min_h_0()
        .gap_1p5()
        .child(
            h_flex()
                .px_2p5()
                .items_center()
                .justify_between()
                .gap_1()
                .child(
                    Button::new("activity-repos-all")
                        .label(props.labels.select_all.clone())
                        .ghost()
                        .small()
                        .on_click(move |_, window, cx| on_all(true, window, cx)),
                )
                .child(
                    Button::new("activity-repos-none")
                        .label(props.labels.select_none.clone())
                        .ghost()
                        .small()
                        .on_click(move |_, window, cx| on_none(false, window, cx)),
                ),
        )
        .child(
            div()
                .id("activity-repo-multi-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scrollbar()
                .child(v_flex().w_full().pl_2p5().pr_3p5().gap_0p5().children(rows)),
        )
        .into_any_element()
}

fn render_repo_single_list(
    props: &SidebarProps<'_>,
    callbacks: &SidebarCallbacks,
    query: &str,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let mut open_rows = Vec::new();
    let mut recent_rows = Vec::new();

    for entry in props.repos {
        let ActivityRepoStatus::Ready {
            context,
            display_name,
            ..
        } = &entry.status
        else {
            continue;
        };
        if !query.is_empty() && !display_name.to_lowercase().contains(query) {
            continue;
        }
        let common_dir = context.common_dir.clone();
        let selected = props.active_repo.as_ref() == Some(&common_dir);
        let count = props
            .repo_commit_counts
            .get(&common_dir)
            .copied()
            .unwrap_or(0);
        let on_activate = callbacks.on_activate_repo.clone();
        let target_dir = common_dir.clone();
        let row = Button::new(ElementId::Name(
            format!("activity-repo-single:{}", common_dir.display()).into(),
        ))
        .small()
        .w_full()
        .justify_between()
        .when(selected, |b| b.secondary())
        .when(!selected, |b| b.ghost())
        .selected(selected)
        .toggled(selected)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(display_name.clone()),
        )
        .child(
            div()
                .text_xs()
                .flex_shrink_0()
                .text_color(colors.muted_foreground)
                .child(count.to_string()),
        )
        .on_click(move |_, window, cx| on_activate(target_dir.clone(), window, cx));

        if props.open_common_dirs.contains(&common_dir) {
            open_rows.push(row);
        } else {
            recent_rows.push(row);
        }
    }

    div()
        .id("activity-repo-single-scroll")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scrollbar()
        .child(
            v_flex()
                .w_full()
                .pl_2p5()
                .pr_3p5()
                .gap_2()
                .when(!open_rows.is_empty(), |col| {
                    col.child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                div()
                                    .px_1p5()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .text_color(colors.muted_foreground)
                                    .child(props.labels.open_repos_group.clone()),
                            )
                            .children(open_rows),
                    )
                })
                .when(!recent_rows.is_empty(), |col| {
                    col.child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                div()
                                    .px_1p5()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .text_color(colors.muted_foreground)
                                    .child(props.labels.recent_repos_group.clone()),
                            )
                            .children(recent_rows),
                    )
                }),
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

    let rows = props
        .all_authors
        .iter()
        .filter(|author| {
            if query.is_empty() {
                return true;
            }
            author.display_name.to_lowercase().contains(query)
                || author.emails.iter().any(|email| email.contains(query))
        })
        .map(|author| {
            let checked = props.selected_authors.contains(&author.canonical_id);
            let id = author.canonical_id.clone();
            let toggle_id = id.clone();
            let on_toggle = callbacks.on_toggle_author.clone();
            let subtitle = author.emails.first().cloned().unwrap_or_default();

            h_flex()
                .id(ElementId::Name(format!("activity-author-row:{id}").into()))
                .items_center()
                .justify_between()
                .gap_1p5()
                .px_1p5()
                .py_1()
                .rounded_sm()
                .hover(|s| s.bg(colors.list_hover))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_1p5()
                        .child(
                            Checkbox::new(ElementId::Name(
                                format!("activity-author-cb:{id}").into(),
                            ))
                            .small()
                            .checked(checked)
                            .accessibility_label(author.display_name.clone())
                            .on_click(move |next, window, cx| {
                                on_toggle(toggle_id.clone(), *next, window, cx);
                            }),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    h_flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                .truncate()
                                                .child(author.display_name.clone()),
                                        )
                                        .when(author.is_me, |row| {
                                            row.child(
                                                Tag::primary()
                                                    .small()
                                                    .child(props.labels.me_chip.clone()),
                                            )
                                        }),
                                )
                                .when(!subtitle.is_empty(), |col| {
                                    col.child(
                                        div()
                                            .text_xs()
                                            .text_color(colors.muted_foreground)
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
                        .child(author.commit_count.to_string()),
                )
        })
        .collect::<Vec<_>>();

    let can_merge = props.selected_authors.len() >= 2;
    let has_selection = !props.selected_authors.is_empty();
    let on_merge = callbacks.on_merge_selected_authors.clone();
    let on_clear = callbacks.on_clear_authors.clone();

    v_flex()
        .flex_1()
        .min_h_0()
        .gap_1p5()
        .when(me_available, |col| {
            col.child(
                h_flex()
                    .px_2p5()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        Button::new("activity-author-me-chip")
                            .icon(Icon::new(AssetIconName::User).size_3p5())
                            .label(props.labels.me_chip.clone())
                            .small()
                            .when(me_selected, |b| b.primary())
                            .when(!me_selected, |b| b.outline())
                            .selected(me_selected)
                            .toggled(me_selected)
                            .on_click(move |_, window, cx| on_toggle_me(window, cx)),
                    ),
            )
        })
        .child(
            div()
                .id("activity-author-multi-scroll")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scrollbar()
                .child(v_flex().w_full().pl_2p5().pr_3p5().gap_0p5().children(rows)),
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
