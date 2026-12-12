use std::path::{Path, PathBuf};
use std::rc::Rc;

use githunk_file_tree::file_icon_for_path;
use githunk_git_core::{RepoFilePreview, RepoFilePreviewContent};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::diff::{
    Diff, DiffDecoration, DiffLinePosition, DiffLineRange, DiffSpanHighlight, DiffState,
    DiffTextPosition,
};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme, Icon, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, Entity, MouseButton, Window, div};

use crate::ui::diff_viewer::CodePointerCallbacks;
use crate::ui::image_viewer::{ImageViewCallbacks, ImageViewState, render_single_image_view};

pub(crate) struct FilePreviewProps<'a> {
    pub(crate) path: Option<&'a Path>,
    pub(crate) preview: Option<&'a RepoFilePreview>,
    pub(crate) error: Option<&'a str>,
    pub(crate) markdown_rendered: bool,
    pub(crate) diff_state: Entity<DiffState>,
    pub(crate) search_open: bool,
    pub(crate) span_highlights: Vec<DiffSpanHighlight>,
    pub(crate) decorations: Vec<DiffDecoration>,
    pub(crate) selected_range: Option<DiffLineRange>,
    pub(crate) search_overlays: Vec<AnyElement>,
    pub(crate) image_view: &'a ImageViewState,
    pub(crate) blame: Option<crate::ui::diff_viewer::BlameViewLayer>,
    pub(crate) file_history: Option<crate::ui::diff_viewer::FileHistoryViewLayer>,
}

pub(crate) type PreviewClickCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
pub(crate) type PreviewPathCallback = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;
pub(crate) type PreviewTextHoverCallback = Rc<dyn Fn(&DiffTextPosition, &mut Window, &mut App)>;
pub(crate) type PreviewLineClickCallback = Rc<dyn Fn(&DiffLinePosition, &mut Window, &mut App)>;

pub(crate) struct FilePreviewCallbacks {
    pub(crate) on_toggle_markdown_rendered: PreviewClickCallback,
    pub(crate) on_toggle_search: PreviewClickCallback,
    pub(crate) on_text_hover: PreviewTextHoverCallback,
    pub(crate) on_line_click: PreviewLineClickCallback,
    pub(crate) pointer: CodePointerCallbacks,
    pub(crate) on_copy_path: PreviewPathCallback,
    pub(crate) on_open_default: PreviewPathCallback,
    pub(crate) on_close: PreviewClickCallback,
    pub(crate) image_view: ImageViewCallbacks,
    pub(crate) on_request_redraw: Option<Rc<dyn Fn(&mut App)>>,
}

pub(crate) fn render_file_preview(
    props: FilePreviewProps<'_>,
    callbacks: FilePreviewCallbacks,
    cx: &App,
) -> impl IntoElement {
    let colors = cx.theme().colors;
    let path_buf = props.path.map(Path::to_path_buf);
    let path_label = props
        .path
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| crate::t!("diff.no_file_selected").to_string());
    let icon_spec = props.path.map(file_icon_for_path);

    let is_markdown = props.preview.is_some_and(|preview| {
        matches!(
            preview.content,
            RepoFilePreviewContent::Text {
                is_markdown: true,
                ..
            }
        )
    });
    let showing_text_source = props.preview.is_some_and(|preview| {
        matches!(
            preview.content,
            RepoFilePreviewContent::Text { is_markdown, .. }
                if !(is_markdown && props.markdown_rendered)
        )
    });
    let meta_label = props.preview.map(|preview| match &preview.content {
        RepoFilePreviewContent::Text { line_count, .. } => format!(
            "{} · {}",
            crate::t!("preview.lines", count = *line_count),
            format_bytes(preview.size_bytes),
        ),
        RepoFilePreviewContent::Image(side) => format_bytes(side.size_bytes),
        RepoFilePreviewContent::Binary { size_bytes }
        | RepoFilePreviewContent::TooLarge { size_bytes } => format_bytes(*size_bytes),
        RepoFilePreviewContent::Submodule { .. } => crate::t!("diff.submodule_title").to_string(),
        RepoFilePreviewContent::Missing => String::new(),
    });

    let body: AnyElement = if let Some(preview) = props.preview {
        match &preview.content {
            RepoFilePreviewContent::Text {
                text, is_markdown, ..
            } => {
                if *is_markdown && props.markdown_rendered {
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .bg(colors.background)
                        .child(crate::ui::diff_viewer::render_viewport_height_observer(
                            "file-preview-markdown",
                            callbacks.on_request_redraw.clone(),
                        ))
                        .child(
                            div()
                                .debug_selector(|| "file-preview-markdown".into())
                                .flex_1()
                                .min_h_0()
                                .min_w_0()
                                .overflow_y_scrollbar()
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .px_3()
                                        .py_2()
                                        .child(
                                            TextView::markdown(
                                                "file-preview-markdown-body",
                                                crate::ui::diff_viewer::cached_shared_markdown(
                                                    text,
                                                ),
                                            )
                                            .selectable(true),
                                        )
                                        .child(
                                            div()
                                                .h(crate::ui::diff_viewer::bottom_spacer_height_for(
                                                    "file-preview-markdown",
                                                ))
                                                .flex_shrink_0(),
                                        ),
                                ),
                        )
                        .into_any_element()
                } else if let Some(blame_layer) = props.blame.as_ref().filter(|b| b.enabled) {
                    crate::ui::diff_viewer::render_idea_blame_container(
                        props.path,
                        blame_layer,
                        None,
                        &props.span_highlights,
                        &props.decorations,
                        props.search_overlays,
                        callbacks.on_request_redraw.clone(),
                        colors,
                        cx,
                    )
                } else {
                    let on_text_hover = callbacks.on_text_hover.clone();
                    let on_line_click = callbacks.on_line_click.clone();
                    let pointer = callbacks.pointer.clone();
                    let on_line_hover = pointer.on_line_hover.clone();
                    let on_hover_exit = pointer.on_hover_exit.clone();
                    let on_mouse_down = pointer.on_mouse_down.clone();
                    let on_mouse_up = pointer.on_mouse_up.clone();
                    let on_mouse_up_out = pointer.on_mouse_up.clone();
                    let on_context_menu = pointer.on_context_menu.clone();
                    let mut diff_el = Diff::new(&props.diff_state)
                        .size_full()
                        .border_0()
                        .text_cursor(gpui_kit::CursorStyle::IBeam)
                        .header_visible(false)
                        .hunk_separator(gpui_kit::component::diff::DiffHunkSeparator::Simple)
                        .span_highlights(props.span_highlights)
                        .decorations(props.decorations);
                    let spacer_bounds = crate::ui::diff_viewer::new_bottom_spacer_bounds();
                    if let Some(spacer) = crate::ui::diff_viewer::bottom_spacer_annotation(
                        props.diff_state.read(cx).files(),
                    ) {
                        let spacer_bounds_for_ann = spacer_bounds.clone();
                        diff_el = diff_el.annotations([spacer]).render_annotation(
                            move |_, window, cx| {
                                crate::ui::diff_viewer::render_bottom_spacer(
                                    "file-preview",
                                    cx.theme().colors.background,
                                    spacer_bounds_for_ann.clone(),
                                    window,
                                    cx,
                                )
                            },
                        );
                    }
                    let surface = div()
                        .id("file-preview-text")
                        .debug_selector(|| "file-preview-text".into())
                        .relative()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .h_full()
                        .overflow_hidden()
                        .bg(colors.background)
                        .on_hover(move |hovered, window, cx| {
                            if !*hovered {
                                on_hover_exit(window, cx);
                            }
                        })
                        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                            on_mouse_down(event.modifiers.shift, window, cx);
                        })
                        .on_mouse_up(MouseButton::Left, move |_, window, cx| {
                            on_mouse_up(true, window, cx);
                        })
                        .on_mouse_up_out(MouseButton::Left, move |_, window, cx| {
                            on_mouse_up_out(false, window, cx);
                        })
                        .child(
                            diff_el
                                .on_text_hover(move |pos, _, window, cx| {
                                    if let Some(pos) = pos {
                                        on_text_hover(pos, window, cx);
                                    }
                                })
                                .on_line_hover(move |pos, window, cx| {
                                    on_line_hover(pos, window, cx);
                                })
                                .on_line_click(move |pos, _, window, cx| {
                                    on_line_click(pos, window, cx);
                                }),
                        )
                        .child(crate::ui::diff_viewer::render_bottom_spacer_border_mask(
                            "file-preview",
                            spacer_bounds,
                            colors.background,
                            None,
                            callbacks.on_request_redraw.clone(),
                        ))
                        .child(crate::ui::diff_viewer::selection_auto_scroll(false, 0.5))
                        .children(props.search_overlays);
                    if let Some(build_menu) = on_context_menu {
                        use gpui_kit::component::menu::ContextMenuExt as _;
                        surface
                            .context_menu(move |menu, window, cx| build_menu(menu, window, cx))
                            .into_any_element()
                    } else {
                        surface.into_any_element()
                    }
                }
            }
            RepoFilePreviewContent::Image(side) => {
                render_single_image_view(side, props.image_view, callbacks.image_view, colors)
            }
            RepoFilePreviewContent::Binary { size_bytes } => render_notice_card(
                crate::t!("preview.binary_title").to_string(),
                crate::t!(
                    "preview.binary_description",
                    size = format_bytes(*size_bytes)
                )
                .to_string(),
                path_buf.clone(),
                callbacks.on_open_default.clone(),
                colors,
            ),
            RepoFilePreviewContent::TooLarge { size_bytes } => render_notice_card(
                crate::t!("preview.too_large_title").to_string(),
                crate::t!(
                    "preview.too_large_description",
                    size = format_bytes(*size_bytes)
                )
                .to_string(),
                path_buf.clone(),
                callbacks.on_open_default.clone(),
                colors,
            ),
            RepoFilePreviewContent::Submodule { oid, dirty } => {
                render_submodule_preview(oid.as_deref(), *dirty, colors)
            }
            RepoFilePreviewContent::Missing => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .text_sm()
                .text_color(colors.muted_foreground)
                .child(crate::t!("preview.missing").to_string())
                .into_any_element(),
        }
    } else if let Some(error) = props.error {
        div()
            .debug_selector(|| "file-preview-error".into())
            .flex_1()
            .p_6()
            .text_sm()
            .text_color(colors.danger)
            .child(crate::t!("preview.load_failed", error = error).to_string())
            .into_any_element()
    } else {
        div()
            .flex_1()
            .p_6()
            .text_sm()
            .text_color(colors.muted_foreground)
            .child(crate::t!("preview.loading").to_string())
            .into_any_element()
    };

    div()
        .debug_selector(|| "file-preview-view".into())
        .size_full()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .bg(colors.background)
        .text_color(colors.foreground)
        .flex()
        .flex_col()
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
                .when_some(icon_spec, |header, spec| {
                    header.child(
                        Icon::new(spec.icon)
                            .size_4()
                            .text_color(spec.accent.color(colors)),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .child(path_label),
                )
                .when_some(
                    meta_label.filter(|label| !label.is_empty()),
                    |header, label| {
                        header.child(
                            div()
                                .flex_shrink_0()
                                .text_color(colors.muted_foreground)
                                .child(label),
                        )
                    },
                )
                .when(showing_text_source, |header| {
                    let on_toggle_search = callbacks.on_toggle_search.clone();
                    let blame_toggle = props
                        .blame
                        .as_ref()
                        .map(|b| (b.enabled, b.on_toggle.clone()));
                    let history_toggle = props
                        .file_history
                        .as_ref()
                        .map(|h| (h.open, h.on_toggle.clone()));
                    let selection_history = props
                        .selected_range
                        .clone()
                        .or_else(|| props.diff_state.read(cx).selected_lines())
                        .and_then(|range| {
                            let lo = range.start().min(range.end());
                            let hi = range.start().max(range.end());
                            props
                                .file_history
                                .as_ref()
                                .map(|h| (lo, hi, h.on_open_selection.clone()))
                        });
                    header
                        .when_some(selection_history, |header, (lo, hi, on_open_selection)| {
                            header.child(
                                Button::new("file-preview-selection-history")
                                    .label(
                                        crate::t!("history.selection_button", start = lo, end = hi)
                                            .to_string(),
                                    )
                                    .ghost()
                                    .compact()
                                    .debug_selector(|| "file-preview-selection-history".into())
                                    .on_click(move |_, window, cx| {
                                        on_open_selection(lo, hi, window, cx);
                                    }),
                            )
                        })
                        .when_some(
                            history_toggle,
                            |header, (history_open, on_toggle_history)| {
                                header.child(
                                    Button::new("file-preview-toggle-history")
                                        .label(crate::t!("history.toggle").to_string())
                                        .when(history_open, |b| b.secondary())
                                        .when(!history_open, |b| b.ghost())
                                        .toggled(history_open)
                                        .tooltip(crate::t!("history.tooltip").to_string())
                                        .accessibility_label(
                                            crate::t!("history.tooltip").to_string(),
                                        )
                                        .debug_selector(|| "file-preview-toggle-history".into())
                                        .on_click(move |event, window, cx| {
                                            on_toggle_history(event, window, cx);
                                        }),
                                )
                            },
                        )
                        .when_some(blame_toggle, |header, (blame_enabled, on_toggle_blame)| {
                            header.child(
                                Button::new("file-preview-toggle-blame")
                                    .label(crate::t!("blame.toggle").to_string())
                                    .when(blame_enabled, |b| b.secondary())
                                    .when(!blame_enabled, |b| b.ghost())
                                    .toggled(blame_enabled)
                                    .tooltip(crate::t!("blame.tooltip").to_string())
                                    .accessibility_label(crate::t!("blame.tooltip").to_string())
                                    .debug_selector(|| "file-preview-toggle-blame".into())
                                    .on_click(move |event, window, cx| {
                                        on_toggle_blame(event, window, cx);
                                    }),
                            )
                        })
                        .child(
                            Button::new("file-preview-toggle-search")
                                .icon(Icon::new(AssetIconName::Search))
                                .when(props.search_open, |b| b.secondary())
                                .when(!props.search_open, |b| b.ghost())
                                .toggled(props.search_open)
                                .tooltip(crate::t!("diff.search").to_string())
                                .accessibility_label(crate::t!("diff.search").to_string())
                                .debug_selector(|| "file-preview-toggle-search".into())
                                .on_click(move |event, window, cx| {
                                    on_toggle_search(event, window, cx);
                                }),
                        )
                })
                .when(is_markdown, |header| {
                    let on_toggle = callbacks.on_toggle_markdown_rendered.clone();
                    let rendered = props.markdown_rendered;
                    header.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Button::new("file-preview-md-source")
                                    .label(crate::t!("preview.source").to_string())
                                    .when(!rendered, |b| b.secondary())
                                    .when(rendered, |b| b.ghost())
                                    .toggled(!rendered)
                                    .on_click({
                                        let on_toggle = on_toggle.clone();
                                        move |event, window, cx| {
                                            if rendered {
                                                on_toggle(event, window, cx);
                                            }
                                        }
                                    }),
                            )
                            .child(
                                Button::new("file-preview-md-rendered")
                                    .label(crate::t!("diff.preview").to_string())
                                    .when(rendered, |b| b.secondary())
                                    .when(!rendered, |b| b.ghost())
                                    .toggled(rendered)
                                    .on_click(move |event, window, cx| {
                                        if !rendered {
                                            on_toggle(event, window, cx);
                                        }
                                    }),
                            ),
                    )
                })
                .when_some(path_buf.clone(), |header, path| {
                    let on_copy = callbacks.on_copy_path.clone();
                    let on_open = callbacks.on_open_default.clone();
                    header
                        .child(
                            Button::new("file-preview-copy-path")
                                .icon(Icon::new(AssetIconName::Copy))
                                .ghost()
                                .tooltip(crate::t!("files.copy_path").to_string())
                                .accessibility_label(crate::t!("files.copy_path").to_string())
                                .on_click({
                                    let path = path.clone();
                                    move |_, window, cx| on_copy(path.clone(), window, cx)
                                }),
                        )
                        .child(
                            Button::new("file-preview-open-default")
                                .icon(Icon::new(AssetIconName::ExternalLink))
                                .ghost()
                                .tooltip(crate::t!("files.open_default").to_string())
                                .accessibility_label(crate::t!("files.open_default").to_string())
                                .on_click(move |_, window, cx| on_open(path.clone(), window, cx)),
                        )
                })
                .child(
                    Button::new("file-preview-close")
                        .icon(Icon::new(AssetIconName::X))
                        .ghost()
                        .tooltip(crate::t!("preview.close").to_string())
                        .accessibility_label(crate::t!("preview.close").to_string())
                        .debug_selector(|| "file-preview-close".into())
                        .on_click(move |event, window, cx| (callbacks.on_close)(event, window, cx)),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .flex()
                .flex_row()
                .child(body)
                .children(
                    props
                        .file_history
                        .as_ref()
                        .filter(|h| h.open)
                        .map(|h| crate::ui::diff_viewer::render_file_history_panel(h, colors)),
                ),
        )
}

fn render_notice_card(
    title: String,
    description: String,
    path: Option<PathBuf>,
    on_open_default: PreviewPathCallback,
    colors: ThemeColor,
) -> AnyElement {
    div()
        .flex_1()
        .flex()
        .items_center()
        .justify_center()
        .p_6()
        .child(
            div()
                .p_5()
                .rounded_md()
                .border_1()
                .border_color(colors.border)
                .bg(colors.sidebar)
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(div().text_color(colors.muted_foreground).child(description))
                .when_some(path, |card, path| {
                    card.child(
                        div().pt_2().child(
                            Button::new("file-preview-notice-open")
                                .label(crate::t!("files.open_default").to_string())
                                .secondary()
                                .on_click(move |_, window, cx| {
                                    on_open_default(path.clone(), window, cx)
                                }),
                        ),
                    )
                }),
        )
        .into_any_element()
}

fn render_submodule_preview(oid: Option<&str>, dirty: bool, colors: ThemeColor) -> AnyElement {
    div()
        .flex_1()
        .p_6()
        .child(
            div()
                .p_4()
                .rounded_md()
                .border_1()
                .border_color(colors.border)
                .bg(colors.sidebar)
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .child(crate::t!("diff.submodule_title").to_string()),
                        )
                        .when(dirty, |row| {
                            row.child(
                                Tag::new()
                                    .text_color(colors.warning)
                                    .child(crate::t!("diff.submodule_dirty").to_string()),
                            )
                        }),
                )
                .child(
                    div()
                        .text_color(colors.muted_foreground)
                        .child(oid.unwrap_or("—").to_owned()),
                ),
        )
        .into_any_element()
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
    use gpui_kit::component::diff::{DiffFile, DiffFileStatus};

    #[test]
    fn unchanged_diff_file_handles_large_markdown_and_minified_single_line_js() {
        let mut large_md = String::with_capacity(48 * 1024);
        for i in 0..800 {
            large_md.push_str(&format!(
                "## Heading {i}\nSome paragraph text for line {i}.\n\n"
            ));
        }
        let md_file = DiffFile::unchanged("docs/README.md", &large_md);
        assert_eq!(md_file.status(), DiffFileStatus::Unchanged);
        assert_eq!(md_file.source_lines().count(), 2400);

        let minified_js = "var a=1;".repeat(20_000);
        let js_file = DiffFile::unchanged("dist/bundle.min.js", &minified_js);
        assert_eq!(js_file.status(), DiffFileStatus::Unchanged);
        assert_eq!(js_file.source_lines().count(), 1);
    }
}
