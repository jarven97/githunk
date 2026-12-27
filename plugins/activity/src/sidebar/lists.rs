use crate::model::CanonicalAuthorInfo;
use githunk_backend::{ActivityRepoEntry, ActivityRepoStatus};
use githunk_core::{CompiledSearchQuery, SearchOptions};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::list::{List, ListDelegate, ListItem, ListState};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, IndexPath, Selectable, Sizable, h_flex, v_flex,
};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, ElementId, Entity, SharedString, Window, div, px, rems};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use super::*;

pub(super) const REPO_ROW_HEIGHT_REMS: f32 = 2.0;
pub(super) const AUTHOR_ROW_HEIGHT_REMS: f32 = 2.875;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilteredRepoRow {
    pub common_dir: PathBuf,
    pub name: String,
    pub checked: bool,
    pub commit_count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilteredAuthorRow {
    pub canonical_id: String,
    pub display_name: String,
    pub subtitle: String,
    pub is_me: bool,
    pub checked: bool,
    pub commit_count: u64,
}

pub type CheckableToggleFn<T> = Rc<dyn Fn(&T, bool, &mut Window, &mut App)>;
pub type CheckableRenderFn<T> =
    Rc<dyn Fn(&T, &CheckableToggleFn<T>, &mut Window, &App) -> AnyElement>;

/// Shared `ListDelegate` powering Activity sidebar multi-select checkbox lists
/// (repositories and authors) with uniform row height and keyboard navigation.
pub struct CheckableListDelegate<T: Clone + 'static> {
    items: Vec<T>,
    row_height: f32,
    selected_index: Option<IndexPath>,
    is_checked: Rc<dyn Fn(&T) -> bool>,
    accessibility_label: Rc<dyn Fn(&T) -> SharedString>,
    on_toggle: CheckableToggleFn<T>,
    render_row: CheckableRenderFn<T>,
}

impl<T: Clone + 'static> CheckableListDelegate<T> {
    pub fn new(
        row_height: f32,
        is_checked: impl Fn(&T) -> bool + 'static,
        accessibility_label: impl Fn(&T) -> SharedString + 'static,
        on_toggle: CheckableToggleFn<T>,
        render_row: CheckableRenderFn<T>,
    ) -> Self {
        Self {
            items: Vec::new(),
            row_height,
            selected_index: None,
            is_checked: Rc::new(is_checked),
            accessibility_label: Rc::new(accessibility_label),
            on_toggle,
            render_row,
        }
    }

    pub fn update_data(
        &mut self,
        items: Vec<T>,
        on_toggle: CheckableToggleFn<T>,
        render_row: CheckableRenderFn<T>,
    ) where
        T: PartialEq,
    {
        self.on_toggle = on_toggle;
        self.render_row = render_row;
        if self.items == items {
            return;
        }
        self.items = items;
        if let Some(ix) = self.selected_index
            && ix.row >= self.items.len()
        {
            self.selected_index = (!self.items.is_empty()).then_some(IndexPath::new(0));
        }
    }
}

impl<T: Clone + 'static> ListDelegate for CheckableListDelegate<T> {
    type Item = ListItem;

    fn items_count(&self, _section: usize, _cx: &App) -> usize {
        self.items.len()
    }

    fn item_accessibility_label(&self, ix: IndexPath, _cx: &App) -> Option<SharedString> {
        self.items
            .get(ix.row)
            .map(|item| (self.accessibility_label)(item))
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        let item = self.items.get(ix.row)?;
        let content = (self.render_row)(item, &self.on_toggle, window, cx);
        Some(
            ListItem::new(ix.row)
                .w_full()
                .h(rems(self.row_height))
                .p_0()
                .child(content),
        )
    }

    fn render_empty(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        div()
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _window: &mut Window,
        _cx: &mut Context<ListState<Self>>,
    ) {
        self.selected_index = ix;
    }

    fn confirm(
        &mut self,
        _secondary: bool,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) {
        let Some(ix) = self.selected_index else {
            return;
        };
        let Some(item) = self.items.get(ix.row).cloned() else {
            return;
        };
        let next = !(self.is_checked)(&item);
        (self.on_toggle)(&item, next, window, cx);
    }
}

pub type RepoCheckableListState = ListState<CheckableListDelegate<FilteredRepoRow>>;
pub type AuthorCheckableListState = ListState<CheckableListDelegate<FilteredAuthorRow>>;

pub fn new_repo_list_state(window: &mut Window, cx: &mut App) -> Entity<RepoCheckableListState> {
    let noop: CheckableToggleFn<FilteredRepoRow> = Rc::new(|_, _, _, _| {});
    let noop_render: CheckableRenderFn<FilteredRepoRow> =
        Rc::new(|_, _, _, _| div().into_any_element());
    let delegate = CheckableListDelegate::new(
        REPO_ROW_HEIGHT_REMS,
        |item| item.checked,
        |item| SharedString::from(item.name.clone()),
        noop,
        noop_render,
    );
    cx.new(|cx| ListState::new(delegate, window, cx).searchable(false))
}

pub fn new_author_list_state(
    window: &mut Window,
    cx: &mut App,
) -> Entity<AuthorCheckableListState> {
    let noop: CheckableToggleFn<FilteredAuthorRow> = Rc::new(|_, _, _, _| {});
    let noop_render: CheckableRenderFn<FilteredAuthorRow> =
        Rc::new(|_, _, _, _| div().into_any_element());
    let delegate = CheckableListDelegate::new(
        AUTHOR_ROW_HEIGHT_REMS,
        |item| item.checked,
        |item| SharedString::from(item.display_name.clone()),
        noop,
        noop_render,
    );
    cx.new(|cx| ListState::new(delegate, window, cx).searchable(false))
}

fn render_repo_row(
    item: &FilteredRepoRow,
    on_toggle: &CheckableToggleFn<FilteredRepoRow>,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let common_dir = item.common_dir.clone();
    let name = item.name.clone();
    let checked = item.checked;
    let count = item.commit_count;
    let cb_id = ElementId::Name(format!("activity-repo-cb:{}", common_dir.display()).into());
    let row_id = ElementId::Name(format!("activity-repo-check:{}", common_dir.display()).into());
    let item_cb = item.clone();
    let on_toggle_cb = on_toggle.clone();

    div()
        .w_full()
        .h_full()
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
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .items_center()
                        .gap_1p5()
                        .child(
                            Checkbox::new(cb_id)
                                .flex_shrink_0()
                                .checked(checked)
                                .accessibility_label(name.clone())
                                .on_click(move |next, window, cx| {
                                    cx.stop_propagation();
                                    on_toggle_cb(&item_cb, *next, window, cx);
                                }),
                        )
                        .child(div().flex_1().min_w_0().truncate().child(name)),
                )
                .when(count > 0, |row| {
                    row.child(
                        div()
                            .flex_shrink_0()
                            .text_color(colors.muted_foreground)
                            .child(count.to_string()),
                    )
                }),
        )
        .into_any_element()
}

fn render_author_row(
    item: &FilteredAuthorRow,
    on_toggle: &CheckableToggleFn<FilteredAuthorRow>,
    me_chip_label: &SharedString,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let id = item.canonical_id.clone();
    let display_name = item.display_name.clone();
    let subtitle = item.subtitle.clone();
    let is_me = item.is_me;
    let checked = item.checked;
    let commit_count = item.commit_count;
    let me_chip = me_chip_label.clone();
    let item_cb = item.clone();
    let on_toggle_cb = on_toggle.clone();

    div()
        .w_full()
        .h_full()
        .pl_2p5()
        .pr_3p5()
        .py(px(1.0))
        .child(
            h_flex()
                .id(ElementId::Name(format!("activity-author-row:{id}").into()))
                .size_full()
                .min_w_0()
                .items_center()
                .justify_between()
                .gap_1p5()
                .px_1p5()
                .rounded_sm()
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .items_center()
                        .gap_1p5()
                        .child(
                            Checkbox::new(ElementId::Name(
                                format!("activity-author-cb:{id}").into(),
                            ))
                            .flex_shrink_0()
                            .checked(checked)
                            .accessibility_label(display_name.clone())
                            .on_click(move |next, window, cx| {
                                cx.stop_propagation();
                                on_toggle_cb(&item_cb, *next, window, cx);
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
                                                .font_weight(gpui_kit::FontWeight::MEDIUM)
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
                                            .text_color(colors.muted_foreground)
                                            .truncate()
                                            .child(subtitle),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(colors.muted_foreground)
                        .child(commit_count.to_string()),
                ),
        )
        .into_any_element()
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
    cx: &mut App,
) -> AnyElement {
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
    let on_toggle_repo = callbacks.on_toggle_repo.clone();
    let toggle_fn: CheckableToggleFn<FilteredRepoRow> = Rc::new(move |item, next, window, cx| {
        on_toggle_repo(item.common_dir.clone(), next, window, cx);
    });
    let render_fn: CheckableRenderFn<FilteredRepoRow> =
        Rc::new(|item, on_toggle, _window, cx| render_repo_row(item, on_toggle, cx));
    props.repo_list_state.update(cx, |state, _| {
        state
            .delegate_mut()
            .update_data(filtered_rows, toggle_fn, render_fn);
    });

    v_flex()
        .flex_1()
        .min_h_0()
        .pt_1p5()
        .gap_1()
        .child(
            h_flex()
                .h_7()
                .pl_3p5()
                .pr_3p5()
                .items_center()
                .justify_between()
                .gap_1()
                .child(
                    Checkbox::new("activity-repos-toggle-all")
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
                .child(List::new(props.repo_list_state).size_full()),
        )
        .into_any_element()
}

pub(super) fn render_author_multi_list(
    props: &SidebarProps<'_>,
    callbacks: &SidebarCallbacks,
    query: &str,
    cx: &mut App,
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
    let on_toggle_author = callbacks.on_toggle_author.clone();
    let toggle_fn: CheckableToggleFn<FilteredAuthorRow> = Rc::new(move |item, next, window, cx| {
        on_toggle_author(item.canonical_id.clone(), next, window, cx);
    });
    let me_chip_label = props.labels.me_chip.clone();
    let render_fn: CheckableRenderFn<FilteredAuthorRow> =
        Rc::new(move |item, on_toggle, _window, cx| {
            render_author_row(item, on_toggle, &me_chip_label, cx)
        });
    props.author_list_state.update(cx, |state, _| {
        state
            .delegate_mut()
            .update_data(filtered_rows, toggle_fn, render_fn);
    });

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
        .pt_1p5()
        .gap_1()
        .child(
            h_flex()
                .h_7()
                .pl_3p5()
                .pr_3p5()
                .items_center()
                .justify_between()
                .gap_1()
                .child(
                    Checkbox::new("activity-authors-toggle-all")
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
                            .when(me_selected, |b| b.secondary())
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
                .child(List::new(props.author_list_state).size_full()),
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
