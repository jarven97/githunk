use std::cell::RefCell;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use githunk_file_tree::file_icon_for_path;
use githunk_git_core::{DiffImageFormat, ImageDiffSide, RepoFilePreview, RepoFilePreviewContent};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::Rope;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::highlighter::{HighlightTheme, SyntaxHighlighter};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme, Icon, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClickEvent, HighlightStyle, Image, ImageFormat, ObjectFit, SharedString,
    StyledText, UniformListScrollHandle, Window, div, img, px, uniform_list,
};

/// Upper bounds for synchronous tree-sitter highlighting on the UI thread so
/// opening large Markdown or source files stays responsive.
const MAX_TREE_SITTER_BYTES: usize = 64 * 1024;
const MAX_MARKDOWN_TREE_SITTER_BYTES: usize = 24 * 1024;

pub(crate) struct FilePreviewProps<'a> {
    pub(crate) path: Option<&'a Path>,
    pub(crate) preview: Option<&'a RepoFilePreview>,
    pub(crate) error: Option<&'a str>,
    pub(crate) markdown_rendered: bool,
    pub(crate) scroll_handle: &'a UniformListScrollHandle,
}

pub(crate) type PreviewClickCallback = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
pub(crate) type PreviewPathCallback = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;

pub(crate) struct FilePreviewCallbacks {
    pub(crate) on_toggle_markdown_rendered: PreviewClickCallback,
    pub(crate) on_copy_path: PreviewPathCallback,
    pub(crate) on_open_default: PreviewPathCallback,
    pub(crate) on_close: PreviewClickCallback,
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
                text,
                is_markdown,
                ..
            } => {
                if *is_markdown && props.markdown_rendered {
                    div()
                        .debug_selector(|| "file-preview-markdown".into())
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .overflow_hidden()
                        .bg(colors.background)
                        .child(
                            TextView::markdown(
                                "file-preview-markdown-body",
                                crate::ui::diff_viewer::cached_shared_markdown(text),
                            )
                            .scrollable(true)
                            .selectable(true)
                            .size_full()
                            .px_3()
                            .py_2(),
                        )
                        .into_any_element()
                } else {
                    render_text_preview(
                        text,
                        props.path,
                        &cx.theme().highlight_theme,
                        cx.theme().mono_font_size,
                        props.scroll_handle,
                        colors,
                    )
                }
            }
            RepoFilePreviewContent::Image(side) => render_image_preview(side, colors),
            RepoFilePreviewContent::Binary { size_bytes } => render_notice_card(
                crate::t!("preview.binary_title").to_string(),
                crate::t!("preview.binary_description", size = format_bytes(*size_bytes))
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
        .flex_1()
        .min_w_0()
        .min_h_0()
        .h_full()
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
        .child(body)
}

#[derive(Clone)]
struct HighlightedLine {
    text: SharedString,
    highlights: Vec<(Range<usize>, HighlightStyle)>,
}

struct HighlightCacheEntry {
    text_ptr: usize,
    text_len: usize,
    language: Option<&'static str>,
    theme_ptr: usize,
    lines: Arc<Vec<HighlightedLine>>,
}

thread_local! {
    static PREVIEW_HIGHLIGHT_CACHE: RefCell<Option<HighlightCacheEntry>> = const { RefCell::new(None) };
}

pub(crate) fn language_for_path(path: Option<&Path>) -> Option<&'static str> {
    let path = path?;
    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
        match name {
            "Makefile" | "GNUmakefile" | "makefile" => return Some("make"),
            "CMakeLists.txt" => return Some("cmake"),
            "Cargo.lock" => return Some("toml"),
            _ => {}
        }
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "rs" => Some("rust"),
        "ts" | "mts" | "cts" => Some("typescript"),
        "tsx" => Some("tsx"),
        "js" | "mjs" | "cjs" => Some("javascript"),
        "jsx" => Some("jsx"),
        "py" | "pyi" => Some("python"),
        "go" => Some("go"),
        "c" | "h" => Some("c"),
        "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" => Some("cpp"),
        "cs" => Some("csharp"),
        "java" => Some("java"),
        "kt" | "kts" => Some("kotlin"),
        "swift" => Some("swift"),
        "rb" => Some("ruby"),
        "php" => Some("php"),
        "json" | "jsonc" => Some("json"),
        "yaml" | "yml" => Some("yaml"),
        "toml" => Some("toml"),
        "html" | "htm" => Some("html"),
        "css" | "scss" => Some("css"),
        "sh" | "bash" | "zsh" => Some("bash"),
        "sql" => Some("sql"),
        "md" | "markdown" | "mdx" => Some("markdown"),
        "lua" => Some("lua"),
        "zig" => Some("zig"),
        "scala" | "sc" => Some("scala"),
        "ex" | "exs" => Some("elixir"),
        "svelte" => Some("svelte"),
        "astro" => Some("astro"),
        "graphql" | "gql" => Some("graphql"),
        "proto" => Some("proto"),
        "diff" | "patch" => Some("diff"),
        "cmake" => Some("cmake"),
        "ejs" => Some("ejs"),
        "erb" => Some("erb"),
        _ => None,
    }
}

fn highlight_lines_for_source(
    source: &str,
    language: Option<&'static str>,
    highlight_theme: &HighlightTheme,
) -> Vec<HighlightedLine> {
    if source.is_empty() {
        return vec![HighlightedLine {
            text: SharedString::from(" "),
            highlights: Vec::new(),
        }];
    }

    let highlight_limit = if language == Some("markdown") {
        MAX_MARKDOWN_TREE_SITTER_BYTES
    } else {
        MAX_TREE_SITTER_BYTES
    };
    let doc_styles: Vec<(Range<usize>, HighlightStyle)> = language
        .filter(|_| source.len() <= highlight_limit)
        .map(|lang| {
            let rope = Rope::from(source);
            let mut highlighter = SyntaxHighlighter::new(lang);
            highlighter.update(None, &rope, None);
            highlighter
                .styles(&(0..source.len()), highlight_theme)
                .into_iter()
                .filter(|(range, style)| {
                    !range.is_empty()
                        && (style.color.is_some()
                            || style.font_weight.is_some()
                            || style.font_style.is_some()
                            || style.underline.is_some())
                })
                .collect()
        })
        .unwrap_or_default();

    let mut lines = Vec::new();
    let mut style_cursor = 0usize;
    let mut offset = 0usize;
    for raw_line in source.split_inclusive('\n') {
        let line_len = raw_line
            .strip_suffix("\r\n")
            .or_else(|| raw_line.strip_suffix('\n'))
            .map(str::len)
            .unwrap_or(raw_line.len());
        let line_start = offset;
        let line_end = line_start + line_len;
        let line_str = &source[line_start..line_end];

        while style_cursor < doc_styles.len() && doc_styles[style_cursor].0.end <= line_start {
            style_cursor += 1;
        }
        let mut line_highlights = Vec::new();
        let mut idx = style_cursor;
        while idx < doc_styles.len() && doc_styles[idx].0.start < line_end {
            let (ref range, style) = doc_styles[idx];
            let start = range.start.max(line_start) - line_start;
            let end = range.end.min(line_end) - line_start;
            if start < end && line_str.is_char_boundary(start) && line_str.is_char_boundary(end) {
                line_highlights.push((start..end, style));
            }
            if range.end <= line_end {
                idx += 1;
            } else {
                break;
            }
        }

        let text = if line_str.is_empty() {
            SharedString::from(" ")
        } else {
            SharedString::from(line_str.to_owned())
        };
        lines.push(HighlightedLine {
            text,
            highlights: line_highlights,
        });
        offset += raw_line.len();
    }
    lines
}

fn cached_highlighted_lines(
    text: &Arc<String>,
    path: Option<&Path>,
    highlight_theme: &Arc<HighlightTheme>,
) -> Arc<Vec<HighlightedLine>> {
    let text_ptr = Arc::as_ptr(text) as usize;
    let text_len = text.len();
    let language = language_for_path(path);
    let theme_ptr = Arc::as_ptr(highlight_theme) as usize;

    PREVIEW_HIGHLIGHT_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(entry) = cache.as_ref()
            && entry.text_ptr == text_ptr
            && entry.text_len == text_len
            && entry.language == language
            && entry.theme_ptr == theme_ptr
        {
            return Arc::clone(&entry.lines);
        }
        let lines = Arc::new(highlight_lines_for_source(
            text.as_str(),
            language,
            highlight_theme.as_ref(),
        ));
        *cache = Some(HighlightCacheEntry {
            text_ptr,
            text_len,
            language,
            theme_ptr,
            lines: Arc::clone(&lines),
        });
        lines
    })
}

fn render_text_preview(
    text: &Arc<String>,
    path: Option<&Path>,
    highlight_theme: &Arc<HighlightTheme>,
    mono_font_size: gpui_kit::Pixels,
    scroll_handle: &UniformListScrollHandle,
    colors: ThemeColor,
) -> AnyElement {
    let lines = cached_highlighted_lines(text, path, highlight_theme);
    let line_count = lines.len();
    let max_digits = line_count.max(1).to_string().len();
    let gutter_width = px((max_digits as f32 * f32::from(mono_font_size) * 0.65 + 24.0).max(48.0));
    let row_height = px((f32::from(mono_font_size) * 1.55).ceil().max(18.0));
    let list_lines = Arc::clone(&lines);

    div()
        .debug_selector(|| "file-preview-text".into())
        .flex_1()
        .min_h_0()
        .min_w_0()
        .relative()
        .overflow_hidden()
        .bg(colors.background)
        .font_family("ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace")
        .text_size(mono_font_size)
        .child(
            uniform_list("file-preview-text-list", line_count, move |range, _, _| {
                range
                    .map(|index| {
                        let line = &list_lines[index];
                        let number = (index + 1).to_string();
                        let content = if line.highlights.is_empty() {
                            div()
                                .flex_1()
                                .min_w_0()
                                .pr_4()
                                .text_color(colors.foreground)
                                .whitespace_nowrap()
                                .child(line.text.clone())
                                .into_any_element()
                        } else {
                            div()
                                .flex_1()
                                .min_w_0()
                                .pr_4()
                                .text_color(colors.foreground)
                                .whitespace_nowrap()
                                .child(
                                    StyledText::new(line.text.clone())
                                        .with_highlights(line.highlights.clone()),
                                )
                                .into_any_element()
                        };
                        div()
                            .h(row_height)
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_center()
                            .hover(|row| row.bg(colors.accent.opacity(0.25)))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .w(gutter_width)
                                    .pr_3()
                                    .text_right()
                                    .text_color(colors.muted_foreground.opacity(0.75))
                                    .child(number),
                            )
                            .child(content)
                    })
                    .collect()
            })
            .size_full()
            .py_2()
            .track_scroll(scroll_handle),
        )
        .vertical_scrollbar(scroll_handle)
        .into_any_element()
}

fn render_image_preview(side: &ImageDiffSide, colors: ThemeColor) -> AnyElement {
    let format = match side.format {
        DiffImageFormat::Png => ImageFormat::Png,
        DiffImageFormat::Jpeg => ImageFormat::Jpeg,
        DiffImageFormat::Webp => ImageFormat::Webp,
        DiffImageFormat::Gif => ImageFormat::Gif,
        DiffImageFormat::Svg => ImageFormat::Svg,
        DiffImageFormat::Bmp => ImageFormat::Bmp,
        DiffImageFormat::Tiff => ImageFormat::Tiff,
        DiffImageFormat::Ico => ImageFormat::Ico,
    };
    let gpui_img = Arc::new(Image::from_bytes(format, side.bytes.as_ref().clone()));

    div()
        .debug_selector(|| "file-preview-image".into())
        .flex_1()
        .min_h_0()
        .overflow_y_scrollbar()
        .p_6()
        .flex()
        .items_center()
        .justify_center()
        .bg(colors.background)
        .child(
            img(gpui_img)
                .max_w_full()
                .max_h(px(560.0))
                .object_fit(ObjectFit::Contain),
        )
        .into_any_element()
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
                .child(
                    div()
                        .text_color(colors.muted_foreground)
                        .child(description),
                )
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
    use super::*;

    #[test]
    fn language_for_path_maps_common_extensions_and_filenames() {
        assert_eq!(
            language_for_path(Some(Path::new("src/main.rs"))),
            Some("rust")
        );
        assert_eq!(language_for_path(Some(Path::new("app.tsx"))), Some("tsx"));
        assert_eq!(
            language_for_path(Some(Path::new("script.py"))),
            Some("python")
        );
        assert_eq!(
            language_for_path(Some(Path::new("Makefile"))),
            Some("make")
        );
        assert_eq!(
            language_for_path(Some(Path::new("Cargo.lock"))),
            Some("toml")
        );
        assert_eq!(language_for_path(Some(Path::new("notes.unknown"))), None);
    }

    #[test]
    fn syntax_highlighter_produces_styles_for_rust_and_typescript() {
        let theme = HighlightTheme::default_dark();
        let rust_lines = highlight_lines_for_source(
            "fn main() {\n    let count: usize = 42;\n}\n",
            Some("rust"),
            &theme,
        );
        assert_eq!(rust_lines.len(), 3);
        assert!(
            rust_lines.iter().any(|line| !line.highlights.is_empty()),
            "rust source must produce tree-sitter syntax highlights"
        );

        let ts_lines = highlight_lines_for_source(
            "export const greet = (name: string): string => `hi ${name}`;\n",
            Some("typescript"),
            &theme,
        );
        assert_eq!(ts_lines.len(), 1);
        assert!(
            !ts_lines[0].highlights.is_empty(),
            "typescript source must produce tree-sitter syntax highlights"
        );
    }

    #[test]
    fn large_markdown_skips_synchronous_tree_sitter_and_preserves_all_lines() {
        let theme = HighlightTheme::default_dark();
        let mut large_md = String::with_capacity(MAX_MARKDOWN_TREE_SITTER_BYTES + 2048);
        for i in 0..800 {
            large_md.push_str(&format!("## Heading {i}\nSome paragraph text for line {i}.\n\n"));
        }
        assert!(large_md.len() > MAX_MARKDOWN_TREE_SITTER_BYTES);
        let lines = highlight_lines_for_source(&large_md, Some("markdown"), &theme);
        assert_eq!(lines.len(), 2400);
        assert!(lines.iter().all(|line| line.highlights.is_empty()));
    }
}
