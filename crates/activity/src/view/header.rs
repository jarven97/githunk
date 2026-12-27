use crate::model::{
    ActivityDateBasis, ActivityDimension, ActivityMetric, ActivityTimeRange, ActivityWeekStart,
};
use crate::scanner::ScanPhase;
use chrono::{Datelike, Local};
use githunk_backend::ActivityBranchScope;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::date_picker::{DatePicker, DateRangePreset};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme, Icon, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, Context, SharedString, Window, div, rems};

use super::*;

impl ActivityView {
    pub(super) fn render_header(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let view_weak = cx.weak_entity();
        let current_year = Local::now().date_naive().year();
        let mut years = self
            .aggregation
            .as_ref()
            .map(|a| a.available_years.clone())
            .unwrap_or_default();
        if !years.contains(&current_year) {
            years.insert(0, current_year);
        }

        let today = Local::now().date_naive();
        let mut range_presets = Vec::new();
        for (range, label) in [
            (
                ActivityTimeRange::Last12Months,
                self.labels.range_last_12_months.clone(),
            ),
            (
                ActivityTimeRange::Last90Days,
                self.labels.range_last_90_days.clone(),
            ),
            (
                ActivityTimeRange::Last30Days,
                self.labels.range_last_30_days.clone(),
            ),
        ] {
            let (start, end) = range.resolve_bounds(today);
            if let (Some(s), Some(e)) = (naive_to_jiff_date(start), naive_to_jiff_date(end)) {
                range_presets.push(DateRangePreset::range(label, s, e));
            }
        }
        for &year in &years {
            let (start, end) = ActivityTimeRange::Year(year).resolve_bounds(today);
            if let (Some(s), Some(e)) = (naive_to_jiff_date(start), naive_to_jiff_date(end)) {
                range_presets.push(DateRangePreset::range(
                    (self.labels.format_year_label)(year),
                    s,
                    e,
                ));
            }
        }
        let metric_index = match self.metric {
            ActivityMetric::Commits => 0,
            ActivityMetric::Lines => 1,
        };
        let scanning = matches!(
            self.scan_progress.phase,
            ScanPhase::ScanningHeaders | ScanPhase::ScanningLineStats
        );
        let progress_text = match self.scan_progress.phase {
            ScanPhase::ScanningHeaders if self.scan_progress.total_repos > 0 => {
                Some((self.labels.scan_headers_progress)(
                    self.scan_progress.headers_done,
                    self.scan_progress.total_repos,
                ))
            }
            ScanPhase::ScanningLineStats if self.scan_progress.total_repos > 0 => {
                Some((self.labels.scan_stats_progress)(
                    self.scan_progress.stats_done,
                    self.scan_progress.total_repos,
                ))
            }
            _ => None,
        };

        let is_monthly = self.dimension == ActivityDimension::MonthlyReport;
        let options_open = self.options_open;
        let prefs = self.prefs.clone();
        let labels_for_opts = self.labels.clone();

        h_flex()
            .id("activity-header")
            .h_11()
            .flex_shrink_0()
            .px_4()
            .items_center()
            .justify_between()
            .gap_3()
            .bg(colors.sidebar)
            .border_b_1()
            .border_color(colors.border)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(Icon::new(AssetIconName::Activity).size_4().text_color(colors.primary))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(self.labels.tab_title.clone()),
                    )
                    .when_some(progress_text, |row, text| {
                        row.child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(text),
                        )
                    }),
            )
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        DatePicker::new(&self.range_picker)
                            .small()
                            .number_of_months(2)
                            .presets(range_presets)
                            .w(rems(14.5)),
                    )
                    .when(!is_monthly, |controls| {
                        let metric_view = view_weak.clone();

                        controls.child(
                            TabBar::new("activity-metric-tabs")
                                .segmented()
                                .small()
                                .selected_index(metric_index)
                                .on_click(move |index, _, cx| {
                                    let next = if *index == 0 {
                                        ActivityMetric::Commits
                                    } else {
                                        ActivityMetric::Lines
                                    };
                                    metric_view
                                        .update(cx, |v, cx| {
                                            v.metric = next;
                                            v.recompute_aggregation(cx);
                                            cx.notify();
                                        })
                                        .ok();
                                })
                                .child(Tab::new().label(self.labels.metric_commits.clone()))
                                .child(Tab::new().label(self.labels.metric_lines.clone())),
                        )
                    })
                    .child(
                        Popover::new("activity-options-popover")
                            .anchor(Anchor::TopRight)
                            .open(options_open)
                            .on_open_change({
                                let view = view_weak.clone();
                                move |open, _, cx| {
                                    view.update(cx, |v, cx| {
                                        v.options_open = *open;
                                        cx.notify();
                                    })
                                    .ok();
                                }
                            })
                            .trigger(
                                Button::new("activity-options-btn")
                                    .icon(Icon::new(AssetIconName::SlidersHorizontal).size_3p5())
                                    .label(self.labels.options.clone())
                                    .outline()
                                    .small()
                                    .selected(options_open)
                                    .toggled(options_open),
                            )
                            .content(move |_, _, _| {
                                let view_scope = view_weak.clone();
                                let view_merges = view_weak.clone();
                                let view_mailmap = view_weak.clone();
                                let view_week = view_weak.clone();
                                let view_basis = view_weak.clone();
                                let view_alias = view_weak.clone();

                                let scope_btn =
                                    |id: &'static str,
                                     label: SharedString,
                                     target: ActivityBranchScope| {
                                        let active = prefs.branch_scope == target;
                                        let view = view_scope.clone();
                                        Button::new(id)
                                            .label(label)
                                            .small()
                                            .w_full()
                                            .justify_start()
                                            .when(active, |b| b.secondary())
                                            .when(!active, |b| b.ghost())
                                            .selected(active)
                                            .toggled(active)
                                            .on_click(move |_, window, cx| {
                                                let next_scope = target.clone();
                                                view.update(cx, |v, cx| {
                                                    v.prefs.branch_scope = next_scope;
                                                    v.persist_preferences(window, cx);
                                                    v.refresh(false, cx);
                                                })
                                                .ok();
                                            })
                                    };

                                v_flex()
                                    .w(rems(18.0))
                                    .p_2()
                                    .gap_2p5()
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                    .text_color(colors.muted_foreground)
                                                    .child(labels_for_opts.branch_scope_label.clone()),
                                            )
                                            .child(scope_btn(
                                                "activity-scope-local",
                                                labels_for_opts.scope_local_and_head.clone(),
                                                ActivityBranchScope::LocalBranchesAndHead,
                                            ))
                                            .child(scope_btn(
                                                "activity-scope-head",
                                                labels_for_opts.scope_head_only.clone(),
                                                ActivityBranchScope::HeadOnly,
                                            ))
                                            .child(scope_btn(
                                                "activity-scope-all",
                                                labels_for_opts.scope_all_refs.clone(),
                                                ActivityBranchScope::AllRefs,
                                            )),
                                    )
                                    .child(div().h_px().bg(colors.border))
                                    .child(
                                        Switch::new("activity-opt-merges")
                                            .small()
                                            .checked(prefs.include_merges)
                                            .label(labels_for_opts.include_merges.clone())
                                            .on_click(move |next, window, cx| {
                                                view_merges
                                                    .update(cx, |v, cx| {
                                                        v.prefs.include_merges = *next;
                                                        v.persist_preferences(window, cx);
                                                        v.recompute_aggregation(cx);
                                                        cx.notify();
                                                    })
                                                    .ok();
                                            }),
                                    )
                                    .child(
                                        Switch::new("activity-opt-mailmap")
                                            .small()
                                            .checked(prefs.use_mailmap)
                                            .label(labels_for_opts.use_mailmap.clone())
                                            .on_click(move |next, window, cx| {
                                                view_mailmap
                                                    .update(cx, |v, cx| {
                                                        v.prefs.use_mailmap = *next;
                                                        v.persist_preferences(window, cx);
                                                        v.refresh(false, cx);
                                                    })
                                                    .ok();
                                            }),
                                    )
                                    .child(div().h_px().bg(colors.border))
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                    .text_color(colors.muted_foreground)
                                                    .child(labels_for_opts.week_start_label.clone()),
                                            )
                                            .child(h_flex().gap_1().children([
                                                {
                                                    let active = prefs.week_start
                                                        == ActivityWeekStart::Sunday;
                                                    let v = view_week.clone();
                                                    Button::new("activity-week-sun")
                                                        .label(labels_for_opts.week_sunday.clone())
                                                        .small()
                                                        .flex_1()
                                                        .when(active, |b| b.secondary())
                                                        .when(!active, |b| b.ghost())
                                                        .selected(active)
                                                        .on_click(move |_, window, cx| {
                                                            v.update(cx, |view, cx| {
                                                                view.prefs.week_start =
                                                                    ActivityWeekStart::Sunday;
                                                                view.persist_preferences(
                                                                    window, cx,
                                                                );
                                                                view.recompute_aggregation(cx);
                                                                cx.notify();
                                                            })
                                                            .ok();
                                                        })
                                                },
                                                {
                                                    let active = prefs.week_start
                                                        == ActivityWeekStart::Monday;
                                                    let v = view_week.clone();
                                                    Button::new("activity-week-mon")
                                                        .label(labels_for_opts.week_monday.clone())
                                                        .small()
                                                        .flex_1()
                                                        .when(active, |b| b.secondary())
                                                        .when(!active, |b| b.ghost())
                                                        .selected(active)
                                                        .on_click(move |_, window, cx| {
                                                            v.update(cx, |view, cx| {
                                                                view.prefs.week_start =
                                                                    ActivityWeekStart::Monday;
                                                                view.persist_preferences(
                                                                    window, cx,
                                                                );
                                                                view.recompute_aggregation(cx);
                                                                cx.notify();
                                                            })
                                                            .ok();
                                                        })
                                                },
                                            ])),
                                    )
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                                    .text_color(colors.muted_foreground)
                                                    .child(labels_for_opts.date_basis_label.clone()),
                                            )
                                            .child(h_flex().gap_1().children([
                                                {
                                                    let active = prefs.date_basis
                                                        == ActivityDateBasis::AuthorDate;
                                                    let v = view_basis.clone();
                                                    Button::new("activity-basis-author")
                                                        .label(labels_for_opts.date_author.clone())
                                                        .small()
                                                        .flex_1()
                                                        .when(active, |b| b.secondary())
                                                        .when(!active, |b| b.ghost())
                                                        .selected(active)
                                                        .on_click(move |_, window, cx| {
                                                            v.update(cx, |view, cx| {
                                                                view.prefs.date_basis =
                                                                    ActivityDateBasis::AuthorDate;
                                                                view.persist_preferences(
                                                                    window, cx,
                                                                );
                                                                view.recompute_aggregation(cx);
                                                                cx.notify();
                                                            })
                                                            .ok();
                                                        })
                                                },
                                                {
                                                    let active = prefs.date_basis
                                                        == ActivityDateBasis::CommitterDate;
                                                    let v = view_basis.clone();
                                                    Button::new("activity-basis-commit")
                                                        .label(
                                                            labels_for_opts.date_committer.clone(),
                                                        )
                                                        .small()
                                                        .flex_1()
                                                        .when(active, |b| b.secondary())
                                                        .when(!active, |b| b.ghost())
                                                        .selected(active)
                                                        .on_click(move |_, window, cx| {
                                                            v.update(cx, |view, cx| {
                                                                view.prefs.date_basis =
                                                                    ActivityDateBasis::CommitterDate;
                                                                view.persist_preferences(
                                                                    window, cx,
                                                                );
                                                                view.recompute_aggregation(cx);
                                                                cx.notify();
                                                            })
                                                            .ok();
                                                        })
                                                },
                                            ])),
                                    )
                                    .child(div().h_px().bg(colors.border))
                                    .child(
                                        Button::new("activity-manage-aliases")
                                            .label(labels_for_opts.manage_aliases.clone())
                                            .ghost()
                                            .small()
                                            .w_full()
                                            .justify_start()
                                            .on_click(move |_, window, cx| {
                                                view_alias
                                                    .update(cx, |view, cx| {
                                                        view.options_open = false;
                                                        (view.host.on_open_alias_settings)(
                                                            window, cx,
                                                        );
                                                        cx.notify();
                                                    })
                                                    .ok();
                                            }),
                                    )
                            }),
                    )
                    .child(
                        Button::new("activity-refresh")
                            .ghost()
                            .small()
                            .when(!scanning, |b| {
                                b.icon(Icon::new(AssetIconName::RefreshCw).size_3p5())
                            })
                            .when(scanning, |b| {
                                b.loading(true)
                                    .loading_icon(Icon::new(AssetIconName::RefreshCw).size_3p5())
                            })
                            .tooltip(self.labels.refresh.clone())
                            .accessibility_label(self.labels.refresh.clone())
                            .on_click(cx.listener(|view, _, _, cx| view.refresh(false, cx))),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn is_initial_loading(&self) -> bool {
        matches!(
            self.scan_progress.phase,
            ScanPhase::ScanningHeaders | ScanPhase::ScanningLineStats
        ) && self.aggregation.is_none()
    }

    pub(super) fn render_loading_skeleton(&self, cx: &Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let kpi_cards = (0..4).map(|_| {
            v_flex()
                .flex_1()
                .min_w_0()
                .p_3()
                .gap_2()
                .rounded_lg()
                .bg(colors.background)
                .border_1()
                .border_color(colors.border)
                .child(Skeleton::new().w(rems(5.0)).h_3().rounded_sm().secondary())
                .child(Skeleton::new().w(rems(7.5)).h_6().rounded_sm().secondary())
                .child(Skeleton::new().w(rems(9.0)).h_3().rounded_sm().secondary())
        });
        let leaderboard_rows = (0..6).map(|_| {
            h_flex()
                .items_center()
                .justify_between()
                .gap_2()
                .py_1()
                .child(
                    v_flex()
                        .flex_1()
                        .gap_1()
                        .child(Skeleton::new().w(rems(8.0)).h_3().rounded_sm().secondary())
                        .child(
                            Skeleton::new()
                                .w(rems(11.0))
                                .h_2p5()
                                .rounded_sm()
                                .secondary(),
                        ),
                )
                .child(Skeleton::new().size_5().rounded_sm().secondary())
        });
        div()
            .id("activity-loading-skeleton")
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .child(
                v_flex()
                    .id("activity-skeleton-scroll")
                    .size_full()
                    .overflow_y_scrollbar()
                    .p_4()
                    .gap_4()
                    .child(h_flex().gap_3().children(kpi_cards))
                    .child(
                        v_flex()
                            .p_3()
                            .gap_3()
                            .rounded_lg()
                            .bg(colors.background)
                            .border_1()
                            .border_color(colors.border)
                            .child(
                                h_flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        Skeleton::new().w(rems(7.0)).h_4().rounded_sm().secondary(),
                                    )
                                    .child(
                                        Skeleton::new()
                                            .w(rems(10.0))
                                            .h_3()
                                            .rounded_sm()
                                            .secondary(),
                                    ),
                            )
                            .child(
                                Skeleton::new()
                                    .w_full()
                                    .h(rems(8.5))
                                    .rounded_md()
                                    .secondary(),
                            ),
                    )
                    .child(
                        h_flex()
                            .items_start()
                            .gap_4()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .p_3()
                                    .gap_3()
                                    .rounded_lg()
                                    .bg(colors.background)
                                    .border_1()
                                    .border_color(colors.border)
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                Skeleton::new()
                                                    .w(rems(6.5))
                                                    .h_4()
                                                    .rounded_sm()
                                                    .secondary(),
                                            )
                                            .child(
                                                Skeleton::new()
                                                    .w(rems(12.0))
                                                    .h_6()
                                                    .rounded_sm()
                                                    .secondary(),
                                            ),
                                    )
                                    .child(
                                        Skeleton::new()
                                            .w_full()
                                            .h(rems(12.0))
                                            .rounded_md()
                                            .secondary(),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .w(rems(22.0))
                                    .flex_shrink_0()
                                    .p_3()
                                    .gap_2p5()
                                    .rounded_lg()
                                    .bg(colors.background)
                                    .border_1()
                                    .border_color(colors.border)
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                Skeleton::new()
                                                    .w(rems(7.0))
                                                    .h_4()
                                                    .rounded_sm()
                                                    .secondary(),
                                            )
                                            .child(
                                                Skeleton::new()
                                                    .w(rems(4.5))
                                                    .h_5()
                                                    .rounded_sm()
                                                    .secondary(),
                                            ),
                                    )
                                    .children(leaderboard_rows),
                            ),
                    ),
            )
            .into_any_element()
    }
}
