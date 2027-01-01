use std::rc::Rc;

use githunk_core::RepoSnapshot;
use githunk_ui::state::repo_tab::Comparison;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::commit_picker::{DetachedContextMode, short_oid};
use super::compare_select::{CompareSelectRow, CompareSelectSide};
use crate::shell::AppShell;

const DROPDOWN_ROW_HEIGHT_PX: f32 = 34.0;
const DROPDOWN_MAX_LIST_HEIGHT_PX: f32 = 340.0;

fn resolve_oid_display_label(
    oid: [u8; 20],
    snapshot: Option<&RepoSnapshot>,
    tab: &githunk_ui::state::repo_tab::RepoTab,
) -> (AssetIconName, String, Option<String>) {
    let short = short_oid(&oid);
    if let Some(snap) = snapshot {
        if snap.head == Some(oid) && !snap.branch.is_empty() {
            let subject = tab.commit_by_oid(oid).map(|c| c.subject.as_str().to_owned());
            return (
                AssetIconName::GitBranch,
                format!("{} ({short})", snap.branch),
                subject,
            );
        }
        if let Some((branch, _)) = snap.branch_tips.iter().find(|(_, tip)| *tip == oid) {
            let subject = tab.commit_by_oid(oid).map(|c| c.subject.as_str().to_owned());
            return (
                AssetIconName::GitBranch,
                format!("{} ({short})", branch.as_ref()),
                subject,
            );
        }
        if let Some((tag, _)) = snap.tag_tips.iter().find(|(_, tip)| *tip == oid) {
            let subject = tab.commit_by_oid(oid).map(|c| c.subject.as_str().to_owned());
            return (
                AssetIconName::Tag,
                format!("{} ({short})", tag.as_ref()),
                subject,
            );
        }
    }
    let subject = tab.commit_by_oid(oid).map(|c| c.subject.as_str().to_owned());
    (AssetIconName::GitCommitHorizontal, short, subject)
}

impl AppShell {
    /// Renders the dedicated 40px Compare Bar directly below the detached
    /// window's TitleBar: `[ Base Select ▼ ]  ⇄  [ Target Select ▼ ]`.
    pub(super) fn render_detached_compare_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let open_select = self
            .detached_diff_host
            .as_ref()
            .and_then(|ctx| ctx.open_select);
        let mode = self.detached_context_mode(cx);
        let can_swap = matches!(mode, DetachedContextMode::Comparison(Comparison::Commits(_)));

        let (base_icon, base_primary, base_secondary, target_icon, target_primary, target_secondary) =
            if let Some(tab) = self.active_tab() {
                let t = tab.read(cx);
                let snap = t.snapshot.as_ref();
                let changes_count = t.changes().len();
                let wt_label = if changes_count > 0 {
                    format!("{} ({changes_count})", t!("diff.context_working_tree"))
                } else {
                    t!("diff.context_working_tree").to_string()
                };
                match mode {
                    DetachedContextMode::WorkingTree => {
                        let branch = snap.map(|s| s.branch.as_str()).unwrap_or("");
                        let head_label = if !branch.is_empty() {
                            format!("HEAD ({branch})")
                        } else {
                            "HEAD".to_owned()
                        };
                        (
                            AssetIconName::GitBranch,
                            head_label,
                            None,
                            AssetIconName::FileDiff,
                            wt_label,
                            None,
                        )
                    }
                    DetachedContextMode::Commit(oid) => {
                        let parent_label = t
                            .commit_by_oid(oid)
                            .and_then(|c| c.parents.first())
                            .map(|p| {
                                t!("diff.compare_auto_parent_short", oid = short_oid(p)).to_string()
                            })
                            .unwrap_or_else(|| t!("diff.compare_root_commit").to_string());
                        let (t_icon, t_primary, t_secondary) =
                            resolve_oid_display_label(oid, snap, t);
                        (
                            AssetIconName::GitCommitHorizontal,
                            parent_label,
                            None,
                            t_icon,
                            t_primary,
                            t_secondary,
                        )
                    }
                    DetachedContextMode::Comparison(Comparison::Commits(pair)) => {
                        let (b_icon, b_primary, b_secondary) =
                            resolve_oid_display_label(pair.base, snap, t);
                        let (t_icon, t_primary, t_secondary) =
                            resolve_oid_display_label(pair.target, snap, t);
                        (
                            b_icon,
                            b_primary,
                            b_secondary,
                            t_icon,
                            t_primary,
                            t_secondary,
                        )
                    }
                    DetachedContextMode::Comparison(Comparison::WorkingTree { oid }) => {
                        let (b_icon, b_primary, b_secondary) =
                            resolve_oid_display_label(oid, snap, t);
                        (
                            b_icon,
                            b_primary,
                            b_secondary,
                            AssetIconName::FileDiff,
                            wt_label,
                            None,
                        )
                    }
                }
            } else {
                (
                    AssetIconName::GitBranch,
                    "HEAD".to_owned(),
                    None,
                    AssetIconName::FileDiff,
                    t!("diff.context_working_tree").to_string(),
                    None,
                )
            };

        let render_trigger = |id: &'static str,
                              side: CompareSelectSide,
                              role_tag: String,
                              accent: Hsla,
                              icon: AssetIconName,
                              primary: String,
                              secondary: Option<String>,
                              is_open: bool,
                              cx: &mut Context<Self>| {
            let has_secondary = secondary.is_some();
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex_1()
                .min_w_0()
                .max_w(rems(28.0))
                .h(px(30.0))
                .px_2p5()
                .rounded_md()
                .border_1()
                .border_color(if is_open {
                    colors.primary
                } else {
                    colors.border
                })
                .bg(if is_open {
                    colors.accent.opacity(0.6)
                } else {
                    colors.background
                })
                .hover(|s| s.bg(colors.accent.opacity(0.45)))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_2()
                .on_click(cx.listener(move |app, _, window, cx| {
                    app.open_detached_compare_select(side, window, cx);
                }))
                .child(
                    div()
                        .flex_shrink_0()
                        .px_1p5()
                        .py(px(1.0))
                        .rounded_xs()
                        .bg(accent.opacity(0.14))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(accent)
                        .child(role_tag),
                )
                .child(
                    Icon::new(icon)
                        .size(px(13.0))
                        .flex_shrink_0()
                        .text_color(colors.muted_foreground),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .max_w(rems(14.0))
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .truncate()
                        .child(primary),
                )
                .when_some(secondary, |row, subj| {
                    row.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .truncate()
                            .child(subj),
                    )
                })
                .when(!has_secondary, |row| row.child(div().flex_1()))
                .child(
                    Icon::new(AssetIconName::ChevronDown)
                        .size(px(13.0))
                        .flex_shrink_0()
                        .text_color(colors.muted_foreground),
                )
        };

        let base_trigger = render_trigger(
            "detached-compare-base-select",
            CompareSelectSide::Base,
            t!("diff.compare_base_label").to_string(),
            colors.info,
            base_icon,
            base_primary,
            base_secondary,
            open_select == Some(CompareSelectSide::Base),
            cx,
        );
        let target_trigger = render_trigger(
            "detached-compare-target-select",
            CompareSelectSide::Target,
            t!("diff.compare_target_label").to_string(),
            colors.success,
            target_icon,
            target_primary,
            target_secondary,
            open_select == Some(CompareSelectSide::Target),
            cx,
        );

        div()
            .debug_selector(|| "detached-compare-bar".into())
            .h(px(40.0))
            .w_full()
            .flex_shrink_0()
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .bg(colors.sidebar)
            .border_b_1()
            .border_color(colors.border)
            .child(base_trigger)
            .child(
                Button::new("detached-compare-swap")
                    .icon(Icon::new(AssetIconName::ArrowLeftRight))
                    .tooltip(t!("diff.compare_swap_tooltip").to_string())
                    .small()
                    .ghost()
                    .disabled(!can_swap)
                    .on_click(cx.listener(|app, _, _, cx| app.detached_swap_comparison(cx))),
            )
            .child(target_trigger)
            .into_any_element()
    }

    /// Renders the floating searchable dropdown for the currently open Base or
    /// Target select, backed by a cached flat row list and GPUI `uniform_list`
    /// virtualization so large repositories remain instant.
    pub(super) fn render_detached_compare_dropdown(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let side = self
            .detached_diff_host
            .as_ref()
            .and_then(|ctx| ctx.open_select)?;
        let rows = self.cached_compare_select_rows(side, cx);
        let (search_input, scroll_handle, highlight_idx, is_native) = {
            let ctx = self.detached_diff_host.as_ref()?;
            (
                ctx.picker_search_input.clone(),
                ctx.select_scroll.clone(),
                ctx.select_highlight,
                ctx.is_native_window,
            )
        };
        let colors = cx.theme().colors;
        let mono_font = cx.theme().mono_font_family.clone();
        let row_count = rows.len();
        let list_height = ((row_count as f32) * DROPDOWN_ROW_HEIGHT_PX)
            .clamp(DROPDOWN_ROW_HEIGHT_PX, DROPDOWN_MAX_LIST_HEIGHT_PX);
        let top_offset = if is_native { px(74.0) } else { px(80.0) };

        let list_body: AnyElement = if rows.is_empty() {
            div()
                .px_3()
                .py_6()
                .text_center()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(t!("diff.switcher_empty").to_string())
                .into_any_element()
        } else {
            let rows_for_list = Rc::clone(&rows);
            let app_entity = cx.entity().clone();
            uniform_list(
                "detached-compare-select-list",
                row_count,
                move |range, _window, _cx| {
                    let mut items = Vec::with_capacity(range.len());
                    for idx in range {
                        let Some(row) = rows_for_list.get(idx) else {
                            continue;
                        };
                        let is_highlighted = idx == highlight_idx;
                        items.push(render_compare_select_row(
                            idx,
                            side,
                            row,
                            is_highlighted,
                            colors,
                            mono_font.clone(),
                            app_entity.clone(),
                        ));
                    }
                    items
                },
            )
            .track_scroll(&scroll_handle)
            .w_full()
            .h(px(list_height))
            .into_any_element()
        };

        let dropdown_card = div()
            .id("detached-compare-dropdown")
            .debug_selector(|| "detached-compare-dropdown".into())
            .w(rems(30.0))
            .max_w_full()
            .rounded_lg()
            .border_1()
            .border_color(colors.border)
            .bg(colors.popover)
            .text_color(colors.popover_foreground)
            .shadow_lg()
            .overflow_hidden()
            .flex()
            .flex_col()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_scroll(|_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                div()
                    .p_2()
                    .border_b_1()
                    .border_color(colors.border)
                    .child(Input::new(&search_input).small().cleanable(true)),
            )
            .child(list_body);

        let positioned = match side {
            CompareSelectSide::Base => div()
                .absolute()
                .top(top_offset)
                .left_3()
                .child(dropdown_card),
            CompareSelectSide::Target => div()
                .absolute()
                .top(top_offset)
                .left(rems(16.0))
                .child(dropdown_card),
        };

        Some(
            div()
                .id("detached-compare-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|app, _, window, cx| {
                        app.close_detached_compare_select(window, cx);
                    }),
                )
                .on_scroll(|_, _, cx| {
                    cx.stop_propagation();
                })
                .child(positioned)
                .into_any_element(),
        )
    }
}

fn render_compare_select_row(
    idx: usize,
    side: CompareSelectSide,
    row: &CompareSelectRow,
    is_highlighted: bool,
    colors: gpui_kit::component::ThemeColor,
    mono_font: SharedString,
    app_entity: Entity<AppShell>,
) -> AnyElement {
    match row {
        CompareSelectRow::SectionHeader { title, count } => div()
            .h(px(DROPDOWN_ROW_HEIGHT_PX))
            .w_full()
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .bg(colors.sidebar.opacity(0.45))
            .child(
                div()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(colors.muted_foreground)
                    .child(title.clone()),
            )
            .child(
                div()
                    .text_size(px(10.5))
                    .text_color(colors.muted_foreground)
                    .child(count.to_string()),
            )
            .into_any_element(),
        _ => {
            let (icon, icon_color, title, subtitle, trailing_mono, badge, is_selected) = match row {
                CompareSelectRow::AutoParent {
                    parent_short,
                    selected,
                } => (
                    AssetIconName::GitCommitHorizontal,
                    colors.info,
                    SharedString::from(t!("diff.compare_auto_parent").to_string()),
                    None,
                    parent_short.clone(),
                    None,
                    *selected,
                ),
                CompareSelectRow::WorkingTree {
                    change_count,
                    selected,
                } => (
                    AssetIconName::FileDiff,
                    colors.success,
                    SharedString::from(t!("diff.context_working_tree").to_string()),
                    Some(SharedString::from(
                        t!("diff.compare_working_tree_desc").to_string(),
                    )),
                    None,
                    (*change_count > 0).then(|| SharedString::from(change_count.to_string())),
                    *selected,
                ),
                CompareSelectRow::Head {
                    branch,
                    short_oid,
                    selected,
                    ..
                } => (
                    AssetIconName::GitBranch,
                    colors.primary,
                    if branch.is_empty() {
                        SharedString::from("HEAD")
                    } else {
                        SharedString::from(format!("HEAD ({branch})"))
                    },
                    None,
                    Some(short_oid.clone()),
                    None,
                    *selected,
                ),
                CompareSelectRow::Branch {
                    name,
                    short_oid,
                    is_current,
                    is_remote,
                    selected,
                    ..
                } => (
                    if *is_remote {
                        AssetIconName::Cloud
                    } else {
                        AssetIconName::GitBranch
                    },
                    if *is_current {
                        colors.primary
                    } else {
                        colors.muted_foreground
                    },
                    name.clone(),
                    None,
                    Some(short_oid.clone()),
                    (*is_current).then(|| SharedString::from("HEAD")),
                    *selected,
                ),
                CompareSelectRow::Tag {
                    name,
                    short_oid,
                    selected,
                    ..
                } => (
                    AssetIconName::Tag,
                    colors.warning,
                    name.clone(),
                    None,
                    Some(short_oid.clone()),
                    None,
                    *selected,
                ),
                CompareSelectRow::Commit {
                    short_oid,
                    subject,
                    author,
                    primary_ref,
                    selected,
                    ..
                } => (
                    AssetIconName::GitCommitHorizontal,
                    colors.muted_foreground,
                    subject.clone(),
                    Some(author.clone()),
                    Some(short_oid.clone()),
                    primary_ref.clone(),
                    *selected,
                ),
                CompareSelectRow::SectionHeader { .. } => unreachable!(),
            };

            let row_clone = row.clone();
            let bg = if is_highlighted {
                colors.list_hover
            } else if is_selected {
                colors.list_active.opacity(0.65)
            } else {
                gpui_kit::transparent_black()
            };

            div()
                .id(ElementId::Name(
                    format!("detached-compare-row-{idx}").into(),
                ))
                .h(px(DROPDOWN_ROW_HEIGHT_PX))
                .w_full()
                .px_3()
                .bg(bg)
                .hover(|s| s.bg(colors.list_hover))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_2()
                .on_click(move |_, window, cx| {
                    app_entity.update(cx, |app, cx| {
                        app.apply_compare_select_row(side, row_clone.clone(), window, cx);
                    });
                })
                .child(
                    Icon::new(icon)
                        .size(px(13.0))
                        .flex_shrink_0()
                        .text_color(icon_color),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            div()
                                .min_w_0()
                                .text_xs()
                                .font_weight(if is_selected {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(colors.foreground)
                                .truncate()
                                .child(title),
                        )
                        .when_some(badge, |el, b| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .px_1()
                                    .py(px(0.5))
                                    .rounded_xs()
                                    .bg(colors.primary.opacity(0.14))
                                    .text_size(px(10.0))
                                    .text_color(colors.primary)
                                    .child(b),
                            )
                        })
                        .when_some(subtitle, |el, sub| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .max_w(rems(8.0))
                                    .text_size(px(11.0))
                                    .text_color(colors.muted_foreground)
                                    .truncate()
                                    .child(sub),
                            )
                        }),
                )
                .when_some(trailing_mono, |el, sha| {
                    el.child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11.0))
                            .font_family(mono_font)
                            .text_color(colors.muted_foreground)
                            .child(sha),
                    )
                })
                .when(is_selected, |el| {
                    el.child(
                        Icon::new(AssetIconName::Check)
                            .size(px(12.0))
                            .flex_shrink_0()
                            .text_color(colors.primary),
                    )
                })
                .into_any_element()
        }
    }
}
