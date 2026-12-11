use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_git_core::{DiffImageFormat, ImageDiff, ImageDiffSide, SubmoduleDiff};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{
    Diff, DiffDecoration, DiffLinePosition, DiffMode, DiffSpanHighlight, DiffState,
    DiffTextPosition,
};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClickEvent, Entity, Image, ImageFormat, ObjectFit, SharedString, Window, div,
    img, px,
};

pub(crate) struct DiffViewerProps {
    pub(crate) selected_path: Option<PathBuf>,
    pub(crate) has_diff: bool,
    pub(crate) error: Option<String>,
    pub(crate) is_worktree: bool,
    pub(crate) has_change: bool,
    pub(crate) change_is_staged: bool,
    pub(crate) added: u32,
    pub(crate) removed: u32,
    pub(crate) diff_state: Entity<DiffState>,
    pub(crate) busy: bool,
    pub(crate) viewed: bool,
    pub(crate) submodule: Option<SubmoduleDiff>,
    pub(crate) submodule_exists: bool,
    pub(crate) image: Option<ImageDiff>,
    pub(crate) markdown_preview: Option<Arc<String>>,
    pub(crate) markdown_before: Option<Arc<String>>,
    pub(crate) patch: Option<String>,
    pub(crate) markdown_preview_active: bool,
    pub(crate) visual_mode_active: bool,
    pub(crate) full_context: bool,
    pub(crate) char_inline: bool,
    pub(crate) search_open: bool,
    pub(crate) span_highlights: Vec<DiffSpanHighlight>,
    pub(crate) decorations: Vec<DiffDecoration>,
    pub(crate) search_overlay: Option<AnyElement>,
}

pub(crate) type DiffModeCallback = Rc<dyn Fn(Entity<DiffState>, DiffMode, &mut Window, &mut App)>;
pub(crate) type DiffStateCallback = Rc<dyn Fn(Entity<DiffState>, &mut Window, &mut App)>;
pub(crate) type DiffClickCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
pub(crate) type DiffPatchCallback = Rc<dyn Fn(String, &mut Window, &mut App)>;
pub(crate) type DiffSubmoduleCallback = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;
pub(crate) type DiffTextHoverCallback = Rc<dyn Fn(&DiffTextPosition, &mut Window, &mut App)>;
pub(crate) type DiffLineClickCallback = Rc<dyn Fn(&DiffLinePosition, &mut Window, &mut App)>;

pub(crate) struct DiffViewerCallbacks {
    pub(crate) on_set_mode: DiffModeCallback,
    pub(crate) on_toggle_markdown_preview: DiffClickCallback,
    pub(crate) on_toggle_visual_mode: DiffClickCallback,
    pub(crate) on_toggle_full_context: DiffStateCallback,
    pub(crate) on_toggle_inline_unit: DiffStateCallback,
    pub(crate) on_toggle_search: DiffClickCallback,
    pub(crate) on_text_hover: DiffTextHoverCallback,
    pub(crate) on_line_click: DiffLineClickCallback,
    pub(crate) on_copy_patch: DiffPatchCallback,
    pub(crate) on_enter_submodule: DiffSubmoduleCallback,
    pub(crate) on_toggle_viewed: DiffClickCallback,
    pub(crate) on_stage_selected: DiffClickCallback,
    pub(crate) on_close: DiffClickCallback,
}

pub(crate) fn render_diff(
    props: DiffViewerProps,
    callbacks: DiffViewerCallbacks,
    cx: &App,
) -> impl IntoElement {
    let DiffViewerProps {
        selected_path,
        has_diff,
        error,
        is_worktree,
        has_change,
        change_is_staged,
        added,
        removed,
        diff_state,
        busy,
        viewed,
        submodule,
        submodule_exists,
        image,
        markdown_preview,
        markdown_before,
        patch,
        markdown_preview_active,
        visual_mode_active,
        full_context,
        char_inline,
        search_open,
        span_highlights,
        decorations,
        search_overlay,
    } = props;
    let mode = diff_state.read(cx).mode();
    let colors = cx.theme().colors;

    let path_label = selected_path
        .as_ref()
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| crate::t!("diff.no_file_selected").to_string());
    let action_id = selected_path
        .as_ref()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_default();

    let has_markdown = markdown_preview.is_some() || markdown_before.is_some();
    let has_image = image.is_some();
    let is_submodule = submodule.is_some();
    let showing_markdown_preview = has_diff && has_markdown && markdown_preview_active;
    let showing_image_visual = has_diff && has_image && visual_mode_active;
    let showing_text_diff = has_diff && !is_submodule && !showing_markdown_preview && !showing_image_visual;

    let content: AnyElement = if let Some(sub) = submodule {
        render_submodule_diff(
            selected_path.as_deref(),
            &sub,
            submodule_exists,
            callbacks.on_enter_submodule.clone(),
            colors,
        )
    } else if showing_image_visual {
        if let Some(image_diff) = image {
            render_image_diff(&image_diff, colors)
        } else {
            div().into_any_element()
        }
    } else if showing_markdown_preview {
        render_markdown_preview(markdown_before.as_ref(), markdown_preview.as_ref(), colors)
    } else if has_diff {
        let show_file_headers = diff_state.read(cx).files().len() > 1;
        let on_text_hover = callbacks.on_text_hover.clone();
        let on_line_click = callbacks.on_line_click.clone();
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                Diff::new(&diff_state)
                    .size_full()
                    .header_visible(show_file_headers)
                    .span_highlights(span_highlights)
                    .decorations(decorations)
                    .on_text_hover(move |pos, _, window, cx| {
                        if let Some(pos) = pos {
                            on_text_hover(pos, window, cx);
                        }
                    })
                    .on_line_click(move |pos, _, window, cx| {
                        on_line_click(pos, window, cx);
                    }),
            )
            .children(search_overlay)
            .into_any_element()
    } else if selected_path.is_some()
        && let Some(error) = error
    {
        div()
            .debug_selector(|| "diff-error".into())
            .flex_1()
            .p_6()
            .text_sm()
            .text_color(colors.danger)
            .child(crate::t!("diff.load_failed", error = error).to_string())
            .into_any_element()
    } else if selected_path.is_some() {
        div()
            .flex_1()
            .p_6()
            .text_sm()
            .text_color(colors.muted_foreground)
            .child(crate::t!("diff.loading").to_string())
            .into_any_element()
    } else {
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(colors.muted_foreground)
            .child(crate::t!("diff.select_file_hint").to_string())
            .into_any_element()
    };

    div()
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(colors.background)
        .text_color(colors.foreground)
        .flex()
        .flex_col()
        .debug_selector(|| "diff-view".into())
        .child(
            div()
                .h_11()
                .flex_shrink_0()
                .px_3()
                .flex()
                .items_center()
                .gap_2()
                .border_b_1()
                .border_color(colors.border)
                .bg(colors.sidebar)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .child(path_label),
                )
                .when(has_diff && has_image, |toolbar| {
                    let on_toggle_visual = callbacks.on_toggle_visual_mode.clone();
                    toolbar.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("diff-image-visual")
                                    .label(crate::t!("diff.visual").to_string())
                                    .when(visual_mode_active, |b| b.secondary())
                                    .when(!visual_mode_active, |b| b.ghost())
                                    .toggled(visual_mode_active)
                                    .on_click({
                                        let on_toggle = on_toggle_visual.clone();
                                        move |event, window, cx| {
                                            if !visual_mode_active {
                                                on_toggle(event, window, cx);
                                            }
                                        }
                                    }),
                            )
                            .child(
                                Button::new("diff-image-patch")
                                    .label(crate::t!("diff.patch").to_string())
                                    .when(!visual_mode_active, |b| b.secondary())
                                    .when(visual_mode_active, |b| b.ghost())
                                    .toggled(!visual_mode_active)
                                    .on_click(move |event, window, cx| {
                                        if visual_mode_active {
                                            on_toggle_visual(event, window, cx);
                                        }
                                    }),
                            ),
                    )
                })
                .when(has_diff && has_markdown, |toolbar| {
                    let on_toggle_md = callbacks.on_toggle_markdown_preview.clone();
                    toolbar.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("diff-markdown-diff")
                                    .label(crate::t!("diff.diff").to_string())
                                    .when(!markdown_preview_active, |b| b.secondary())
                                    .when(markdown_preview_active, |b| b.ghost())
                                    .toggled(!markdown_preview_active)
                                    .on_click({
                                        let on_toggle = on_toggle_md.clone();
                                        move |event, window, cx| {
                                            if markdown_preview_active {
                                                on_toggle(event, window, cx);
                                            }
                                        }
                                    }),
                            )
                            .child(
                                Button::new("diff-markdown-preview")
                                    .label(crate::t!("diff.preview").to_string())
                                    .when(markdown_preview_active, |b| b.secondary())
                                    .when(!markdown_preview_active, |b| b.ghost())
                                    .toggled(markdown_preview_active)
                                    .debug_selector(|| "diff-markdown-preview-btn".into())
                                    .on_click(move |event, window, cx| {
                                        if !markdown_preview_active {
                                            on_toggle_md(event, window, cx);
                                        }
                                    }),
                            ),
                    )
                })
                .when(has_diff, |toolbar| {
                    let on_set_mode_split = callbacks.on_set_mode.clone();
                    let on_set_mode_unified = callbacks.on_set_mode.clone();
                    let on_toggle_full_context = callbacks.on_toggle_full_context.clone();
                    let on_toggle_inline_unit = callbacks.on_toggle_inline_unit.clone();
                    let on_toggle_search = callbacks.on_toggle_search.clone();
                    let on_copy_patch = callbacks.on_copy_patch.clone();
                    toolbar
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(div().text_color(colors.success).child(format!("+{added}")))
                                .child(
                                    div().text_color(colors.danger).child(format!("−{removed}")),
                                ),
                        )
                        .when(showing_text_diff, |toolbar| {
                            toolbar
                                .child(
                                    Button::new("diff-toggle-search")
                                        .icon(Icon::new(AssetIconName::Search))
                                        .when(search_open, |b| b.secondary())
                                        .when(!search_open, |b| b.ghost())
                                        .toggled(search_open)
                                        .tooltip(crate::t!("diff.search").to_string())
                                        .accessibility_label(crate::t!("diff.search").to_string())
                                        .debug_selector(|| "diff-toggle-search".into())
                                        .on_click(move |event, window, cx| {
                                            on_toggle_search(event, window, cx);
                                        }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            Button::new("diff-previous-change")
                                                .icon(Icon::new(AssetIconName::ArrowUp))
                                                            .ghost()
                                                .tooltip(crate::t!("diff.previous_change").to_string())
                                                .accessibility_label(
                                                    crate::t!("diff.previous_change").to_string(),
                                                )
                                                .debug_selector(|| "diff-previous-change".into())
                                                .on_click({
                                                    let state = diff_state.clone();
                                                    move |_: &ClickEvent, _, cx| {
                                                        state.update(cx, |state, cx| {
                                                            state.previous_change(cx)
                                                        });
                                                    }
                                                }),
                                        )
                                        .child(
                                            Button::new("diff-next-change")
                                                .icon(Icon::new(AssetIconName::ArrowDown))
                                                            .ghost()
                                                .tooltip(crate::t!("diff.next_change").to_string())
                                                .accessibility_label(
                                                    crate::t!("diff.next_change").to_string(),
                                                )
                                                .debug_selector(|| "diff-next-change".into())
                                                .on_click({
                                                    let state = diff_state.clone();
                                                    move |_: &ClickEvent, _, cx| {
                                                        state.update(cx, |state, cx| {
                                                            state.next_change(cx)
                                                        });
                                                    }
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            Button::new("diff-toggle-context")
                                                .icon(Icon::new(AssetIconName::ChevronsUpDown))
                                                            .when(full_context, |b| b.secondary())
                                                .when(!full_context, |b| b.ghost())
                                                .toggled(full_context)
                                                .tooltip(if full_context {
                                                    crate::t!("diff.collapse_context").to_string()
                                                } else {
                                                    crate::t!("diff.expand_context").to_string()
                                                })
                                                .debug_selector(|| "diff-toggle-context".into())
                                                .on_click({
                                                    let state = diff_state.clone();
                                                    move |_: &ClickEvent, window, cx| {
                                                        on_toggle_full_context(
                                                            state.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    }
                                                }),
                                        )
                                        .child(
                                            Button::new("diff-toggle-inline-unit")
                                                .label(if char_inline { "Aa" } else { "W" })
                                                            .when(char_inline, |b| b.secondary())
                                                .when(!char_inline, |b| b.ghost())
                                                .toggled(char_inline)
                                                .tooltip(if char_inline {
                                                    crate::t!("diff.inline_word").to_string()
                                                } else {
                                                    crate::t!("diff.inline_char").to_string()
                                                })
                                                .debug_selector(|| "diff-toggle-inline-unit".into())
                                                .on_click({
                                                    let state = diff_state.clone();
                                                    move |_: &ClickEvent, window, cx| {
                                                        on_toggle_inline_unit(
                                                            state.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    }
                                                }),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            Button::new("diff-mode-split")
                                                .icon(Icon::new(AssetIconName::Columns2))
                                                            .when(mode == DiffMode::Split, |button| {
                                                    button.secondary()
                                                })
                                                .when(mode != DiffMode::Split, |button| {
                                                    button.ghost()
                                                })
                                                .toggled(mode == DiffMode::Split)
                                                .tooltip(crate::t!("diff.mode_split").to_string())
                                                .accessibility_label(
                                                    crate::t!("diff.mode_split").to_string(),
                                                )
                                                .debug_selector(|| "diff-mode-split".into())
                                                .on_click({
                                                    let state = diff_state.clone();
                                                    move |_: &ClickEvent, window, cx| {
                                                        on_set_mode_split(
                                                            state.clone(),
                                                            DiffMode::Split,
                                                            window,
                                                            cx,
                                                        );
                                                    }
                                                }),
                                        )
                                        .child(
                                            Button::new("diff-mode-unified")
                                                .icon(Icon::new(AssetIconName::Rows3))
                                                            .when(mode == DiffMode::Unified, |button| {
                                                    button.secondary()
                                                })
                                                .when(mode != DiffMode::Unified, |button| {
                                                    button.ghost()
                                                })
                                                .toggled(mode == DiffMode::Unified)
                                                .tooltip(crate::t!("diff.mode_unified").to_string())
                                                .accessibility_label(
                                                    crate::t!("diff.mode_unified").to_string(),
                                                )
                                                .debug_selector(|| "diff-mode-unified".into())
                                                .on_click({
                                                    let state = diff_state.clone();
                                                    move |_: &ClickEvent, window, cx| {
                                                        on_set_mode_unified(
                                                            state.clone(),
                                                            DiffMode::Unified,
                                                            window,
                                                            cx,
                                                        );
                                                    }
                                                }),
                                        ),
                                )
                        })
                        .when_some(patch.clone(), |toolbar, patch| {
                            toolbar.child(
                                Button::new("diff-copy-patch")
                                    .icon(Icon::new(AssetIconName::Copy))
                                    .ghost()
                                    .tooltip(crate::t!("diff.copy_patch").to_string())
                                    .accessibility_label(crate::t!("diff.copy_patch").to_string())
                                    .debug_selector(|| "diff-copy-patch".into())
                                    .on_click(move |_: &ClickEvent, window, cx| {
                                        on_copy_patch(patch.clone(), window, cx);
                                    }),
                            )
                        })
                })
                .when(
                    is_worktree && selected_path.is_some() && has_change,
                    |toolbar| {
                        let on_toggle_viewed = callbacks.on_toggle_viewed.clone();
                        let on_stage_selected = callbacks.on_stage_selected.clone();
                        toolbar
                            .child(
                                Button::new(format!("toggle-viewed:{action_id}"))
                                    .label(if viewed {
                                        crate::t!("diff.reviewed").to_string()
                                    } else {
                                        crate::t!("diff.mark_reviewed").to_string()
                                    })
                                    .ghost()
                                    .disabled(busy)
                                    .on_click(move |event, window, cx| {
                                        on_toggle_viewed(event, window, cx)
                                    }),
                            )
                            .child(
                                Button::new(format!("stage:{action_id}"))
                                    .label(if change_is_staged {
                                        crate::t!("diff.unstage").to_string()
                                    } else {
                                        crate::t!("diff.stage").to_string()
                                    })
                                    .primary()
                                    .disabled(busy || !has_change)
                                    .on_click(move |event, window, cx| {
                                        on_stage_selected(event, window, cx)
                                    }),
                            )
                    },
                )
                .child(
                    Button::new("diff-close")
                        .icon(Icon::new(AssetIconName::X))
                        .ghost()
                        .tooltip(crate::t!("diff.close").to_string())
                        .accessibility_label(crate::t!("diff.close").to_string())
                        .debug_selector(|| "diff-close".into())
                        .on_click({
                            let on_close = callbacks.on_close.clone();
                            move |event, window, cx| on_close(event, window, cx)
                        }),
                ),
        )
        .child(content)
}

fn render_submodule_diff(
    path: Option<&Path>,
    sub: &SubmoduleDiff,
    submodule_exists: bool,
    on_enter_submodule: DiffSubmoduleCallback,
    colors: ThemeColor,
) -> AnyElement {
    let path_buf = path.map(Path::to_path_buf);
    let side_card = |selector: &'static str,
                     label: String,
                     oid: Option<&str>,
                     accent: gpui_kit::Hsla,
                     dirty: bool| {
        div()
            .debug_selector(move || selector.into())
            .flex_1()
            .min_w_0()
            .p_4()
            .rounded_md()
            .border_1()
            .border_color(accent.opacity(0.45))
            .bg(colors.sidebar)
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(accent)
                            .child(label),
                    )
                    .when(dirty, |row| {
                        row.child(
                            Tag::new()
                                .text_color(colors.warning)
                                .child(crate::t!("diff.submodule_dirty").to_string()),
                        )
                    }),
            )
            .child(match oid {
                Some(oid) => div()
                    .p_2()
                    .rounded_sm()
                    .bg(colors.background)
                    .border_1()
                    .border_color(colors.border)
                    .font_family("ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace")
                    .text_color(accent)
                    .child(oid.to_owned())
                    .into_any_element(),
                None => div()
                    .p_2()
                    .rounded_sm()
                    .bg(colors.background)
                    .border_1()
                    .border_color(colors.border)
                    .text_color(colors.muted_foreground)
                    .child(crate::t!("diff.not_present").to_string())
                    .into_any_element(),
            })
    };

    div()
        .debug_selector(|| "diff-submodule-view".into())
        .flex_1()
        .min_h_0()
        .p_6()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(crate::t!("diff.submodule_title").to_string()),
                )
                .when(submodule_exists, |row| {
                    if let Some(path_buf) = path_buf {
                        row.child(
                            Button::new("diff-open-submodule")
                                .label(crate::t!("diff.submodule_open").to_string())
                                .secondary()
                                .on_click(move |_, window, cx| {
                                    on_enter_submodule(path_buf.clone(), window, cx);
                                }),
                        )
                    } else {
                        row
                    }
                }),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .gap_4()
                .min_w_0()
                .child(side_card(
                    "diff-submodule-before",
                    crate::t!("diff.submodule_before").to_string(),
                    sub.before_oid.as_deref(),
                    colors.danger,
                    false,
                ))
                .child(side_card(
                    "diff-submodule-after",
                    crate::t!("diff.submodule_after").to_string(),
                    sub.after_oid.as_deref(),
                    colors.success,
                    sub.dirty,
                )),
        )
        .into_any_element()
}

fn render_image_diff(image: &ImageDiff, colors: ThemeColor) -> AnyElement {
    let side_card = |selector: &'static str,
                     label: String,
                     side: Option<&ImageDiffSide>,
                     empty_label: String,
                     accent: gpui_kit::Hsla| {
        div()
            .debug_selector(move || selector.into())
            .flex_1()
            .min_w_0()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(accent.opacity(0.45))
            .bg(colors.sidebar)
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(accent)
                            .child(label),
                    )
                    .when_some(side, |row, side| {
                        row.child(
                            div()
                                .text_color(colors.muted_foreground)
                                .child(format_bytes(side.size_bytes)),
                        )
                    }),
            )
            .child(match side.and_then(to_gpui_image) {
                Some(gpui_img) => div()
                    .w_full()
                    .min_h(px(160.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        img(gpui_img)
                            .max_w_full()
                            .max_h(px(440.0))
                            .object_fit(ObjectFit::Contain),
                    )
                    .into_any_element(),
                None => div()
                    .min_h(px(160.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(colors.muted_foreground)
                    .child(empty_label)
                    .into_any_element(),
            })
    };

    div()
        .debug_selector(|| "diff-image-view".into())
        .flex_1()
        .min_h_0()
        .overflow_y_scrollbar()
        .p_4()
        .flex()
        .flex_row()
        .gap_4()
        .child(side_card(
            "diff-image-before",
            crate::t!("diff.image_before").to_string(),
            image.before.as_ref(),
            crate::t!("diff.not_present").to_string(),
            colors.danger,
        ))
        .child(side_card(
            "diff-image-after",
            crate::t!("diff.image_after").to_string(),
            image.after.as_ref(),
            crate::t!("diff.image_deleted").to_string(),
            colors.success,
        ))
        .into_any_element()
}

struct CachedSharedMarkdown {
    ptr: usize,
    len: usize,
    shared: SharedString,
}

thread_local! {
    static MARKDOWN_SHARED_CACHE: RefCell<Vec<CachedSharedMarkdown>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn cached_shared_markdown(text: &Arc<String>) -> SharedString {
    let ptr = Arc::as_ptr(text) as usize;
    let len = text.len();
    MARKDOWN_SHARED_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(entry) = cache.iter().find(|e| e.ptr == ptr && e.len == len) {
            return entry.shared.clone();
        }
        let shared = SharedString::from(text.as_ref().clone());
        if cache.len() >= 4 {
            cache.remove(0);
        }
        cache.push(CachedSharedMarkdown {
            ptr,
            len,
            shared: shared.clone(),
        });
        shared
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MarkdownDiffRow {
    Unchanged(SharedString),
    Removed(SharedString),
    Added(SharedString),
    Modified {
        before: SharedString,
        after: SharedString,
    },
}

fn split_markdown_blocks(source: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current = String::new();
    let mut fence: Option<(char, usize)> = None;

    let flush = |blocks: &mut Vec<String>, current: &mut String| {
        let trimmed = current.trim();
        if !trimmed.is_empty() {
            blocks.push(trimmed.to_owned());
        }
        current.clear();
    };

    for raw_line in source.lines() {
        let trimmed_start = raw_line.trim_start();
        if let Some((ch, min_len)) = fence {
            current.push_str(raw_line);
            current.push('\n');
            let count = trimmed_start.chars().take_while(|&c| c == ch).count();
            if count >= min_len && trimmed_start[count..].trim().is_empty() {
                fence = None;
                flush(&mut blocks, &mut current);
            }
            continue;
        }

        let first = trimmed_start.chars().next();
        if matches!(first, Some('`' | '~')) {
            let ch = first.unwrap();
            let count = trimmed_start.chars().take_while(|&c| c == ch).count();
            if count >= 3 {
                flush(&mut blocks, &mut current);
                fence = Some((ch, count));
                current.push_str(raw_line);
                current.push('\n');
                continue;
            }
        }

        if raw_line.trim().is_empty() {
            flush(&mut blocks, &mut current);
            continue;
        }

        if trimmed_start.starts_with('#')
            && trimmed_start
                .trim_start_matches('#')
                .starts_with(|c: char| c.is_whitespace())
        {
            flush(&mut blocks, &mut current);
            blocks.push(raw_line.trim().to_owned());
            continue;
        }

        current.push_str(raw_line);
        current.push('\n');
    }
    flush(&mut blocks, &mut current);
    blocks
}

fn coalesce_unchanged_rows(rows: Vec<MarkdownDiffRow>) -> Vec<MarkdownDiffRow> {
    let mut merged: Vec<MarkdownDiffRow> = Vec::with_capacity(rows.len());
    let mut pending_unchanged: Vec<String> = Vec::new();

    let flush_unchanged = |merged: &mut Vec<MarkdownDiffRow>, pending: &mut Vec<String>| {
        if !pending.is_empty() {
            merged.push(MarkdownDiffRow::Unchanged(SharedString::from(
                pending.join("\n\n"),
            )));
            pending.clear();
        }
    };

    for row in rows {
        match row {
            MarkdownDiffRow::Unchanged(text) => pending_unchanged.push(text.to_string()),
            other => {
                flush_unchanged(&mut merged, &mut pending_unchanged);
                merged.push(other);
            }
        }
    }
    flush_unchanged(&mut merged, &mut pending_unchanged);
    merged
}

fn align_markdown_blocks(before: Option<&str>, after: Option<&str>) -> Vec<MarkdownDiffRow> {
    let before_trimmed = before.map(str::trim).filter(|s| !s.is_empty());
    let after_trimmed = after.map(str::trim).filter(|s| !s.is_empty());

    match (before_trimmed, after_trimmed) {
        (None, None) => return Vec::new(),
        (None, Some(after_text)) => {
            return vec![MarkdownDiffRow::Added(SharedString::from(
                after_text.to_owned(),
            ))];
        }
        (Some(before_text), None) => {
            return vec![MarkdownDiffRow::Removed(SharedString::from(
                before_text.to_owned(),
            ))];
        }
        (Some(b), Some(a)) if b == a => {
            return vec![MarkdownDiffRow::Unchanged(SharedString::from(a.to_owned()))];
        }
        _ => {}
    }

    let before_blocks = before.map(split_markdown_blocks).unwrap_or_default();
    let after_blocks = after.map(split_markdown_blocks).unwrap_or_default();

    let n = before_blocks.len();
    let m = after_blocks.len();
    if n.saturating_mul(m) > 250_000 {
        let len = n.max(m);
        let mut rows = Vec::with_capacity(len);
        for i in 0..len {
            match (before_blocks.get(i), after_blocks.get(i)) {
                (Some(b), Some(a)) if b == a => {
                    rows.push(MarkdownDiffRow::Unchanged(SharedString::from(b.clone())));
                }
                (Some(b), Some(a)) => rows.push(MarkdownDiffRow::Modified {
                    before: SharedString::from(b.clone()),
                    after: SharedString::from(a.clone()),
                }),
                (Some(b), None) => {
                    rows.push(MarkdownDiffRow::Removed(SharedString::from(b.clone())));
                }
                (None, Some(a)) => {
                    rows.push(MarkdownDiffRow::Added(SharedString::from(a.clone())));
                }
                (None, None) => {}
            }
        }
        return coalesce_unchanged_rows(rows);
    }

    let mut dp = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if before_blocks[i] == after_blocks[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }

    let mut rows = Vec::new();
    let mut pending_removed: Vec<String> = Vec::new();
    let mut pending_added: Vec<String> = Vec::new();

    let flush_pending = |rows: &mut Vec<MarkdownDiffRow>,
                         removed: &mut Vec<String>,
                         added: &mut Vec<String>| {
        let pairs = removed.len().min(added.len());
        let mut rem_iter = removed.drain(..);
        let mut add_iter = added.drain(..);
        for _ in 0..pairs {
            rows.push(MarkdownDiffRow::Modified {
                before: SharedString::from(rem_iter.next().unwrap()),
                after: SharedString::from(add_iter.next().unwrap()),
            });
        }
        for b in rem_iter {
            rows.push(MarkdownDiffRow::Removed(SharedString::from(b)));
        }
        for a in add_iter {
            rows.push(MarkdownDiffRow::Added(SharedString::from(a)));
        }
    };

    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        if i < n && j < m && before_blocks[i] == after_blocks[j] {
            flush_pending(&mut rows, &mut pending_removed, &mut pending_added);
            rows.push(MarkdownDiffRow::Unchanged(SharedString::from(
                before_blocks[i].clone(),
            )));
            i += 1;
            j += 1;
        } else if i < n && (j == m || dp[i + 1][j] >= dp[i][j + 1]) {
            pending_removed.push(before_blocks[i].clone());
            i += 1;
        } else {
            pending_added.push(after_blocks[j].clone());
            j += 1;
        }
    }
    flush_pending(&mut rows, &mut pending_removed, &mut pending_added);
    coalesce_unchanged_rows(rows)
}

struct CachedMarkdownDiff {
    before_ptr: usize,
    before_len: usize,
    after_ptr: usize,
    after_len: usize,
    rows: Arc<Vec<MarkdownDiffRow>>,
}

thread_local! {
    static MARKDOWN_DIFF_CACHE: RefCell<Option<CachedMarkdownDiff>> = const { RefCell::new(None) };
}

fn cached_markdown_diff_rows(
    before: Option<&Arc<String>>,
    after: Option<&Arc<String>>,
) -> Arc<Vec<MarkdownDiffRow>> {
    let before_ptr = before.map_or(0, |s| Arc::as_ptr(s) as usize);
    let before_len = before.map_or(0, |s| s.len());
    let after_ptr = after.map_or(0, |s| Arc::as_ptr(s) as usize);
    let after_len = after.map_or(0, |s| s.len());

    MARKDOWN_DIFF_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(entry) = cache.as_ref()
            && entry.before_ptr == before_ptr
            && entry.before_len == before_len
            && entry.after_ptr == after_ptr
            && entry.after_len == after_len
        {
            return Arc::clone(&entry.rows);
        }
        let rows = Arc::new(align_markdown_blocks(
            before.map(|s| s.as_str()),
            after.map(|s| s.as_str()),
        ));
        *cache = Some(CachedMarkdownDiff {
            before_ptr,
            before_len,
            after_ptr,
            after_len,
            rows: Arc::clone(&rows),
        });
        rows
    })
}

fn render_markdown_preview(
    before: Option<&Arc<String>>,
    after: Option<&Arc<String>>,
    colors: ThemeColor,
) -> AnyElement {
    let rows = cached_markdown_diff_rows(before, after);
    let removed_bg = colors.danger.opacity(0.10);
    let added_bg = colors.success.opacity(0.10);
    let empty_bg = colors.muted.opacity(0.28);

    let render_cell = |id: (&'static str, usize),
                       block: Option<SharedString>,
                       bg: Option<gpui_kit::Hsla>,
                       accent_bar: Option<gpui_kit::Hsla>| {
        let mut cell = div().flex_1().min_w_0().flex().flex_row();
        if let Some(bg) = bg {
            cell = cell.bg(bg);
        }
        if let Some(accent) = accent_bar {
            cell = cell.child(div().w(px(3.0)).flex_shrink_0().bg(accent));
        }
        match block {
            Some(markdown) => cell
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .px_3()
                        .py_2()
                        .child(TextView::markdown(id, markdown).selectable(true)),
                )
                .into_any_element(),
            None => cell
                .bg(empty_bg)
                .child(div().flex_1().min_h(px(24.0)))
                .into_any_element(),
        }
    };

    div()
        .debug_selector(|| "diff-markdown-preview".into())
        .flex_1()
        .min_h_0()
        .min_w_0()
        .flex()
        .flex_col()
        .bg(colors.background)
        .child(if rows.is_empty() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .text_color(colors.muted_foreground)
                .child(crate::t!("diff.not_present").to_string())
                .into_any_element()
        } else {
            div()
                .debug_selector(|| "diff-markdown-synced-scroll".into())
                .flex_1()
                .min_h_0()
                .min_w_0()
                .flex()
                .flex_col()
                .overflow_y_scrollbar()
                .children(rows.iter().enumerate().map(|(ix, row)| {
                    let (left, right) = match row {
                        MarkdownDiffRow::Unchanged(text) => (
                            render_cell(("diff-md-l", ix), Some(text.clone()), None, None),
                            render_cell(("diff-md-r", ix), Some(text.clone()), None, None),
                        ),
                        MarkdownDiffRow::Removed(text) => (
                            render_cell(
                                ("diff-md-l", ix),
                                Some(text.clone()),
                                Some(removed_bg),
                                Some(colors.danger),
                            ),
                            render_cell(("diff-md-r", ix), None, None, None),
                        ),
                        MarkdownDiffRow::Added(text) => (
                            render_cell(("diff-md-l", ix), None, None, None),
                            render_cell(
                                ("diff-md-r", ix),
                                Some(text.clone()),
                                Some(added_bg),
                                Some(colors.success),
                            ),
                        ),
                        MarkdownDiffRow::Modified { before, after } => (
                            render_cell(
                                ("diff-md-l", ix),
                                Some(before.clone()),
                                Some(removed_bg),
                                Some(colors.danger),
                            ),
                            render_cell(
                                ("diff-md-r", ix),
                                Some(after.clone()),
                                Some(added_bg),
                                Some(colors.success),
                            ),
                        ),
                    };
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .when(ix == 0, |d| {
                                    d.debug_selector(|| "diff-markdown-before".into())
                                })
                                .child(left),
                        )
                        .child(div().w_px().flex_shrink_0().bg(colors.border))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .when(ix == 0, |d| {
                                    d.debug_selector(|| "diff-markdown-after".into())
                                })
                                .child(right),
                        )
                }))
                .into_any_element()
        })
        .into_any_element()
}

struct CachedGpuiImage {
    bytes_ptr: usize,
    bytes_len: usize,
    format: DiffImageFormat,
    image: Arc<Image>,
}

thread_local! {
    static IMAGE_CACHE: RefCell<Vec<CachedGpuiImage>> = const { RefCell::new(Vec::new()) };
}

fn to_gpui_image(side: &ImageDiffSide) -> Option<Arc<Image>> {
    let bytes_ptr = Arc::as_ptr(&side.bytes) as usize;
    let bytes_len = side.bytes.len();
    let format = side.format;

    IMAGE_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(entry) = cache
            .iter()
            .find(|e| e.bytes_ptr == bytes_ptr && e.bytes_len == bytes_len && e.format == format)
        {
            return Some(Arc::clone(&entry.image));
        }
        let gpui_format = match format {
            DiffImageFormat::Png => ImageFormat::Png,
            DiffImageFormat::Jpeg => ImageFormat::Jpeg,
            DiffImageFormat::Webp => ImageFormat::Webp,
            DiffImageFormat::Gif => ImageFormat::Gif,
            DiffImageFormat::Svg => ImageFormat::Svg,
            DiffImageFormat::Bmp => ImageFormat::Bmp,
            DiffImageFormat::Tiff => ImageFormat::Tiff,
            DiffImageFormat::Ico => ImageFormat::Ico,
        };
        let image = Arc::new(Image::from_bytes(gpui_format, side.bytes.as_ref().clone()));
        if cache.len() >= 4 {
            cache.remove(0);
        }
        cache.push(CachedGpuiImage {
            bytes_ptr,
            bytes_len,
            format,
            image: Arc::clone(&image),
        });
        Some(image)
    })
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::AppContext;
    use gpui_kit::component::diff::{DiffFile, DiffMode, DiffState};
    use std::path::Path;

    #[test]
    fn empty_file_additions_and_deletions_are_accepted_by_native_diff() {
        for (before, after) in [(None, Some(b"".as_slice())), (Some(b"".as_slice()), None)] {
            let diff = githunk_review_model::diff_engine::diff_blobs_with_presence(
                Path::new("empty.txt"),
                before,
                after,
            )
            .unwrap();
            let files = DiffFile::parse(&diff.patch).unwrap();
            assert_eq!(files.len(), 1);
            assert_eq!(files[0].path(), "empty.txt");
        }
    }

    #[test]
    fn generated_patch_is_accepted_by_native_diff() {
        let diff = githunk_git_core::diff_contents(
            Path::new("src/a b.rs"),
            b"one\ntwo\n",
            b"one\nthree\n",
        )
        .unwrap();
        let files = DiffFile::parse(&diff.patch).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path(), "src/a b.rs");
    }

    #[test]
    fn generated_binary_patch_is_accepted_by_native_diff() {
        let diff =
            githunk_git_core::diff_contents(Path::new("image.png"), b"abc", b"a\0c").unwrap();
        let files = DiffFile::parse(&diff.patch).unwrap();
        assert_eq!(files.len(), 1);
        assert!(files[0].is_binary());
    }

    #[gpui_kit::test]
    fn native_diff_state_switches_modes_without_replacing_files(cx: &mut gpui_kit::TestAppContext) {
        let diff =
            githunk_git_core::diff_contents(Path::new("a.rs"), b"before\n", b"after\n").unwrap();
        let files = DiffFile::parse(&diff.patch).unwrap();
        let state = cx.new(|cx| DiffState::new(files, cx));
        assert_eq!(cx.update(|cx| state.read(cx).mode()), DiffMode::Unified);

        state.update(cx, |state, cx| state.set_mode(DiffMode::Split, cx));
        assert_eq!(cx.update(|cx| state.read(cx).mode()), DiffMode::Split);
        assert_eq!(cx.update(|cx| state.read(cx).files().len()), 1);

        state.update(cx, |state, cx| state.set_mode(DiffMode::Unified, cx));
        assert_eq!(cx.update(|cx| state.read(cx).mode()), DiffMode::Unified);
        assert_eq!(cx.update(|cx| state.read(cx).files().len()), 1);
    }

    #[gpui_kit::test]
    fn resource_diffs_render_side_by_side_before_and_after_panes(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::prelude::*;
        use gpui_kit::{Context, Render, Window, div};

        enum ResourceFixture {
            Submodule,
            Image,
            Markdown,
        }

        struct Harness(ResourceFixture);

        impl Render for Harness {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                use super::ActiveTheme as _;
                let colors = cx.theme().colors;
                let body = match self.0 {
                    ResourceFixture::Submodule => super::render_submodule_diff(
                        Some(Path::new("vendor/lib")),
                        &super::SubmoduleDiff {
                            before_oid: Some("1111111".into()),
                            after_oid: Some("2222222".into()),
                            dirty: true,
                        },
                        true,
                        super::Rc::new(|_, _, _| {}),
                        colors,
                    ),
                    ResourceFixture::Image => super::render_image_diff(
                        &super::ImageDiff {
                            before: None,
                            after: None,
                        },
                        colors,
                    ),
                    ResourceFixture::Markdown => {
                        let before = super::Arc::new("# Old Title\n\nOld body".to_owned());
                        let after = super::Arc::new("# New Title\n\nNew body".to_owned());
                        super::render_markdown_preview(Some(&before), Some(&after), colors)
                    }
                };
                div().w(super::px(900.0)).h(super::px(500.0)).flex().child(body)
            }
        }

        cx.update(gpui_kit::init);
        for (fixture, before_sel, after_sel) in [
            (
                ResourceFixture::Submodule,
                "diff-submodule-before",
                "diff-submodule-after",
            ),
            (
                ResourceFixture::Image,
                "diff-image-before",
                "diff-image-after",
            ),
            (
                ResourceFixture::Markdown,
                "diff-markdown-before",
                "diff-markdown-after",
            ),
        ] {
            let (_, vcx) = cx.add_window_view(move |_, _| Harness(fixture));
            vcx.update(|window, cx| window.draw(cx).clear(cx));
            let before = vcx
                .debug_bounds(before_sel)
                .unwrap_or_else(|| panic!("missing {before_sel}"));
            let after = vcx
                .debug_bounds(after_sel)
                .unwrap_or_else(|| panic!("missing {after_sel}"));
            assert!(
                before.right() <= after.left() + super::px(1.0),
                "{before_sel} ({before:?}) must be to the left of {after_sel} ({after:?})"
            );
            assert!(
                (before.origin.y - after.origin.y).abs() <= super::px(1.0),
                "{before_sel} and {after_sel} must align horizontally"
            );
        }
    }
}
