use crate::model::CanonicalAuthorInfo;
use githunk_core::{ActivityRepoEntry, ActivityRepoStatus, CompiledSearchQuery, SearchOptions};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, div, px, rems};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use super::*;

pub(super) const REPO_ROW_HEIGHT_REMS: f32 = 1.75;
pub(super) const AUTHOR_ROW_HEIGHT_REMS: f32 = 2.625;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FilteredRepoRow {
    pub(super) common_dir: PathBuf,
    pub(super) name: String,
    pub(super) checked: bool,
    pub(super) commit_count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FilteredAuthorRow {
    pub(super) canonical_id: String,
    pub(super) display_name: String,
    pub(super) subtitle: String,
    pub(super) is_me: bool,
    pub(super) checked: bool,
    pub(super) commit_count: u64,
}

pub(super) fn filter_repo_rows(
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
            let ActivityRepoStatus::Ready {
                context,
                display_name,
                ..
            } = &entry.status
            else {
                return None;
            };
            let common_dir = context.common_dir.clone();
            let name = display_name.clone();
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
                checked,
                commit_count,
            })
        })
        .collect()
}

pub(super) fn filter_author_rows(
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

pub(super) fn render_repo_multi_list(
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
                                    let checked = item.checked;
                                    let count = item.commit_count;
                                    let on_toggle = on_toggle_repo.clone();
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
                                    let toggle_dir_cb = common_dir.clone();
                                    let on_toggle_cb = on_toggle.clone();
                                    let toggle_dir_label = common_dir;
                                    let on_toggle_label = on_toggle;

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
                                                        .child(
                                                            Checkbox::new(cb_id)
                                                                .small()
                                                                .flex_shrink_0()
                                                                .checked(checked)
                                                                .accessibility_label(name.clone())
                                                                .on_click(
                                                                    move |next, window, cx| {
                                                                        on_toggle_cb(
                                                                            toggle_dir_cb.clone(),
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
                                                                .on_click(move |_, window, cx| {
                                                                    on_toggle_label(
                                                                        toggle_dir_label.clone(),
                                                                        !checked,
                                                                        window,
                                                                        cx,
                                                                    );
                                                                })
                                                                .child(name),
                                                        ),
                                                )
                                                .when(count > 0, |row| {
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

pub(super) fn render_author_multi_list(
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

pub(super) fn contains_case_insensitive(haystack: &str, needle_lower: &str) -> bool {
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
