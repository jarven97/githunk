use std::rc::Rc;

use gpui_kit::component::chart::{AreaChart, BarChart};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Corners, SharedString, Window, div, px, rems};

use crate::model::{ActivityMetric, ActivityWeekStart, AggregatedActivity};
use crate::types::ActivityLabels;

pub type SelectChartTabFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(Clone)]
struct BarDatum {
    band: SharedString,
    value: f64,
}

pub fn render_analytics_charts(
    agg: &AggregatedActivity,
    metric: ActivityMetric,
    active_tab: usize,
    on_select_tab: SelectChartTabFn,
    labels: &ActivityLabels,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;

    let chart_body: AnyElement = match active_tab {
        0 => {
            if agg.trend_buckets.len() < 2 {
                let single_bars = agg
                    .trend_buckets
                    .iter()
                    .map(|bucket| BarDatum {
                        band: bucket.label.clone().into(),
                        value: match metric {
                            ActivityMetric::Commits => bucket.commits as f64,
                            ActivityMetric::Lines => {
                                bucket.insertions.saturating_add(bucket.deletions) as f64
                            }
                        },
                    })
                    .collect::<Vec<_>>();
                BarChart::new(single_bars)
                    .id("activity-trend-single-bar")
                    .accessibility_label(labels.chart_trend.clone())
                    .band(|d| d.band.clone())
                    .value(|d| d.value)
                    .fill(move |_, _, _, _| colors.primary)
                    .label_axis(true)
                    .value_axis(true)
                    .corner_radii(Corners::all(px(3.0)))
                    .appear(false)
                    .into_any_element()
            } else {
                let chart = AreaChart::new(agg.trend_buckets.clone())
                    .id("activity-trend-chart")
                    .accessibility_label(labels.chart_trend.clone())
                    .x(|b| SharedString::from(b.label.clone()))
                    .x_axis(true)
                    .y_axis(true)
                    .grid(true)
                    .appear(false);
                match metric {
                    ActivityMetric::Commits => chart
                        .y(|b| b.commits as f64)
                        .stroke(colors.primary)
                        .fill(colors.primary.opacity(0.18))
                        .name(labels.metric_commits.clone())
                        .linear()
                        .into_any_element(),
                    ActivityMetric::Lines => chart
                        .y(|b| b.insertions as f64)
                        .stroke(colors.success)
                        .fill(colors.success.opacity(0.16))
                        .name(labels.insertions.clone())
                        .linear()
                        .y(|b| b.deletions as f64)
                        .stroke(colors.danger)
                        .fill(colors.danger.opacity(0.14))
                        .name(labels.deletions.clone())
                        .linear()
                        .into_any_element(),
                }
            }
        }
        1 => {
            let order: [usize; 7] = match agg.heatmap.week_start {
                ActivityWeekStart::Monday => [0, 1, 2, 3, 4, 5, 6],
                ActivityWeekStart::Sunday => [6, 0, 1, 2, 3, 4, 5],
            };
            let bars = order
                .into_iter()
                .map(|wd_ix| {
                    let b = &agg.weekday_buckets[wd_ix];
                    BarDatum {
                        band: labels.weekday_short[wd_ix].clone(),
                        value: match metric {
                            ActivityMetric::Commits => b.commits as f64,
                            ActivityMetric::Lines => {
                                b.insertions.saturating_add(b.deletions) as f64
                            }
                        },
                    }
                })
                .collect::<Vec<_>>();
            BarChart::new(bars)
                .id("activity-weekday-chart")
                .accessibility_label(labels.chart_weekday.clone())
                .band(|d| d.band.clone())
                .value(|d| d.value)
                .fill(move |_, _, _, _| colors.primary)
                .label_axis(true)
                .value_axis(true)
                .corner_radii(Corners::all(px(3.0)))
                .appear(false)
                .into_any_element()
        }
        _ => {
            let bars = agg
                .hour_buckets
                .iter()
                .map(|b| BarDatum {
                    band: format!("{:02}", b.hour).into(),
                    value: match metric {
                        ActivityMetric::Commits => b.commits as f64,
                        ActivityMetric::Lines => b.insertions.saturating_add(b.deletions) as f64,
                    },
                })
                .collect::<Vec<_>>();
            BarChart::new(bars)
                .id("activity-hour-chart")
                .accessibility_label(labels.chart_hour.clone())
                .band(|d| d.band.clone())
                .value(|d| d.value)
                .band_tick_count(8)
                .fill(move |_, _, _, _| colors.primary)
                .label_axis(true)
                .value_axis(true)
                .corner_radii(Corners::all(px(2.0)))
                .appear(false)
                .into_any_element()
        }
    };

    v_flex()
        .id("activity-charts-card")
        .gap_3()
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
                        .child(labels.analytics_title.clone()),
                )
                .child(
                    TabBar::new("activity-chart-tabs")
                        .segmented()
                        .small()
                        .selected_index(active_tab.min(2))
                        .on_click(move |index, window, cx| {
                            on_select_tab(*index, window, cx);
                        })
                        .child(Tab::new().label(labels.chart_trend.clone()))
                        .child(Tab::new().label(labels.chart_weekday.clone()))
                        .child(Tab::new().label(labels.chart_hour.clone())),
                ),
        )
        .child(div().w_full().h(rems(13.0)).child(chart_body))
        .into_any_element()
}
