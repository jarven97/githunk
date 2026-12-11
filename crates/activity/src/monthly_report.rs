use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use githunk_review_ledger::{
    ReviewRecord, ReviewSeverity, ReviewTarget, ReviewVerdict, format_review_markdown,
    suggested_review_markdown_filename,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::{
    ElementExt as _, HandleEdge, InteractiveElementExt as _, ResizeHandleRenderer,
    ResizeHandleState,
};
use gpui_kit::component::button::{Button, ButtonVariants as _, DropdownButton};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::resizable::resize_handle;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Axis, DragMoveEvent, ElementId, Empty, MouseButton, MouseDownEvent, Pixels,
    SharedString, Window, div, px, rems,
};

use crate::export::{format_monthly_report_csv_bytes, format_monthly_report_markdown};
use crate::model::{MonthlyReport, MonthlyReportRow};
use crate::types::{
    ActivityLabels, ExportFileFn, NotifyToastFn, OpenReviewTargetFn, PreviewMarkdownFn,
    REPORT_COLUMN_COUNT,
    RevealCommitFn,
};

pub type SortMonthlyFn = Rc<dyn Fn(MonthlySortColumn, &mut Window, &mut App)>;
pub type SelectMonthlyMemberFn = Rc<dyn Fn(Option<String>, &mut Window, &mut App)>;
pub type SelectMonthlyDetailTabFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;
pub type ReportStartResizeFn = Rc<dyn Fn(f32, usize, &mut App)>;
pub type ReportDragResizeFn = Rc<dyn Fn(Pixels, &mut App)>;
pub type ReportEndResizeFn = Rc<dyn Fn(&mut Window, &mut App)>;
pub type ReportResetColumnFn = Rc<dyn Fn(usize, &mut Window, &mut App)>;

struct DraggedReportColumn;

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

pub struct MonthlyReportCallbacks {
    pub on_sort: SortMonthlyFn,
    pub on_select_member: SelectMonthlyMemberFn,
    pub on_select_detail_tab: SelectMonthlyDetailTabFn,
    pub on_start_resize: ReportStartResizeFn,
    pub on_drag_resize: ReportDragResizeFn,
    pub on_end_resize: ReportEndResizeFn,
    pub on_reset_column_width: ReportResetColumnFn,
    pub on_reveal_commit: RevealCommitFn,
    pub on_open_review_target: OpenReviewTargetFn,
    pub on_export_file: ExportFileFn,
    pub on_preview_markdown: PreviewMarkdownFn,
    pub on_notify_toast: NotifyToastFn,
}

pub struct MonthlyReportProps<'a> {
    pub report: &'a MonthlyReport,
    pub scope_label: &'a str,
    pub column_widths: [f32; REPORT_COLUMN_COUNT],
    pub table_width: Rc<RefCell<f32>>,
    pub is_resizing: bool,
    pub sort_col: MonthlySortColumn,
    pub sort_desc: bool,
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
        scope_label,
        column_widths,
        table_width,
        is_resizing,
        sort_col,
        sort_desc,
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

    let mut sorted_rows: Vec<&MonthlyReportRow> = report.rows.iter().collect();
    sorted_rows.sort_by(|left, right| {
        let ord = match sort_col {
            MonthlySortColumn::Member => left
                .display_name
                .to_lowercase()
                .cmp(&right.display_name.to_lowercase()),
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

                    let report_md = report_for_md.clone();
                    let scope_md = scope_md.clone();
                    let on_export_md = on_export_md.clone();

                    let report_csv = report_for_csv.clone();
                    let on_export_csv = on_export_csv.clone();

                    menu.item(
                        PopupMenuItem::new(copy_label.clone())
                            .icon(AssetIconName::Copy)
                            .on_click(move |_, window, cx| {
                                let md = format_monthly_report_markdown(&report_copy, &scope_copy);
                                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(md));
                                on_toast(copied_msg.clone(), window, cx);
                            }),
                    )
                    .item(
                        PopupMenuItem::new(save_md_label.clone())
                            .icon(AssetIconName::FileText)
                            .on_click(move |_, window, cx| {
                                let md = format_monthly_report_markdown(&report_md, &scope_md);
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

    let column_specs = [
        (
            0usize,
            "monthly-sort-member",
            "monthly-resize-member",
            labels.monthly_col_member.clone(),
            MonthlySortColumn::Member,
            true,
        ),
        (
            1,
            "monthly-sort-commits",
            "monthly-resize-commits",
            labels.monthly_col_commits.clone(),
            MonthlySortColumn::Commits,
            false,
        ),
        (
            2,
            "monthly-sort-lines",
            "monthly-resize-lines",
            labels.monthly_col_lines.clone(),
            MonthlySortColumn::Lines,
            false,
        ),
        (
            3,
            "monthly-sort-days",
            "monthly-resize-days",
            labels.monthly_col_active_days.clone(),
            MonthlySortColumn::ActiveDays,
            false,
        ),
        (
            4,
            "monthly-sort-large",
            "monthly-resize-large",
            labels.monthly_col_large_commits.clone(),
            MonthlySortColumn::LargeCommits,
            false,
        ),
        (
            5,
            "monthly-sort-reviewed",
            "monthly-resize-reviewed",
            labels.monthly_col_reviewed.clone(),
            MonthlySortColumn::Reviewed,
            false,
        ),
        (
            6,
            "monthly-sort-approval",
            "monthly-resize-approval",
            labels.monthly_col_approval_rate.clone(),
            MonthlySortColumn::ApprovalRate,
            false,
        ),
        (
            7,
            "monthly-sort-issues",
            "monthly-resize-issues",
            labels.monthly_col_issues.clone(),
            MonthlySortColumn::Issues,
            false,
        ),
        (
            8,
            "monthly-sort-given",
            "monthly-resize-given",
            labels.monthly_col_reviews_given.clone(),
            MonthlySortColumn::ReviewsGiven,
            false,
        ),
    ];

    let on_drag_resize = callbacks.on_drag_resize.clone();
    let on_end_resize_drop = callbacks.on_end_resize.clone();

    let table =
        if sorted_rows.is_empty() {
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
            let header_cells = column_specs.into_iter().map(
                |(col_ix, sort_id, resize_id, label, col, align_left)| {
                    let active = sort_col == col;
                    let on_sort = callbacks.on_sort.clone();
                    let arrow = if active {
                        if sort_desc { " ↓" } else { " ↑" }
                    } else {
                        ""
                    };
                    div()
                        .relative()
                        .when(col_ix == 0, |cell| {
                            cell.flex_1().min_w(px(column_widths[0]))
                        })
                        .when(col_ix > 0, |cell| {
                            cell.w(px(column_widths[col_ix])).flex_shrink_0()
                        })
                        .flex()
                        .items_center()
                        .pr_1p5()
                        .child(
                            Button::new(sort_id)
                                .label(format!("{label}{arrow}"))
                                .ghost()
                                .small()
                                .w_full()
                                .when(align_left, |b| b.justify_start())
                                .when(!align_left, |b| b.justify_end())
                                .when(active, |b| b.font_weight(gpui_kit::FontWeight::SEMIBOLD))
                                .on_click(move |_, window, cx| on_sort(col, window, cx)),
                        )
                        .when(col_ix + 1 < REPORT_COLUMN_COUNT, |cell| {
                            cell.child(report_column_resize_handle(
                                resize_id,
                                col_ix,
                                callbacks.on_start_resize.clone(),
                                callbacks.on_end_resize.clone(),
                                callbacks.on_reset_column_width.clone(),
                            ))
                        })
                },
            );
            let table_width_prepaint = table_width.clone();

            div()
                .id("monthly-table")
                .w_full()
                .overflow_x_scroll()
                .rounded_lg()
                .border_1()
                .border_color(colors.border)
                .bg(colors.background)
                .on_drag_move::<DraggedReportColumn>(
                    move |event: &DragMoveEvent<DraggedReportColumn>, _, cx| {
                        on_drag_resize(event.event.position.x, cx);
                    },
                )
                .on_drop::<DraggedReportColumn>(move |_, window, cx| {
                    on_end_resize_drop(window, cx);
                })
                .when(is_resizing, |this| this.cursor_col_resize())
                .child(
                    v_flex()
                        .w_full()
                        .min_w_full()
                        .child(
                            h_flex()
                                .w_full()
                                .min_w_full()
                                .px_2p5()
                                .py_1p5()
                                .bg(colors.sidebar)
                                .border_b_1()
                                .border_color(colors.border)
                                .on_prepaint(move |bounds, _, _| {
                                    *table_width_prepaint.borrow_mut() =
                                        (f32::from(bounds.size.width) - 20.0).max(0.0);
                                })
                                .children(header_cells),
                        )
                        .child(v_flex().w_full().min_w_full().children(
                            sorted_rows.into_iter().map(|row| {
                                let is_selected =
                                    selected_member == Some(row.canonical_id.as_str());
                                let id_str = row.canonical_id.clone();
                                let on_select = callbacks.on_select_member.clone();
                                let rate_text = row
                                    .approval_rate
                                    .map(|rate| format!("{rate:.0}%"))
                                    .unwrap_or_else(|| labels.kpi_none.to_string());

                                v_flex()
                                    .w_full()
                                    .min_w_full()
                                    .border_b_1()
                                    .border_color(colors.border.opacity(0.5))
                                    .child(
                                        h_flex()
                                            .id(ElementId::Name(
                                                format!("monthly-row:{id_str}").into(),
                                            ))
                                            .w_full()
                                            .min_w_full()
                                            .px_2p5()
                                            .py_2()
                                            .items_center()
                                            .cursor_pointer()
                                            .when(is_selected, |el| el.bg(colors.list_active))
                                            .when(!is_selected, |el| {
                                                el.hover(|s| s.bg(colors.list_hover))
                                            })
                                            .on_click(move |_, window, cx| {
                                                let next = if is_selected {
                                                    None
                                                } else {
                                                    Some(id_str.clone())
                                                };
                                                on_select(next, window, cx);
                                            })
                                            .child(
                                                h_flex()
                                                    .flex_1()
                                                    .min_w(px(column_widths[0]))
                                                    .pr_2()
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
                                                            .font_weight(
                                                                gpui_kit::FontWeight::MEDIUM,
                                                            )
                                                            .truncate()
                                                            .child(row.display_name.clone()),
                                                    )
                                                    .when(row.is_me, |col| {
                                                        col.child(
                                                            Tag::primary()
                                                                .small()
                                                                .child(labels.me_chip.clone()),
                                                        )
                                                    }),
                                            )
                                            .child(cell_text(
                                                row.commit_count.to_string(),
                                                column_widths[1],
                                            ))
                                            .child(
                                                h_flex()
                                                    .w(px(column_widths[2]))
                                                    .flex_shrink_0()
                                                    .pr_2()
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
                                                    ),
                                            )
                                            .child(cell_text(
                                                row.active_days.to_string(),
                                                column_widths[3],
                                            ))
                                            .child(cell_text(
                                                row.large_commit_count.to_string(),
                                                column_widths[4],
                                            ))
                                            .child(cell_text(
                                                row.reviewed_count.to_string(),
                                                column_widths[5],
                                            ))
                                            .child(cell_text(rate_text, column_widths[6]))
                                            .child(cell_text(
                                                (labels.format_review_counts)(
                                                    row.blockers,
                                                    row.majors,
                                                    row.suggestions,
                                                ),
                                                column_widths[7],
                                            ))
                                            .child(cell_text(
                                                row.reviews_given_count.to_string(),
                                                column_widths[8],
                                            )),
                                    )
                                    .when(is_selected, |container| {
                                        container.child(render_member_inline_detail(
                                            row, detail_tab, labels, &callbacks, cx,
                                        ))
                                    })
                            }),
                        )),
                )
                .into_any_element()
        };

    v_flex()
        .id("activity-monthly-report")
        .gap_4()
        .child(header_bar)
        .child(kpi_strip)
        .child(table)
        .into_any_element()
}

fn report_column_resize_handle(
    id: &'static str,
    col_ix: usize,
    on_start_resize: ReportStartResizeFn,
    on_end_resize: ReportEndResizeFn,
    on_reset_column_width: ReportResetColumnFn,
) -> AnyElement {
    let appearance: ResizeHandleRenderer = Rc::new(move |handle, _, cx| {
        let colors = cx.theme().colors;
        let color = match handle.state() {
            ResizeHandleState::Idle => colors.border.opacity(0.75),
            ResizeHandleState::Hovered => colors.ring,
            ResizeHandleState::Pressed | ResizeHandleState::Dragging => colors.primary,
        };
        Some(
            div()
                .flex_none()
                .w_px()
                .h_full()
                .bg(color)
                .into_any_element(),
        )
    });

    resize_handle::<DraggedReportColumn, Empty>(id, Axis::Horizontal)
        .inside(HandleEdge::Trailing)
        .with_appearance(appearance)
        .on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, cx| {
            on_start_resize(f32::from(event.position.x), col_ix, cx);
            cx.stop_propagation();
        })
        .on_drag(DraggedReportColumn, |_, _, _, cx| cx.new(|_| Empty))
        .on_mouse_up(MouseButton::Left, move |_, window, cx| {
            on_end_resize(window, cx);
        })
        .on_double_click(move |_, window, cx| {
            on_reset_column_width(col_ix, window, cx);
            cx.stop_propagation();
        })
        .on_click(|_, _, cx| cx.stop_propagation())
        .into_any_element()
}

fn cell_text(text: String, width: f32) -> AnyElement {
    div()
        .w(px(width))
        .flex_shrink_0()
        .pr_2()
        .text_right()
        .text_xs()
        .truncate()
        .child(text)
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
        .flex_1()
        .min_w_0()
        .h_full()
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
                .child(label),
        )
        .child(
            div()
                .text_lg()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child(value),
        )
        .when_some(subtitle, |col, sub| {
            col.child(
                div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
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
                        let hex = githunk_git_core::oid_hex(&commit.oid);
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
            let on_open = callbacks.on_open_review_target.clone();
            let on_toast = callbacks.on_notify_toast.clone();
            let on_export = callbacks.on_export_file.clone();
            let on_preview = callbacks.on_preview_markdown.clone();
            let preview_tip = labels.monthly_preview_markdown.clone();
            let copy_tip = labels.monthly_copy_markdown.clone();
            let export_tip = labels.monthly_export_markdown.clone();
            let copied_msg = labels.monthly_copied.to_string();
            let preview_btn_id =
                ElementId::Name(format!("monthly-review-preview-md:{}", record.id).into());
            let copy_btn_id =
                ElementId::Name(format!("monthly-review-copy-md:{}", record.id).into());
            let export_btn_id =
                ElementId::Name(format!("monthly-review-export-md:{}", record.id).into());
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
                                .child(Tag::secondary().small().child(record.repo_name.clone()))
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
                                .child((labels.format_files_reviewed)(
                                    record.reviewed_files,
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
                                            let md = format_review_markdown(&rec_for_preview);
                                            let filename = suggested_review_markdown_filename(
                                                &rec_for_preview,
                                            );
                                            on_preview(
                                                rec_for_preview.repo_name.clone(),
                                                filename,
                                                md,
                                                window,
                                                cx,
                                            );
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
                                            let md = format_review_markdown(&rec_for_copy);
                                            cx.write_to_clipboard(
                                                gpui_kit::ClipboardItem::new_string(md),
                                            );
                                            on_toast(copied_msg.clone(), window, cx);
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
                                            let md = format_review_markdown(&rec_for_export);
                                            let filename = suggested_review_markdown_filename(
                                                &rec_for_export,
                                            );
                                            on_export(filename, md.into_bytes(), window, cx);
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
                                let line_suffix = comment
                                    .start_line
                                    .map(|n| format!(":{n}"))
                                    .unwrap_or_default();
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
