use std::sync::Arc;

use gpui_kit::base::SelectableText;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    AvailableSpace, Bounds, ContentMask, Element, GlobalElementId, InspectorElementId, LayoutId,
    Pixels, Position, ScrollStrategy, Style, UniformListScrollHandle, Window, point, px, relative,
    size,
};

use crate::log_viewer::{
    LogViewerCallbacks, LogViewerFilterTab, LogViewerProps, log_panel_skeleton, render_log_viewer,
};
use crate::panel::*;

const LOG_ROW_HEIGHT_REMS: f32 = 1.5;
const COMMAND_WRAP_CHARS: usize = 240;
const OUTPUT_WRAP_CHARS: usize = 260;

#[derive(Clone)]
enum ExpandedDetailRow {
    Meta { entry_id: u64, meta_text: String },
    CommandLine(String),
    SectionHeader { label: String, is_error: bool },
    OutputLine { text: String, is_error: bool },
    FallbackReason(String),
}

#[derive(Clone)]
pub struct RepoLogCache {
    pub revision: u64,
    pub directories: Vec<PathBuf>,
    pub errors_only: bool,
    pub has_any_entries: bool,
    pub filtered: Arc<Vec<OpLogEntry>>,
    expanded_detail: Option<(u64, Arc<Vec<ExpandedDetailRow>>)>,
}

pub fn build_repo_log_cache(
    revision: u64,
    directories: Vec<PathBuf>,
    errors_only: bool,
) -> RepoLogCache {
    let raw_entries = entries_for_directories(&directories);
    let has_any_entries = !raw_entries.is_empty();
    let filtered: Vec<OpLogEntry> = raw_entries
        .into_iter()
        .filter(|entry| {
            !errors_only
                || matches!(
                    entry.kind,
                    OpLogKind::Command {
                        running: false,
                        succeeded: false,
                        ..
                    }
                )
        })
        .collect();
    RepoLogCache {
        revision,
        directories,
        errors_only,
        has_any_entries,
        filtered: Arc::new(filtered),
        expanded_detail: None,
    }
}

fn push_wrapped_lines(
    target: &mut Vec<ExpandedDetailRow>,
    text: &str,
    max_chars: usize,
    mut make_row: impl FnMut(String) -> ExpandedDetailRow,
) {
    for raw_line in text.lines() {
        if raw_line.is_empty() {
            target.push(make_row(String::new()));
            continue;
        }
        let mut start = 0usize;
        let mut count = 0usize;
        for (byte_idx, _) in raw_line.char_indices() {
            if count == max_chars {
                target.push(make_row(raw_line[start..byte_idx].to_owned()));
                start = byte_idx;
                count = 0;
            }
            count += 1;
        }
        if start < raw_line.len() {
            target.push(make_row(raw_line[start..].to_owned()));
        }
    }
}

fn build_expanded_detail_rows(entry: &OpLogEntry) -> Vec<ExpandedDetailRow> {
    let mut rows = Vec::new();
    match &entry.kind {
        OpLogKind::Action { name, detail } => {
            let dir = entry
                .directory
                .as_deref()
                .map(|d| d.display().to_string())
                .unwrap_or_default();
            rows.push(ExpandedDetailRow::Meta {
                entry_id: entry.id,
                meta_text: dir,
            });
            push_wrapped_lines(
                &mut rows,
                &format!("{name} {detail}"),
                COMMAND_WRAP_CHARS,
                ExpandedDetailRow::CommandLine,
            );
        }
        OpLogKind::Command {
            program,
            arguments,
            duration_ms,
            exit_code,
            running,
            succeeded,
            stdout_len,
            stdout,
            stderr,
        } => {
            let is_failed = !*running && !*succeeded;
            let meta_text = format!(
                "{} · {}ms · stdout {}B",
                entry
                    .directory
                    .as_deref()
                    .map(|d| d.display().to_string())
                    .unwrap_or_default(),
                duration_ms,
                stdout_len
            );
            rows.push(ExpandedDetailRow::Meta {
                entry_id: entry.id,
                meta_text,
            });
            push_wrapped_lines(
                &mut rows,
                &format!("$ {program} {arguments}"),
                COMMAND_WRAP_CHARS,
                ExpandedDetailRow::CommandLine,
            );
            if !stdout.is_empty() {
                rows.push(ExpandedDetailRow::SectionHeader {
                    label: format!("--- stdout ({stdout_len}B) ---"),
                    is_error: false,
                });
                push_wrapped_lines(&mut rows, stdout, OUTPUT_WRAP_CHARS, |line| {
                    ExpandedDetailRow::OutputLine {
                        text: line,
                        is_error: false,
                    }
                });
            }
            if !stderr.is_empty() {
                rows.push(ExpandedDetailRow::SectionHeader {
                    label: "--- stderr ---".to_owned(),
                    is_error: is_failed,
                });
                push_wrapped_lines(&mut rows, stderr, OUTPUT_WRAP_CHARS, |line| {
                    ExpandedDetailRow::OutputLine {
                        text: line,
                        is_error: is_failed,
                    }
                });
            }
            if is_failed && stdout.is_empty() && stderr.is_empty() {
                let fallback = match exit_code {
                    Some(-1) => rust_i18n::t!("log_panel.exit_terminated_by_signal").to_string(),
                    Some(code) => {
                        rust_i18n::t!("log_panel.exit_no_output", code = code).to_string()
                    }
                    None => rust_i18n::t!("log_panel.exit_failed_no_output").to_string(),
                };
                rows.push(ExpandedDetailRow::FallbackReason(fallback));
            }
        }
    }
    rows
}

#[allow(clippy::too_many_arguments)]
fn render_entry_header_row(
    entry: &OpLogEntry,
    is_expanded: bool,
    is_sticky: bool,
    show_dir_label: bool,
    colors: ThemeColor,
    on_toggle_entry: ToggleExpandEntryCallback,
) -> AnyElement {
    let entry_id = entry.id;
    let (badge_label, badge_color, summary, extra, is_running) = match &entry.kind {
        OpLogKind::Action { name, detail } => (
            rust_i18n::t!("log_panel.status_action").to_string(),
            colors.info,
            format!("{name} {detail}"),
            None,
            false,
        ),
        OpLogKind::Command {
            program,
            arguments,
            duration_ms,
            exit_code,
            running,
            succeeded,
            ..
        } => {
            let (label, color) = if *running {
                (
                    rust_i18n::t!("log_panel.status_running").to_string(),
                    colors.warning,
                )
            } else if *succeeded {
                (
                    rust_i18n::t!("log_panel.status_ok").to_string(),
                    colors.success,
                )
            } else if let Some(code) = exit_code {
                (
                    rust_i18n::t!("log_panel.status_exit", code = code).to_string(),
                    colors.danger,
                )
            } else {
                (
                    rust_i18n::t!("log_panel.status_failed").to_string(),
                    colors.danger,
                )
            };
            let detail = if *running {
                Some("…".to_string())
            } else {
                Some(format!("{duration_ms}ms"))
            };
            (
                label,
                color,
                format!("{program} {arguments}"),
                detail,
                *running,
            )
        }
    };
    let summary = flatten_single_line(&summary);
    let dir_tag = show_dir_label.then(|| directory_label(entry)).flatten();
    let row_id = if is_sticky {
        ("log-panel-sticky-entry", entry_id)
    } else {
        ("log-panel-entry", entry_id)
    };
    div()
        .id(row_id)
        .h(gpui_kit::rems(LOG_ROW_HEIGHT_REMS))
        .w_full()
        .px_3()
        .overflow_hidden()
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_2()
        .when(is_sticky, |d| d.bg(colors.sidebar))
        .when(!is_sticky && is_expanded, |d| {
            d.bg(colors.list_hover.opacity(0.65))
        })
        .hover(|style| {
            if is_sticky {
                style.bg(colors.sidebar)
            } else {
                style.bg(colors.list_hover.opacity(0.45))
            }
        })
        .on_click(move |_, _, cx| {
            on_toggle_entry(entry_id, cx);
        })
        .child(
            Icon::new(if is_expanded {
                AssetIconName::ChevronDown
            } else {
                AssetIconName::ChevronRight
            })
            .size_3()
            .flex_shrink_0()
            .text_color(colors.muted_foreground),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_color(colors.muted_foreground)
                .child(githunk_util::text::format_iso_date(&entry.timestamp)),
        )
        .child(
            div()
                .flex_shrink_0()
                .px_1()
                .rounded_sm()
                .bg(badge_color.opacity(0.14))
                .text_color(badge_color)
                .child(badge_label),
        )
        .when_some(dir_tag, |row, dir_tag| {
            row.child(
                div()
                    .flex_shrink_0()
                    .text_color(colors.muted_foreground)
                    .child(format!("[{dir_tag}]")),
            )
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(colors.foreground)
                .child(summary),
        )
        .when_some(extra, |row, extra| {
            row.child(
                div()
                    .flex_shrink_0()
                    .max_w_64()
                    .truncate()
                    .text_color(colors.muted_foreground)
                    .child(extra),
            )
        })
        .when(is_running, |row| {
            row.child(
                Button::new((
                    if is_sticky {
                        "log-sticky-entry-cancel"
                    } else {
                        "log-entry-cancel"
                    },
                    entry_id,
                ))
                .icon(Icon::new(AssetIconName::X).size_3())
                .small()
                .ghost()
                .text_color(colors.danger)
                .tooltip(rust_i18n::t!("common.cancel").to_string())
                .on_click(move |_, _, cx| {
                    cancel_command(entry_id);
                    cx.stop_propagation();
                }),
            )
        })
        .into_any_element()
}

fn selectable_detail_text(
    entry_id: u64,
    detail_ix: usize,
    is_sticky: bool,
    text: String,
) -> AnyElement {
    let id = if is_sticky {
        format!("log-sticky-detail-text-{entry_id}-{detail_ix}")
    } else {
        format!("log-detail-text-{entry_id}-{detail_ix}")
    };
    div()
        .flex_1()
        .w_full()
        .min_w_0()
        .truncate()
        .cursor_text()
        .child(
            SelectableText::new(ElementId::Name(id.into()), text).document_order(detail_ix as u64),
        )
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_inline_detail_row(
    detail_ix: usize,
    row: &ExpandedDetailRow,
    expanded_entry: &OpLogEntry,
    is_last: bool,
    is_sticky: bool,
    colors: ThemeColor,
    mono_font_family: &SharedString,
    on_toggle_entry: ToggleExpandEntryCallback,
) -> AnyElement {
    let entry_id = expanded_entry.id;
    let row_id = if is_sticky {
        ("log-sticky-panel-detail-row", detail_ix)
    } else {
        ("log-panel-detail-row", detail_ix)
    };
    let base = div()
        .id(row_id)
        .h(gpui_kit::rems(LOG_ROW_HEIGHT_REMS))
        .w_full()
        .pl_6()
        .pr_3()
        .bg(if is_sticky {
            colors.sidebar
        } else {
            colors.sidebar.opacity(0.45)
        })
        .border_l_2()
        .border_color(colors.primary.opacity(0.45))
        .when(!is_sticky && is_last, |d| {
            d.border_b_1().border_color(colors.border.opacity(0.6))
        })
        .flex()
        .items_center();

    match row {
        ExpandedDetailRow::Meta {
            entry_id,
            meta_text,
        } => {
            let entry_id = *entry_id;
            let entry_for_copy = expanded_entry.clone();
            let copy_id = if is_sticky {
                "log-sticky-entry-copy"
            } else {
                "log-entry-copy"
            };
            let close_id = if is_sticky {
                "log-sticky-entry-close-detail"
            } else {
                "log-entry-close-detail"
            };
            base.justify_between()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(selectable_detail_text(
                            entry_id,
                            detail_ix,
                            is_sticky,
                            meta_text.clone(),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .flex_shrink_0()
                        .child(
                            Button::new((copy_id, entry_id))
                                .icon(Icon::new(AssetIconName::Copy).size_3())
                                .small()
                                .ghost()
                                .on_click(move |_, _, cx| {
                                    copy_text(format_entry_detail(&entry_for_copy), cx);
                                }),
                        )
                        .child(
                            Button::new((close_id, entry_id))
                                .icon(Icon::new(AssetIconName::X).size_3())
                                .small()
                                .ghost()
                                .on_click(move |_, _, cx| {
                                    on_toggle_entry(entry_id, cx);
                                }),
                        ),
                )
                .into_any_element()
        }
        ExpandedDetailRow::CommandLine(line) => base
            .text_xs()
            .font_family(mono_font_family.clone())
            .text_color(colors.foreground)
            .child(selectable_detail_text(
                entry_id,
                detail_ix,
                is_sticky,
                line.clone(),
            ))
            .into_any_element(),
        ExpandedDetailRow::SectionHeader { label, is_error } => base
            .text_xs()
            .font_family(mono_font_family.clone())
            .text_color(if *is_error {
                colors.danger
            } else {
                colors.muted_foreground
            })
            .child(selectable_detail_text(
                entry_id,
                detail_ix,
                is_sticky,
                label.clone(),
            ))
            .into_any_element(),
        ExpandedDetailRow::OutputLine { text, is_error } => base
            .when(*is_error, |d| d.bg(colors.danger.opacity(0.08)))
            .text_xs()
            .font_family(mono_font_family.clone())
            .text_color(if *is_error {
                colors.danger
            } else {
                colors.foreground
            })
            .child(selectable_detail_text(
                entry_id,
                detail_ix,
                is_sticky,
                text.clone(),
            ))
            .into_any_element(),
        ExpandedDetailRow::FallbackReason(reason) => base
            .bg(colors.danger.opacity(0.08))
            .text_xs()
            .text_color(colors.danger)
            .child(selectable_detail_text(
                entry_id,
                detail_ix,
                is_sticky,
                reason.clone(),
            ))
            .into_any_element(),
    }
}

/// Overlay element that keeps the expanded log entry's header row and Meta
/// action row pinned to the top of the scroll viewport while its inline details
/// are visible, and smoothly pushes them upward out of view as the bottom of
/// the expanded block scrolls past the top edge.
struct StickyExpandedHeader {
    scroll: UniformListScrollHandle,
    exp_ix: usize,
    detail_count: usize,
    sticky_rows: usize,
    child: AnyElement,
}

impl StickyExpandedHeader {
    fn sticky_offset_y(&self, row_height: f32) -> Option<Pixels> {
        let header_top = self.exp_ix as f32 * row_height;
        let block_bottom = (self.exp_ix + 1 + self.detail_count) as f32 * row_height;
        let sticky_height = self.sticky_rows as f32 * row_height;
        let scroll_top = f32::from((-self.scroll.0.borrow().base_handle.offset().y).max(px(0.0)));
        if scroll_top <= header_top || scroll_top >= block_bottom {
            return None;
        }
        let y = (block_bottom - sticky_height - scroll_top).min(0.0);
        Some(px(y))
    }
}

impl Element for StickyExpandedHeader {
    type RequestLayoutState = ();
    type PrepaintState = Option<Bounds<Pixels>>;

    fn id(&self) -> Option<ElementId> {
        Some(ElementId::Name("repo-log-sticky-header".into()))
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    #[allow(clippy::field_reassign_with_default)]
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.position = Position::Absolute;
        style.inset.top = px(0.0).into();
        style.inset.left = px(0.0).into();
        style.size = size(relative(1.0).into(), relative(1.0).into());
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let row_height =
            f32::from(gpui_kit::rems(LOG_ROW_HEIGHT_REMS).to_pixels(window.rem_size()));
        let offset_y = self.sticky_offset_y(row_height)?;
        let sticky_height = self.sticky_rows as f32 * row_height;
        let available = size(
            AvailableSpace::Definite(bounds.size.width),
            AvailableSpace::Definite(px(sticky_height)),
        );
        self.child.layout_as_root(available, window, cx);
        let origin = point(bounds.origin.x, bounds.origin.y + offset_y);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.child.prepaint_at(origin, window, cx);
        });
        Some(bounds)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(bounds) = *prepaint else {
            return;
        };
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.child.paint(window, cx);
        });
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_repo_log_view(
    has_repo: bool,
    directories: Vec<PathBuf>,
    errors_only: bool,
    expanded_entry_id: Option<u64>,
    scroll: &UniformListScrollHandle,
    last_revision: &mut u64,
    cache: &mut Option<RepoLogCache>,
    colors: ThemeColor,
    mono_font_family: SharedString,
    on_set_errors_only: ToggleLogFilterCallback,
    on_toggle_entry: ToggleExpandEntryCallback,
    on_clear: ClearRepoLogCallback,
    on_open_dir: OpenDirCallback,
) -> AnyElement {
    let is_loading = has_repo && cache.is_none();
    let show_dir_label = directories.len() > 1;

    let (has_any_entries, filtered, expanded_idx, detail_rows) = if has_repo {
        if let Some(cached) = cache.as_mut() {
            let expanded_idx = expanded_entry_id
                .and_then(|id| cached.filtered.iter().position(|entry| entry.id == id));
            let detail_rows: Arc<Vec<ExpandedDetailRow>> = match expanded_idx {
                Some(idx) => {
                    let entry = &cached.filtered[idx];
                    let entry_id = entry.id;
                    let detail_hit = cached
                        .expanded_detail
                        .as_ref()
                        .is_some_and(|(id, _)| *id == entry_id);
                    if detail_hit && let Some((_, rows)) = cached.expanded_detail.as_ref() {
                        Arc::clone(rows)
                    } else {
                        let rows = Arc::new(build_expanded_detail_rows(entry));
                        cached.expanded_detail = Some((entry_id, Arc::clone(&rows)));
                        rows
                    }
                }
                None => {
                    cached.expanded_detail = None;
                    Arc::new(Vec::new())
                }
            };
            (
                cached.has_any_entries,
                Arc::clone(&cached.filtered),
                expanded_idx,
                detail_rows,
            )
        } else {
            (false, Arc::new(Vec::new()), None, Arc::new(Vec::new()))
        }
    } else {
        (false, Arc::new(Vec::new()), None, Arc::new(Vec::new()))
    };

    let entry_count = if has_repo { filtered.len() } else { 0 };
    let detail_count = if expanded_idx.is_some() {
        detail_rows.len()
    } else {
        0
    };
    let total_rows = entry_count + detail_count;

    if let Some(cached) = cache.as_ref()
        && cached.revision != *last_revision
    {
        *last_revision = cached.revision;
        if let Some(last_index) = total_rows.checked_sub(1) {
            scroll.scroll_to_item(last_index, ScrollStrategy::Bottom);
        }
    }

    let entries_for_list = Arc::clone(&filtered);
    let detail_rows_for_list = Arc::clone(&detail_rows);
    let on_toggle_for_list = on_toggle_entry.clone();

    let sticky_overlay = expanded_idx.filter(|_| detail_count > 0).map(|exp_ix| {
        let header_el = render_entry_header_row(
            &filtered[exp_ix],
            true,
            true,
            show_dir_label,
            colors,
            on_toggle_entry.clone(),
        );
        let meta_el = detail_rows.first().map(|meta_row| {
            render_inline_detail_row(
                0,
                meta_row,
                &filtered[exp_ix],
                detail_count == 1,
                true,
                colors,
                &mono_font_family,
                on_toggle_entry.clone(),
            )
        });
        let sticky_rows = if meta_el.is_some() { 2 } else { 1 };
        let sticky_child = div()
            .w_full()
            .flex()
            .flex_col()
            .bg(colors.sidebar)
            .border_b_1()
            .border_color(colors.border)
            .shadow_xs()
            .child(header_el)
            .children(meta_el)
            .into_any_element();
        StickyExpandedHeader {
            scroll: scroll.clone(),
            exp_ix,
            detail_count,
            sticky_rows,
            child: sticky_child,
        }
    });

    let body = if is_loading {
        log_panel_skeleton("repo-log-loading")
    } else {
        div()
            .size_full()
            .min_h_0()
            .min_w_0()
            .relative()
            .overflow_hidden()
            .child(
                gpui_kit::uniform_list("log-panel-list", total_rows, move |range, _, _| {
                    range
                        .map(|ix| {
                            if let Some(exp_ix) = expanded_idx {
                                if ix > exp_ix && ix <= exp_ix + detail_count {
                                    let detail_ix = ix - exp_ix - 1;
                                    return render_inline_detail_row(
                                        detail_ix,
                                        &detail_rows_for_list[detail_ix],
                                        &entries_for_list[exp_ix],
                                        detail_ix + 1 == detail_count,
                                        false,
                                        colors,
                                        &mono_font_family,
                                        on_toggle_for_list.clone(),
                                    );
                                }
                                let entry_ix = if ix > exp_ix + detail_count {
                                    ix - detail_count
                                } else {
                                    ix
                                };
                                let entry = &entries_for_list[entry_ix];
                                return render_entry_header_row(
                                    entry,
                                    entry_ix == exp_ix,
                                    false,
                                    show_dir_label,
                                    colors,
                                    on_toggle_for_list.clone(),
                                );
                            }
                            let entry = &entries_for_list[ix];
                            render_entry_header_row(
                                entry,
                                false,
                                false,
                                show_dir_label,
                                colors,
                                on_toggle_for_list.clone(),
                            )
                        })
                        .collect()
                })
                .size_full()
                .track_scroll(scroll),
            )
            .children(sticky_overlay)
            .vertical_scrollbar(scroll)
            .into_any_element()
    };

    let empty_message = if !has_repo {
        rust_i18n::t!("log_panel.no_repo").to_string()
    } else if errors_only {
        rust_i18n::t!("log_panel.empty_errors").to_string()
    } else {
        rust_i18n::t!("log_panel.empty").to_string()
    };

    let clear_directories = directories;
    let entries_for_copy = filtered;
    render_log_viewer(
        LogViewerProps {
            id_prefix: "repo-log",
            filter_tabs: vec![
                LogViewerFilterTab {
                    selector: "log-panel-filter-all",
                    label: rust_i18n::t!("log_panel.filter_all").to_string(),
                },
                LogViewerFilterTab {
                    selector: "log-panel-filter-errors",
                    label: rust_i18n::t!("log_panel.filter_errors").to_string(),
                },
            ],
            selected_filter: usize::from(errors_only),
            copy_selector: "log-panel-copy-all",
            clear_selector: "log-panel-clear",
            open_dir_selector: "log-panel-open-dir",
            copy_enabled: entry_count > 0,
            clear_enabled: has_any_entries,
            disk_log_dir: log_directory(),
            empty_message,
            is_empty: !is_loading && entry_count == 0,
            body,
            colors,
        },
        LogViewerCallbacks {
            on_select_filter: Rc::new(move |ix, cx| on_set_errors_only(ix == 1, cx)),
            on_copy_all: Rc::new(move |cx| {
                let text = entries_for_copy
                    .iter()
                    .map(format_entry)
                    .collect::<Vec<_>>()
                    .join("\n");
                copy_text(text, cx);
            }),
            on_clear: Rc::new(move |cx| {
                clear_for_directories(&clear_directories);
                on_clear(clear_directories.clone(), cx);
            }),
            on_open_dir,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui_kit::test]
    fn expanded_detail_rows_support_multi_line_text_selection(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::base::{TextSelection, TextSelectionLayer};
        use gpui_kit::component::ActiveTheme as _;
        use gpui_kit::{Context, Modifiers, MouseButton, Render, Window};

        struct DetailHarness {
            entry: OpLogEntry,
            rows: Vec<ExpandedDetailRow>,
        }

        impl Render for DetailHarness {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let colors = cx.theme().colors;
                let mono_font = cx.theme().mono_font_family.clone();
                let on_toggle: ToggleExpandEntryCallback = Rc::new(|_, _| {});
                let total = self.rows.len();
                div()
                    .w(px(640.0))
                    .h(px(240.0))
                    .flex()
                    .flex_col()
                    .child(TextSelectionLayer)
                    .children(self.rows.iter().enumerate().map(|(ix, row)| {
                        render_inline_detail_row(
                            ix,
                            row,
                            &self.entry,
                            ix + 1 == total,
                            false,
                            colors,
                            &mono_font,
                            on_toggle.clone(),
                        )
                    }))
            }
        }

        cx.update(gpui_kit::init);
        let entry = OpLogEntry {
            id: 42,
            timestamp: "2026-12-23T12:00:00Z".to_owned(),
            directory: Some(PathBuf::from("/tmp/demo")),
            kind: OpLogKind::Command {
                program: "git".to_owned(),
                arguments: "status --short".to_owned(),
                duration_ms: 12,
                exit_code: Some(0),
                running: false,
                succeeded: true,
                stdout_len: 11,
                stdout: "M README.md".to_owned(),
                stderr: String::new(),
            },
        };
        let rows = build_expanded_detail_rows(&entry);
        let (_view, vcx) = cx.add_window_view(|_, _| DetailHarness { entry, rows });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let _ = window.draw(cx);
        });

        let row_h = vcx.update(|window, _| {
            f32::from(gpui_kit::rems(LOG_ROW_HEIGHT_REMS).to_pixels(window.rem_size()))
        });
        // Drag from the CommandLine row (index 1) through the stdout OutputLine row (index 3).
        let start = point(px(26.0), px(row_h * 1.5));
        let end = point(px(560.0), px(row_h * 3.5));
        vcx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        vcx.simulate_mouse_move(end, Some(MouseButton::Left), Modifiers::default());
        vcx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());

        vcx.update(|window, cx| {
            let _ = window.draw(cx);
            let selected = TextSelection::selected_text(window, cx);
            assert!(
                selected.contains("$ git status --short"),
                "got: {selected:?}"
            );
            assert!(
                selected.contains("--- stdout (11B) ---"),
                "got: {selected:?}"
            );
            assert!(selected.contains("M README.md"), "got: {selected:?}");
        });
    }
}
