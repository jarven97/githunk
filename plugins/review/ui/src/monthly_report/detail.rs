use std::path::PathBuf;

use githunk_plugin_review_api::{
    MonthlyReportCallbacks, MonthlyReportRow, ReviewRecord, ReviewSeverity, ReviewTarget,
    ReviewVerdict,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Icon, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, SharedString, div, rems};

use super::export::format_comment_line_suffix;
use super::{format_commits_count, format_files_covered, format_review_counts, oid_hex};

pub(super) fn render_member_inline_detail(
    row: &MonthlyReportRow,
    detail_tab: usize,
    callbacks: &MonthlyReportCallbacks,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let on_close = callbacks.on_select_member.clone();
    let on_tab = callbacks.on_select_detail_tab.clone();
    let large_commits_title = rust_i18n::t!("report.large_commits_title");
    let large_commits_tab_label: SharedString = if row.large_commits.is_empty() {
        large_commits_title.into_owned().into()
    } else {
        format!("{} ({})", large_commits_title, row.large_commits.len()).into()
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
                            .child(format_commits_count(repo.commit_count))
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
                    .child(rust_i18n::t!("report.no_large_commits").into_owned())
                    .into_any_element()
            } else {
                v_flex()
                    .gap_1()
                    .children(row.large_commits.iter().map(|commit| {
                        let hex = oid_hex(&commit.oid);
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
        2 => render_review_list(&row.received_reviews, true, callbacks, cx),
        _ => render_review_list(&row.given_reviews, false, callbacks, cx),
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
                                .child(
                                    Tab::new()
                                        .label(rust_i18n::t!("report.detail_output").into_owned()),
                                )
                                .child(Tab::new().label(large_commits_tab_label))
                                .child(
                                    Tab::new().label(
                                        rust_i18n::t!("report.detail_received").into_owned(),
                                    ),
                                )
                                .child(
                                    Tab::new()
                                        .label(rust_i18n::t!("report.detail_given").into_owned()),
                                ),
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

pub(super) fn render_review_list(
    reviews: &[ReviewRecord],
    is_received: bool,
    callbacks: &MonthlyReportCallbacks,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    if reviews.is_empty() {
        return div()
            .py_4()
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(rust_i18n::t!("report.no_reviews").into_owned())
            .into_any_element();
    }

    let preview_tip_base: SharedString =
        rust_i18n::t!("report.preview_markdown").into_owned().into();
    let copy_tip_base: SharedString = rust_i18n::t!("report.copy_markdown").into_owned().into();
    let export_tip_base: SharedString = rust_i18n::t!("report.export_markdown").into_owned().into();
    let delete_tip_base: SharedString = rust_i18n::t!("report.delete_review").into_owned().into();
    let copied_msg_base = rust_i18n::t!("report.copied").into_owned();
    let verdict_approved: SharedString = rust_i18n::t!("inspector.verdict_approved")
        .into_owned()
        .into();
    let verdict_commented: SharedString = rust_i18n::t!("inspector.verdict_commented")
        .into_owned()
        .into();
    let verdict_changes_requested: SharedString =
        rust_i18n::t!("inspector.verdict_changes_requested")
            .into_owned()
            .into();
    let sev_blocker: SharedString = rust_i18n::t!("inspector.severity_blocker")
        .into_owned()
        .into();
    let sev_major: SharedString = rust_i18n::t!("inspector.severity_major")
        .into_owned()
        .into();
    let sev_suggestion: SharedString = rust_i18n::t!("inspector.severity_suggestion")
        .into_owned()
        .into();
    let sev_note: SharedString = rust_i18n::t!("inspector.severity_note").into_owned().into();

    v_flex()
        .gap_2()
        .children(reviews.iter().map(|record| {
            let verdict_tag = match record.verdict {
                ReviewVerdict::Approved => Tag::success().small().child(verdict_approved.clone()),
                ReviewVerdict::Commented => Tag::info().small().child(verdict_commented.clone()),
                ReviewVerdict::ChangesRequested => Tag::warning()
                    .small()
                    .child(verdict_changes_requested.clone()),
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
            let preview_tip = preview_tip_base.clone();
            let copy_tip = copy_tip_base.clone();
            let export_tip = export_tip_base.clone();
            let delete_tip = delete_tip_base.clone();
            let copied_msg = copied_msg_base.clone();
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
                                .child(format_files_covered(
                                    record.total_files,
                                    record.covered_insertions,
                                    record.covered_deletions,
                                ))
                                .child(format_review_counts(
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
                                    ReviewSeverity::Blocker => sev_blocker.clone(),
                                    ReviewSeverity::Major => sev_major.clone(),
                                    ReviewSeverity::Suggestion => sev_suggestion.clone(),
                                    ReviewSeverity::Note => sev_note.clone(),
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
