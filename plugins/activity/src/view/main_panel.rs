use crate::charts::render_analytics_charts;
use crate::heatmap::{
    ActivityHeatmap, HeatmapClear, HeatmapDown, HeatmapEnd, HeatmapHome, HeatmapLeft, HeatmapRight,
    HeatmapSelect, HeatmapUp, render_heatmap_hover_popover, render_heatmap_legend,
};
use crate::model::{ActivityDimension, AggregatedActivity};
use crate::scanner::ScanPhase;
use githunk_shell_services::{ActivityReportHostCallbacks, ActivityReportProps};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, SharedString, Window, div, rems};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use super::*;

impl ActivityView {
    pub(super) fn render_activity_main(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        if self.is_initial_loading() || self.aggregation_loading {
            return self.render_loading_skeleton(cx);
        }
        let ready_repos = self.ready_repos();
        if ready_repos.is_empty() && !matches!(self.scan_progress.phase, ScanPhase::ScanningHeaders)
        {
            return v_flex()
                .id("activity-empty-repos")
                .size_full()
                .items_center()
                .justify_center()
                .gap_2()
                .p_8()
                .child(
                    Icon::new(AssetIconName::FolderGit2)
                        .size_8()
                        .text_color(colors.muted_foreground),
                )
                .child(
                    div()
                        .text_base()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(self.labels.empty_repos_title.clone()),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(colors.muted_foreground)
                        .child(self.labels.empty_repos_description.clone()),
                )
                .into_any_element();
        }

        if self.dimension == ActivityDimension::MonthlyReport {
            let Some(render_report) = self.host.render_monthly_report.clone() else {
                return div().into_any_element();
            };
            let scope_label = match &self.selected_repos {
                Some(set) => (self.labels.format_repos_count)(set.len()),
                None => self.labels.nav_all_repos.to_string(),
            };
            let resolver = Arc::new(self.identity_resolver());
            let view_widths = cx.weak_entity();
            let Some(report_el) = render_report(
                ActivityReportProps {
                    output: &self.output_report,
                    scope_label: &scope_label,
                    column_widths: self.report_column_widths,
                },
                ActivityReportHostCallbacks {
                    resolve_author: Rc::new(move |name, email| {
                        let resolved = resolver.resolve(name, email);
                        ActivityResolvedAuthor {
                            canonical_id: resolved.canonical_id,
                            preferred_display_name: resolved.preferred_display_name,
                            is_me: resolved.is_me,
                        }
                    }),
                    on_column_widths_changed: Rc::new(move |next, window, cx| {
                        view_widths
                            .update(cx, |v, cx| {
                                v.report_column_widths = next;
                                v.prefs.report_column_widths = Some(next);
                                v.persist_preferences(window, cx);
                            })
                            .ok();
                    }),
                    on_reveal_commit: Rc::clone(&self.host.on_reveal_commit),
                    on_export_file: Rc::clone(&self.host.on_export_file),
                    on_preview_markdown: Rc::clone(&self.host.on_preview_markdown),
                    on_notify_toast: Rc::clone(&self.host.on_notify_toast),
                },
                window,
                cx,
            ) else {
                return div().into_any_element();
            };

            return div()
                .id("activity-monthly-scroll")
                .debug_selector(|| "activity-monthly-scroll".into())
                .test_support()
                .flex_1()
                .h_full()
                .min_w_0()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_4()
                .child(report_el)
                .into_any_element();
        }

        let Some(agg) = self.aggregation.clone() else {
            return div().into_any_element();
        };

        let view_weak = cx.weak_entity();
        let grid_arc = Arc::clone(&agg.heatmap);
        let hover_popover = self.hovered_cell.and_then(|info| {
            agg.heatmap
                .weeks
                .get(info.week_ix)
                .and_then(|week| week.get(info.day_ix))
                .map(|cell| {
                    render_heatmap_hover_popover(
                        cell,
                        info.anchor,
                        window,
                        self.metric,
                        &self.labels,
                        cx,
                    )
                })
        });

        let extra_cards: Vec<AnyElement> = self
            .host
            .render_extra_cards
            .as_ref()
            .map(|renderer| renderer(window, cx))
            .unwrap_or_default();
        let kpi_strip = self.render_kpi_strip(&agg, cx);
        let heatmap_card = self.render_heatmap_card(&agg, grid_arc, cx);
        let analytics_card = render_analytics_charts(
            &agg,
            self.metric,
            self.active_chart_tab,
            Rc::new({
                let view = view_weak.clone();
                move |tab_ix, _, cx| {
                    view.update(cx, |v, cx| {
                        v.active_chart_tab = tab_ix;
                        cx.notify();
                    })
                    .ok();
                }
            }),
            &self.labels,
            cx,
        );
        let leaderboard_card = self.render_leaderboard_card(&agg, cx);
        let day_drawer = self
            .selected_date
            .map(|date| self.render_day_drawer(date, cx));

        div()
            .id("activity-main-pane")
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .child(
                v_flex()
                    .id("activity-main-scroll")
                    .size_full()
                    .overflow_y_scrollbar()
                    .p_4()
                    .gap_4()
                    .children(extra_cards)
                    .child(kpi_strip)
                    .child(heatmap_card)
                    .when(agg.total_commits == 0, |col| {
                        col.child(
                            v_flex()
                                .id("activity-empty-commits")
                                .p_5()
                                .items_center()
                                .gap_1()
                                .rounded_lg()
                                .border_1()
                                .border_color(colors.border)
                                .bg(colors.background)
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .child(self.labels.empty_commits_title.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(self.labels.empty_commits_description.clone()),
                                ),
                        )
                    })
                    .child(
                        h_flex()
                            .items_start()
                            .gap_4()
                            .child(div().flex_1().min_w_0().child(analytics_card))
                            .child(div().w(rems(22.0)).flex_shrink_0().child(leaderboard_card)),
                    )
                    .when_some(day_drawer, |col, drawer| col.child(drawer)),
            )
            .when_some(hover_popover, |this, pop| this.child(pop))
            .into_any_element()
    }

    pub(super) fn render_kpi_strip(
        &self,
        agg: &AggregatedActivity,
        cx: &Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let view_peak = cx.weak_entity();
        let active_pct = if agg.elapsed_days > 0 {
            format!(
                "{} / {} ({}%)",
                agg.active_days,
                agg.elapsed_days,
                (u64::from(agg.active_days) * 100) / u64::from(agg.elapsed_days)
            )
        } else {
            agg.active_days.to_string()
        };
        let lines_sub = if agg.line_stats_complete {
            format!("+{} / -{}", agg.total_insertions, agg.total_deletions)
        } else {
            format!(
                "+{} / -{} · {}",
                agg.total_insertions, agg.total_deletions, self.labels.line_stats_partial_hint
            )
        };
        let streak_sub = format!(
            "{}: {}",
            self.labels.kpi_longest_streak,
            (self.labels.format_streak_days)(agg.streaks.longest_days)
        );
        let peak_val = agg
            .peak_day
            .map(|(d, count)| format!("{} ({count})", d.format("%Y-%m-%d")))
            .unwrap_or_else(|| self.labels.kpi_none.to_string());
        let peak_date = agg.peak_day.map(|(d, _)| d);

        h_flex()
            .id("activity-kpi-strip")
            .gap_3()
            .items_stretch()
            .child(self.metric_card(
                "activity-kpi-commits",
                self.labels.kpi_total_commits.clone(),
                agg.total_commits.to_string(),
                Some(lines_sub),
                None,
                cx,
            ))
            .child(self.metric_card(
                "activity-kpi-active-days",
                self.labels.kpi_active_days.clone(),
                active_pct,
                None,
                None,
                cx,
            ))
            .child(self.metric_card(
                "activity-kpi-streak",
                self.labels.kpi_current_streak.clone(),
                (self.labels.format_streak_days)(agg.streaks.current_days),
                Some(streak_sub),
                None,
                cx,
            ))
            .child(
                v_flex()
                    .id("activity-kpi-peak")
                    .flex_1()
                    .min_w_0()
                    .p_3()
                    .gap_1()
                    .rounded_lg()
                    .bg(colors.background)
                    .border_1()
                    .border_color(colors.border)
                    .when_some(peak_date, |card, date| {
                        card.hover(|s| s.bg(colors.list_hover))
                            .on_click(move |_, _, cx| {
                                view_peak
                                    .update(cx, |v, cx| {
                                        v.selected_date = Some(date);
                                        v.load_day_details_for(date, cx);
                                        cx.notify();
                                    })
                                    .ok();
                            })
                    })
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(
                                Icon::new(AssetIconName::Flame)
                                    .size_3()
                                    .text_color(colors.warning),
                            )
                            .child(self.labels.kpi_peak_day.clone()),
                    )
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .truncate()
                            .child(peak_val),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn metric_card(
        &self,
        id: &'static str,
        label: SharedString,
        value: String,
        subtitle: Option<String>,
        icon: Option<AssetIconName>,
        cx: &App,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        v_flex()
            .id(id)
            .flex_1()
            .min_w_0()
            .p_3()
            .gap_1()
            .rounded_lg()
            .bg(colors.background)
            .border_1()
            .border_color(colors.border)
            .child(
                h_flex()
                    .items_center()
                    .gap_1()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .when_some(icon, |row, name| row.child(Icon::new(name).size_3()))
                    .child(label),
            )
            .child(
                div()
                    .text_lg()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .truncate()
                    .child(value),
            )
            .when_some(subtitle, |col, sub| {
                col.child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .truncate()
                        .child(sub),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_heatmap_card(
        &self,
        agg: &AggregatedActivity,
        grid: Arc<crate::model::HeatmapGrid>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let view_hover = cx.weak_entity();
        let view_select = cx.weak_entity();
        let focused_cell = self.focused_cell;
        let hovered_cell = self.hovered_cell.map(|h| (h.week_ix, h.day_ix));

        v_flex()
            .id("activity-heatmap-card")
            .track_focus(&self.heatmap_focus_handle)
            .key_context("ActivityHeatmap")
            .on_action(cx.listener(|view, _: &HeatmapLeft, _, cx| {
                view.move_focused_cell(-1, 0, cx);
            }))
            .on_action(cx.listener(|view, _: &HeatmapRight, _, cx| {
                view.move_focused_cell(1, 0, cx);
            }))
            .on_action(cx.listener(|view, _: &HeatmapUp, _, cx| {
                view.move_focused_cell(0, -1, cx);
            }))
            .on_action(cx.listener(|view, _: &HeatmapDown, _, cx| {
                view.move_focused_cell(0, 1, cx);
            }))
            .on_action(cx.listener(|view, _: &HeatmapHome, _, cx| {
                view.focused_cell = Some((0, 0));
                cx.notify();
            }))
            .on_action(cx.listener(|view, _: &HeatmapEnd, _, cx| {
                if let Some(agg) = &view.aggregation
                    && !agg.heatmap.weeks.is_empty()
                {
                    view.focused_cell = Some((agg.heatmap.weeks.len() - 1, 6));
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|view, _: &HeatmapSelect, _, cx| {
                if let Some((w, d)) = view.focused_cell
                    && let Some(agg) = &view.aggregation
                    && let Some(cell) = agg.heatmap.weeks.get(w).and_then(|wk| wk.get(d))
                    && cell.kind == crate::model::HeatmapCellKind::InRange
                {
                    let next = if view.selected_date == Some(cell.date) {
                        None
                    } else {
                        Some(cell.date)
                    };
                    view.selected_date = next;
                    if let Some(date) = next {
                        view.load_day_details_for(date, cx);
                    } else {
                        view.day_details.clear();
                    }
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|view, _: &HeatmapClear, _, cx| {
                view.selected_date = None;
                view.focused_cell = None;
                view.day_details.clear();
                cx.notify();
            }))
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
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(self.labels.heatmap_title.clone()),
                    )
                    .child(render_heatmap_legend(
                        agg.heatmap.thresholds,
                        self.metric,
                        &self.labels,
                        cx,
                    )),
            )
            .child(
                div()
                    .id("activity-heatmap-scroll")
                    .w_full()
                    .overflow_x_scroll()
                    .child(ActivityHeatmap::new(
                        "activity-heatmap-grid",
                        grid,
                        self.selected_date,
                        focused_cell,
                        hovered_cell,
                        self.labels.month_names.clone(),
                        self.labels.weekday_short.clone(),
                        Rc::new(move |info, _, cx| {
                            view_hover
                                .update(cx, |v, cx| {
                                    v.hovered_cell = info;
                                    cx.notify();
                                })
                                .ok();
                        }),
                        Rc::new(move |next_date, _, cx| {
                            view_select
                                .update(cx, |v, cx| {
                                    v.selected_date = next_date;
                                    if let Some(date) = next_date {
                                        v.load_day_details_for(date, cx);
                                    } else {
                                        v.day_details.clear();
                                    }
                                    cx.notify();
                                })
                                .ok();
                        }),
                    )),
            )
            .into_any_element()
    }

    pub(super) fn single_selected_repo(&self) -> Option<PathBuf> {
        match &self.selected_repos {
            Some(set) if set.len() == 1 => set.iter().next().cloned(),
            None => {
                let ready = self.ready_repos();
                (ready.len() == 1).then(|| ready[0].0.common_dir.clone())
            }
            _ => None,
        }
    }
}
