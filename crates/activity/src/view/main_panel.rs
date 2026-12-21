use crate::charts::render_analytics_charts;
use crate::heatmap::{
    ActivityHeatmap, HeatmapClear, HeatmapDown, HeatmapEnd, HeatmapHome, HeatmapLeft, HeatmapRight,
    HeatmapSelect, HeatmapUp, render_heatmap_hover_popover, render_heatmap_legend,
};
use crate::model::{ActivityDimension, AggregatedActivity};
use crate::monthly_report::{MonthlyReportCallbacks, MonthlyReportProps, render_monthly_report};
use crate::scanner::ScanPhase;
use gpui_kit::assets::IconName as AssetIconName;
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
            let scope_label = match &self.selected_repos {
                Some(set) => (self.labels.format_repos_count)(set.len()),
                None => self.labels.nav_all_repos.to_string(),
            };
            let view_member = cx.weak_entity();
            let view_tab = cx.weak_entity();
            let view_delete = cx.weak_entity();
            let on_reveal = Rc::clone(&self.host.on_reveal_commit);
            let on_review_target = Rc::clone(&self.host.on_open_review_target);
            let on_toast_for_delete = Rc::clone(&self.host.on_notify_toast);
            let deleted_msg = self.labels.monthly_review_deleted.to_string();
            let on_export = Rc::clone(&self.host.on_export_file);
            let on_preview_md = Rc::clone(&self.host.on_preview_markdown);
            let on_toast = Rc::clone(&self.host.on_notify_toast);

            return div()
                .id("activity-monthly-scroll")
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_y_scrollbar()
                .p_4()
                .child(render_monthly_report(
                    MonthlyReportProps {
                        report: &self.monthly_report,
                        table_state: &self.report_table,
                        scope_label: &scope_label,
                        selected_member: self.selected_monthly_member.as_deref(),
                        detail_tab: self.monthly_detail_tab,
                        labels: &self.labels,
                    },
                    MonthlyReportCallbacks {
                        on_select_member: Rc::new(move |member, _, cx| {
                            view_member
                                .update(cx, |v, cx| {
                                    v.selected_monthly_member = member.clone();
                                    v.monthly_detail_tab = 0;
                                    v.report_table.update(cx, |state, cx| {
                                        state.delegate_mut().set_selected_member(member.as_deref());
                                        if let Some(id) = member.as_deref() {
                                            if let Some(ix) = state.delegate().row_index_of(id) {
                                                state.set_selected_row(ix, cx);
                                            }
                                        } else {
                                            state.clear_selection(cx);
                                        }
                                    });
                                    cx.notify();
                                })
                                .ok();
                        }),
                        on_select_detail_tab: Rc::new(move |tab_ix, _, cx| {
                            view_tab
                                .update(cx, |v, cx| {
                                    v.monthly_detail_tab = tab_ix;
                                    cx.notify();
                                })
                                .ok();
                        }),
                        on_reveal_commit: on_reveal,
                        on_open_review_target: on_review_target,
                        on_delete_review_record: Rc::new(move |id, created_at, window, cx| {
                            let deleted_msg = deleted_msg.clone();
                            let on_toast = Rc::clone(&on_toast_for_delete);
                            let async_store = view_delete
                                .read_with(cx, |v, cx| {
                                    v.host.async_review_store.as_ref().and_then(|f| f(cx))
                                })
                                .ok()
                                .flatten();
                            if let Some(async_store) = async_store {
                                let view = view_delete.clone();
                                let window_handle = window.window_handle();
                                cx.spawn(async move |cx| {
                                    let ok = async_store
                                        .delete_record(id.clone(), created_at)
                                        .await
                                        .unwrap_or(false);
                                    if ok {
                                        let _ = window_handle.update(cx, |_, window, cx| {
                                            let _ = view.update(cx, |v, cx| {
                                                v.monthly_reviews.retain(|r| r.id != id);
                                                v.recompute_aggregation_async(false, false, cx);
                                                cx.notify();
                                            });
                                            on_toast(deleted_msg, window, cx);
                                        });
                                    }
                                })
                                .detach();
                            } else if cfg!(test) {
                                let deleted = view_delete
                                    .update(cx, |v, cx| {
                                        let Some(store) = (v.host.ledger_store)(cx) else {
                                            return false;
                                        };
                                        let ok =
                                            store.delete_record(&id, created_at).unwrap_or(false);
                                        if ok {
                                            v.monthly_reviews.retain(|r| r.id != id);
                                            v.recompute_aggregation_async(false, false, cx);
                                            cx.notify();
                                        }
                                        ok
                                    })
                                    .unwrap_or(false);
                                if deleted {
                                    on_toast(deleted_msg, window, cx);
                                }
                            } else {
                                let Some(store) = view_delete
                                    .read_with(cx, |v, cx| (v.host.ledger_store)(cx))
                                    .ok()
                                    .flatten()
                                else {
                                    return;
                                };
                                let view = view_delete.clone();
                                let window_handle = window.window_handle();
                                cx.spawn(async move |cx| {
                                    let id_bg = id.clone();
                                    let ok = cx
                                        .background_executor()
                                        .spawn(async move {
                                            store.delete_record(&id_bg, created_at).unwrap_or(false)
                                        })
                                        .await;
                                    if ok {
                                        let _ = window_handle.update(cx, |_, window, cx| {
                                            let _ = view.update(cx, |v, cx| {
                                                v.monthly_reviews.retain(|r| r.id != id);
                                                v.recompute_aggregation_async(false, false, cx);
                                                cx.notify();
                                            });
                                            on_toast(deleted_msg, window, cx);
                                        });
                                    }
                                })
                                .detach();
                            }
                        }),
                        on_export_file: on_export,
                        on_preview_markdown: on_preview_md,
                        on_notify_toast: on_toast,
                        resolve_review_repo_name: Rc::clone(&self.host.resolve_review_repo_name),
                        format_review_markdown: Rc::clone(&self.host.format_review_markdown),
                        format_review_markdown_async: self
                            .host
                            .format_review_markdown_async
                            .clone(),
                    },
                    cx,
                ))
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
            .extra_card_renderers
            .iter()
            .filter_map(|renderer| renderer(window, cx))
            .collect();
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
                        card.cursor_pointer()
                            .hover(|s| s.bg(colors.list_hover))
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
