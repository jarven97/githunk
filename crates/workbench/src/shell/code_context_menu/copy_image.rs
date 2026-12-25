use gpui_kit::{ClipboardItem, Context, Image, ImageFormat};

use crate::shell::AppShell;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeImagePayload {
    pub title: String,
    pub code: String,
    pub start_line: usize,
    pub is_dark: bool,
}

impl AppShell {
    pub fn copy_code_as_image(&mut self, payload: CodeImagePayload, cx: &mut Context<Self>) {
        #[cfg(not(target_family = "wasm"))]
        {
            match render_code_snapshot_png(&payload) {
                Ok(png_bytes) => {
                    let image = Image::from_bytes(ImageFormat::Png, png_bytes);
                    cx.write_to_clipboard(ClipboardItem::new_image(&image));
                    self.notify_code_image_status(
                        crate::t!("code_menu.copied_image").to_string(),
                        cx,
                    );
                }
                Err(err) => {
                    log::warn!("failed to render code snapshot image: {err}");
                    self.notify_code_image_status(
                        crate::t!("code_menu.copy_as_image_failed").to_string(),
                        cx,
                    );
                }
            }
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = payload;
            self.notify_code_image_status(
                crate::t!("code_menu.copy_as_image_failed").to_string(),
                cx,
            );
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

fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // Strip XML-invalid control characters (keep tab/newline/CR handled separately).
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Estimates display width in em-units for monospace code sizing (CJK chars count as ~2 cols).
fn estimate_monospace_columns(text: &str) -> usize {
    text.chars()
        .map(|ch| if ch.is_ascii() { 1 } else { 2 })
        .sum()
}

pub(crate) fn build_code_snapshot_svg(payload: &CodeImagePayload) -> (String, u32, u32) {
    let normalized = payload.code.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<String> = normalized
        .split('\n')
        .map(|line| line.replace('\t', "    "))
        .collect();
    if lines.len() > 1 && lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    if lines.is_empty() {
        lines.push(String::new());
    }

    let start_line = payload.start_line.max(1);
    let font_size = 13.0_f32;
    let char_width = 7.9_f32;
    let line_height = 20.0_f32;
    let header_h = 38.0_f32;
    let body_pad_x = 18.0_f32;
    let body_pad_y = 14.0_f32;
    let outer_pad = 24.0_f32;

    let max_line_no = start_line.saturating_add(lines.len().saturating_sub(1));
    let max_digits = max_line_no.to_string().len().max(2);
    let gutter_w = max_digits as f32 * 8.5 + 22.0;

    let max_code_cols = lines
        .iter()
        .map(|l| estimate_monospace_columns(l))
        .max()
        .unwrap_or(1)
        .max(20);
    let title_cols = estimate_monospace_columns(&payload.title);
    let content_w = gutter_w + (max_code_cols as f32 * char_width) + body_pad_x * 2.0;
    let title_w = (title_cols as f32 * 7.5) + 140.0;
    let card_w = content_w.max(title_w).clamp(420.0, 1200.0).ceil();
    let card_h = (header_h + body_pad_y * 2.0 + lines.len() as f32 * line_height).ceil();

    let canvas_w = (card_w + outer_pad * 2.0).ceil() as u32;
    let canvas_h = (card_h + outer_pad * 2.0).ceil() as u32;

    let (bg_start, bg_end, card_fill, card_stroke, divider, title_fg, num_fg, code_fg) =
        if payload.is_dark {
            (
                "#1c212e",
                "#14171f",
                "#1a1c24",
                "rgba(255,255,255,0.12)",
                "rgba(255,255,255,0.08)",
                "#bfc7d6",
                "#737d8f",
                "#e6ebf5",
            )
        } else {
            (
                "#e0e8f5",
                "#d1dbed",
                "#fcfdff",
                "rgba(0,0,0,0.09)",
                "rgba(0,0,0,0.07)",
                "#525c6b",
                "#8c96a6",
                "#1f242e",
            )
        };

    let code_font =
        "Menlo, Consolas, 'DejaVu Sans Mono', 'PingFang SC', 'Microsoft YaHei', 'Noto Sans CJK SC', monospace";
    let ui_font =
        "system-ui, -apple-system, 'Segoe UI', 'PingFang SC', 'Microsoft YaHei', 'Noto Sans CJK SC', sans-serif";

    let mut svg = String::with_capacity(1024 + lines.len() * 160);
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
      <rect x="{outer_pad}" y="{outer_pad}" width="{card_w}" height="{card_h}" rx="12" ry="12"/>
    </clipPath>
  </defs>
  <rect x="0" y="0" width="{canvas_w}" height="{canvas_h}" fill="url(#bg)"/>
  <rect x="{outer_pad}" y="{outer_pad}" width="{card_w}" height="{card_h}" rx="12" ry="12" fill="{card_fill}" stroke="{card_stroke}" stroke-width="1"/>
  <line x1="{outer_pad}" y1="{header_y}" x2="{card_right}" y2="{header_y}" stroke="{divider}" stroke-width="1"/>
  <circle cx="{dot1_x}" cy="{dot_y}" r="5.5" fill="#ff5e57"/>
  <circle cx="{dot2_x}" cy="{dot_y}" r="5.5" fill="#ffbd2e"/>
  <circle cx="{dot3_x}" cy="{dot_y}" r="5.5" fill="#26c940"/>
  <text x="{title_x}" y="{title_y}" fill="{title_fg}" font-family="{ui_font}" font-size="12" font-weight="500" text-anchor="middle">{title}</text>
  <g clip-path="url(#card-clip)">
"##,
        header_y = outer_pad + header_h,
        card_right = outer_pad + card_w,
        dot1_x = outer_pad + 16.0,
        dot2_x = outer_pad + 36.0,
        dot3_x = outer_pad + 56.0,
        dot_y = outer_pad + header_h / 2.0,
        title_x = outer_pad + card_w / 2.0,
        title_y = outer_pad + header_h / 2.0 + 4.0,
        title = escape_xml(&payload.title),
    );

    let top_y = outer_pad + header_h + body_pad_y;
    let num_x = outer_pad + gutter_w - 14.0;
    let code_x = outer_pad + gutter_w;
    for (idx, line) in lines.iter().enumerate() {
        let y = top_y + (idx as f32 + 1.0) * line_height - 5.0;
        let line_no = start_line + idx;
        let _ = writeln!(
            svg,
            r#"    <text x="{num_x}" y="{y}" fill="{num_fg}" font-family="{code_font}" font-size="{font_size}" text-anchor="end">{line_no}</text>"#
        );
        if !line.is_empty() {
            let _ = writeln!(
                svg,
                r#"    <text x="{code_x}" y="{y}" fill="{code_fg}" font-family="{code_font}" font-size="{font_size}" xml:space="preserve">{}</text>"#,
                escape_xml(line)
            );
        }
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
    pixmap
        .encode_png()
        .map_err(|e| format!("encode png: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_image_payload_preserves_metadata() {
        let payload = CodeImagePayload {
            title: "src/main.rs".to_owned(),
            code: "fn main() {}".to_owned(),
            start_line: 10,
            is_dark: true,
        };
        assert_eq!(payload.start_line, 10);
        assert!(payload.is_dark);
    }

    #[test]
    fn build_code_snapshot_svg_escapes_xml_and_expands_tabs() {
        let payload = CodeImagePayload {
            title: "src/<demo>&.rs".to_owned(),
            code: "\tif a < b && c > d { \"ok\" }".to_owned(),
            start_line: 5,
            is_dark: false,
        };
        let (svg, w, h) = build_code_snapshot_svg(&payload);
        assert!(w >= 468 && h > 80);
        assert!(svg.contains("src/&lt;demo&gt;&amp;.rs"));
        assert!(svg.contains("    if a &lt; b &amp;&amp; c &gt; d { &quot;ok&quot; }"));
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn render_code_snapshot_png_produces_valid_png_header() {
        let payload = CodeImagePayload {
            title: "crates/demo/lib.rs".to_owned(),
            code: "fn greet() {\n    println!(\"你好\");\n}".to_owned(),
            start_line: 1,
            is_dark: true,
        };
        let bytes = render_code_snapshot_png(&payload).expect("render png");
        assert!(bytes.len() > 100);
        assert_eq!(&bytes[0..8], b"\x89PNG\r\n\x1a\n");
    }
}
