use std::ops::Range;
use std::path::Path;

use githunk_diff::{DiffLineRange, DiffSide, DisplayRowKind, LineKind, ProjectedDiff};
#[cfg(not(target_family = "wasm"))]
use gpui_kit::{ClipboardItem, Image, ImageFormat};
use gpui_kit::{Context, Hsla};

use crate::shell::AppShell;

/// Resolved SVG text styling for a byte range of code.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SvgTokenStyle {
    pub color_hex: Option<String>,
    pub bold: bool,
    pub italic: bool,
}

/// One projected code/diff line captured directly from the live diff view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeImageLine {
    pub line_no: usize,
    pub kind: LineKind,
    pub text: String,
    /// Inline word/character diff highlight byte ranges inside `text`.
    pub word_highlights: Vec<Range<usize>>,
}

/// Live visual palette and typography captured directly from `cx.theme()`.
#[derive(Clone, Debug, PartialEq)]
pub struct CodeImagePalette {
    pub backdrop_start: String,
    pub backdrop_end: String,
    pub background: String,
    pub border: String,
    pub title_fg: String,
    pub gutter_fg: String,
    pub code_fg: String,
    pub added_row_bg: String,
    pub added_word_bg: String,
    pub added_sign_fg: String,
    pub removed_row_bg: String,
    pub removed_word_bg: String,
    pub removed_sign_fg: String,
    pub mono_font_family: String,
    pub ui_font_family: String,
    pub font_size: f32,
    pub line_height: f32,
}

fn hsla_to_hex(hsla: Hsla) -> String {
    let rgb = hsla.to_rgb();
    let r = (rgb.r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (rgb.g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (rgb.b.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn hsla_to_css_rgba(hsla: Hsla) -> String {
    let rgb = hsla.to_rgb();
    let r = (rgb.r.clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (rgb.g.clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (rgb.b.clamp(0.0, 1.0) * 255.0).round() as u8;
    let a = hsla.a.clamp(0.0, 1.0);
    format!("rgba({r},{g},{b},{a:.3})")
}

impl CodeImagePalette {
    /// Builds a palette matching the live theme colors and typography 1:1.
    pub fn from_theme(theme: &gpui_kit::component::Theme) -> Self {
        let colors = theme.colors;
        let font_size = f32::from(theme.mono_font_size).clamp(11.0, 20.0);
        let line_height = (font_size * 1.65).round().max(font_size + 6.0);
        let mono_family = theme.mono_font_family.trim();
        let ui_family = theme.font_family.trim();
        let mono_font_family = if mono_family.is_empty() {
            "Menlo, Consolas, 'DejaVu Sans Mono', 'PingFang SC', 'Microsoft YaHei', 'Noto Sans CJK SC', monospace".to_owned()
        } else {
            format!(
                "'{mono_family}', Menlo, Consolas, 'DejaVu Sans Mono', 'PingFang SC', 'Microsoft YaHei', 'Noto Sans CJK SC', monospace"
            )
        };
        let ui_font_family = if ui_family.is_empty() {
            "system-ui, -apple-system, 'Segoe UI', 'PingFang SC', 'Microsoft YaHei', 'Noto Sans CJK SC', sans-serif".to_owned()
        } else {
            format!(
                "'{ui_family}', system-ui, -apple-system, 'Segoe UI', 'PingFang SC', 'Microsoft YaHei', 'Noto Sans CJK SC', sans-serif"
            )
        };
        let (backdrop_start, backdrop_end) = if theme.mode.is_dark() {
            (
                hsla_to_hex(colors.muted.opacity(1.0)),
                hsla_to_hex(colors.background.opacity(1.0)),
            )
        } else {
            (
                hsla_to_hex(colors.muted.opacity(1.0)),
                hsla_to_hex(colors.secondary.opacity(1.0)),
            )
        };
        Self {
            backdrop_start,
            backdrop_end,
            background: hsla_to_hex(colors.background),
            border: hsla_to_css_rgba(colors.border),
            title_fg: hsla_to_hex(colors.foreground),
            gutter_fg: hsla_to_hex(colors.muted_foreground),
            code_fg: hsla_to_hex(colors.foreground),
            // Exact opacities from `crates/diff/src/row_chrome.rs`.
            added_row_bg: hsla_to_css_rgba(colors.success.opacity(0.11)),
            added_word_bg: hsla_to_css_rgba(colors.success.opacity(0.32)),
            added_sign_fg: hsla_to_hex(colors.success),
            removed_row_bg: hsla_to_css_rgba(colors.danger.opacity(0.11)),
            removed_word_bg: hsla_to_css_rgba(colors.danger.opacity(0.32)),
            removed_sign_fg: hsla_to_hex(colors.danger),
            mono_font_family,
            ui_font_family,
            font_size,
            line_height,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CodeImagePayload {
    pub title: String,
    pub lines: Vec<CodeImageLine>,
    pub palette: CodeImagePalette,
    pub highlights: Vec<(Range<usize>, SvgTokenStyle)>,
}

/// Extracts exact projected diff lines (preserving `LineKind`, line numbers, and
/// inline word/character diff highlight ranges) for `range`.
pub fn extract_diff_image_lines(
    projected: &ProjectedDiff,
    range: &DiffLineRange,
) -> Vec<CodeImageLine> {
    let lo = range.start().min(range.end());
    let hi = range.start().max(range.end());
    let target_side = range.side();
    let mut out = Vec::new();
    for row in &projected.rows {
        match &row.kind {
            DisplayRowKind::UnifiedLine {
                kind,
                old_line,
                new_line,
                text,
                word_highlights,
                ..
            } => {
                let line_no = match target_side {
                    DiffSide::Original => old_line.or(*new_line),
                    DiffSide::Modified => new_line.or(*old_line),
                };
                if let Some(ln) = line_no
                    && ln >= lo
                    && ln <= hi
                {
                    let side_matches = match target_side {
                        DiffSide::Original => old_line.is_some(),
                        DiffSide::Modified => new_line.is_some(),
                    };
                    if side_matches {
                        out.push(CodeImageLine {
                            line_no: ln,
                            kind: *kind,
                            text: text.to_string(),
                            word_highlights: word_highlights.as_slice().to_vec(),
                        });
                    }
                }
            }
            DisplayRowKind::SplitLine { left, right, .. } => {
                let cell = match target_side {
                    DiffSide::Original => left.as_ref(),
                    DiffSide::Modified => right.as_ref(),
                };
                if let Some(cell) = cell
                    && cell.line_no >= lo
                    && cell.line_no <= hi
                {
                    out.push(CodeImageLine {
                        line_no: cell.line_no,
                        kind: cell.kind,
                        text: cell.text.to_string(),
                        word_highlights: cell.word_highlights.as_slice().to_vec(),
                    });
                }
            }
            _ => {}
        }
    }
    out
}

/// Fallback: builds plain `Context` lines from copied text when no projected
/// diff rows match the selection.
pub fn plain_code_image_lines(code: &str, start_line: usize) -> Vec<CodeImageLine> {
    let normalized = code.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<String> = normalized.split('\n').map(str::to_owned).collect();
    if lines.len() > 1 && lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    let start = start_line.max(1);
    lines
        .into_iter()
        .enumerate()
        .map(|(i, text)| CodeImageLine {
            line_no: start + i,
            kind: LineKind::Context,
            text,
            word_highlights: Vec::new(),
        })
        .collect()
}

fn highlight_style_to_svg(style: &gpui_kit::HighlightStyle) -> SvgTokenStyle {
    let color_hex = style.color.map(hsla_to_hex);
    let bold = style
        .font_weight
        .is_some_and(|w| w >= gpui_kit::FontWeight::SEMIBOLD);
    let italic = style
        .font_style
        .is_some_and(|s| matches!(s, gpui_kit::FontStyle::Italic));
    SvgTokenStyle {
        color_hex,
        bold,
        italic,
    }
}

/// Converts per-line `HighlightStyle` spans reused from `NativeDiffState`'s
/// syntax highlighter cache into byte-offset SVG spans matching `lines`.
pub fn highlight_styles_to_svg_spans(
    lines: &[CodeImageLine],
    per_line_styles: &[Vec<(Range<usize>, gpui_kit::HighlightStyle)>],
) -> Vec<(Range<usize>, SvgTokenStyle)> {
    let mut out = Vec::new();
    let mut byte_cursor = 0usize;
    for (line, styles) in lines.iter().zip(per_line_styles.iter()) {
        for (range, style) in styles {
            if range.start < range.end
                && range.end <= line.text.len()
                && line.text.is_char_boundary(range.start)
                && line.text.is_char_boundary(range.end)
            {
                out.push((
                    (byte_cursor + range.start)..(byte_cursor + range.end),
                    highlight_style_to_svg(style),
                ));
            }
        }
        byte_cursor += line.text.len() + 1;
    }
    out
}

/// Computes Tree-sitter syntax highlight spans for `lines` joined with `\n`
/// using the file path's detected language and the active GPUI `HighlightTheme`.
pub fn compute_code_image_highlights(
    path: &str,
    lines: &[CodeImageLine],
    theme: &gpui_kit::component::highlighter::HighlightTheme,
) -> Vec<(Range<usize>, SvgTokenStyle)> {
    let joined = lines
        .iter()
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    if joined.is_empty() {
        return Vec::new();
    }
    let Some(language) = crate::shell::diff_trees::extra_language_for_path(path)
        .map(str::to_owned)
        .or_else(|| githunk_diff::detect_language(Path::new(path)))
    else {
        return Vec::new();
    };
    githunk_ui::syntax::highlight_source_with_injections(&language, &joined, theme)
        .into_iter()
        .map(|(range, style)| (range, highlight_style_to_svg(&style)))
        .collect()
}

impl AppShell {
    pub fn copy_code_as_image(&mut self, payload: CodeImagePayload, cx: &mut Context<Self>) {
        #[cfg(not(target_family = "wasm"))]
        {
            #[cfg(any(test, feature = "test-support"))]
            {
                self.finish_copy_code_as_image(render_code_snapshot_png(&payload), cx);
            }
            #[cfg(not(any(test, feature = "test-support")))]
            {
                let app = cx.weak_entity();
                let render = cx
                    .background_executor()
                    .spawn(async move { render_code_snapshot_png(&payload) });
                cx.spawn(async move |_, cx| {
                    let result = render.await;
                    let _ = app.update(cx, |app, cx| {
                        app.finish_copy_code_as_image(result, cx);
                    });
                })
                .detach();
            }
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = payload;
            self.notify_code_image_status(
                crate::t!(
                    "code_menu.copy_as_image_failed",
                    error = "unsupported on web"
                )
                .to_string(),
                cx,
            );
        }
    }

    #[cfg(not(target_family = "wasm"))]
    fn finish_copy_code_as_image(
        &mut self,
        result: Result<Vec<u8>, String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(png_bytes) => {
                let image = Image::from_bytes(ImageFormat::Png, png_bytes);
                cx.write_to_clipboard(ClipboardItem::new_image(&image));
                self.notify_code_image_status(crate::t!("code_menu.copied_image").to_string(), cx);
            }
            Err(err) => {
                log::warn!("failed to render code snapshot image: {err}");
                self.notify_code_image_status(
                    crate::t!("code_menu.copy_as_image_failed", error = &err).to_string(),
                    cx,
                );
            }
        }
    }

    fn notify_code_image_status(&mut self, msg: String, cx: &mut Context<Self>) {
        if let Some(tab) = self.active_tab() {
            tab.update(cx, |tab, cx| {
                tab.notice = Some(msg);
                cx.notify();
            });
        }
    }
}

#[cfg(any(not(target_family = "wasm"), test))]
fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // Strip XML-invalid control characters (tabs/newlines handled separately).
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Estimates display width in em-units for monospace code sizing (CJK chars count as ~2 cols).
#[cfg(any(not(target_family = "wasm"), test))]
fn estimate_monospace_columns(text: &str) -> usize {
    text.chars()
        .map(|ch| {
            if ch == '\t' {
                4
            } else if ch.is_ascii() {
                1
            } else {
                2
            }
        })
        .sum()
}

#[cfg(any(not(target_family = "wasm"), test))]
fn format_line_tspans(
    line: &str,
    line_byte_start: usize,
    highlights: &[(Range<usize>, SvgTokenStyle)],
) -> String {
    use std::fmt::Write as _;
    let line_byte_end = line_byte_start + line.len();
    let mut overlapping: Vec<(usize, usize, &SvgTokenStyle)> = highlights
        .iter()
        .filter_map(|(r, style)| {
            let s = r.start.max(line_byte_start);
            let e = r.end.min(line_byte_end);
            (s < e).then(|| (s - line_byte_start, e - line_byte_start, style))
        })
        .collect();
    if overlapping.is_empty() {
        return escape_xml(&line.replace('\t', "    "));
    }
    overlapping.sort_by_key(|(s, e, _)| (*s, *e));

    let mut out = String::with_capacity(line.len() * 2);
    let mut cursor = 0usize;
    for (s, e, style) in overlapping {
        if e <= cursor || !line.is_char_boundary(s) || !line.is_char_boundary(e) {
            continue;
        }
        let s = s.max(cursor);
        if s > cursor {
            out.push_str(&escape_xml(&line[cursor..s].replace('\t', "    ")));
        }
        let segment = escape_xml(&line[s..e].replace('\t', "    "));
        if !segment.is_empty() {
            let has_attr = style.color_hex.is_some() || style.bold || style.italic;
            if has_attr {
                out.push_str("<tspan");
                if let Some(color) = style.color_hex.as_deref() {
                    let _ = write!(out, r#" fill="{color}""#);
                }
                if style.bold {
                    out.push_str(r#" font-weight="bold""#);
                }
                if style.italic {
                    out.push_str(r#" font-style="italic""#);
                }
                out.push('>');
                out.push_str(&segment);
                out.push_str("</tspan>");
            } else {
                out.push_str(&segment);
            }
        }
        cursor = e;
    }
    if cursor < line.len() {
        out.push_str(&escape_xml(&line[cursor..].replace('\t', "    ")));
    }
    out
}

#[cfg(any(not(target_family = "wasm"), test))]
pub(crate) fn build_code_snapshot_svg(payload: &CodeImagePayload) -> (String, u32, u32) {
    let palette = &payload.palette;
    let empty_fallback;
    let lines: &[CodeImageLine] = if payload.lines.is_empty() {
        empty_fallback = [CodeImageLine {
            line_no: 1,
            kind: LineKind::Context,
            text: String::new(),
            word_highlights: Vec::new(),
        }];
        &empty_fallback
    } else {
        &payload.lines
    };

    let show_diff_chrome = lines.iter().any(|l| l.kind != LineKind::Context);
    let font_size = palette.font_size;
    let char_width = font_size * 0.605;
    let line_height = palette.line_height;
    let header_h = 36.0_f32;
    let body_pad_y = 8.0_f32;
    let code_pad_right = 20.0_f32;
    let outer_pad = 16.0_f32;

    let max_line_no = lines.iter().map(|l| l.line_no).max().unwrap_or(1);
    let max_digits = max_line_no.to_string().len().max(2);
    let line_num_w = (max_digits as f32 * char_width + 12.0).ceil();
    let sign_w = if show_diff_chrome { 18.0_f32 } else { 10.0_f32 };
    let gutter_w = line_num_w + sign_w;

    let max_code_cols = lines
        .iter()
        .map(|l| estimate_monospace_columns(&l.text))
        .max()
        .unwrap_or(1)
        .max(20);
    let title_cols = estimate_monospace_columns(&payload.title);
    let content_w = gutter_w + (max_code_cols as f32 * char_width) + code_pad_right;
    let title_w = (title_cols as f32 * 7.5) + 140.0;
    let card_w = content_w.max(title_w).clamp(420.0, 1400.0).ceil();
    let card_h = (header_h + body_pad_y * 2.0 + lines.len() as f32 * line_height).ceil();

    let canvas_w = (card_w + outer_pad * 2.0).ceil() as u32;
    let canvas_h = (card_h + outer_pad * 2.0).ceil() as u32;

    let mut svg = String::with_capacity(1536 + lines.len() * 256);
    use std::fmt::Write as _;
    let _ = write!(
        svg,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{canvas_w}" height="{canvas_h}" viewBox="0 0 {canvas_w} {canvas_h}">
  <defs>
    <linearGradient id="bg" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="{bg_start}"/>
      <stop offset="100%" stop-color="{bg_end}"/>
    </linearGradient>
    <clipPath id="card-clip">
      <rect x="{outer_pad}" y="{outer_pad}" width="{card_w}" height="{card_h}" rx="10" ry="10"/>
    </clipPath>
  </defs>
  <rect x="0" y="0" width="{canvas_w}" height="{canvas_h}" fill="url(#bg)"/>
  <rect x="{outer_pad}" y="{outer_pad}" width="{card_w}" height="{card_h}" rx="10" ry="10" fill="{card_bg}" stroke="{border}" stroke-width="1"/>
  <g clip-path="url(#card-clip)">
    <line x1="{outer_pad}" y1="{header_y}" x2="{card_right}" y2="{header_y}" stroke="{border}" stroke-width="1"/>
    <circle cx="{dot1_x}" cy="{dot_y}" r="5" fill="#ff5e57"/>
    <circle cx="{dot2_x}" cy="{dot_y}" r="5" fill="#ffbd2e"/>
    <circle cx="{dot3_x}" cy="{dot_y}" r="5" fill="#26c940"/>
    <text x="{title_x}" y="{title_y}" fill="{title_fg}" font-family="{ui_font}" font-size="12" font-weight="500" text-anchor="middle">{title}</text>
"##,
        bg_start = palette.backdrop_start,
        bg_end = palette.backdrop_end,
        card_bg = palette.background,
        border = palette.border,
        header_y = outer_pad + header_h,
        card_right = outer_pad + card_w,
        dot1_x = outer_pad + 16.0,
        dot2_x = outer_pad + 34.0,
        dot3_x = outer_pad + 52.0,
        dot_y = outer_pad + header_h / 2.0,
        title_x = outer_pad + card_w / 2.0,
        title_y = outer_pad + header_h / 2.0 + 4.0,
        title_fg = palette.title_fg,
        ui_font = palette.ui_font_family,
        title = escape_xml(&payload.title),
    );

    let top_y = outer_pad + header_h + body_pad_y;
    let num_x = outer_pad + line_num_w - 4.0;
    let sign_x = outer_pad + line_num_w + 4.0;
    let code_x = outer_pad + gutter_w;
    let text_offset_y = (line_height + font_size * 0.72) / 2.0;

    let mut byte_cursor = 0usize;
    for (idx, line) in lines.iter().enumerate() {
        let row_y = top_y + idx as f32 * line_height;
        let baseline_y = row_y + text_offset_y;

        // 1. Exact diff row background tint.
        let (row_bg, sign, sign_color, word_bg) = match line.kind {
            LineKind::Added => (
                Some(palette.added_row_bg.as_str()),
                "+",
                palette.added_sign_fg.as_str(),
                Some(palette.added_word_bg.as_str()),
            ),
            LineKind::Removed => (
                Some(palette.removed_row_bg.as_str()),
                "-",
                palette.removed_sign_fg.as_str(),
                Some(palette.removed_word_bg.as_str()),
            ),
            LineKind::Context => (None, " ", palette.gutter_fg.as_str(), None),
        };
        if let Some(bg) = row_bg {
            let _ = writeln!(
                svg,
                r#"    <rect x="{outer_pad}" y="{row_y}" width="{card_w}" height="{line_height}" fill="{bg}"/>"#
            );
        }

        // 2. Inline word/character diff highlight rectangles behind the text.
        if let Some(wbg) = word_bg {
            for r in &line.word_highlights {
                if r.start < r.end
                    && r.end <= line.text.len()
                    && line.text.is_char_boundary(r.start)
                    && line.text.is_char_boundary(r.end)
                {
                    let start_col = estimate_monospace_columns(&line.text[..r.start]);
                    let span_cols = estimate_monospace_columns(&line.text[r.start..r.end]);
                    if span_cols > 0 {
                        let hx = code_x + start_col as f32 * char_width;
                        let hw = span_cols as f32 * char_width;
                        let _ = writeln!(
                            svg,
                            r#"    <rect x="{hx:.2}" y="{row_y:.2}" width="{hw:.2}" height="{line_height:.2}" rx="2" fill="{wbg}"/>"#
                        );
                    }
                }
            }
        }

        // 3. Line number and diff sign (`+` / `-`).
        let _ = writeln!(
            svg,
            r#"    <text x="{num_x}" y="{baseline_y:.2}" fill="{gutter_fg}" font-family="{mono_font}" font-size="{font_size}" text-anchor="end">{}</text>"#,
            line.line_no,
            gutter_fg = palette.gutter_fg,
            mono_font = palette.mono_font_family,
        );
        if show_diff_chrome && sign != " " {
            let _ = writeln!(
                svg,
                r#"    <text x="{sign_x}" y="{baseline_y:.2}" fill="{sign_color}" font-family="{mono_font}" font-size="{font_size}">{sign}</text>"#,
                mono_font = palette.mono_font_family,
            );
        }

        // 4. Syntax-highlighted code text.
        if !line.text.is_empty() {
            let content = format_line_tspans(&line.text, byte_cursor, &payload.highlights);
            let _ = writeln!(
                svg,
                r#"    <text x="{code_x}" y="{baseline_y:.2}" fill="{code_fg}" font-family="{mono_font}" font-size="{font_size}" xml:space="preserve">{content}</text>"#,
                code_fg = palette.code_fg,
                mono_font = palette.mono_font_family,
            );
        }
        byte_cursor += line.text.len() + 1;
    }

    svg.push_str("  </g>\n</svg>\n");
    (svg, canvas_w, canvas_h)
}

#[cfg(not(target_family = "wasm"))]
fn shared_fontdb() -> std::sync::Arc<resvg::usvg::fontdb::Database> {
    use std::sync::{Arc, OnceLock};
    static FONT_DB: OnceLock<Arc<resvg::usvg::fontdb::Database>> = OnceLock::new();
    Arc::clone(FONT_DB.get_or_init(|| {
        let mut db = resvg::usvg::fontdb::Database::new();
        db.load_system_fonts();
        Arc::new(db)
    }))
}

#[cfg(not(target_family = "wasm"))]
fn render_code_snapshot_png(payload: &CodeImagePayload) -> Result<Vec<u8>, String> {
    let (svg, canvas_w, canvas_h) = build_code_snapshot_svg(payload);
    let scale = 2.0_f32;
    let pixel_w = (canvas_w as f32 * scale).ceil() as u32;
    let pixel_h = (canvas_h as f32 * scale).ceil() as u32;

    let options = resvg::usvg::Options {
        fontdb: shared_fontdb(),
        ..Default::default()
    };
    let tree =
        resvg::usvg::Tree::from_str(&svg, &options).map_err(|e| format!("parse svg: {e}"))?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pixel_w, pixel_h)
        .ok_or_else(|| format!("allocate pixmap {pixel_w}x{pixel_h}"))?;
    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    pixmap.encode_png().map_err(|e| format!("encode png: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_palette() -> CodeImagePalette {
        CodeImagePalette {
            backdrop_start: "#1c212e".to_owned(),
            backdrop_end: "#14171f".to_owned(),
            background: "#1a1c24".to_owned(),
            border: "rgba(255,255,255,0.120)".to_owned(),
            title_fg: "#bfc7d6".to_owned(),
            gutter_fg: "#737d8f".to_owned(),
            code_fg: "#e6ebf5".to_owned(),
            added_row_bg: "rgba(40,200,90,0.110)".to_owned(),
            added_word_bg: "rgba(40,200,90,0.320)".to_owned(),
            added_sign_fg: "#28c85a".to_owned(),
            removed_row_bg: "rgba(230,70,70,0.110)".to_owned(),
            removed_word_bg: "rgba(230,70,70,0.320)".to_owned(),
            removed_sign_fg: "#e64646".to_owned(),
            mono_font_family: "Menlo, monospace".to_owned(),
            ui_font_family: "system-ui, sans-serif".to_owned(),
            font_size: 13.0,
            line_height: 21.0,
        }
    }

    #[test]
    fn code_image_payload_preserves_diff_metadata() {
        let payload = CodeImagePayload {
            title: "src/main.rs".to_owned(),
            lines: vec![CodeImageLine {
                line_no: 10,
                kind: LineKind::Added,
                text: "let x = 2;".to_owned(),
                word_highlights: vec![Range { start: 8, end: 9 }],
            }],
            palette: test_palette(),
            highlights: Vec::new(),
        };
        let (svg, _, _) = build_code_snapshot_svg(&payload);
        assert!(svg.contains("rgba(40,200,90,0.110)"));
        assert!(svg.contains("rgba(40,200,90,0.320)"));
        assert!(svg.contains(">+<"));
    }

    #[test]
    fn build_code_snapshot_svg_escapes_xml_expands_tabs_and_emits_tspans() {
        let payload = CodeImagePayload {
            title: "src/<demo>&.rs".to_owned(),
            lines: plain_code_image_lines("\tif a < b && c > d { \"ok\" }", 5),
            palette: test_palette(),
            highlights: vec![(
                1..3,
                SvgTokenStyle {
                    color_hex: Some("#cc5500".to_owned()),
                    bold: true,
                    italic: false,
                },
            )],
        };
        let (svg, w, h) = build_code_snapshot_svg(&payload);
        assert!(w >= 452 && h > 70);
        assert!(svg.contains("src/&lt;demo&gt;&amp;.rs"));
        assert!(svg.contains(r##"<tspan fill="#cc5500" font-weight="bold">if</tspan>"##));
        assert!(svg.contains(" a &lt; b &amp;&amp; c &gt; d { &quot;ok&quot; }"));
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn render_code_snapshot_png_produces_valid_png_header() {
        let theme = gpui_kit::component::highlighter::HighlightTheme::default_dark();
        let lines = vec![
            CodeImageLine {
                line_no: 1,
                kind: LineKind::Removed,
                text: "fn old() {".to_owned(),
                word_highlights: vec![Range { start: 3, end: 6 }],
            },
            CodeImageLine {
                line_no: 1,
                kind: LineKind::Added,
                text: "fn greet() {".to_owned(),
                word_highlights: vec![Range { start: 3, end: 8 }],
            },
            CodeImageLine {
                line_no: 2,
                kind: LineKind::Context,
                text: "    println!(\"你好\");\n}".to_owned(),
                word_highlights: Vec::new(),
            },
        ];
        let highlights =
            compute_code_image_highlights("crates/demo/lib.rs", &lines, theme.as_ref());
        assert!(
            !highlights.is_empty(),
            "rust code should produce highlight spans"
        );
        let payload = CodeImagePayload {
            title: "crates/demo/lib.rs".to_owned(),
            lines,
            palette: test_palette(),
            highlights,
        };
        let bytes = render_code_snapshot_png(&payload).expect("render png");
        assert!(bytes.len() > 100);
        assert_eq!(&bytes[0..8], b"\x89PNG\r\n\x1a\n");
    }

    #[test]
    fn highlight_styles_to_svg_spans_offsets_lines_and_skips_invalid_ranges() {
        let lines = vec![
            CodeImageLine {
                line_no: 1,
                kind: LineKind::Context,
                text: "let x = 1;".to_owned(),
                word_highlights: Vec::new(),
            },
            CodeImageLine {
                line_no: 2,
                kind: LineKind::Added,
                text: "你好 world".to_owned(),
                word_highlights: Vec::new(),
            },
        ];
        let keyword = gpui_kit::HighlightStyle {
            color: Some(gpui_kit::rgb(0xff0000).into()),
            font_weight: Some(gpui_kit::FontWeight::BOLD),
            font_style: Some(gpui_kit::FontStyle::Italic),
            ..Default::default()
        };
        let per_line = vec![
            vec![
                (0..3, keyword),
                (5..5, keyword),   // empty range skipped
                (0..999, keyword), // out-of-bounds skipped
            ],
            vec![
                (1..4, keyword), // mid-char boundary skipped
                (7..12, keyword),
            ],
        ];
        let spans = highlight_styles_to_svg_spans(&lines, &per_line);
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0].0, 0..3);
        assert_eq!(
            spans[0].1,
            SvgTokenStyle {
                color_hex: Some("#ff0000".to_owned()),
                bold: true,
                italic: true,
            }
        );
        // Line 1 is 10 bytes + 1 newline byte = offset 11; 11 + 7..11 + 12 = 18..23.
        assert_eq!(spans[1].0, 18..23);
    }
}
