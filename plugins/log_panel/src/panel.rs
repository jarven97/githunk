pub(crate) use std::path::PathBuf;
pub(crate) use std::rc::Rc;

pub(crate) use gpui_kit::assets::IconName as AssetIconName;
pub(crate) use gpui_kit::component::button::{Button, ButtonVariants as _};
pub(crate) use gpui_kit::component::{Disableable, Icon, Sizable, ThemeColor};
pub(crate) use gpui_kit::prelude::*;
pub(crate) use gpui_kit::{
    AnyElement, App, ClipboardItem, ElementId, ScrollHandle, SharedString, div,
};

pub(crate) use githunk_core::{ReflogEntry, oid_hex};
pub(crate) use githunk_logger::app_log::{self, AppLogEntry, AppLogLevel};
pub(crate) use githunk_logger::oplog::{
    OpLogEntry, OpLogKind, cancel_command, clear_for_directories, entries_for_directories,
    format_entry, format_entry_detail, log_directory,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AppLogFilter {
    #[default]
    All,
    Warnings,
    Errors,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReflogRecoveryAction {
    Checkout,
    CreateBranch(String),
    ResetMixed,
}

pub(crate) type ToggleLogFilterCallback = Rc<dyn Fn(bool, &mut App)>;
pub(crate) type SelectAppLogFilterCallback = Rc<dyn Fn(AppLogFilter, &mut App)>;
pub(crate) type ToggleExpandEntryCallback = Rc<dyn Fn(u64, &mut App)>;
pub(crate) type ClearRepoLogCallback = Rc<dyn Fn(Vec<PathBuf>, &mut App)>;
pub(crate) type ClearAppLogCallback = Rc<dyn Fn(&mut App)>;
pub(crate) type OpenDirCallback = Rc<dyn Fn(&PathBuf)>;
pub(crate) type ReflogActionCallback = Rc<dyn Fn([u8; 20], ReflogRecoveryAction, &mut App)>;
pub(crate) type ReflogRefreshCallback = Rc<dyn Fn(&mut App)>;

pub(crate) fn directory_label(entry: &OpLogEntry) -> Option<String> {
    entry
        .directory
        .as_deref()
        .and_then(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
}

pub(crate) fn copy_text(text: String, cx: &mut App) {
    if text.is_empty() {
        return;
    }
    cx.write_to_clipboard(ClipboardItem::new_string(text));
}

pub(super) fn flatten_single_line(text: &str) -> String {
    if !text.contains(['\n', '\r']) {
        return text.to_owned();
    }
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_reflog_view(
    has_repo: bool,
    entries: &[ReflogEntry],
    loading: bool,
    error: Option<&str>,
    scroll: ScrollHandle,
    on_refresh: ReflogRefreshCallback,
    on_action: ReflogActionCallback,
    colors: ThemeColor,
    mono_font_family: SharedString,
) -> AnyElement {
    if !has_repo {
        return div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(rust_i18n::t!("log_panel.no_repo").to_string())
            .into_any_element();
    }

    let toolbar = div()
        .h_8()
        .flex_shrink_0()
        .px_3()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .border_b_1()
        .border_color(colors.border.opacity(0.6))
        .bg(colors.sidebar.opacity(0.45))
        .child(
            div()
                .text_xs()
                .text_color(colors.muted_foreground)
                .truncate()
                .child(rust_i18n::t!("reflog.description", count = entries.len()).to_string()),
        )
        .child(
            Button::new("reflog-panel-refresh")
                .when(!loading, |b| {
                    b.icon(Icon::new(AssetIconName::RefreshCw).size_3p5())
                })
                .when(loading, |b| {
                    b.loading(true)
                        .loading_icon(Icon::new(AssetIconName::RefreshCw).size_3p5())
                })
                .label(rust_i18n::t!("common.refresh").to_string())
                .small()
                .ghost()
                .disabled(loading)
                .on_click(move |_, _, cx| on_refresh(cx)),
        );

    let body: AnyElement = if loading && entries.is_empty() {
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(rust_i18n::t!("reflog.loading").to_string())
            .into_any_element()
    } else if let Some(err) = error {
        div()
            .flex_1()
            .p_3()
            .text_xs()
            .text_color(colors.danger)
            .child(err.to_owned())
            .into_any_element()
    } else if entries.is_empty() {
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(rust_i18n::t!("reflog.empty").to_string())
            .into_any_element()
    } else {
        let mut list = div()
            .id("reflog-panel-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .flex()
            .flex_col();

        for entry in entries {
            let oid = entry.oid;
            let short = entry.short_oid.clone();
            let recover_branch = format!("recover-{short}");
            let cb_checkout = on_action.clone();
            let cb_branch = on_action.clone();
            let cb_reset = on_action.clone();
            let row_key = format!("{}-{}", entry.selector, oid_hex(&oid));
            let row_id = gpui_kit::SharedString::from(format!("reflog-panel-row-{row_key}"));
            let checkout_id =
                gpui_kit::SharedString::from(format!("reflog-panel-checkout-{row_key}"));
            let branch_id = gpui_kit::SharedString::from(format!("reflog-panel-branch-{row_key}"));
            let reset_id = gpui_kit::SharedString::from(format!("reflog-panel-reset-{row_key}"));

            list = list.child(
                div()
                    .id(row_id)
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .border_b_1()
                    .border_color(colors.border.opacity(0.35))
                    .hover(|s| s.bg(colors.list_hover.opacity(0.4)))
                    .child(
                        div()
                            .w(gpui_kit::rems(5.5))
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .font_family(mono_font_family.clone())
                            .text_xs()
                            .text_color(colors.primary)
                            .child(entry.selector.clone()),
                    )
                    .child(
                        div()
                            .w(gpui_kit::rems(6.0))
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .font_family(mono_font_family.clone())
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(short),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_xs()
                                    .text_color(colors.foreground)
                                    .child(entry.action.clone()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .text_color(colors.muted_foreground)
                                    .child(entry.subject.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new(checkout_id)
                                    .label(rust_i18n::t!("reflog.checkout").to_string())
                                    .ghost()
                                    .compact()
                                    .on_click(move |_, _, cx| {
                                        cb_checkout(oid, ReflogRecoveryAction::Checkout, cx);
                                    }),
                            )
                            .child(
                                Button::new(branch_id)
                                    .label(rust_i18n::t!("reflog.create_branch").to_string())
                                    .ghost()
                                    .compact()
                                    .on_click(move |_, _, cx| {
                                        cb_branch(
                                            oid,
                                            ReflogRecoveryAction::CreateBranch(
                                                recover_branch.clone(),
                                            ),
                                            cx,
                                        );
                                    }),
                            )
                            .child(
                                Button::new(reset_id)
                                    .label(rust_i18n::t!("reflog.reset_mixed").to_string())
                                    .ghost()
                                    .compact()
                                    .on_click(move |_, _, cx| {
                                        cb_reset(oid, ReflogRecoveryAction::ResetMixed, cx);
                                    }),
                            ),
                    ),
            );
        }
        list.into_any_element()
    };

    div()
        .debug_selector(|| "reflog-panel".into())
        .size_full()
        .flex()
        .flex_col()
        .min_h_0()
        .child(toolbar)
        .child(body)
        .into_any_element()
}
