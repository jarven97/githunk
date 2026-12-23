use std::ops::Range;

use super::DiffDocument;
use crate::types::{DiffLinePosition, DiffLineRange, DiffSide};

/// Character-level anchor inside one side of one diff file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DiffTextAnchor {
    pub path: String,
    pub side: DiffSide,
    pub line: usize,
    pub byte_offset: usize,
}

/// Active selection within a [`DiffDocument`].
///
/// Text selections are strictly locked to a single `(path, side)` so Split mode
/// never mixes Original and Modified columns or inline widget text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffSelection {
    Lines(DiffLineRange),
    Text {
        anchor: DiffTextAnchor,
        focus: DiffTextAnchor,
    },
}

impl DiffSelection {
    /// Creates a text selection clamped to `anchor`'s `(path, side)`.
    pub fn text(anchor: DiffTextAnchor, mut focus: DiffTextAnchor) -> Self {
        if focus.path != anchor.path || focus.side != anchor.side {
            focus.path = anchor.path.clone();
            focus.side = anchor.side;
            focus.byte_offset = 0;
        }
        Self::Text { anchor, focus }
    }

    pub fn side(&self) -> DiffSide {
        match self {
            Self::Lines(range) => range.side(),
            Self::Text { anchor, .. } => anchor.side,
        }
    }

    pub fn path(&self) -> &str {
        match self {
            Self::Lines(range) => range.path(),
            Self::Text { anchor, .. } => &anchor.path,
        }
    }

    pub fn line_range(&self) -> DiffLineRange {
        match self {
            Self::Lines(range) => range.clone(),
            Self::Text { anchor, focus } => {
                DiffLineRange::new(&anchor.path, anchor.side, anchor.line, focus.line)
            }
        }
    }

    fn ordered_text_endpoints(&self) -> Option<(&DiffTextAnchor, &DiffTextAnchor)> {
        let Self::Text { anchor, focus } = self else {
            return None;
        };
        if (anchor.line, anchor.byte_offset) <= (focus.line, focus.byte_offset) {
            Some((anchor, focus))
        } else {
            Some((focus, anchor))
        }
    }

    /// Returns the selected byte range on `pos`, or `None` if `pos` is outside
    /// this selection (or belongs to the opposite Split side).
    pub fn selected_byte_range_for_line(
        &self,
        pos: &DiffLinePosition,
        line_len: usize,
    ) -> Option<Range<usize>> {
        if pos.path() != self.path() || pos.side() != self.side() {
            return None;
        }
        match self {
            Self::Lines(range) => range.contains(pos).then_some(0..line_len),
            Self::Text { .. } => {
                let (start, end) = self.ordered_text_endpoints()?;
                let line = pos.line();
                if line < start.line || line > end.line {
                    return None;
                }
                let lo = if line == start.line {
                    start.byte_offset.min(line_len)
                } else {
                    0
                };
                let hi = if line == end.line {
                    end.byte_offset.min(line_len)
                } else {
                    line_len
                };
                (lo < hi).then_some(lo..hi)
            }
        }
    }
}

fn clamp_char_boundary(text: &str, mut byte_ix: usize) -> usize {
    byte_ix = byte_ix.min(text.len());
    while byte_ix > 0 && !text.is_char_boundary(byte_ix) {
        byte_ix -= 1;
    }
    byte_ix
}

/// Extracts plain text for `selection` strictly from the single selected side
/// of `doc` (never concatenating opposite Split columns or inline widgets).
pub fn extract_selected_text(doc: &DiffDocument, selection: &DiffSelection) -> String {
    let Some(file) = doc.file(selection.path()) else {
        return String::new();
    };
    let side = selection.side();
    let range = selection.line_range();
    let mut lines_out = Vec::new();
    for line_no in range.start_line()..=range.end_line() {
        let Some(text) = file.line_text(side, line_no) else {
            continue;
        };
        let pos = DiffLinePosition::new(file.path.as_str(), side, line_no);
        match selection {
            DiffSelection::Lines(_) => {
                lines_out.push(text.to_owned());
            }
            DiffSelection::Text { .. } => {
                if let Some(byte_range) = selection.selected_byte_range_for_line(&pos, text.len()) {
                    let lo = clamp_char_boundary(text, byte_range.start);
                    let hi = clamp_char_boundary(text, byte_range.end);
                    if lo <= hi {
                        lines_out.push(text[lo..hi].to_owned());
                    }
                }
            }
        }
    }
    lines_out.join("\n")
}

#[derive(Clone, Copy)]
enum WordKind {
    Word,
    Whitespace,
    Break,
}

fn is_combining_mark(ch: char) -> bool {
    matches!(
        ch,
        '\u{0300}'..='\u{036F}'
            | '\u{0591}'..='\u{05BD}'
            | '\u{05BF}'
            | '\u{05C1}'..='\u{05C2}'
            | '\u{05C4}'..='\u{05C5}'
            | '\u{05C7}'
            | '\u{0610}'..='\u{061A}'
            | '\u{064B}'..='\u{065F}'
            | '\u{0670}'
            | '\u{06D6}'..='\u{06DC}'
            | '\u{06DF}'..='\u{06E4}'
            | '\u{06E7}'..='\u{06E8}'
            | '\u{06EA}'..='\u{06ED}'
            | '\u{08D3}'..='\u{08E1}'
            | '\u{08E3}'..='\u{08FF}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{FE20}'..='\u{FE2F}'
    )
}

fn is_word_character(character: char) -> bool {
    let hebrew_or_arabic = matches!(
        character,
        '\u{0590}'..='\u{05FF}'
            | '\u{0600}'..='\u{06FF}'
            | '\u{0750}'..='\u{077F}'
            | '\u{0870}'..='\u{08FF}'
            | '\u{FB1D}'..='\u{FB4F}'
            | '\u{FB50}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFF}'
            | '\u{10EC0}'..='\u{10EFF}'
    ) && (character.is_alphanumeric() || is_combining_mark(character));

    let greek = matches!(character, '\u{0370}'..='\u{03FF}' | '\u{1F00}'..='\u{1FFF}')
        && (character.is_alphanumeric() || is_combining_mark(character));

    let latin_or_cyrillic = matches!(
        character,
        '\u{00C0}'..='\u{024F}'
            | '\u{0400}'..='\u{04FF}'
            | '\u{1E00}'..='\u{1EFF}'
            | '\u{0300}'..='\u{036F}'
    ) && (character.is_alphanumeric() || is_combining_mark(character));

    character == '_'
        || character.is_ascii_alphanumeric()
        || latin_or_cyrillic
        || hebrew_or_arabic
        || greek
        || matches!(
            character,
            '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}' | '\u{AC00}'..='\u{D7A3}'
        )
}

fn word_kind(character: char) -> WordKind {
    if is_word_character(character) {
        WordKind::Word
    } else if character.is_whitespace() && !matches!(character, '\n' | '\r') {
        WordKind::Whitespace
    } else {
        WordKind::Break
    }
}

/// Computes a bounded VS Code / GPUI Base-compatible word range around `offset`.
///
/// Treats ASCII/Latin/Cyrillic/Greek/Hebrew/Arabic/Korean letters, digits,
/// underscores, and combining marks as word characters while breaking on
/// punctuation, math signs (`×`, `÷`), and CJK ideographs.
pub fn word_range(text: &str, mut offset: usize) -> Option<Range<usize>> {
    offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    if offset == text.len() {
        let last = text
            .chars()
            .next_back()
            .filter(|character| !matches!(character, '\n' | '\r'))?;
        offset -= last.len_utf8();
    }
    let character = text[offset..].chars().next()?;
    let kind = word_kind(character);
    let connects = |character: &char| {
        matches!(
            (kind, word_kind(*character)),
            (WordKind::Word, WordKind::Word) | (WordKind::Whitespace, WordKind::Whitespace)
        )
    };
    let start = text[..offset]
        .chars()
        .rev()
        .take(128)
        .take_while(connects)
        .fold(offset, |offset, character| offset - character.len_utf8());
    let end = offset + character.len_utf8();
    let end = text[end..]
        .chars()
        .take(128)
        .take_while(connects)
        .fold(end, |offset, character| offset + character.len_utf8());
    Some(start..end)
}

#[cfg(test)]
mod tests {
    use super::word_range;

    #[test]
    fn word_selection_respects_unicode_and_flank_bounds() {
        let token = "a".repeat(1024);
        assert_eq!(word_range(&token, 512), Some(384..641));
        assert_eq!(word_range("  foo_bar  !", 4), Some(2..9));
        assert_eq!(word_range("  foo_bar  !", 9), Some(9..11));
        assert_eq!(word_range("  foo_bar  !", 11), Some(11..12));
        let text = "éяa\u{0301}界";
        assert_eq!(word_range(text, 2), Some(0..7));
        assert_eq!(word_range(text, 7), Some(7..10));
        assert_eq!(word_range(text, text.len()), Some(7..10));
    }

    #[test]
    fn word_selection_handles_rtl_and_korean_text() {
        for (text, clicked, expected) in [
            ("مرحبا بالعالم", Some("حبا"), Some("مرحبا")),
            ("مرحبا بالعالم", Some("بالعالم"), Some("بالعالم")),
            ("قَالَ مُحَمَّدٌ", Some("حَمَّدٌ"), Some("مُحَمَّدٌ")),
            ("قَالَ مُحَمَّدٌ", Some("\u{064F}"), Some("مُحَمَّدٌ")),
            ("שלום עולם", Some("לום"), Some("שלום")),
            ("שָׁלוֹם עוֹלָם", Some("וֹלָם"), Some("עוֹלָם")),
            ("مرحبا، كيف حالك؟", Some("،"), Some("،")),
            ("العام ٢٠٢٦", Some("٢٠"), Some("٢٠٢٦")),
            ("Hello مرحبا world", Some("مرحبا"), Some("مرحبا")),
            ("Hello שלום, world", Some("שלום"), Some("שלום")),
            ("안녕하세요, ㅋㅋㅋ", Some("녕"), Some("안녕하세요")),
            ("안녕하세요, ㅋㅋㅋ", Some("ㅋ"), Some("ㅋㅋㅋ")),
            ("hello world", None, Some("world")),
            ("مرحبا GPUI", None, Some("GPUI")),
            ("שלום עולם", None, Some("עולם")),
            ("hello ", None, Some(" ")),
            ("", None, None),
            ("مرحبا\n", None, None),
        ] {
            let offset = clicked.map_or(text.len(), |clicked| text.find(clicked).unwrap());
            assert_eq!(
                word_range(text, offset).map(|range| &text[range]),
                expected,
                "{text:?} at {offset}"
            );
        }
    }

    #[test]
    fn word_selection_handles_greek_and_math_signs() {
        for (text, clicked, expected) in [
            ("Ελληνικά είναι ωραία", "λλην", "Ελληνικά"),
            ("Ελληνικά είναι ωραία", "ραί", "ωραία"),
            ("Ἑλληνικὴ γλῶσσα", "λλην", "Ἑλληνικὴ"),
            ("κάνεις\u{037E} ναι", "άνε", "κάνεις"),
            ("1920×1080", "1920", "1920"),
            ("1920×1080", "1080", "1080"),
            ("6÷3", "6", "6"),
            ("naïve café", "fé", "café"),
            ("Ёлка ёж", "лка", "Ёлка"),
        ] {
            let offset = text.find(clicked).unwrap();
            assert_eq!(
                word_range(text, offset).map(|range| &text[range]),
                Some(expected),
                "{text:?} at {offset}"
            );
        }
    }
}
