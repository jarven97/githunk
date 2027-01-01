use encoding_rs::{
    BIG5, EUC_KR, Encoding, GB18030, SHIFT_JIS, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1251,
    WINDOWS_1252,
};
use serde::{Deserialize, Serialize};

/// Supported text file character encodings for Diff, File Preview, and editing.
///
/// `Auto` inspects BOMs, UTF-8 validity, UTF-16 NUL patterns, and legacy CJK /
/// Western single-byte encodings. Any explicit variant forces decoding with
/// that encoding (even for files containing NUL bytes, such as BOM-less UTF-16).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextEncoding {
    Auto,
    #[default]
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Gb18030,
    Big5,
    ShiftJis,
    EucKr,
    Windows1252,
    Iso8859_1,
    Windows1251,
}

impl TextEncoding {
    /// Ordered list of explicit encodings shown in the encoding switcher menu.
    pub const ALL_EXPLICIT: &'static [TextEncoding] = &[
        TextEncoding::Utf8,
        TextEncoding::Utf8Bom,
        TextEncoding::Utf16Le,
        TextEncoding::Utf16Be,
        TextEncoding::Gb18030,
        TextEncoding::Big5,
        TextEncoding::ShiftJis,
        TextEncoding::EucKr,
        TextEncoding::Windows1252,
        TextEncoding::Iso8859_1,
        TextEncoding::Windows1251,
    ];

    /// Compact label for toolbar badges (e.g. `UTF-8`, `GB18030`, `UTF-16 LE`).
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Gb18030 => "GB18030",
            Self::Big5 => "Big5",
            Self::ShiftJis => "Shift_JIS",
            Self::EucKr => "EUC-KR",
            Self::Windows1252 => "Windows-1252",
            Self::Iso8859_1 => "ISO-8859-1",
            Self::Windows1251 => "Windows-1251",
        }
    }

    /// Descriptive label for popup menus.
    pub fn display_label(self) -> &'static str {
        match self {
            Self::Auto => "Auto Detect",
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 with BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Gb18030 => "GB18030 / GBK",
            Self::Big5 => "Big5",
            Self::ShiftJis => "Shift_JIS",
            Self::EucKr => "EUC-KR",
            Self::Windows1252 => "Windows-1252",
            Self::Iso8859_1 => "ISO-8859-1 (Latin-1)",
            Self::Windows1251 => "Windows-1251 (Cyrillic)",
        }
    }

    fn as_encoding_rs(self) -> &'static Encoding {
        match self {
            Self::Auto | Self::Utf8 | Self::Utf8Bom => UTF_8,
            Self::Utf16Le => UTF_16LE,
            Self::Utf16Be => UTF_16BE,
            Self::Gb18030 => GB18030,
            Self::Big5 => BIG5,
            Self::ShiftJis => SHIFT_JIS,
            Self::EucKr => EUC_KR,
            Self::Windows1252 | Self::Iso8859_1 => WINDOWS_1252,
            Self::Windows1251 => WINDOWS_1251,
        }
    }
}

/// Result of decoding raw file bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedText {
    pub text: String,
    pub encoding: TextEncoding,
    pub had_errors: bool,
}

/// Detects BOM-less UTF-16 LE/BE by checking the distribution of NUL bytes
/// across even/odd positions in an even-length sample.
fn detect_bomless_utf16(bytes: &[u8]) -> Option<TextEncoding> {
    if bytes.len() < 4 || !bytes.len().is_multiple_of(2) {
        return None;
    }
    let sample = &bytes[..bytes.len().min(4096)];
    let sample_len = sample.len() & !1;
    let pairs = sample_len / 2;
    if pairs < 2 {
        return None;
    }
    let mut even_nul = 0usize;
    let mut odd_nul = 0usize;
    let mut printable_le = 0usize;
    let mut printable_be = 0usize;
    for &[b0, b1] in sample[..sample_len].as_chunks::<2>().0 {
        if b0 == 0 {
            even_nul += 1;
        }
        if b1 == 0 {
            odd_nul += 1;
        }
        if b1 == 0 && (b0 == b'\n' || b0 == b'\r' || b0 == b'\t' || (0x20..=0x7e).contains(&b0)) {
            printable_le += 1;
        }
        if b0 == 0 && (b1 == b'\n' || b1 == b'\r' || b1 == b'\t' || (0x20..=0x7e).contains(&b1)) {
            printable_be += 1;
        }
    }
    if odd_nul * 10 >= pairs * 6 && even_nul * 20 <= pairs && printable_le * 10 >= pairs * 5 {
        Some(TextEncoding::Utf16Le)
    } else if even_nul * 10 >= pairs * 6 && odd_nul * 20 <= pairs && printable_be * 10 >= pairs * 5
    {
        Some(TextEncoding::Utf16Be)
    } else {
        None
    }
}

/// Returns `true` when raw bytes look like a genuine binary file rather than
/// text in any supported encoding (including UTF-16).
pub fn is_likely_binary(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return false;
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF])
        || bytes.starts_with(&[0xFF, 0xFE])
        || bytes.starts_with(&[0xFE, 0xFF])
    {
        return false;
    }
    let sample = &bytes[..bytes.len().min(8000)];
    if !sample.contains(&0) {
        return false;
    }
    detect_bomless_utf16(bytes).is_none()
}

/// Detects the most likely [`TextEncoding`] for a byte slice, or returns `None`
/// if the payload appears to be binary.
pub fn detect_encoding(bytes: &[u8]) -> Option<TextEncoding> {
    if bytes.is_empty() {
        return Some(TextEncoding::Utf8);
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Some(TextEncoding::Utf8Bom);
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return Some(TextEncoding::Utf16Le);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return Some(TextEncoding::Utf16Be);
    }
    let sample = &bytes[..bytes.len().min(8000)];
    if sample.contains(&0) {
        return detect_bomless_utf16(bytes);
    }
    if std::str::from_utf8(bytes).is_ok() {
        return Some(TextEncoding::Utf8);
    }

    // Score CJK legacy encodings that decode cleanly without replacement errors.
    let candidates = [
        TextEncoding::Gb18030,
        TextEncoding::ShiftJis,
        TextEncoding::EucKr,
        TextEncoding::Big5,
    ];
    let mut best: Option<(i64, TextEncoding)> = None;
    for candidate in candidates {
        let (decoded, _, had_errors) = candidate.as_encoding_rs().decode(sample);
        if had_errors {
            continue;
        }
        let score = score_decoded_text(&decoded, candidate);
        if best.is_none_or(|(best_score, _)| score > best_score) {
            best = Some((score, candidate));
        }
    }
    if let Some((score, enc)) = best
        && score > 0
    {
        return Some(enc);
    }

    Some(TextEncoding::Windows1252)
}

fn score_decoded_text(text: &str, encoding: TextEncoding) -> i64 {
    let mut non_ascii = 0i64;
    let mut cjk_ideographs = 0i64;
    let mut kana = 0i64;
    let mut hangul = 0i64;
    let mut bad = 0i64;

    for ch in text.chars() {
        if ch.is_ascii() {
            continue;
        }
        non_ascii += 1;
        let code = ch as u32;
        match code {
            // Half-width katakana or C1 controls are usually mojibake when guessing CJK
            0x0080..=0x009F | 0xFF61..=0xFF9F => bad += 1,
            // Private use / replacement
            0xE000..=0xF8FF | 0xFFFD => bad += 2,
            // Japanese Hiragana / Katakana
            0x3040..=0x30FF => kana += 1,
            // Korean Hangul
            0xAC00..=0xD7AF | 0x1100..=0x11FF | 0x3130..=0x318F => hangul += 1,
            // Common CJK Unified Ideographs + fullwidth punctuation
            0x4E00..=0x9FFF | 0x3000..=0x303F | 0xFF00..=0xFF60 | 0xFFA0..=0xFFEF => {
                cjk_ideographs += 1;
            }
            _ => {}
        }
    }

    if non_ascii == 0 {
        return 0;
    }

    match encoding {
        TextEncoding::Gb18030 => cjk_ideographs * 5 - bad * 8,
        TextEncoding::Big5 => cjk_ideographs * 4 - bad * 8,
        TextEncoding::ShiftJis => {
            if kana > 0 {
                kana * 7 + cjk_ideographs * 4 - bad * 8
            } else {
                cjk_ideographs * 2 - bad * 8
            }
        }
        TextEncoding::EucKr => {
            if hangul * 10 >= non_ascii * 7 {
                hangul * 7 + cjk_ideographs * 2 - bad * 8
            } else {
                hangul * 2 + cjk_ideographs - bad * 8
            }
        }
        _ => 0,
    }
}

/// Decodes raw bytes using either auto-detection (`TextEncoding::Auto`) or an
/// explicitly chosen [`TextEncoding`].
///
/// Returns `None` only when `requested == TextEncoding::Auto` and the payload
/// looks like binary data.
pub fn decode_bytes(bytes: &[u8], requested: TextEncoding) -> Option<DecodedText> {
    let resolved = match requested {
        TextEncoding::Auto => detect_encoding(bytes)?,
        explicit => explicit,
    };

    if resolved == TextEncoding::Iso8859_1 {
        let text: String = bytes.iter().map(|&b| b as char).collect();
        return Some(DecodedText {
            text,
            encoding: TextEncoding::Iso8859_1,
            had_errors: false,
        });
    }

    let stripped = match resolved {
        TextEncoding::Utf8 | TextEncoding::Utf8Bom => {
            bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes)
        }
        TextEncoding::Utf16Le => bytes.strip_prefix(&[0xFF, 0xFE]).unwrap_or(bytes),
        TextEncoding::Utf16Be => bytes.strip_prefix(&[0xFE, 0xFF]).unwrap_or(bytes),
        _ => bytes,
    };

    if matches!(resolved, TextEncoding::Utf8 | TextEncoding::Utf8Bom)
        && let Ok(valid) = std::str::from_utf8(stripped)
    {
        return Some(DecodedText {
            text: valid.to_owned(),
            encoding: resolved,
            had_errors: false,
        });
    }

    let (decoded, had_errors) = resolved
        .as_encoding_rs()
        .decode_without_bom_handling(stripped);
    Some(DecodedText {
        text: decoded.into_owned(),
        encoding: resolved,
        had_errors,
    })
}

/// Encodes UTF-8 text back into raw bytes for the requested [`TextEncoding`]
/// (preserving BOM for `Utf8Bom`, `Utf16Le`, and `Utf16Be`).
pub fn encode_text(text: &str, encoding: TextEncoding) -> Vec<u8> {
    match encoding {
        TextEncoding::Auto | TextEncoding::Utf8 => text.as_bytes().to_vec(),
        TextEncoding::Utf8Bom => {
            let mut out = Vec::with_capacity(text.len() + 3);
            out.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
            out.extend_from_slice(text.as_bytes());
            out
        }
        TextEncoding::Utf16Le => {
            let mut out = Vec::with_capacity(text.len() * 2 + 2);
            out.extend_from_slice(&[0xFF, 0xFE]);
            for unit in text.encode_utf16() {
                out.extend_from_slice(&unit.to_le_bytes());
            }
            out
        }
        TextEncoding::Utf16Be => {
            let mut out = Vec::with_capacity(text.len() * 2 + 2);
            out.extend_from_slice(&[0xFE, 0xFF]);
            for unit in text.encode_utf16() {
                out.extend_from_slice(&unit.to_be_bytes());
            }
            out
        }
        TextEncoding::Iso8859_1 => text
            .chars()
            .map(|ch| {
                let code = ch as u32;
                if code <= 0xFF { code as u8 } else { b'?' }
            })
            .collect(),
        other => {
            let (encoded, _, _) = other.as_encoding_rs().encode(text);
            encoded.into_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_detects_utf8_bom_utf16_and_gb18030() {
        let utf8 = decode_bytes("hello 世界\n".as_bytes(), TextEncoding::Auto).unwrap();
        assert_eq!(utf8.encoding, TextEncoding::Utf8);
        assert_eq!(utf8.text, "hello 世界\n");
        assert!(!utf8.had_errors);

        let bom_bytes = encode_text("hello", TextEncoding::Utf8Bom);
        let bom = decode_bytes(&bom_bytes, TextEncoding::Auto).unwrap();
        assert_eq!(bom.encoding, TextEncoding::Utf8Bom);
        assert_eq!(bom.text, "hello");

        let utf16_le = encode_text("你好 UTF16", TextEncoding::Utf16Le);
        assert!(!is_likely_binary(&utf16_le));
        let dec_le = decode_bytes(&utf16_le, TextEncoding::Auto).unwrap();
        assert_eq!(dec_le.encoding, TextEncoding::Utf16Le);
        assert_eq!(dec_le.text, "你好 UTF16");

        let utf16_be = encode_text("Hello BE", TextEncoding::Utf16Be);
        let dec_be = decode_bytes(&utf16_be, TextEncoding::Auto).unwrap();
        assert_eq!(dec_be.encoding, TextEncoding::Utf16Be);
        assert_eq!(dec_be.text, "Hello BE");

        let gb_bytes = encode_text("中文测试内容，欢迎使用代码对比工具", TextEncoding::Gb18030);
        assert!(std::str::from_utf8(&gb_bytes).is_err());
        let dec_gb = decode_bytes(&gb_bytes, TextEncoding::Auto).unwrap();
        assert_eq!(dec_gb.encoding, TextEncoding::Gb18030);
        assert_eq!(dec_gb.text, "中文测试内容，欢迎使用代码对比工具");
    }

    #[test]
    fn auto_detects_shift_jis_and_euc_kr_and_rejects_binary() {
        let sjis_bytes = encode_text(
            "こんにちは世界、日本語のテストです。",
            TextEncoding::ShiftJis,
        );
        let dec_sjis = decode_bytes(&sjis_bytes, TextEncoding::Auto).unwrap();
        assert_eq!(dec_sjis.encoding, TextEncoding::ShiftJis);
        assert_eq!(dec_sjis.text, "こんにちは世界、日本語のテストです。");

        let euckr_bytes = encode_text("안녕하세요 한국어 테스트입니다.", TextEncoding::EucKr);
        let dec_euckr = decode_bytes(&euckr_bytes, TextEncoding::Auto).unwrap();
        assert_eq!(dec_euckr.encoding, TextEncoding::EucKr);
        assert_eq!(dec_euckr.text, "안녕하세요 한국어 테스트입니다.");

        let binary = [
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00,
        ];
        assert!(is_likely_binary(&binary));
        assert!(decode_bytes(&binary, TextEncoding::Auto).is_none());
    }

    #[test]
    fn explicit_encoding_overrides_detection_and_roundtrips_iso8859_1() {
        let latin1 = vec![0x63, 0x61, 0x66, 0xE9]; // "café" in ISO-8859-1 / Windows-1252
        let dec = decode_bytes(&latin1, TextEncoding::Iso8859_1).unwrap();
        assert_eq!(dec.encoding, TextEncoding::Iso8859_1);
        assert_eq!(dec.text, "café");
        assert_eq!(encode_text(&dec.text, TextEncoding::Iso8859_1), latin1);
    }

    #[test]
    fn file_diff_and_preview_redecode_in_memory_without_losing_raw_bytes() {
        let before_gbk = encode_text("第一行\n旧内容\n", TextEncoding::Gb18030);
        let after_gbk = encode_text("第一行\n新内容\n", TextEncoding::Gb18030);
        let diff = crate::diff_contents(std::path::Path::new("notes.txt"), &before_gbk, &after_gbk)
            .expect("diff_contents");
        assert_eq!(diff.encoding, TextEncoding::Gb18030);
        assert!(diff.can_redecode());
        assert!(diff.patch.contains("-旧内容"));
        assert!(diff.patch.contains("+新内容"));

        // Switching explicitly to Windows-1252 and back to GB18030 works in-memory.
        let as_win1252 = diff
            .redecode(TextEncoding::Windows1252)
            .expect("redecode win1252");
        assert_eq!(as_win1252.encoding, TextEncoding::Windows1252);
        assert!(!as_win1252.patch.contains("+新内容"));
        let back_to_gbk = as_win1252
            .redecode(TextEncoding::Gb18030)
            .expect("redecode gbk");
        assert_eq!(back_to_gbk.encoding, TextEncoding::Gb18030);
        assert!(back_to_gbk.patch.contains("+新内容"));

        // UTF-16 LE diff is decoded as text rather than binary.
        let before_u16 = encode_text("hello\nworld\n", TextEncoding::Utf16Le);
        let after_u16 = encode_text("hello\nrust\n", TextEncoding::Utf16Le);
        let u16_diff =
            crate::diff_contents(std::path::Path::new("win.txt"), &before_u16, &after_u16)
                .expect("utf16 diff");
        assert_eq!(u16_diff.encoding, TextEncoding::Utf16Le);
        assert!(u16_diff.patch.contains("-world"));
        assert!(u16_diff.patch.contains("+rust"));
    }
}
