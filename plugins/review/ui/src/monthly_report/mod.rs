mod detail;
pub mod export;
pub mod merge;
#[cfg(test)]
mod tests;
pub mod types;
mod view;

use std::cell::RefCell;
use std::cmp::Ordering;

use detail::render_member_inline_detail;
use export::{format_monthly_report_csv_bytes, format_monthly_report_markdown};
use githunk_plugin_review_api::MonthlyReportRow;
use githunk_shell_services::{ActivityReportHostCallbacks, ActivityReportProps};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::table::{Column, ColumnSort, DataTable, TableDelegate, TableState};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, SharedString, Window, div, px};
use types::{
    MonthlyReportCallbacks, MonthlyReportProps, REPORT_COLUMN_COUNT, REPORT_COLUMN_MAX_WIDTHS,
    REPORT_COLUMN_MIN_WIDTHS, ReviewMonthlyReportRenderer, ReviewReportHostCallbacks,
};
use view::MonthlyReportView;

pub(super) fn format_commits_count(count: u64) -> String {
    rust_i18n::t!("report.commits_count", count = count).into_owned()
}

pub(super) fn format_review_counts(comments: u32, unresolved: u32) -> String {
    format!("{comments} / {unresolved}")
}

pub(super) fn format_files_covered(total: u32, ins: u64, del: u64) -> String {
    rust_i18n::t!("report.files_reviewed", total = total, ins = ins, del = del).into_owned()
}

fn cmp_ignore_case(left: &str, right: &str) -> Ordering {
    left.to_lowercase()
        .cmp(&right.to_lowercase())
        .then_with(|| left.cmp(right))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MonthlySortColumn {
    Member,
    #[default]
    Commits,
    Lines,
    ActiveDays,
    LargeCommits,
    Reviewed,
    ApprovalRate,
    Issues,
    ReviewsGiven,
}

impl MonthlySortColumn {
    pub fn from_col_ix(col_ix: usize) -> Option<Self> {
        match col_ix {
            0 => Some(Self::Member),
            1 => Some(Self::Commits),
            2 => Some(Self::Lines),
            3 => Some(Self::ActiveDays),
            4 => Some(Self::LargeCommits),
            5 => Some(Self::Reviewed),
            6 => Some(Self::ApprovalRate),
            7 => Some(Self::Issues),
            8 => Some(Self::ReviewsGiven),
            _ => None,
        }
    }
}

pub struct MonthlyReportTableDelegate {
    rows: Vec<MonthlyReportRow>,
    column_widths: [f32; REPORT_COLUMN_COUNT],
    sort_col: MonthlySortColumn,
    sort_desc: bool,
    selected_member: Option<String>,
}

impl MonthlyReportTableDelegate {
    pub fn new(column_widths: [f32; REPORT_COLUMN_COUNT]) -> Self {
        Self {
            rows: Vec::new(),
            column_widths,
            sort_col: MonthlySortColumn::Commits,
            sort_desc: true,
            selected_member: None,
        }
    }

    pub fn sync(
        &mut self,
        rows: Vec<MonthlyReportRow>,
        column_widths: [f32; REPORT_COLUMN_COUNT],
        selected_member: Option<&str>,
    ) {
        self.rows = rows;
        self.column_widths = column_widths;
        self.selected_member = selected_member.map(str::to_owned);
        self.sort_rows();
    }

    pub fn set_selected_member(&mut self, selected_member: Option<&str>) {
        self.selected_member = selected_member.map(str::to_owned);
    }

    pub fn row_canonical_id(&self, row_ix: usize) -> Option<&str> {
        self.rows.get(row_ix).map(|r| r.canonical_id.as_str())
    }

    pub fn row_index_of(&self, canonical_id: &str) -> Option<usize> {
        self.rows
            .iter()
            .position(|r| r.canonical_id == canonical_id)
    }

    fn sort_rows(&mut self) {
        let sort_col = self.sort_col;
        let sort_desc = self.sort_desc;
        self.rows.sort_by(|left, right| {
            let ord = match sort_col {
                MonthlySortColumn::Member => {
                    cmp_ignore_case(&left.display_name, &right.display_name)
                }
                MonthlySortColumn::Commits => left.commit_count.cmp(&right.commit_count),
                MonthlySortColumn::Lines => left
                    .insertions
                    .saturating_add(left.deletions)
                    .cmp(&right.insertions.saturating_add(right.deletions)),
                MonthlySortColumn::ActiveDays => left.active_days.cmp(&right.active_days),
                MonthlySortColumn::LargeCommits => {
                    left.large_commit_count.cmp(&right.large_commit_count)
                }
                MonthlySortColumn::Reviewed => left.reviewed_count.cmp(&right.reviewed_count),
                MonthlySortColumn::ApprovalRate => left
                    .approval_rate
                    .unwrap_or(-1.0)
                    .total_cmp(&right.approval_rate.unwrap_or(-1.0)),
                MonthlySortColumn::Issues => left
                    .unresolved_count
                    .cmp(&right.unresolved_count)
                    .then_with(|| left.comment_count.cmp(&right.comment_count)),
                MonthlySortColumn::ReviewsGiven => {
                    left.reviews_given_count.cmp(&right.reviews_given_count)
                }
            };
            if sort_desc { ord.reverse() } else { ord }
        });
    }
}

impl TableDelegate for MonthlyReportTableDelegate {
    fn columns_count(&self, _cx: &App) -> usize {
        REPORT_COLUMN_COUNT
    }

    fn rows_count(&self, _cx: &App) -> usize {
        self.rows.len()
    }

    fn column(&self, col_ix: usize, _cx: &App) -> Column {
        let (key, name, sort_col) = match col_ix {
            0 => (
                "member",
                SharedString::from(rust_i18n::t!("report.col_member").into_owned()),
                MonthlySortColumn::Member,
            ),
            1 => (
                "commits",
                SharedString::from(rust_i18n::t!("report.col_commits").into_owned()),
                MonthlySortColumn::Commits,
            ),
            2 => (
                "lines",
                SharedString::from(rust_i18n::t!("report.col_lines").into_owned()),
                MonthlySortColumn::Lines,
            ),
            3 => (
                "active_days",
                SharedString::from(rust_i18n::t!("report.col_active_days").into_owned()),
                MonthlySortColumn::ActiveDays,
            ),
            4 => (
                "large_commits",
                SharedString::from(rust_i18n::t!("report.col_large_commits").into_owned()),
                MonthlySortColumn::LargeCommits,
            ),
            5 => (
                "reviewed",
                SharedString::from(rust_i18n::t!("report.col_reviewed").into_owned()),
                MonthlySortColumn::Reviewed,
            ),
            6 => (
                "approval_rate",
                SharedString::from(rust_i18n::t!("report.col_approval_rate").into_owned()),
                MonthlySortColumn::ApprovalRate,
            ),
            7 => (
                "issues",
                SharedString::from(rust_i18n::t!("report.col_issues").into_owned()),
                MonthlySortColumn::Issues,
            ),
            _ => (
                "reviews_given",
                SharedString::from(rust_i18n::t!("report.col_reviews_given").into_owned()),
                MonthlySortColumn::ReviewsGiven,
            ),
        };
        let sort = if self.sort_col == sort_col {
            if self.sort_desc {
                ColumnSort::Descending
            } else {
                ColumnSort::Ascending
            }
        } else {
            ColumnSort::Default
        };

        let mut col = Column::new(key, name)
            .width(px(self.column_widths[col_ix]))
            .min_width(px(REPORT_COLUMN_MIN_WIDTHS[col_ix]))
            .max_width(px(REPORT_COLUMN_MAX_WIDTHS[col_ix]))
            .sort(sort)
            .movable(false)
            .selectable(false)
            .resizable(true);
        if col_ix > 0 {
            col = col.text_right();
        }
        col
    }

    fn perform_sort(
        &mut self,
        col_ix: usize,
        sort: ColumnSort,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let Some(col) = MonthlySortColumn::from_col_ix(col_ix) else {
            return;
        };
        match sort {
            ColumnSort::Descending => {
                self.sort_col = col;
                self.sort_desc = true;
            }
            ColumnSort::Ascending => {
                self.sort_col = col;
                self.sort_desc = false;
            }
            ColumnSort::Default => {
                self.sort_col = MonthlySortColumn::Commits;
                self.sort_desc = true;
            }
        }
        self.sort_rows();
        if let Some(member_id) = &self.selected_member {
            let new_ix = self.rows.iter().position(|r| &r.canonical_id == member_id);
            let entity = cx.entity();
            cx.defer(move |cx| {
                entity.update(cx, |state, cx| {
                    if let Some(ix) = new_ix {
                        state.set_selected_row(ix, cx);
                    } else {
                        state.clear_selection(cx);
                    }
                });
            });
        }
        cx.notify();
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(row) = self.rows.get(row_ix) else {
            return div().into_any_element();
        };
        let colors = cx.theme().colors;
        match col_ix {
            0 => {
                let is_selected =
                    self.selected_member.as_deref() == Some(row.canonical_id.as_str());
                h_flex()
                    .h_full()
                    .items_center()
                    .gap_1p5()
                    .overflow_hidden()
                    .child(
                        Icon::new(if is_selected {
                            AssetIconName::ChevronDown
                        } else {
                            AssetIconName::ChevronRight
                        })
                        .size_3p5()
                        .flex_shrink_0()
                        .text_color(colors.muted_foreground),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .truncate()
                            .child(row.display_name.clone()),
                    )
                    .when(row.is_me, |col| {
                        col.child(
                            Tag::primary()
                                .small()
                                .child(rust_i18n::t!("report.me_chip").into_owned()),
                        )
                    })
                    .into_any_element()
            }
            2 => h_flex()
                .h_full()
                .items_center()
                .justify_end()
                .gap_1()
                .text_xs()
                .overflow_hidden()
                .child(
                    div()
                        .text_color(colors.success)
                        .child(format!("+{}", row.insertions)),
                )
                .child(
                    div()
                        .text_color(colors.danger)
                        .child(format!("-{}", row.deletions)),
                )
                .into_any_element(),
            col => {
                let text = match col {
                    1 => row.commit_count.to_string(),
                    3 => row.active_days.to_string(),
                    4 => row.large_commit_count.to_string(),
                    5 => row.reviewed_count.to_string(),
                    6 => row
                        .approval_rate
                        .map(|rate| format!("{rate:.0}%"))
                        .unwrap_or_else(|| rust_i18n::t!("report.kpi_none").into_owned()),
                    7 => format_review_counts(row.comment_count, row.unresolved_count),
                    _ => row.reviews_given_count.to_string(),
                };
                div()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_end()
                    .text_xs()
                    .truncate()
                    .child(text)
                    .into_any_element()
            }
        }
    }

    fn render_empty(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .text_sm()
            .text_color(cx.theme().colors.muted_foreground)
            .child(rust_i18n::t!("report.empty").into_owned())
            .into_any_element()
    }
}

type ReportRuntimeHandle = (
    std::rc::Rc<dyn githunk_plugin_review_api::AsyncReviewStore>,
    githunk_plugin_api::PluginSettingsScope,
    githunk_plugin_api::ServiceRegistryView,
    Entity<crate::controller::ReviewController>,
);

#[derive(Default)]
pub(crate) struct PluginMonthlyReportRenderer {
    view: RefCell<Option<Entity<MonthlyReportView>>>,
    runtime: RefCell<Option<ReportRuntimeHandle>>,
}

impl PluginMonthlyReportRenderer {
    pub(crate) fn configure(
        &self,
        store: std::rc::Rc<dyn githunk_plugin_review_api::AsyncReviewStore>,
        settings: githunk_plugin_api::PluginSettingsScope,
        services: githunk_plugin_api::ServiceRegistryView,
        controller: Entity<crate::controller::ReviewController>,
    ) {
        *self.runtime.borrow_mut() = Some((store, settings, services, controller));
    }

    pub(crate) fn reset(&self) {
        self.view.borrow_mut().take();
        self.runtime.borrow_mut().take();
    }
}

impl githunk_shell_services::ActivityReportRendererService for PluginMonthlyReportRenderer {
    fn render_report(
        &self,
        props: ActivityReportProps<'_>,
        activity_callbacks: ActivityReportHostCallbacks,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        use std::rc::Rc;
        let Some((store, settings, services, controller)) = self.runtime.borrow().clone() else {
            return gpui_kit::div().into_any_element();
        };
        let services_name = services.clone();
        let services_id = services.clone();
        let services_sync = services.clone();
        let format_sync_settings = settings.clone();
        let services_async = services.clone();
        let format_async_settings = settings;
        let services_open = services;
        let open_target_ctrl = controller;

        let review_callbacks = ReviewReportHostCallbacks {
            ledger_store: Rc::new(|_| None),
            async_review_store: Some(Rc::new(move |_| Some(Rc::clone(&store)))),
            resolve_review_repo_name: Rc::new(move |record, _cx| {
                services_name
                    .get::<githunk_plugin_api::HostWorkspaceCatalogKey>()
                    .map(|catalog| {
                        catalog.resolve_repo_display_name(
                            &record.repo_id,
                            record.submodule_path.as_deref(),
                        )
                    })
                    .unwrap_or_else(|| record.repo_id.clone())
            }),
            resolve_repo_id_for_path: Rc::new(move |path, _cx| {
                services_id
                    .get::<githunk_plugin_api::HostWorkspaceCatalogKey>()
                    .and_then(|catalog| catalog.resolve_repo_id_for_path(path))
            }),
            format_review_markdown: Rc::new(move |record, _cx| {
                let display_name = services_sync
                    .get::<githunk_plugin_api::HostWorkspaceCatalogKey>()
                    .map(|catalog| {
                        catalog.resolve_repo_display_name(
                            &record.repo_id,
                            record.submodule_path.as_deref(),
                        )
                    })
                    .unwrap_or_else(|| record.repo_id.clone());
                let excerpts = std::collections::HashMap::new();
                let options = crate::markdown_export_options_from_settings(
                    &format_sync_settings.read_only(),
                    &rust_i18n::locale(),
                );
                let markdown = githunk_plugin_review_api::format_review_markdown_with_options(
                    record,
                    &display_name,
                    &excerpts,
                    &options,
                );
                let filename = githunk_plugin_review_api::suggested_review_markdown_filename(
                    record,
                    &display_name,
                );
                (display_name, filename, markdown)
            }),
            format_review_markdown_async: Some(Rc::new(move |record, _cx| {
                let catalog = services_async.get::<githunk_plugin_api::HostWorkspaceCatalogKey>();
                let display_name = catalog
                    .as_ref()
                    .map(|c| {
                        c.resolve_repo_display_name(
                            &record.repo_id,
                            record.submodule_path.as_deref(),
                        )
                    })
                    .unwrap_or_else(|| record.repo_id.clone());
                let resolved = catalog.and_then(|c| {
                    c.resolve_repo_work_dir_and_bundle(
                        &record.repo_id,
                        record.submodule_path.as_deref(),
                    )
                });
                let options = crate::markdown_export_options_from_settings(
                    &format_async_settings.read_only(),
                    &rust_i18n::locale(),
                );
                Box::pin(async move {
                    let excerpts = match resolved {
                        Some((work_dir, bundle)) => {
                            githunk_plugin_review_api::extract_review_excerpts_async(
                                bundle.as_ref(),
                                Some(work_dir.as_path()),
                                &record.target,
                                &record.comments,
                            )
                            .await
                        }
                        None => std::collections::HashMap::new(),
                    };
                    let markdown = githunk_plugin_review_api::format_review_markdown_with_options(
                        &record,
                        &display_name,
                        &excerpts,
                        &options,
                    );
                    let filename = githunk_plugin_review_api::suggested_review_markdown_filename(
                        &record,
                        &display_name,
                    );
                    (display_name, filename, markdown)
                })
            })),
            on_open_review_target: Rc::new(move |record, first_path, _, cx| {
                let services = services_open.clone();
                let ctrl = open_target_ctrl.clone();
                cx.defer(move |cx| {
                    let Some(nav) = services.get::<githunk_plugin_api::ShellNavigatorKey>() else {
                        return;
                    };
                    if let Some((tab_id, has_history)) = nav.0.open_repo_for_target(
                        &record.repo_id,
                        record.submodule_path.as_deref(),
                        cx,
                    ) {
                        ctrl.update(cx, |ctrl, cx| {
                            ctrl.schedule_or_restore_record(
                                tab_id,
                                has_history,
                                record,
                                first_path,
                                cx,
                            );
                        });
                    }
                });
            }),
        };

        ReviewMonthlyReportRenderer::render_report(
            self,
            props,
            activity_callbacks,
            review_callbacks,
            window,
            cx,
        )
    }
}

impl ReviewMonthlyReportRenderer for PluginMonthlyReportRenderer {
    fn render_report(
        &self,
        props: ActivityReportProps<'_>,
        activity_callbacks: ActivityReportHostCallbacks,
        review_callbacks: ReviewReportHostCallbacks,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let mut slot = self.view.borrow_mut();
        if let Some(view) = slot.as_ref() {
            view.update(cx, |v, cx| {
                v.sync(props, activity_callbacks, review_callbacks, cx);
            });
            return view.clone().into_any_element();
        }
        let view = cx.new(|cx| {
            MonthlyReportView::new(props, activity_callbacks, review_callbacks, window, cx)
        });
        *slot = Some(view.clone());
        view.into_any_element()
    }
}

pub(super) fn render_monthly_report(
    props: &MonthlyReportProps<'_>,
    table_state: &Entity<TableState<MonthlyReportTableDelegate>>,
    callbacks: MonthlyReportCallbacks,
    cx: &App,
) -> AnyElement {
    let report = props.report;
    let scope_label = props.scope_label;
    let selected_member = props.selected_member;
    let detail_tab = props.detail_tab;
    let colors = cx.theme().colors;

    let report_for_copy = report.clone();
    let report_for_md = report.clone();
    let report_for_csv = report.clone();
    let scope_copy = scope_label.to_owned();
    let scope_md = scope_label.to_owned();
    let copied_msg = rust_i18n::t!("report.copied").into_owned();
    let copy_label: SharedString = rust_i18n::t!("report.copy_markdown").into_owned().into();
    let save_md_label: SharedString = rust_i18n::t!("report.export_markdown").into_owned().into();
    let save_csv_label: SharedString = rust_i18n::t!("report.export_csv").into_owned().into();
    let on_toast = callbacks.on_notify_toast.clone();
    let on_export_md = callbacks.on_export_file.clone();
    let on_export_csv = callbacks.on_export_file.clone();
    let resolve_repo_name_copy = callbacks.resolve_review_repo_name.clone();
    let resolve_repo_name_md = callbacks.resolve_review_repo_name.clone();

    let approval_display = report
        .summary
        .overall_approval_rate
        .map(|rate| format!("{rate:.0}%"))
        .unwrap_or_else(|| rust_i18n::t!("report.kpi_none").into_owned());

    let header_bar = h_flex()
        .items_center()
        .justify_between()
        .gap_3()
        .flex_wrap()
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_base()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(rust_i18n::t!("report.title").into_owned()),
                )
                .child(
                    div()
                        .id("monthly-period-label")
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .bg(colors.muted)
                        .child(format!(
                            "{} ~ {}",
                            report.start_date.format("%Y-%m-%d"),
                            report.end_date.format("%Y-%m-%d"),
                        )),
                )
                .child(
                    Tag::secondary()
                        .small()
                        .child(rust_i18n::t!("report.local_source_hint").into_owned()),
                ),
        )
        .child(
            Button::new("monthly-export-btn")
                .outline()
                .small()
                .icon(Icon::new(AssetIconName::Download).size_3p5())
                .label(rust_i18n::t!("report.export").into_owned())
                .dropdown_caret(true)
                .dropdown_menu(move |menu, _, _| {
                    let report_copy = report_for_copy.clone();
                    let scope_copy = scope_copy.clone();
                    let copied_msg = copied_msg.clone();
                    let on_toast = on_toast.clone();
                    let resolve_copy = resolve_repo_name_copy.clone();

                    let report_md = report_for_md.clone();
                    let scope_md = scope_md.clone();
                    let on_export_md = on_export_md.clone();
                    let resolve_md = resolve_repo_name_md.clone();

                    let report_csv = report_for_csv.clone();
                    let on_export_csv = on_export_csv.clone();

                    menu.item(
                        PopupMenuItem::new(copy_label.clone())
                            .icon(AssetIconName::Copy)
                            .on_click(move |_, window, cx| {
                                let md = format_monthly_report_markdown(
                                    &report_copy,
                                    &scope_copy,
                                    |review| resolve_copy(review, cx),
                                );
                                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(md));
                                on_toast(copied_msg.clone(), window, cx);
                            }),
                    )
                    .item(
                        PopupMenuItem::new(save_md_label.clone())
                            .icon(AssetIconName::FileText)
                            .on_click(move |_, window, cx| {
                                let md = format_monthly_report_markdown(
                                    &report_md,
                                    &scope_md,
                                    |review| resolve_md(review, cx),
                                );
                                let filename = format!(
                                    "githunk-report-{}_{}.md",
                                    report_md.start_date.format("%Y-%m-%d"),
                                    report_md.end_date.format("%Y-%m-%d"),
                                );
                                on_export_md(filename, md.into_bytes(), window, cx);
                            }),
                    )
                    .item(
                        PopupMenuItem::new(save_csv_label.clone())
                            .icon(AssetIconName::Table)
                            .on_click(move |_, window, cx| {
                                let bytes = format_monthly_report_csv_bytes(&report_csv);
                                let filename = format!(
                                    "githunk-report-{}_{}.csv",
                                    report_csv.start_date.format("%Y-%m-%d"),
                                    report_csv.end_date.format("%Y-%m-%d"),
                                );
                                on_export_csv(filename, bytes, window, cx);
                            }),
                    )
                }),
        );

    let kpi_strip = h_flex()
        .gap_3()
        .items_stretch()
        .child(kpi_card(
            "monthly-kpi-members",
            rust_i18n::t!("report.kpi_members").into_owned().into(),
            report.summary.member_count.to_string(),
            None,
            cx,
        ))
        .child(kpi_card(
            "monthly-kpi-output",
            rust_i18n::t!("report.kpi_output").into_owned().into(),
            format_commits_count(report.summary.total_commits),
            Some(format!(
                "+{} / -{}",
                report.summary.total_insertions, report.summary.total_deletions
            )),
            cx,
        ))
        .child(kpi_card(
            "monthly-kpi-reviews",
            rust_i18n::t!("report.kpi_reviews").into_owned().into(),
            report.summary.total_reviews.to_string(),
            Some(approval_display),
            cx,
        ))
        .child(kpi_card(
            "monthly-kpi-issues",
            rust_i18n::t!("report.kpi_issues").into_owned().into(),
            format_review_counts(
                report.summary.total_comments,
                report.summary.total_unresolved,
            ),
            None,
            cx,
        ));

    let table = if report.rows.is_empty() {
        v_flex()
            .id("monthly-empty")
            .p_6()
            .items_center()
            .justify_center()
            .rounded_lg()
            .border_1()
            .border_color(colors.border)
            .child(
                div()
                    .text_sm()
                    .text_color(colors.muted_foreground)
                    .child(rust_i18n::t!("report.empty").into_owned()),
            )
            .into_any_element()
    } else {
        let row_height = f32::from(Size::Small.table_row_height());
        let table_height =
            (row_height * (1 + report.rows.len()) as f32 + 14.0).clamp(row_height * 3.0, 520.0);
        div()
            .id("monthly-table")
            .w_full()
            .h(px(table_height))
            .child(
                DataTable::new(table_state)
                    .small()
                    .stripe(true)
                    .bordered(true),
            )
            .into_any_element()
    };

    let selected_row_data =
        selected_member.and_then(|id| report.rows.iter().find(|row| row.canonical_id == id));

    v_flex()
        .id("activity-monthly-report")
        .gap_4()
        .child(header_bar)
        .child(kpi_strip)
        .child(table)
        .when_some(selected_row_data, |col, row| {
            col.child(
                div()
                    .rounded_lg()
                    .border_1()
                    .border_color(colors.border)
                    .overflow_hidden()
                    .child(render_member_inline_detail(row, detail_tab, &callbacks, cx)),
            )
        })
        .into_any_element()
}

pub(super) fn kpi_card(
    id: &'static str,
    label: SharedString,
    value: String,
    subtitle: Option<String>,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    v_flex()
        .id(id)
        .debug_selector(move || id.into())
        .flex_1()
        .min_w_0()
        .p_3()
        .gap_1()
        .rounded_lg()
        .bg(colors.background)
        .border_1()
        .border_color(colors.border)
        .child(
            div()
                .text_xs()
                .text_color(colors.muted_foreground)
                .truncate()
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
