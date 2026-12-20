use crate::model::{ActivityDimension, ActivityLeaderboardSort, AggregatedActivity};
use chrono::NaiveDate;
use githunk_core::oid_hex;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _, DropdownButton};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, ElementId, div, rems};
use std::rc::Rc;

use super::*;

impl ActivityView {
    pub(super) fn render_leaderboard_card(
        &self,
        agg: &AggregatedActivity,
        cx: &Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let single_repo = (self.dimension != ActivityDimension::Author)
            .then(|| self.single_selected_repo())
            .flatten();
        let show_authors = single_repo.is_some();
        let title = if show_authors {
            self.labels.leaderboard_authors.clone()
        } else {
            self.labels.leaderboard_repos.clone()
        };

        let sort_label = match self.leaderboard_sort {
            ActivityLeaderboardSort::Commits => self.labels.sort_commits.clone(),
            ActivityLeaderboardSort::Insertions => self.labels.sort_insertions.clone(),
            ActivityLeaderboardSort::TotalLines => self.labels.sort_total_lines.clone(),
            ActivityLeaderboardSort::ActiveDays => self.labels.sort_active_days.clone(),
        };
        let sort_labels = self.labels.clone();
        let current_sort = self.leaderboard_sort;
        let view_sort = cx.weak_entity();

        let agg_ptr = std::ptr::from_ref(agg) as usize;
        let agg_gen = self.aggregation_generation;
        {
            let mut cache = self.leaderboard_cache.borrow_mut();
            let valid = cache.as_ref().is_some_and(|c| {
                c.agg_ptr == agg_ptr
                    && c.agg_generation == agg_gen
                    && c.sort == current_sort
                    && c.show_authors == show_authors
            });
            if !valid {
                let (authors, repos) = if show_authors {
                    let mut items = agg.author_ranks.clone();
                    items.sort_by_key(|item| {
                        std::cmp::Reverse(match current_sort {
                            ActivityLeaderboardSort::Commits => item.commit_count,
                            ActivityLeaderboardSort::Insertions => item.insertions,
                            ActivityLeaderboardSort::TotalLines => {
                                item.insertions.saturating_add(item.deletions)
                            }
                            ActivityLeaderboardSort::ActiveDays => u64::from(item.active_days),
                        })
                    });
                    items.truncate(20);
                    (items, Vec::new())
                } else {
                    let mut items = agg.repo_ranks.clone();
                    items.sort_by_key(|item| {
                        std::cmp::Reverse(match current_sort {
                            ActivityLeaderboardSort::Commits => item.commit_count,
                            ActivityLeaderboardSort::Insertions => item.insertions,
                            ActivityLeaderboardSort::TotalLines => {
                                item.insertions.saturating_add(item.deletions)
                            }
                            ActivityLeaderboardSort::ActiveDays => u64::from(item.active_days),
                        })
                    });
                    items.truncate(20);
                    (Vec::new(), items)
                };
                *cache = Some(CachedLeaderboard {
                    agg_ptr,
                    agg_generation: agg_gen,
                    sort: current_sort,
                    show_authors,
                    authors,
                    repos,
                });
            }
        }
        let cache_borrow = self.leaderboard_cache.borrow();
        let cached = cache_borrow.as_ref().expect("leaderboard cache populated");

        let rows: Vec<AnyElement> = if show_authors {
            let active_work_dir = single_repo.as_ref().and_then(|dir| {
                self.ready_repos()
                    .into_iter()
                    .find(|(ctx, _)| &ctx.common_dir == dir)
                    .map(|(ctx, _)| ctx.work_dir)
            });

            cached
                .authors
                .iter()
                .map(|author| {
                    let view_drill = cx.weak_entity();
                    let id = author.canonical_id.clone();
                    let id_for_click = id.clone();
                    let emails = author.emails.clone();
                    let work_dir = active_work_dir.clone();
                    let on_filter = Rc::clone(&self.host.on_filter_author_in_repo);
                    let filter_tip = self.labels.filter_in_graph.clone();

                    h_flex()
                        .id(ElementId::Name(format!("activity-rank-author:{id}").into()))
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .py_1p5()
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(|s| s.bg(colors.list_hover))
                        .on_click(move |_, _, cx| {
                            view_drill
                                .update(cx, |v, cx| {
                                    v.dimension = ActivityDimension::Author;
                                    v.selected_authors.clear();
                                    v.selected_authors.insert(id_for_click.clone());
                                    v.recompute_aggregation(cx);
                                    cx.notify();
                                })
                                .ok();
                        })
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
                                                    .child(self.labels.me_chip.clone()),
                                            )
                                        }),
                                )
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child((self.labels.format_commits_count)(
                                            author.commit_count,
                                        ))
                                        .child(format!(
                                            "+{} / -{}",
                                            author.insertions, author.deletions
                                        )),
                                ),
                        )
                        .when_some(work_dir.filter(|_| !emails.is_empty()), |row, wd| {
                            row.child(
                                Button::new(ElementId::Name(
                                    format!("activity-filter-graph:{id}").into(),
                                ))
                                .icon(Icon::new(AssetIconName::ListFilter).size_3p5())
                                .ghost()
                                .small()
                                .tooltip(filter_tip.clone())
                                .on_click(move |_, window, cx| {
                                    cx.stop_propagation();
                                    on_filter(wd.clone(), emails.clone(), window, cx);
                                }),
                            )
                        })
                        .into_any_element()
                })
                .collect()
        } else {
            cached
                .repos
                .iter()
                .map(|repo| {
                    let view_drill = cx.weak_entity();
                    let common_dir = repo.common_dir.clone();
                    let work_dir = repo.work_dir.clone();
                    let on_open = Rc::clone(&self.host.on_open_repo);
                    let open_tip = self.labels.open_repo_action.clone();
                    let id_key = common_dir.display().to_string();

                    h_flex()
                        .id(ElementId::Name(
                            format!("activity-rank-repo:{id_key}").into(),
                        ))
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .py_1p5()
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(|s| s.bg(colors.list_hover))
                        .on_click(move |_, _, cx| {
                            view_drill
                                .update(cx, |v, cx| {
                                    v.dimension = ActivityDimension::AllRepositories;
                                    v.selected_repos =
                                        Some(std::iter::once(common_dir.clone()).collect());
                                    v.recompute_aggregation(cx);
                                    cx.notify();
                                })
                                .ok();
                        })
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .truncate()
                                        .child(repo.display_name.clone()),
                                )
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child((self.labels.format_commits_count)(
                                            repo.commit_count,
                                        ))
                                        .child(format!(
                                            "+{} / -{}",
                                            repo.insertions, repo.deletions
                                        )),
                                ),
                        )
                        .child(
                            Button::new(ElementId::Name(
                                format!("activity-open-repo:{id_key}").into(),
                            ))
                            .icon(Icon::new(AssetIconName::ArrowUpRight).size_3p5())
                            .ghost()
                            .small()
                            .tooltip(open_tip)
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                on_open(work_dir.clone(), window, cx);
                            }),
                        )
                        .into_any_element()
                })
                .collect()
        };

        v_flex()
            .id("activity-leaderboard-card")
            .gap_2p5()
            .p_3()
            .rounded_lg()
            .bg(colors.background)
            .border_1()
            .border_color(colors.border)
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        DropdownButton::new("activity-leaderboard-sort")
                            .ghost()
                            .small()
                            .button(Button::new("activity-sort-btn").label(sort_label))
                            .dropdown_menu(move |mut menu, _, _| {
                                for (mode, label) in [
                                    (
                                        ActivityLeaderboardSort::Commits,
                                        sort_labels.sort_commits.to_string(),
                                    ),
                                    (
                                        ActivityLeaderboardSort::Insertions,
                                        sort_labels.sort_insertions.to_string(),
                                    ),
                                    (
                                        ActivityLeaderboardSort::TotalLines,
                                        sort_labels.sort_total_lines.to_string(),
                                    ),
                                    (
                                        ActivityLeaderboardSort::ActiveDays,
                                        sort_labels.sort_active_days.to_string(),
                                    ),
                                ] {
                                    let view = view_sort.clone();
                                    menu = menu.item(
                                        PopupMenuItem::new(label)
                                            .checked(current_sort == mode)
                                            .on_click(move |_, _, cx| {
                                                view.update(cx, |v, cx| {
                                                    v.leaderboard_sort = mode;
                                                    cx.notify();
                                                })
                                                .ok();
                                            }),
                                    );
                                }
                                menu
                            }),
                    ),
            )
            .child(
                div()
                    .id("activity-leaderboard-list")
                    .w_full()
                    .max_h(rems(13.0))
                    .overflow_y_scrollbar()
                    .child(v_flex().w_full().pr_2().gap_0p5().children(rows)),
            )
            .into_any_element()
    }

    pub(super) fn render_day_drawer(&self, date: NaiveDate, cx: &Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let view_close = cx.weak_entity();
        let on_reveal = Rc::clone(&self.host.on_reveal_commit);

        let body: AnyElement = if self.day_detail_loading && self.day_details.is_empty() {
            div()
                .py_3()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(self.labels.day_commits_loading.clone())
                .into_any_element()
        } else if self.day_details.is_empty() {
            div()
                .py_3()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(self.labels.day_commits_empty.clone())
                .into_any_element()
        } else {
            v_flex()
                .gap_1()
                .children(self.day_details.iter().map(|item| {
                    let hex = oid_hex(&item.detail.oid);
                    let short = hex.chars().take(7).collect::<String>();
                    let wd = item.repo_work_dir.clone();
                    let oid = item.detail.oid;
                    let on_reveal = Rc::clone(&on_reveal);

                    h_flex()
                        .id(ElementId::Name(format!("activity-day-commit:{hex}").into()))
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px_2p5()
                        .py_1p5()
                        .rounded_sm()
                        .cursor_pointer()
                        .hover(|s| s.bg(colors.list_hover))
                        .on_click(move |_, window, cx| on_reveal(wd.clone(), oid, window, cx))
                        .child(
                            h_flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .gap_2()
                                .child(Tag::secondary().small().child(short))
                                .child(Tag::secondary().small().child(item.repo_name.clone()))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .truncate()
                                        .child(item.detail.subject.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(item.detail.author_name.clone()),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_shrink_0()
                                .gap_2()
                                .text_xs()
                                .child(
                                    div()
                                        .text_color(colors.success)
                                        .child(format!("+{}", item.insertions)),
                                )
                                .child(
                                    div()
                                        .text_color(colors.danger)
                                        .child(format!("-{}", item.deletions)),
                                ),
                        )
                }))
                .into_any_element()
        };

        v_flex()
            .id("activity-day-drawer")
            .p_3()
            .gap_2()
            .rounded_lg()
            .bg(colors.background)
            .border_1()
            .border_color(colors.border)
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .child(self.labels.day_commits_title.clone()),
                            )
                            .child(
                                Tag::secondary()
                                    .small()
                                    .child(date.format("%Y-%m-%d").to_string()),
                            ),
                    )
                    .child(
                        Button::new("activity-day-close")
                            .icon(Icon::new(AssetIconName::X).size_3p5())
                            .ghost()
                            .small()
                            .on_click(move |_, _, cx| {
                                view_close
                                    .update(cx, |v, cx| {
                                        v.selected_date = None;
                                        v.day_details.clear();
                                        cx.notify();
                                    })
                                    .ok();
                            }),
                    ),
            )
            .child(body)
            .into_any_element()
    }
}
