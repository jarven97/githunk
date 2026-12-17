use std::path::PathBuf;
use std::rc::Rc;

use githunk_review_ledger::{ReviewRecord, ReviewSeverity, ReviewTarget, ReviewVerdict};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _, DropdownButton};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::table::{Column, ColumnSort, DataTable, TableDelegate, TableState};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, Size, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, ElementId, Entity, SharedString, Window, div, px, rems};

use crate::export::{
    format_comment_line_suffix, format_monthly_report_csv_bytes, format_monthly_report_markdown,
};
use crate::model::{MonthlyReport, MonthlyReportRow, cmp_ignore_case};
use crate::types::{
    ActivityLabels, AsyncFormatReviewMarkdownFn, DeleteReviewRecordFn, ExportFileFn,
    FormatReviewMarkdownFn, NotifyToastFn, OpenReviewTargetFn, PreviewMarkdownFn,
    REPORT_COLUMN_COUNT, REPORT_COLUMN_MAX_WIDTHS, REPORT_COLUMN_MIN_WIDTHS,
    ResolveReviewRepoNameFn, RevealCommitFn,
};

pub type SelectMonthlyMemberFn = Rc<dyn Fn(Option<String>, &mut Window, &mut App)>;
pub type SelectMonthlyDetailTabFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;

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
    labels: ActivityLabels,
}

impl MonthlyReportTableDelegate {
    pub fn new(column_widths: [f32; REPORT_COLUMN_COUNT], labels: ActivityLabels) -> Self {
        Self {
            rows: Vec::new(),
            column_widths,
            sort_col: MonthlySortColumn::Commits,
            sort_desc: true,
            selected_member: None,
            labels,
        }
    }

    pub fn sync(
        &mut self,
        rows: Vec<MonthlyReportRow>,
        column_widths: [f32; REPORT_COLUMN_COUNT],
        selected_member: Option<&str>,
        labels: ActivityLabels,
    ) {
        self.rows = rows;
        self.column_widths = column_widths;
        self.selected_member = selected_member.map(str::to_owned);
        self.labels = labels;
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
                MonthlySortColumn::Issues => {
                    (left.blockers * 100 + left.majors * 10 + left.suggestions)
                        .cmp(&(right.blockers * 100 + right.majors * 10 + right.suggestions))
                }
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
                self.labels.monthly_col_member.clone(),
                MonthlySortColumn::Member,
            ),
            1 => (
                "commits",
                self.labels.monthly_col_commits.clone(),
                MonthlySortColumn::Commits,
            ),
            2 => (
                "lines",
                self.labels.monthly_col_lines.clone(),
                MonthlySortColumn::Lines,
            ),
            3 => (
                "active_days",
                self.labels.monthly_col_active_days.clone(),
                MonthlySortColumn::ActiveDays,
            ),
            4 => (
                "large_commits",
                self.labels.monthly_col_large_commits.clone(),
                MonthlySortColumn::LargeCommits,
            ),
            5 => (
                "reviewed",
                self.labels.monthly_col_reviewed.clone(),
                MonthlySortColumn::Reviewed,
            ),
            6 => (
                "approval_rate",
                self.labels.monthly_col_approval_rate.clone(),
                MonthlySortColumn::ApprovalRate,
            ),
            7 => (
                "issues",
                self.labels.monthly_col_issues.clone(),
                MonthlySortColumn::Issues,
            ),
            _ => (
                "reviews_given",
                self.labels.monthly_col_reviews_given.clone(),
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
                        col.child(Tag::primary().small().child(self.labels.me_chip.clone()))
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
                        .unwrap_or_else(|| self.labels.kpi_none.to_string()),
                    7 => (self.labels.format_review_counts)(
                        row.blockers,
                        row.majors,
                        row.suggestions,
                    ),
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
            .child(self.labels.monthly_empty.clone())
            .into_any_element()
    }
}

pub struct MonthlyReportCallbacks {
    pub on_select_member: SelectMonthlyMemberFn,
    pub on_select_detail_tab: SelectMonthlyDetailTabFn,
    pub on_reveal_commit: RevealCommitFn,
    pub on_open_review_target: OpenReviewTargetFn,
    pub on_delete_review_record: DeleteReviewRecordFn,
    pub on_export_file: ExportFileFn,
    pub on_preview_markdown: PreviewMarkdownFn,
    pub on_notify_toast: NotifyToastFn,
    pub resolve_review_repo_name: ResolveReviewRepoNameFn,
    pub format_review_markdown: FormatReviewMarkdownFn,
    pub format_review_markdown_async: Option<AsyncFormatReviewMarkdownFn>,
}

pub struct MonthlyReportProps<'a> {
    pub report: &'a MonthlyReport,
    pub table_state: &'a Entity<TableState<MonthlyReportTableDelegate>>,
    pub scope_label: &'a str,
    pub selected_member: Option<&'a str>,
    pub detail_tab: usize,
    pub labels: &'a ActivityLabels,
}

pub fn render_monthly_report(
    props: MonthlyReportProps<'_>,
    callbacks: MonthlyReportCallbacks,
    cx: &App,
) -> AnyElement {
    let MonthlyReportProps {
        report,
        table_state,
        scope_label,
        selected_member,
        detail_tab,
        labels,
    } = props;
    let colors = cx.theme().colors;

    let report_for_copy = report.clone();
    let report_for_md = report.clone();
    let report_for_csv = report.clone();
    let scope_copy = scope_label.to_owned();
    let scope_md = scope_label.to_owned();
    let copied_msg = labels.monthly_copied.to_string();
    let copy_label = labels.monthly_copy_markdown.clone();
    let save_md_label = labels.monthly_export_markdown.clone();
    let save_csv_label = labels.monthly_export_csv.clone();
    let on_toast = callbacks.on_notify_toast.clone();
    let on_export_md = callbacks.on_export_file.clone();
    let on_export_csv = callbacks.on_export_file.clone();
    let resolve_repo_name_copy = callbacks.resolve_review_repo_name.clone();
    let resolve_repo_name_md = callbacks.resolve_review_repo_name.clone();

    let approval_display = report
        .summary
        .overall_approval_rate
        .map(|rate| format!("{rate:.0}%"))
        .unwrap_or_else(|| labels.kpi_none.to_string());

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
                        .child(labels.monthly_title.clone()),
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
                        .child(labels.monthly_local_source_hint.clone()),
                ),
        )
        .child(
            DropdownButton::new("monthly-export-menu")
                .outline()
                .small()
                .button(
                    Button::new("monthly-export-btn")
                        .icon(Icon::new(AssetIconName::Download).size_3p5())
                        .label(labels.monthly_export.clone()),
                )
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
            labels.monthly_kpi_members.clone(),
            report.summary.member_count.to_string(),
            None,
            cx,
        ))
        .child(kpi_card(
            "monthly-kpi-output",
            labels.monthly_kpi_output.clone(),
            (labels.format_commits_count)(report.summary.total_commits),
            Some(format!(
                "+{} / -{}",
                report.summary.total_insertions, report.summary.total_deletions
            )),
            cx,
        ))
        .child(kpi_card(
            "monthly-kpi-reviews",
            labels.monthly_kpi_reviews.clone(),
            report.summary.total_reviews.to_string(),
            Some(approval_display),
            cx,
        ))
        .child(kpi_card(
            "monthly-kpi-issues",
            labels.monthly_kpi_issues.clone(),
            (labels.format_review_counts)(
                report.summary.total_blockers,
                report.summary.total_majors,
                report.summary.total_suggestions,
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
                    .child(labels.monthly_empty.clone()),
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
                    .child(render_member_inline_detail(
                        row, detail_tab, labels, &callbacks, cx,
                    )),
            )
        })
        .into_any_element()
}

fn kpi_card(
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

fn render_member_inline_detail(
    row: &MonthlyReportRow,
    detail_tab: usize,
    labels: &ActivityLabels,
    callbacks: &MonthlyReportCallbacks,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let on_close = callbacks.on_select_member.clone();
    let on_tab = callbacks.on_select_detail_tab.clone();
    let large_commits_tab_label: SharedString = if row.large_commits.is_empty() {
        labels.monthly_large_commits_title.clone()
    } else {
        format!(
            "{} ({})",
            labels.monthly_large_commits_title,
            row.large_commits.len()
        )
        .into()
    };

    let body: AnyElement = match detail_tab {
        0 => v_flex()
            .gap_1p5()
            .children(row.repo_breakdown.iter().map(|repo| {
                h_flex()
                    .id(ElementId::Name(
                        format!("monthly-member-repo:{}", repo.common_dir.display()).into(),
                    ))
                    .items_center()
                    .justify_between()
                    .p_2()
                    .rounded_sm()
                    .bg(colors.background)
                    .border_1()
                    .border_color(colors.border.opacity(0.6))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .child(repo.repo_name.clone()),
                    )
                    .child(
                        h_flex()
                            .gap_3()
                            .text_xs()
                            .child((labels.format_commits_count)(repo.commit_count))
                            .child(
                                div()
                                    .text_color(colors.success)
                                    .child(format!("+{}", repo.insertions)),
                            )
                            .child(
                                div()
                                    .text_color(colors.danger)
                                    .child(format!("-{}", repo.deletions)),
                            ),
                    )
            }))
            .into_any_element(),
        1 => {
            if row.large_commits.is_empty() {
                div()
                    .py_4()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(labels.monthly_no_large_commits.clone())
                    .into_any_element()
            } else {
                v_flex()
                    .gap_1()
                    .children(row.large_commits.iter().map(|commit| {
                        let hex = githunk_git_types::oid_hex(&commit.oid);
                        let short = &hex[..7];
                        let work_dir = commit.repo_work_dir.clone();
                        let oid = commit.oid;
                        let on_reveal = callbacks.on_reveal_commit.clone();
                        h_flex()
                            .id(ElementId::Name(format!("monthly-large:{hex}").into()))
                            .items_center()
                            .justify_between()
                            .px_2()
                            .py_1p5()
                            .rounded_sm()
                            .bg(colors.background)
                            .border_1()
                            .border_color(colors.border.opacity(0.6))
                            .cursor_pointer()
                            .hover(|s| s.bg(colors.list_hover))
                            .on_click(move |_, window, cx| {
                                on_reveal(work_dir.clone(), oid, window, cx)
                            })
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(Tag::secondary().small().child(short.to_owned()))
                                    .child(div().text_xs().child(commit.repo_name.clone()))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(colors.muted_foreground)
                                            .child(commit.date.to_string()),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .text_xs()
                                    .child(
                                        div()
                                            .text_color(colors.success)
                                            .child(format!("+{}", commit.insertions)),
                                    )
                                    .child(
                                        div()
                                            .text_color(colors.danger)
                                            .child(format!("-{}", commit.deletions)),
                                    ),
                            )
                    }))
                    .into_any_element()
            }
        }
        2 => render_review_list(&row.received_reviews, true, labels, callbacks, cx),
        _ => render_review_list(&row.given_reviews, false, labels, callbacks, cx),
    };

    v_flex()
        .id("monthly-member-drawer")
        .w_full()
        .min_w_full()
        .px_4()
        .py_3()
        .gap_3()
        .bg(colors.sidebar.opacity(0.45))
        .border_t_1()
        .border_color(colors.border.opacity(0.6))
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(
                            TabBar::new("monthly-member-detail-tabs")
                                .segmented()
                                .small()
                                .selected_index(detail_tab.min(3))
                                .on_click(move |index, window, cx| on_tab(*index, window, cx))
                                .child(Tab::new().label(labels.monthly_detail_output.clone()))
                                .child(Tab::new().label(large_commits_tab_label))
                                .child(Tab::new().label(labels.monthly_detail_received.clone()))
                                .child(Tab::new().label(labels.monthly_detail_given.clone())),
                        )
                        .when(!row.emails.is_empty(), |col| {
                            col.child(
                                div()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .child(row.emails.join(", ")),
                            )
                        }),
                )
                .child(
                    Button::new("monthly-drawer-close")
                        .icon(Icon::new(AssetIconName::X).size_3p5())
                        .ghost()
                        .small()
                        .on_click(move |_, window, cx| on_close(None, window, cx)),
                ),
        )
        .child(div().max_h(rems(18.0)).overflow_y_scrollbar().child(body))
        .into_any_element()
}

fn render_review_list(
    reviews: &[ReviewRecord],
    is_received: bool,
    labels: &ActivityLabels,
    callbacks: &MonthlyReportCallbacks,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    if reviews.is_empty() {
        return div()
            .py_4()
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(labels.monthly_no_reviews.clone())
            .into_any_element();
    }

    v_flex()
        .gap_2()
        .children(reviews.iter().map(|record| {
            let verdict_tag = match record.verdict {
                ReviewVerdict::Approved => Tag::success()
                    .small()
                    .child(labels.verdict_approved.clone()),
                ReviewVerdict::Commented => {
                    Tag::info().small().child(labels.verdict_commented.clone())
                }
                ReviewVerdict::ChangesRequested => Tag::warning()
                    .small()
                    .child(labels.verdict_changes_requested.clone()),
            };
            let target_label = match &record.target {
                ReviewTarget::Commit { oid } => oid.chars().take(7).collect::<String>(),
                ReviewTarget::CommitRange {
                    base_oid,
                    target_oid,
                    branch_name,
                } => {
                    let short_b: String = base_oid.chars().take(7).collect();
                    let short_t: String = target_oid.chars().take(7).collect();
                    match branch_name {
                        Some(branch) => format!("{branch} ({short_b}..{short_t})"),
                        None => format!("{short_b}..{short_t}"),
                    }
                }
                ReviewTarget::PullRequest { number, title, .. } => format!("#{number} {title}"),
            };
            let partner_line = if is_received {
                record.reviewer.name.clone()
            } else {
                record
                    .reviewees
                    .iter()
                    .map(|r| r.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let counts = record.issue_counts();
            let rec_for_open = record.clone();
            let rec_for_preview = record.clone();
            let rec_for_copy = record.clone();
            let rec_for_export = record.clone();
            let rec_id_for_delete = record.id.clone();
            let rec_created_at_for_delete = record.created_at;
            let on_open = callbacks.on_open_review_target.clone();
            let on_delete = callbacks.on_delete_review_record.clone();
            let on_toast = callbacks.on_notify_toast.clone();
            let on_export = callbacks.on_export_file.clone();
            let on_preview = callbacks.on_preview_markdown.clone();
            let format_md_preview = callbacks.format_review_markdown.clone();
            let format_md_copy = callbacks.format_review_markdown.clone();
            let format_md_export = callbacks.format_review_markdown.clone();
            let format_md_preview_async = callbacks.format_review_markdown_async.clone();
            let format_md_copy_async = callbacks.format_review_markdown_async.clone();
            let format_md_export_async = callbacks.format_review_markdown_async.clone();
            let repo_display_name = (callbacks.resolve_review_repo_name)(record, cx);
            let preview_tip = labels.monthly_preview_markdown.clone();
            let copy_tip = labels.monthly_copy_markdown.clone();
            let export_tip = labels.monthly_export_markdown.clone();
            let delete_tip = labels.monthly_delete_review.clone();
            let copied_msg = labels.monthly_copied.to_string();
            let preview_btn_id =
                ElementId::Name(format!("monthly-review-preview-md:{}", record.id).into());
            let copy_btn_id =
                ElementId::Name(format!("monthly-review-copy-md:{}", record.id).into());
            let export_btn_id =
                ElementId::Name(format!("monthly-review-export-md:{}", record.id).into());
            let delete_btn_id =
                ElementId::Name(format!("monthly-review-delete:{}", record.id).into());
            let first_path = record.comments.first().map(|c| PathBuf::from(&c.path));

            v_flex()
                .id(ElementId::Name(
                    format!("monthly-review-card:{}", record.id).into(),
                ))
                .p_2p5()
                .gap_1p5()
                .rounded_md()
                .bg(colors.background)
                .border_1()
                .border_color(colors.border)
                .cursor_pointer()
                .hover(|s| s.bg(colors.list_hover))
                .on_click(move |_, window, cx| {
                    on_open(rec_for_open.clone(), first_path.clone(), window, cx);
                })
                .child(
                    h_flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            h_flex()
                                .items_center()
                                .gap_1p5()
                                .child(verdict_tag)
                                .child(Tag::secondary().small().child(repo_display_name))
                                .child(div().text_xs().child(target_label))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(partner_line),
                                ),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child((labels.format_files_covered)(
                                    record.total_files,
                                    record.covered_insertions,
                                    record.covered_deletions,
                                ))
                                .child((labels.format_review_counts)(
                                    counts.blockers as u32,
                                    counts.majors as u32,
                                    counts.suggestions as u32,
                                ))
                                .child(
                                    Button::new(preview_btn_id)
                                        .icon(Icon::new(AssetIconName::Eye).size_3())
                                        .ghost()
                                        .xsmall()
                                        .tooltip(preview_tip)
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            if let Some(format_async) = &format_md_preview_async {
                                                let fut = format_async(rec_for_preview.clone(), cx);
                                                let on_preview = on_preview.clone();
                                                let window_handle = window.window_handle();
                                                cx.spawn(async move |cx| {
                                                    let (repo_name, filename, md) = fut.await;
                                                    let _ = window_handle.update(
                                                        cx,
                                                        |_, window, cx| {
                                                            on_preview(
                                                                repo_name, filename, md, window, cx,
                                                            );
                                                        },
                                                    );
                                                })
                                                .detach();
                                            } else {
                                                let (repo_name, filename, md) =
                                                    format_md_preview(&rec_for_preview, cx);
                                                on_preview(repo_name, filename, md, window, cx);
                                            }
                                        }),
                                )
                                .child(
                                    Button::new(copy_btn_id)
                                        .icon(Icon::new(AssetIconName::Copy).size_3())
                                        .ghost()
                                        .xsmall()
                                        .tooltip(copy_tip)
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            if let Some(format_async) = &format_md_copy_async {
                                                let fut = format_async(rec_for_copy.clone(), cx);
                                                let on_toast = on_toast.clone();
                                                let copied_msg = copied_msg.clone();
                                                let window_handle = window.window_handle();
                                                cx.spawn(async move |cx| {
                                                    let (_, _, md) = fut.await;
                                                    let _ = window_handle.update(
                                                        cx,
                                                        |_, window, cx| {
                                                            cx.write_to_clipboard(
                                                                gpui_kit::ClipboardItem::new_string(
                                                                    md,
                                                                ),
                                                            );
                                                            on_toast(copied_msg, window, cx);
                                                        },
                                                    );
                                                })
                                                .detach();
                                            } else {
                                                let (_, _, md) = format_md_copy(&rec_for_copy, cx);
                                                cx.write_to_clipboard(
                                                    gpui_kit::ClipboardItem::new_string(md),
                                                );
                                                on_toast(copied_msg.clone(), window, cx);
                                            }
                                        }),
                                )
                                .child(
                                    Button::new(export_btn_id)
                                        .icon(Icon::new(AssetIconName::Download).size_3())
                                        .ghost()
                                        .xsmall()
                                        .tooltip(export_tip)
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            if let Some(format_async) = &format_md_export_async {
                                                let fut = format_async(rec_for_export.clone(), cx);
                                                let on_export = on_export.clone();
                                                let window_handle = window.window_handle();
                                                cx.spawn(async move |cx| {
                                                    let (_, filename, md) = fut.await;
                                                    let _ = window_handle.update(
                                                        cx,
                                                        |_, window, cx| {
                                                            on_export(
                                                                filename,
                                                                md.into_bytes(),
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    );
                                                })
                                                .detach();
                                            } else {
                                                let (_, filename, md) =
                                                    format_md_export(&rec_for_export, cx);
                                                on_export(filename, md.into_bytes(), window, cx);
                                            }
                                        }),
                                )
                                .child(
                                    Button::new(delete_btn_id)
                                        .icon(Icon::new(AssetIconName::Trash).size_3())
                                        .ghost()
                                        .xsmall()
                                        .tooltip(delete_tip)
                                        .on_click(move |_, window, cx| {
                                            cx.stop_propagation();
                                            on_delete(
                                                rec_id_for_delete.clone(),
                                                rec_created_at_for_delete,
                                                window,
                                                cx,
                                            );
                                        }),
                                ),
                        ),
                )
                .when(!record.summary.trim().is_empty(), |col| {
                    col.child(div().text_xs().child(record.summary.clone()))
                })
                .when(!record.comments.is_empty(), |col| {
                    col.child(
                        v_flex()
                            .gap_0p5()
                            .children(record.comments.iter().map(|comment| {
                                let sev_label = match comment.severity {
                                    ReviewSeverity::Blocker => labels.severity_blocker.clone(),
                                    ReviewSeverity::Major => labels.severity_major.clone(),
                                    ReviewSeverity::Suggestion => {
                                        labels.severity_suggestion.clone()
                                    }
                                    ReviewSeverity::Note => labels.severity_note.clone(),
                                };
                                let line_suffix = format_comment_line_suffix(
                                    comment.start_line,
                                    comment.end_line,
                                );
                                div()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .truncate()
                                    .child(format!(
                                        "[{sev_label}] {}{line_suffix} — {}",
                                        comment.path,
                                        comment.body.trim().replace('\n', " ")
                                    ))
                            })),
                    )
                })
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{Render, VisualTestContext};

    struct TestKpiStripView;

    impl Render for TestKpiStripView {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            h_flex()
                .w(px(900.0))
                .gap_3()
                .items_stretch()
                .child(kpi_card(
                    "monthly-kpi-members",
                    "Active Members".into(),
                    "5".to_owned(),
                    None,
                    cx,
                ))
                .child(kpi_card(
                    "monthly-kpi-output",
                    "Team Code Output".into(),
                    "120 commits".to_owned(),
                    Some("+3200 / -800".to_owned()),
                    cx,
                ))
                .child(kpi_card(
                    "monthly-kpi-reviews",
                    "Reviews Completed".into(),
                    "18".to_owned(),
                    Some("94%".to_owned()),
                    cx,
                ))
                .child(kpi_card(
                    "monthly-kpi-issues",
                    "Review Issues".into(),
                    "0B / 2M / 5S".to_owned(),
                    None,
                    cx,
                ))
        }
    }

    #[gpui_kit::test]
    fn monthly_report_kpi_cards_stretch_to_equal_height(cx: &mut gpui_kit::TestAppContext) {
        cx.update(gpui_kit::init);
        let window = cx.add_window(|_, _| TestKpiStripView);
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.refresh().unwrap();
        vcx.run_until_parked();

        let members = vcx
            .debug_bounds("monthly-kpi-members")
            .expect("members bounds");
        let output = vcx
            .debug_bounds("monthly-kpi-output")
            .expect("output bounds");
        let reviews = vcx
            .debug_bounds("monthly-kpi-reviews")
            .expect("reviews bounds");
        let issues = vcx
            .debug_bounds("monthly-kpi-issues")
            .expect("issues bounds");

        assert!(output.size.height > px(0.0));
        assert_eq!(members.size.height, output.size.height);
        assert_eq!(reviews.size.height, output.size.height);
        assert_eq!(issues.size.height, output.size.height);
    }
}
