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
    pub fn copy_code_as_image(
        &mut self,
        payload: CodeImagePayload,
        cx: &mut Context<Self>,
    ) {
        #[cfg(target_os = "macos")]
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
        #[cfg(not(target_os = "macos"))]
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

#[cfg(target_os = "macos")]
fn render_code_snapshot_png(payload: &CodeImagePayload) -> Result<Vec<u8>, String> {
    use std::io::Write;
    use std::process::Command;

    let code_json = serde_json::to_string(&payload.code).map_err(|e| e.to_string())?;
    let title_json = serde_json::to_string(&payload.title).map_err(|e| e.to_string())?;
    let start_line = payload.start_line.max(1);
    let is_dark = if payload.is_dark { "true" } else { "false" };

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let out_path = std::env::temp_dir().join(format!("githunk_code_{nanos}.png"));
    let out_path_str = out_path.to_string_lossy().to_string();
    let out_path_json = serde_json::to_string(&out_path_str).map_err(|e| e.to_string())?;

    let script = format!(
        r#"ObjC.import('AppKit');
ObjC.import('Foundation');

function rgba(r, g, b, a) {{
  return $.NSColor.colorWithSRGBRedGreenBlueAlpha(r, g, b, a);
}}

function run() {{
  var title = {title_json};
  var rawCode = {code_json};
  var startLine = {start_line};
  var isDark = {is_dark};
  var outPath = {out_path_json};

  var lines = rawCode.replace(/\r\n/g, '\n').replace(/\r/g, '\n').split('\n');
  if (lines.length > 1 && lines[lines.length - 1] === '') lines.pop();
  if (lines.length === 0) lines = [''];

  var scale = 2.0;
  var fontSize = 13.0;
  var lineHeight = 20.0;
  var headerH = 38.0;
  var bodyPadX = 18.0;
  var bodyPadY = 14.0;
  var outerPad = 24.0;
  var maxDigits = String(startLine + lines.length - 1).length;
  var gutterW = Math.max(2, maxDigits) * 8.5 + 22.0;

  var codeFont = $.NSFont.fontWithNameSize('Menlo', fontSize) || $.NSFont.monospacedSystemFontOfSizeWeight(fontSize, $.NSFontWeightRegular);
  var titleFont = $.NSFont.systemFontOfSizeWeight(12.0, $.NSFontWeightMedium);

  var measureAttrs = $.NSMutableDictionary.dictionary;
  measureAttrs.setObjectForKey(codeFont, $.NSFontAttributeName);

  var maxLineW = 240.0;
  for (var i = 0; i < lines.length; i++) {{
    var expanded = lines[i].replace(/\t/g, '    ');
    var ns = $(expanded);
    var w = ns.sizeWithAttributes(measureAttrs).width;
    if (w > maxLineW) maxLineW = w;
  }}
  var titleW = $(title).sizeWithAttributes(measureAttrs).width + 120.0;
  var cardW = Math.ceil(Math.min(1200.0, Math.max(420.0, Math.max(titleW, gutterW + maxLineW + bodyPadX * 2.0))));
  var cardH = Math.ceil(headerH + bodyPadY * 2.0 + lines.length * lineHeight);
  var canvasW = Math.ceil(cardW + outerPad * 2.0);
  var canvasH = Math.ceil(cardH + outerPad * 2.0);

  var rep = $.NSBitmapImageRep.alloc.initWithBitmapDataPlanesPixelsWidePixelsHighBitsPerSampleSamplesPerPixelHasAlphaIsPlanarColorSpaceNameBytesPerRowBitsPerPixel(
    null,
    canvasW * scale,
    canvasH * scale,
    8,
    4,
    true,
    false,
    $.NSCalibratedRGBColorSpace,
    0,
    0
  );
  rep.setSize($.NSMakeSize(canvasW, canvasH));

  $.NSGraphicsContext.saveGraphicsState;
  $.NSGraphicsContext.setCurrentContext($.NSGraphicsContext.graphicsContextWithBitmapImageRep(rep));

  var bgGrad = $.NSGradient.alloc.initWithStartingColorEndingColor(
    isDark ? rgba(0.11, 0.13, 0.18, 1.0) : rgba(0.88, 0.91, 0.96, 1.0),
    isDark ? rgba(0.08, 0.09, 0.12, 1.0) : rgba(0.82, 0.86, 0.93, 1.0)
  );
  bgGrad.drawInRectAngle($.NSMakeRect(0, 0, canvasW, canvasH), -35.0);

  var cardRect = $.NSMakeRect(outerPad, outerPad, cardW, cardH);
  var cardPath = $.NSBezierPath.bezierPathWithRoundedRectXRadiusYRadius(cardRect, 12.0, 12.0);
  (isDark ? rgba(0.10, 0.11, 0.14, 0.97) : rgba(0.99, 0.99, 1.0, 0.98)).setFill;
  cardPath.fill;
  (isDark ? rgba(1.0, 1.0, 1.0, 0.12) : rgba(0.0, 0.0, 0.0, 0.09)).setStroke;
  cardPath.setLineWidth(1.0);
  cardPath.stroke;

  // Header divider
  var divPath = $.NSBezierPath.bezierPath;
  divPath.moveToPoint($.NSMakePoint(outerPad, outerPad + cardH - headerH));
  divPath.lineToPoint($.NSMakePoint(outerPad + cardW, outerPad + cardH - headerH));
  (isDark ? rgba(1.0, 1.0, 1.0, 0.08) : rgba(0.0, 0.0, 0.0, 0.07)).setStroke;
  divPath.setLineWidth(1.0);
  divPath.stroke;

  // macOS traffic lights
  var dotY = outerPad + cardH - headerH / 2.0;
  var dotColors = [rgba(1.0, 0.37, 0.34, 1.0), rgba(1.0, 0.74, 0.18, 1.0), rgba(0.15, 0.79, 0.25, 1.0)];
  for (var d = 0; d < 3; d++) {{
    var dot = $.NSBezierPath.bezierPathWithOvalInRect($.NSMakeRect(outerPad + 16.0 + d * 20.0 - 5.5, dotY - 5.5, 11.0, 11.0));
    dotColors[d].setFill;
    dot.fill;
  }}

  // File title
  var titleAttrs = $.NSMutableDictionary.dictionary;
  titleAttrs.setObjectForKey(titleFont, $.NSFontAttributeName);
  titleAttrs.setObjectForKey(isDark ? rgba(0.75, 0.78, 0.84, 1.0) : rgba(0.32, 0.36, 0.42, 1.0), $.NSForegroundColorAttributeName);
  var ts = $(title);
  var tSize = ts.sizeWithAttributes(titleAttrs);
  ts.drawAtPointWithAttributes($.NSMakePoint(outerPad + (cardW - tSize.width) / 2.0, dotY - tSize.height / 2.0), titleAttrs);

  var numAttrs = $.NSMutableDictionary.dictionary;
  numAttrs.setObjectForKey(codeFont, $.NSFontAttributeName);
  numAttrs.setObjectForKey(isDark ? rgba(0.45, 0.49, 0.56, 1.0) : rgba(0.55, 0.59, 0.65, 1.0), $.NSForegroundColorAttributeName);

  var codeAttrs = $.NSMutableDictionary.dictionary;
  codeAttrs.setObjectForKey(codeFont, $.NSFontAttributeName);
  codeAttrs.setObjectForKey(isDark ? rgba(0.90, 0.92, 0.96, 1.0) : rgba(0.12, 0.14, 0.18, 1.0), $.NSForegroundColorAttributeName);

  var topY = outerPad + cardH - headerH - bodyPadY;
  for (var i = 0; i < lines.length; i++) {{
    var y = topY - (i + 1) * lineHeight + 3.0;
    var lnStr = $(String(startLine + i));
    var lnSize = lnStr.sizeWithAttributes(numAttrs);
    lnStr.drawAtPointWithAttributes($.NSMakePoint(outerPad + gutterW - 14.0 - lnSize.width, y), numAttrs);
    var expanded = lines[i].replace(/\t/g, '    ');
    $(expanded).drawAtPointWithAttributes($.NSMakePoint(outerPad + gutterW, y), codeAttrs);
  }}

  $.NSGraphicsContext.restoreGraphicsState;

  var pngData = rep.representationUsingTypeProperties($.NSBitmapImageFileTypePNG, $.NSDictionary.dictionary);
  pngData.writeToFileAtomically(outPath, true);
}}
run();
"#
    );

    let mut child = Command::new("osascript")
        .arg("-l")
        .arg("JavaScript")
        .arg("-")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn osascript: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(script.as_bytes())
            .map_err(|e| format!("write osascript stdin: {e}"))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("wait osascript: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let _ = std::fs::remove_file(&out_path);
        return Err(format!("osascript failed: {}", stderr.trim()));
    }

    let bytes = std::fs::read(&out_path).map_err(|e| format!("read png: {e}"))?;
    let _ = std::fs::remove_file(&out_path);
    Ok(bytes)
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

    #[cfg(target_os = "macos")]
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
