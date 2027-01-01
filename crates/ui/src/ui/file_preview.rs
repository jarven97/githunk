use std::path::{Path, PathBuf};
use std::rc::Rc;

use githunk_core::{RepoFilePreview, RepoFilePreviewContent};
use githunk_diff::DiffLineRange;
use githunk_file_tree::file_icon_for_path;
use githunk_plugin_api::{DiffDecoration, DiffSpanHighlight};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::SelectableText;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Disableable, Icon, Sizable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, AnyView, App, Bounds, ClickEvent, Entity, Pixels, Point, SharedString, Window,
    canvas, div, px,
};

use crate::ui::diff_viewer::CodePointerCallbacks;

#[derive(Clone, Copy, Debug, PartialEq)]
struct FilePreviewActiveRowGeometry {
    viewport_top: Pixels,
    viewport_height: Pixels,
    row_top_in_viewport: Pixels,
    row_height: Pixels,
    trailing_left: Pixels,
}

fn compute_file_preview_active_row_geometry(
    surface_origin: Point<Pixels>,
    viewport: Bounds<Pixels>,
    row_bounds: Bounds<Pixels>,
    text_origin_x: Pixels,
) -> Option<FilePreviewActiveRowGeometry> {
    if viewport.size.height <= px(0.0) || row_bounds.size.height <= px(0.0) {
        return None;
    }
    let visible = row_bounds.bottom() > viewport.top() && row_bounds.top() < viewport.bottom();
    if !visible {
        return None;
    }
    Some(FilePreviewActiveRowGeometry {
        viewport_top: viewport.origin.y - surface_origin.y,
        viewport_height: viewport.size.height,
        row_top_in_viewport: row_bounds.origin.y - viewport.origin.y,
        row_height: row_bounds.size.height,
        trailing_left: (viewport.origin.x - surface_origin.x) + text_origin_x,
    })
}

fn expand_tabs_for_measure(line: &str, tab_width: usize) -> String {
    if !line.contains('\t') {
        return line.to_owned();
    }
    let width = tab_width.max(1);
    let mut out = String::with_capacity(line.len() + 16);
    let mut col = 0usize;
    for ch in line.chars() {
        if ch == '\t' {
            let spaces = width - (col % width);
            for _ in 0..spaces {
                out.push(' ');
            }
            col += spaces;
        } else {
            out.push(ch);
            col += 1;
        }
    }
    out
}

pub type FilePreviewLineTrailingRenderFn =
    Rc<dyn Fn(usize, gpui_kit::Pixels, &mut Window, &mut App) -> Option<AnyElement>>;

pub struct FilePreviewProps<'a> {
    pub path: Option<&'a Path>,
    pub preview: Option<&'a RepoFilePreview>,
    pub error: Option<&'a str>,
    pub editor_state: Option<Entity<EditorState>>,
    pub can_edit: bool,
    pub is_editing: bool,
    pub is_dirty: bool,
    pub is_saving: bool,
    pub search_open: bool,
    pub span_highlights: Vec<DiffSpanHighlight>,
    pub decorations: Vec<DiffDecoration>,
    pub selected_range: Option<DiffLineRange>,
    pub search_overlays: Vec<AnyElement>,
    pub custom_renderer_view: Option<AnyView>,
    pub custom_renderer_label: Option<SharedString>,
    pub custom_renderer_supports_source_toggle: bool,
    pub custom_renderer_active: bool,
    pub blame: Option<crate::ui::diff_viewer::BlameViewLayer>,
    pub file_history: Option<crate::ui::diff_viewer::FileHistoryViewLayer>,
    pub inline_blame_trailing: Option<FilePreviewLineTrailingRenderFn>,
}

pub type PreviewClickCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
pub type PreviewPathCallback = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;

pub struct FilePreviewCallbacks {
    pub on_toggle_markdown_rendered: PreviewClickCallback,
    pub on_start_edit: PreviewClickCallback,
    pub on_save_edit: PreviewClickCallback,
    pub on_cancel_edit: PreviewClickCallback,
    pub on_toggle_search: PreviewClickCallback,
    pub on_set_encoding: Option<crate::ui::diff_viewer::DiffEncodingCallback>,
    pub pointer: CodePointerCallbacks,
    pub on_copy_path: PreviewPathCallback,
    pub on_open_default: PreviewPathCallback,
    pub on_close: PreviewClickCallback,
    pub on_request_redraw: Option<super::RedrawCallback>,
}

pub fn render_file_preview(
    props: FilePreviewProps<'_>,
    callbacks: FilePreviewCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let colors = cx.theme().colors;
    let path_buf = props.path.map(Path::to_path_buf);
    let path_label = props
        .path
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| crate::t!("diff.no_file_selected").to_string());
    let icon_spec = props.path.map(file_icon_for_path);

    let has_custom_renderer = props.custom_renderer_view.is_some();
    let custom_supports_toggle = props.custom_renderer_supports_source_toggle;
    let showing_custom_renderer = has_custom_renderer && props.custom_renderer_active;
    let showing_text_source = props.preview.is_some_and(|preview| {
        matches!(preview.content, RepoFilePreviewContent::Text { .. }) && !showing_custom_renderer
    });
    let meta_label = props.preview.map(|preview| match &preview.content {
        RepoFilePreviewContent::Text { line_count, .. } => format!(
            "{} · {}",
            crate::t!("preview.lines", count = *line_count),
            githunk_util::format_bytes_human(preview.size_bytes),
        ),
        RepoFilePreviewContent::Image(side) => githunk_util::format_bytes_human(side.size_bytes),
        RepoFilePreviewContent::Binary { size_bytes }
        | RepoFilePreviewContent::TooLarge { size_bytes } => {
            githunk_util::format_bytes_human(*size_bytes)
        }
        RepoFilePreviewContent::Submodule { .. } => crate::t!("diff.submodule_title").to_string(),
        RepoFilePreviewContent::Missing => String::new(),
    });

    let body: AnyElement = if let Some(view) = props
        .custom_renderer_view
        .clone()
        .filter(|_| props.custom_renderer_active)
    {
        view.into_any_element()
    } else if let Some(preview) = props.preview {
        match &preview.content {
            RepoFilePreviewContent::Text { .. } => {
                if let Some(blame_layer) = props.blame.as_ref().filter(|b| b.enabled) {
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
                } else if let Some(editor_state) = props.editor_state.as_ref() {
                    let theme = cx.theme().clone();
                    let font_size = crate::types::current_code_diff_font_size(cx);
                    let editor_line_height = (font_size * 1.6).max(window.rem_size() * 1.125);
                    let on_context_menu = callbacks.pointer.on_context_menu.clone();
                    let surface_origin_state = window.use_keyed_state(
                        ("file-preview-surface-origin", editor_state.entity_id()),
                        cx,
                        |_, _| Rc::new(std::cell::Cell::new(None::<Point<Pixels>>)),
                    );
                    let surface_origin_cell = surface_origin_state.read(cx).clone();
                    let surface_origin_for_canvas = Rc::clone(&surface_origin_cell);
                    #[derive(Clone, Default)]
                    struct FilePreviewActiveRowMeasureCache {
                        value_ptr: usize,
                        value_len: usize,
                        row_idx: usize,
                        font_size_bits: u32,
                        font_family: SharedString,
                        code_width: Pixels,
                        valid: bool,
                    }
                    let measure_cache_state = window.use_keyed_state(
                        ("file-preview-active-row-measure", editor_state.entity_id()),
                        cx,
                        |_, _| {
                            Rc::new(std::cell::RefCell::new(
                                FilePreviewActiveRowMeasureCache::default(),
                            ))
                        },
                    );
                    let measure_cache = measure_cache_state.read(cx).clone();
                    let active_row_overlay = {
                        let active_row_data = {
                            let state = editor_state.read(cx);
                            let viewport = state.input_bounds();
                            let scroll_offset = state.scroll_offset();
                            let text_origin_x = state
                                .text_origin_offset()
                                .unwrap_or_else(|| state.line_number_width());
                            let row_idx = state.cursor_position().line as usize;
                            let geometry = surface_origin_cell.get().and_then(|surface_origin| {
                                state.row_bounds(row_idx).and_then(|row_bounds| {
                                    compute_file_preview_active_row_geometry(
                                        surface_origin,
                                        viewport,
                                        row_bounds,
                                        text_origin_x,
                                    )
                                })
                            });
                            geometry.map(|geom| {
                                let value =
                                    if !props.is_editing && props.inline_blame_trailing.is_some() {
                                        Some(state.value())
                                    } else {
                                        None
                                    };
                                (geom, row_idx, scroll_offset, value)
                            })
                        };
                        active_row_data.map(|(geom, row_idx, scroll_offset, value)| {
                            let border_el = div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .top(geom.row_top_in_viewport)
                                .h(geom.row_height)
                                .border_t_1()
                                .border_b_1()
                                .border_color(colors.foreground.opacity(0.11));
                            let trailing_el = if !props.is_editing
                                && let Some(renderer) = props.inline_blame_trailing.as_ref()
                                && let Some(value) = value.as_ref()
                            {
                                let value_ptr = value.as_ptr() as usize;
                                let value_len = value.len();
                                let font_size_bits = f32::from(font_size).to_bits();
                                let code_w = {
                                    let mut cache = measure_cache.borrow_mut();
                                    if cache.valid
                                        && cache.value_ptr == value_ptr
                                        && cache.value_len == value_len
                                        && cache.row_idx == row_idx
                                        && cache.font_size_bits == font_size_bits
                                        && cache.font_family == theme.mono_font_family
                                    {
                                        cache.code_width
                                    } else {
                                        let line_text = value
                                            .split('\n')
                                            .nth(row_idx)
                                            .unwrap_or("")
                                            .trim_end_matches('\r');
                                        let width = if line_text.is_empty() {
                                            px(0.0)
                                        } else {
                                            let shared = SharedString::from(
                                                expand_tabs_for_measure(line_text, 4),
                                            );
                                            window
                                                .text_system()
                                                .shape_line(
                                                    shared.clone(),
                                                    font_size,
                                                    &[gpui_kit::TextRun {
                                                        len: shared.len(),
                                                        font: gpui_kit::Font {
                                                            family: theme.mono_font_family.clone(),
                                                            ..Default::default()
                                                        },
                                                        color: colors.foreground,
                                                        background_color: None,
                                                        underline: None,
                                                        strikethrough: None,
                                                    }],
                                                    None,
                                                )
                                                .width
                                        };
                                        *cache = FilePreviewActiveRowMeasureCache {
                                            value_ptr,
                                            value_len,
                                            row_idx,
                                            font_size_bits,
                                            font_family: theme.mono_font_family.clone(),
                                            code_width: width,
                                            valid: true,
                                        };
                                        width
                                    }
                                };
                                let offset_x = scroll_offset.x + code_w + px(32.0);
                                renderer(row_idx + 1, geom.row_height, window, cx).map(|el| {
                                    div()
                                        .absolute()
                                        .left(geom.trailing_left)
                                        .right_0()
                                        .top(geom.row_top_in_viewport)
                                        .h(geom.row_height)
                                        .overflow_hidden()
                                        .flex()
                                        .items_center()
                                        .child(div().ml(offset_x).flex_shrink_0().child(el))
                                })
                            } else {
                                None
                            };
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .top(geom.viewport_top)
                                .h(geom.viewport_height)
                                .overflow_hidden()
                                .child(border_el)
                                .children(trailing_el)
                        })
                    };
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
                        .child(
                            canvas(
                                move |bounds, window, _| {
                                    if surface_origin_for_canvas.get() != Some(bounds.origin) {
                                        surface_origin_for_canvas.set(Some(bounds.origin));
                                        window.refresh();
                                    }
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .size_full(),
                        )
                        .child(
                            Editor::new(editor_state)
                                .xsmall()
                                .py(githunk_diff::CODE_VIEW_PADDING_Y)
                                .readonly(!props.is_editing)
                                .appearance(false)
                                .bordered(false)
                                .size_full()
                                .font_family(theme.mono_font_family.clone())
                                .text_size(font_size)
                                .line_height(editor_line_height)
                                .gutter_style(githunk_diff::editor_gutter_style(
                                    theme.mono_font_family.clone(),
                                    font_size,
                                    &colors,
                                )),
                        )
                        .children(active_row_overlay)
                        .children(props.search_overlays);
                    if let Some(build_menu) = on_context_menu {
                        use gpui_kit::component::menu::ContextMenuExt as _;
                        surface
                            .context_menu(move |menu, window, cx| build_menu(menu, window, cx))
                            .occlude(true)
                            .into_any_element()
                    } else {
                        surface.into_any_element()
                    }
                } else {
                    div()
                        .flex_1()
                        .p_6()
                        .text_sm()
                        .text_color(colors.muted_foreground)
                        .child(crate::t!("preview.loading").to_string())
                        .into_any_element()
                }
            }
            RepoFilePreviewContent::Image(side) => render_notice_card(
                crate::t!("preview.binary_title").to_string(),
                crate::t!(
                    "preview.binary_description",
                    size = githunk_util::format_bytes_human(side.size_bytes)
                )
                .to_string(),
                path_buf.clone(),
                callbacks.on_open_default.clone(),
                colors,
            ),
            RepoFilePreviewContent::Binary { size_bytes } => render_notice_card(
                crate::t!("preview.binary_title").to_string(),
                crate::t!(
                    "preview.binary_description",
                    size = githunk_util::format_bytes_human(*size_bytes)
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
                    size = githunk_util::format_bytes_human(*size_bytes)
                )
                .to_string(),
                path_buf.clone(),
                callbacks.on_open_default.clone(),
                colors,
            ),
            RepoFilePreviewContent::Submodule { oid, dirty } => render_submodule_preview(
                oid.as_deref(),
                *dirty,
                colors,
                cx.theme().mono_font_family.clone(),
            ),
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
                .min_w_0()
                .px_2()
                .flex()
                .items_center()
                .gap_1()
                .overflow_hidden()
                .border_b_1()
                .border_color(colors.border)
                .bg(colors.sidebar)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .gap_1()
                        .when_some(icon_spec, |header, spec| {
                            header.child(
                                Icon::new(spec.icon)
                                    .size_4()
                                    .flex_shrink_0()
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
                            meta_label.filter(|label| !label.is_empty() && !props.is_editing),
                            |header, label| {
                                header.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .text_color(colors.muted_foreground)
                                        .child(label),
                                )
                            },
                        )
                        .when(props.is_editing, |header| {
                            let on_save = callbacks.on_save_edit.clone();
                            let on_cancel = callbacks.on_cancel_edit.clone();
                            let save_label = if props.is_saving {
                                crate::t!("preview.saving").to_string()
                            } else {
                                crate::t!("preview.save").to_string()
                            };
                            let cancel_label = if props.is_dirty {
                                crate::t!("preview.discard_edits").to_string()
                            } else {
                                crate::t!("preview.done_editing").to_string()
                            };
                            header
                                .when(props.is_dirty, |header| {
                                    header.child(
                                        Tag::new()
                                            .text_color(colors.warning)
                                            .child(crate::t!("preview.unsaved").to_string()),
                                    )
                                })
                                .child(
                                    Button::new("file-preview-save")
                                        .label(save_label)
                                        .primary()
                                        .compact()
                                        .disabled(!props.is_dirty || props.is_saving)
                                        .tooltip(crate::keymap::format_tooltip_with_shortcut(
                                            crate::t!("preview.save_tooltip").to_string(),
                                            "conflict.save",
                                            cx,
                                        ))
                                        .debug_selector(|| "file-preview-save".into())
                                        .on_click(move |event, window, cx| {
                                            on_save(event, window, cx);
                                        }),
                                )
                                .child(
                                    Button::new("file-preview-cancel-edit")
                                        .label(cancel_label)
                                        .ghost()
                                        .compact()
                                        .disabled(props.is_saving)
                                        .debug_selector(|| "file-preview-cancel-edit".into())
                                        .on_click(move |event, window, cx| {
                                            on_cancel(event, window, cx);
                                        }),
                                )
                        })
                        .when(!props.is_editing && props.can_edit, |header| {
                            let on_start_edit = callbacks.on_start_edit.clone();
                            header.child(
                                Button::new("file-preview-edit")
                                    .icon(Icon::new(AssetIconName::Pencil))
                                    .ghost()
                                    .compact()
                                    .tooltip(crate::t!("preview.edit_tooltip").to_string())
                                    .accessibility_label(
                                        crate::t!("preview.edit_tooltip").to_string(),
                                    )
                                    .debug_selector(|| "file-preview-edit".into())
                                    .on_click(move |event, window, cx| {
                                        on_start_edit(event, window, cx);
                                    }),
                            )
                        })
                        .when(showing_text_source, |header| {
                            let on_toggle_search = callbacks.on_toggle_search.clone();
                            let blame_toggle = (!props.is_editing)
                                .then(|| {
                                    props
                                        .blame
                                        .as_ref()
                                        .map(|b| (b.enabled, b.on_toggle.clone()))
                                })
                                .flatten();
                            let history_toggle = props
                                .file_history
                                .as_ref()
                                .map(|h| (h.open, h.on_toggle.clone()));
                            let selection_history =
                                props.selected_range.clone().and_then(|range| {
                                    let lo = range.start().min(range.end());
                                    let hi = range.start().max(range.end());
                                    props
                                        .file_history
                                        .as_ref()
                                        .map(|h| (lo, hi, h.on_open_selection.clone()))
                                });
                            header
                                .when_some(
                                    selection_history,
                                    |header, (lo, hi, on_open_selection)| {
                                        header.child(
                                            Button::new("file-preview-selection-history")
                                                .label(
                                                    crate::t!(
                                                        "history.selection_button",
                                                        start = lo,
                                                        end = hi
                                                    )
                                                    .to_string(),
                                                )
                                                .ghost()
                                                .compact()
                                                .debug_selector(|| {
                                                    "file-preview-selection-history".into()
                                                })
                                                .on_click(move |_, window, cx| {
                                                    on_open_selection(lo, hi, window, cx);
                                                }),
                                        )
                                    },
                                )
                                .when_some(
                                    history_toggle,
                                    |header, (history_open, on_toggle_history)| {
                                        header.child(
                                            Button::new("file-preview-toggle-history")
                                                .label(crate::t!("history.toggle").to_string())
                                                .when(history_open, |b| b.secondary())
                                                .when(!history_open, |b| b.ghost())
                                                .compact()
                                                .toggled(history_open)
                                                .tooltip(crate::t!("history.tooltip").to_string())
                                                .accessibility_label(
                                                    crate::t!("history.tooltip").to_string(),
                                                )
                                                .debug_selector(|| {
                                                    "file-preview-toggle-history".into()
                                                })
                                                .on_click(move |event, window, cx| {
                                                    on_toggle_history(event, window, cx);
                                                }),
                                        )
                                    },
                                )
                                .when_some(
                                    blame_toggle,
                                    |header, (blame_enabled, on_toggle_blame)| {
                                        header.child(
                                            Button::new("file-preview-toggle-blame")
                                                .label(crate::t!("blame.toggle").to_string())
                                                .when(blame_enabled, |b| b.secondary())
                                                .when(!blame_enabled, |b| b.ghost())
                                                .compact()
                                                .toggled(blame_enabled)
                                                .tooltip(crate::t!("blame.tooltip").to_string())
                                                .accessibility_label(
                                                    crate::t!("blame.tooltip").to_string(),
                                                )
                                                .debug_selector(|| {
                                                    "file-preview-toggle-blame".into()
                                                })
                                                .on_click(move |event, window, cx| {
                                                    on_toggle_blame(event, window, cx);
                                                }),
                                        )
                                    },
                                )
                                .child(
                                    Button::new("file-preview-toggle-search")
                                        .icon(Icon::new(AssetIconName::Search))
                                        .when(props.search_open, |b| b.secondary())
                                        .when(!props.search_open, |b| b.ghost())
                                        .compact()
                                        .toggled(props.search_open)
                                        .tooltip(crate::t!("diff.search").to_string())
                                        .accessibility_label(crate::t!("diff.search").to_string())
                                        .debug_selector(|| "file-preview-toggle-search".into())
                                        .on_click(move |event, window, cx| {
                                            on_toggle_search(event, window, cx);
                                        }),
                                )
                        })
                        .when(
                            has_custom_renderer && custom_supports_toggle && !props.is_editing,
                            |header| {
                                let on_toggle = callbacks.on_toggle_markdown_rendered.clone();
                                let rendered = props.custom_renderer_active;
                                let label =
                                    props.custom_renderer_label.clone().unwrap_or_else(|| {
                                        crate::t!("diff.preview").to_string().into()
                                    });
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
                                                .compact()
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
                                                .label(label)
                                                .when(rendered, |b| b.secondary())
                                                .when(!rendered, |b| b.ghost())
                                                .compact()
                                                .toggled(rendered)
                                                .on_click(move |event, window, cx| {
                                                    if !rendered {
                                                        on_toggle(event, window, cx);
                                                    }
                                                }),
                                        ),
                                )
                            },
                        )
                        .when_some(path_buf.clone(), |header, path| {
                            let on_copy = callbacks.on_copy_path.clone();
                            let on_open = callbacks.on_open_default.clone();
                            header
                                .child(
                                    Button::new("file-preview-copy-path")
                                        .icon(Icon::new(AssetIconName::Copy))
                                        .ghost()
                                        .compact()
                                        .tooltip(crate::t!("files.copy_path").to_string())
                                        .accessibility_label(
                                            crate::t!("files.copy_path").to_string(),
                                        )
                                        .on_click({
                                            let path = path.clone();
                                            move |_, window, cx| on_copy(path.clone(), window, cx)
                                        }),
                                )
                                .child(
                                    Button::new("file-preview-open-default")
                                        .icon(Icon::new(AssetIconName::ExternalLink))
                                        .ghost()
                                        .compact()
                                        .tooltip(crate::t!("files.open_default").to_string())
                                        .accessibility_label(
                                            crate::t!("files.open_default").to_string(),
                                        )
                                        .on_click(move |_, window, cx| {
                                            on_open(path.clone(), window, cx)
                                        }),
                                )
                        })
                        .when_some(
                            props
                                .preview
                                .filter(|p| p.can_redecode() && !props.is_editing)
                                .map(|p| p.encoding)
                                .zip(callbacks.on_set_encoding.clone()),
                            |row, (encoding, on_set_encoding)| {
                                row.child(
                                    crate::ui::diff_viewer::header::render_encoding_picker_button(
                                        "file-preview-encoding-picker",
                                        encoding,
                                        on_set_encoding,
                                    ),
                                )
                            },
                        ),
                )
                .child(
                    div().flex_shrink_0().child(
                        Button::new("file-preview-close")
                            .icon(Icon::new(AssetIconName::X))
                            .ghost()
                            .compact()
                            .tooltip(crate::t!("preview.close").to_string())
                            .accessibility_label(crate::t!("preview.close").to_string())
                            .debug_selector(|| "file-preview-close".into())
                            .on_click(move |event, window, cx| {
                                (callbacks.on_close)(event, window, cx)
                            }),
                    ),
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
                .children(props.file_history.as_ref().filter(|h| h.open).map(|h| {
                    crate::ui::diff_viewer::render_file_history_panel(
                        h,
                        colors,
                        cx.theme().mono_font_family.clone(),
                    )
                })),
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

fn render_submodule_preview(
    oid: Option<&str>,
    dirty: bool,
    colors: ThemeColor,
    mono_font_family: SharedString,
) -> AnyElement {
    div()
        .id("file-preview-submodule")
        .debug_selector(|| "file-preview-submodule".into())
        .flex_1()
        .min_w_0()
        .min_h_0()
        .overflow_y_scroll()
        .p_5()
        .child(
            div()
                .min_w_0()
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
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .child(
                            div()
                                .min_w_0()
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
                .child(match oid.filter(|oid| !oid.is_empty()) {
                    Some(oid) => {
                        let copy_label = crate::t!("commit_menu.copy_sha").to_string();
                        div()
                            .p_2()
                            .rounded_sm()
                            .bg(colors.background)
                            .border_1()
                            .border_color(colors.border)
                            .flex()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .overflow_hidden()
                            .child(
                                div()
                                    .id(gpui_kit::ElementId::Name(
                                        format!("file-preview-submodule-oid-scroll-{oid}").into(),
                                    ))
                                    .debug_selector(|| "file-preview-submodule-oid".into())
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_x_scroll()
                                    .whitespace_nowrap()
                                    .cursor_text()
                                    .text_xs()
                                    .font_family(mono_font_family)
                                    .text_color(colors.foreground)
                                    .child(SelectableText::new(
                                        gpui_kit::ElementId::Name(
                                            format!("file-preview-submodule-oid-{oid}").into(),
                                        ),
                                        oid.to_owned(),
                                    )),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "file-preview-submodule-copy".into())
                                    .flex_shrink_0()
                                    .child(
                                        Clipboard::new(gpui_kit::ElementId::Name(
                                            format!("file-preview-submodule-copy-{oid}").into(),
                                        ))
                                        .value(oid.to_owned())
                                        .tooltip(copy_label.clone())
                                        .accessibility_label(copy_label),
                                    ),
                            )
                            .into_any_element()
                    }
                    None => div()
                        .p_2()
                        .rounded_sm()
                        .bg(colors.background)
                        .border_1()
                        .border_color(colors.border)
                        .text_color(colors.muted_foreground)
                        .child("—")
                        .into_any_element(),
                }),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        FilePreviewActiveRowGeometry, compute_file_preview_active_row_geometry,
        expand_tabs_for_measure,
    };
    use githunk_diff::{DiffDocumentFile as DiffFile, DiffFileStatus};
    use gpui_kit::{Bounds, point, px, size};

    #[test]
    fn expand_tabs_for_measure_respects_tab_stops() {
        assert_eq!(expand_tabs_for_measure("plain text", 4), "plain text");
        assert_eq!(expand_tabs_for_measure("\tlet x = 1;", 4), "    let x = 1;");
        assert_eq!(expand_tabs_for_measure("ab\tc", 4), "ab  c");
        assert_eq!(expand_tabs_for_measure("abcd\te", 4), "abcd    e");
    }

    #[test]
    fn unchanged_diff_file_handles_large_markdown_and_minified_single_line_js() {
        let mut large_md = String::with_capacity(48 * 1024);
        for i in 0..800 {
            large_md.push_str(&format!(
                "## Heading {i}\nSome paragraph text for line {i}.\n\n"
            ));
        }
        let md_file = DiffFile::from_source("docs/README.md", &large_md);
        assert_eq!(md_file.status(), DiffFileStatus::Unchanged);
        assert_eq!(md_file.source_lines().len(), 2400);

        let minified_js = "var a=1;".repeat(20_000);
        let js_file = DiffFile::from_source("dist/bundle.min.js", &minified_js);
        assert_eq!(js_file.status(), DiffFileStatus::Unchanged);
        assert_eq!(js_file.source_lines().len(), 1);
    }

    #[test]
    fn active_row_geometry_accounts_for_editor_paddings_and_scroll() {
        let surface_origin = point(px(100.0), px(200.0));
        // Editor insets TextElement by (left: 6px, top: 4px) inside file-preview-text.
        let viewport = Bounds::new(point(px(106.0), px(204.0)), size(px(800.0), px(400.0)));
        let row_bounds = Bounds::new(point(px(106.0), px(246.0)), size(px(800.0), px(20.8)));

        let geom = compute_file_preview_active_row_geometry(
            surface_origin,
            viewport,
            row_bounds,
            px(44.0),
        )
        .expect("visible row");

        assert_eq!(
            geom,
            FilePreviewActiveRowGeometry {
                viewport_top: px(4.0),
                viewport_height: px(400.0),
                row_top_in_viewport: px(42.0),
                row_height: px(20.8),
                trailing_left: px(50.0),
            }
        );
    }

    #[test]
    fn active_row_geometry_hides_rows_scrolled_outside_viewport() {
        let surface_origin = point(px(0.0), px(50.0));
        let viewport = Bounds::new(point(px(6.0), px(56.0)), size(px(600.0), px(200.0)));
        let above = Bounds::new(point(px(6.0), px(30.0)), size(px(600.0), px(20.0)));
        let below = Bounds::new(point(px(6.0), px(256.0)), size(px(600.0), px(20.0)));

        assert_eq!(
            compute_file_preview_active_row_geometry(surface_origin, viewport, above, px(36.0)),
            None
        );
        assert_eq!(
            compute_file_preview_active_row_geometry(surface_origin, viewport, below, px(36.0)),
            None
        );
    }
}
