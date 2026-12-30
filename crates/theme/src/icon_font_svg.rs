//! Converts icon-font glyphs (`.woff` / `.ttf` / `.otf`, e.g. VS Code's built-in
//! `vs-seti` icon theme) into standalone colored SVG documents so they render
//! through the same full-color `dynamic_icons` pipeline on both Desktop and WASM.

use std::fmt::Write as _;
use std::io::Read as _;

use flate2::read::ZlibDecoder;
use ttf_parser::{Face, OutlineBuilder};

const WOFF_SIGNATURE: &[u8; 4] = b"wOFF";

/// Parses a VS Code `fontCharacter` string (such as `"\\E099"`, `"\\e099"`, or
/// an actual Unicode character `"\u{E099}"`) into its scalar `char`.
pub fn parse_font_character(raw: &str) -> Option<char> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(hex) = trimmed.strip_prefix('\\') {
        let hex_digits = hex.trim_start_matches('u').trim_start_matches('U');
        if let Ok(code) = u32::from_str_radix(hex_digits, 16) {
            return char::from_u32(code);
        }
    }
    let mut chars = trimmed.chars();
    let ch = chars.next()?;
    if chars.next().is_none() {
        Some(ch)
    } else {
        None
    }
}

/// Decodes a WOFF 1.0 font container into a standard SFNT (TTF/OTF) byte buffer.
/// Raw SFNT inputs (`.ttf` / `.otf`) are returned as-is.
pub fn decode_woff_to_sfnt(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 12 {
        return Err("Icon font data is too short".to_owned());
    }
    if &data[0..4] != WOFF_SIGNATURE {
        if &data[0..4] == b"wOF2" {
            return Err("WOFF2 icon fonts are not supported; expected WOFF1/TTF/OTF".to_owned());
        }
        return Ok(data.to_vec());
    }
    if data.len() < 44 {
        return Err("Truncated WOFF1 header".to_owned());
    }

    let flavor = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
    let num_tables = u16::from_be_bytes([data[12], data[13]]) as usize;
    let total_sfnt_size = u32::from_be_bytes([data[16], data[17], data[18], data[19]]) as usize;

    let dir_end = 44usize
        .checked_add(num_tables.saturating_mul(20))
        .ok_or_else(|| "WOFF1 table directory overflow".to_owned())?;
    if data.len() < dir_end {
        return Err("Truncated WOFF1 table directory".to_owned());
    }

    let mut tables: Vec<([u8; 4], u32, Vec<u8>)> = Vec::with_capacity(num_tables);
    for i in 0..num_tables {
        let base = 44 + i * 20;
        let tag = [data[base], data[base + 1], data[base + 2], data[base + 3]];
        let offset = u32::from_be_bytes([
            data[base + 4],
            data[base + 5],
            data[base + 6],
            data[base + 7],
        ]) as usize;
        let comp_len = u32::from_be_bytes([
            data[base + 8],
            data[base + 9],
            data[base + 10],
            data[base + 11],
        ]) as usize;
        let orig_len = u32::from_be_bytes([
            data[base + 12],
            data[base + 13],
            data[base + 14],
            data[base + 15],
        ]) as usize;
        let orig_checksum = u32::from_be_bytes([
            data[base + 16],
            data[base + 17],
            data[base + 18],
            data[base + 19],
        ]);

        let end = offset
            .checked_add(comp_len)
            .ok_or_else(|| "WOFF1 table offset overflow".to_owned())?;
        if end > data.len() {
            return Err("WOFF1 table slice out of bounds".to_owned());
        }
        let raw_slice = &data[offset..end];
        let table_bytes = if comp_len < orig_len {
            let mut decoder = ZlibDecoder::new(raw_slice);
            let mut out = Vec::with_capacity(orig_len);
            decoder
                .read_to_end(&mut out)
                .map_err(|err| format!("Failed to decompress WOFF1 table: {err}"))?;
            out
        } else {
            raw_slice.to_vec()
        };
        tables.push((tag, orig_checksum, table_bytes));
    }

    // SFNT offset table (12 bytes) + table records (16 * num_tables)
    let mut entry_selector: u16 = 0;
    let mut max_pow2: u16 = 1;
    while (max_pow2 as usize) * 2 <= num_tables {
        max_pow2 *= 2;
        entry_selector += 1;
    }
    let search_range = max_pow2.saturating_mul(16);
    let range_shift = (num_tables as u16)
        .saturating_mul(16)
        .saturating_sub(search_range);

    let mut out = Vec::with_capacity(total_sfnt_size.max(12 + num_tables * 16));
    out.extend_from_slice(&flavor.to_be_bytes());
    out.extend_from_slice(&(num_tables as u16).to_be_bytes());
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&range_shift.to_be_bytes());

    let mut current_offset = (12 + num_tables * 16) as u32;
    for (tag, checksum, bytes) in &tables {
        let len = bytes.len() as u32;
        out.extend_from_slice(tag);
        out.extend_from_slice(&checksum.to_be_bytes());
        out.extend_from_slice(&current_offset.to_be_bytes());
        out.extend_from_slice(&len.to_be_bytes());
        let padded = (len + 3) & !3;
        current_offset = current_offset.saturating_add(padded);
    }

    for (_, _, bytes) in &tables {
        out.extend_from_slice(bytes);
        let pad = (4 - (bytes.len() % 4)) % 4;
        out.resize(out.len() + pad, 0);
    }

    Ok(out)
}

/// Decoded SFNT font buffer ready to convert glyph outlines into colored SVGs.
pub struct IconFontFace {
    sfnt: Vec<u8>,
}

impl IconFontFace {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let sfnt = decode_woff_to_sfnt(bytes)?;
        // Validate the SFNT header & tables up front so invalid fonts fail fast.
        Face::parse(&sfnt, 0).map_err(|err| format!("Failed to parse icon font: {err}"))?;
        Ok(Self { sfnt })
    }

    /// Extracts `(view_box, svg_path_d)` for the glyph of `ch`.
    pub fn extract_glyph_outline(&self, ch: char) -> Option<(String, String)> {
        let face = Face::parse(&self.sfnt, 0).ok()?;
        let glyph_id = face.glyph_index(ch)?;
        let mut builder = SvgPathBuilder::default();
        let bbox = face.outline_glyph(glyph_id, &mut builder);
        if builder.path.is_empty() {
            return None;
        }

        let (min_x, min_y, max_x, max_y) = if let Some(b) = bbox {
            // Remember we flipped Y (`y_svg = -y_font`) in the path builder.
            (
                f32::from(b.x_min),
                f32::from(-b.y_max),
                f32::from(b.x_max),
                f32::from(-b.y_min),
            )
        } else {
            (builder.min_x, builder.min_y, builder.max_x, builder.max_y)
        };

        let width = (max_x - min_x).max(1.0);
        let height = (max_y - min_y).max(1.0);
        let side = width.max(height);
        let pad = side * 0.1;
        let view_side = side + pad * 2.0;
        let cx = (min_x + max_x) * 0.5;
        let cy = (min_y + max_y) * 0.5;
        let vx = cx - view_side * 0.5;
        let vy = cy - view_side * 0.5;

        let view_box = format!("{vx:.2} {vy:.2} {view_side:.2} {view_side:.2}");
        Some((view_box, builder.path.trim_end().to_owned()))
    }

    /// Renders the glyph for `ch` into a standalone SVG document filled with `color`.
    pub fn render_glyph_svg(&self, ch: char, color: &str) -> Option<Vec<u8>> {
        let (view_box, path) = self.extract_glyph_outline(ch)?;
        let safe_color = sanitize_svg_color(color);
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"16\" viewBox=\"{view_box}\"><path d=\"{path}\" fill=\"{safe_color}\"/></svg>"
        );
        Some(svg.into_bytes())
    }
}

fn sanitize_svg_color(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('"') || trimmed.contains('<') || trimmed.contains('>')
    {
        "currentColor"
    } else {
        trimmed
    }
}

struct SvgPathBuilder {
    path: String,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
}

impl Default for SvgPathBuilder {
    fn default() -> Self {
        Self {
            path: String::new(),
            min_x: f32::INFINITY,
            min_y: f32::INFINITY,
            max_x: f32::NEG_INFINITY,
            max_y: f32::NEG_INFINITY,
        }
    }
}

impl SvgPathBuilder {
    fn track(&mut self, x: f32, y_svg: f32) {
        self.min_x = self.min_x.min(x);
        self.min_y = self.min_y.min(y_svg);
        self.max_x = self.max_x.max(x);
        self.max_y = self.max_y.max(y_svg);
    }
}

impl OutlineBuilder for SvgPathBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        let y_svg = -y;
        self.track(x, y_svg);
        let _ = write!(self.path, "M{x:.2} {y_svg:.2} ");
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let y_svg = -y;
        self.track(x, y_svg);
        let _ = write!(self.path, "L{x:.2} {y_svg:.2} ");
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let y1_svg = -y1;
        let y_svg = -y;
        self.track(x1, y1_svg);
        self.track(x, y_svg);
        let _ = write!(self.path, "Q{x1:.2} {y1_svg:.2} {x:.2} {y_svg:.2} ");
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let y1_svg = -y1;
        let y2_svg = -y2;
        let y_svg = -y;
        self.track(x1, y1_svg);
        self.track(x2, y2_svg);
        self.track(x, y_svg);
        let _ = write!(
            self.path,
            "C{x1:.2} {y1_svg:.2} {x2:.2} {y2_svg:.2} {x:.2} {y_svg:.2} "
        );
    }

    fn close(&mut self) {
        self.path.push_str("Z ");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::ZlibEncoder;
    use std::io::Write as _;

    #[test]
    fn parses_vscode_font_characters() {
        assert_eq!(parse_font_character("\\E099"), Some('\u{E099}'));
        assert_eq!(parse_font_character("\\e001"), Some('\u{E001}'));
        assert_eq!(parse_font_character("\u{E099}"), Some('\u{E099}'));
        assert_eq!(parse_font_character(""), None);
    }

    #[test]
    fn decodes_woff1_compressed_table_into_valid_sfnt() {
        let table_payload = b"hello-sfnt-table-hello-sfnt-table-hello-sfnt-table-hello-sfnt-table";
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(table_payload).unwrap();
        let compressed = encoder.finish().unwrap();
        assert!(compressed.len() < table_payload.len());

        let mut woff = Vec::new();
        woff.extend_from_slice(b"wOFF");
        woff.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // flavor
        woff.extend_from_slice(&0u32.to_be_bytes()); // length (unused)
        woff.extend_from_slice(&1u16.to_be_bytes()); // numTables
        woff.extend_from_slice(&0u16.to_be_bytes()); // reserved
        woff.extend_from_slice(&(12 + 16 + table_payload.len() as u32).to_be_bytes()); // totalSfntSize
        woff.extend_from_slice(&[0u8; 24]); // rest of 44-byte header

        // 1 table directory entry (20 bytes), table data starts at offset 64
        woff.extend_from_slice(b"head");
        woff.extend_from_slice(&64u32.to_be_bytes());
        woff.extend_from_slice(&(compressed.len() as u32).to_be_bytes());
        woff.extend_from_slice(&(table_payload.len() as u32).to_be_bytes());
        woff.extend_from_slice(&0x1234_5678u32.to_be_bytes());
        woff.extend_from_slice(&compressed);

        let sfnt = decode_woff_to_sfnt(&woff).expect("WOFF1 should decode");
        assert_eq!(&sfnt[0..4], &0x0001_0000u32.to_be_bytes());
        assert_eq!(u16::from_be_bytes([sfnt[4], sfnt[5]]), 1);
        assert_eq!(&sfnt[12..16], b"head");
        assert_eq!(&sfnt[28..28 + table_payload.len()], table_payload);
    }
}
