use bevy_ecs::prelude::Mut;
use std::path::PathBuf;

use crate::rope::{
    CharAt, CharLen, CharToLine, LineCount, LineSlice, LineToChar, Rope, RopeInsert, RopeRemove,
};
use unicode_segmentation::UnicodeSegmentation;
use vmux_contract::event::{FileEncoding, FileLineEnding};
use vmux_lsp::lsp_types;

use crate::host::shape::BufferShape;

#[derive(bevy_ecs::prelude::Component)]
pub struct TextBuffer {
    pub rope: Rope,
    pub path: PathBuf,
    pub language: String,
    pub encoding: FileEncoding,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LspEditError {
    Inverted,
    Overlapping,
}

impl std::fmt::Display for LspEditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Inverted => f.write_str("edit range ends before it starts"),
            Self::Overlapping => f.write_str("edit ranges overlap"),
        }
    }
}

impl TextBuffer {
    pub fn from_text(path: PathBuf, language: String, text: &str) -> Self {
        Self {
            rope: Rope::from(text),
            path,
            language,
            encoding: FileEncoding::Utf8,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufferCoords(pub usize, pub usize);

impl From<(&TextBuffer, usize)> for BufferCoords {
    fn from((buffer, char_idx): (&TextBuffer, usize)) -> Self {
        let char_idx = char_idx.min(CharLen::from(&buffer.rope).0);
        let line = CharToLine::from((&buffer.rope, char_idx)).0;
        let col = char_idx - LineToChar::from((&buffer.rope, line)).0;
        Self(line, col)
    }
}

impl From<(&Mut<'_, TextBuffer>, usize)> for BufferCoords {
    fn from((buffer, char_idx): (&Mut<'_, TextBuffer>, usize)) -> Self {
        Self::from((&**buffer, char_idx))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BufferOffset(pub usize);

impl From<(&TextBuffer, BufferCoords)> for BufferOffset {
    fn from((buffer, BufferCoords(line, col)): (&TextBuffer, BufferCoords)) -> Self {
        let total = LineCount::from(&buffer.rope).0;
        let line = line.min(total.saturating_sub(1));
        let base = LineToChar::from((&buffer.rope, line)).0;
        Self(base + col.min(LineLength::from((buffer, line)).0))
    }
}

impl From<(&TextBuffer, lsp_types::Position)> for BufferOffset {
    fn from((buffer, position): (&TextBuffer, lsp_types::Position)) -> Self {
        let line = position.line as usize;
        if line >= LineCount::from(&buffer.rope).0 {
            return Self(CharLen::from(&buffer.rope).0);
        }
        let base = LineToChar::from((&buffer.rope, line)).0;
        let len = LineLength::from((buffer, line)).0;
        let (mut utf16, mut chars) = (0u32, 0usize);
        for ch in LineSlice::from((&buffer.rope, line))
            .0
            .into_iter()
            .take(len)
        {
            if utf16 >= position.character {
                break;
            }
            utf16 += ch.len_utf16() as u32;
            chars += 1;
        }
        Self(base + chars.min(len))
    }
}

impl From<(&Mut<'_, TextBuffer>, BufferCoords)> for BufferOffset {
    fn from((buffer, coords): (&Mut<'_, TextBuffer>, BufferCoords)) -> Self {
        Self::from((&**buffer, coords))
    }
}

impl From<(&Mut<'_, TextBuffer>, lsp_types::Position)> for BufferOffset {
    fn from((buffer, position): (&Mut<'_, TextBuffer>, lsp_types::Position)) -> Self {
        Self::from((&**buffer, position))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineStart(pub usize);

impl From<(&TextBuffer, usize)> for LineStart {
    fn from((buffer, line): (&TextBuffer, usize)) -> Self {
        let line = line.min(LineCount::from(&buffer.rope).0.saturating_sub(1));
        Self(LineToChar::from((&buffer.rope, line)).0)
    }
}

impl From<(&Mut<'_, TextBuffer>, usize)> for LineStart {
    fn from((buffer, line): (&Mut<'_, TextBuffer>, usize)) -> Self {
        Self::from((&**buffer, line))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineLength(pub usize);

impl From<(&TextBuffer, usize)> for LineLength {
    fn from((buffer, line): (&TextBuffer, usize)) -> Self {
        if line >= LineCount::from(&buffer.rope).0 {
            return Self(0);
        }
        let slice = LineSlice::from((&buffer.rope, line)).0;
        let mut n = CharLen::from(slice).0;
        n -= usize::from(n > 0 && CharAt::from((slice, n - 1)).0 == Some('\n'));
        n -= usize::from(n > 0 && CharAt::from((slice, n - 1)).0 == Some('\r'));
        Self(n)
    }
}

impl From<(&Mut<'_, TextBuffer>, usize)> for LineLength {
    fn from((buffer, line): (&Mut<'_, TextBuffer>, usize)) -> Self {
        Self::from((&**buffer, line))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CharLine(pub usize);

impl From<(&TextBuffer, usize)> for CharLine {
    fn from((buffer, char_idx): (&TextBuffer, usize)) -> Self {
        Self(CharToLine::from((&buffer.rope, char_idx.min(CharLen::from(&buffer.rope).0))).0)
    }
}

impl From<(&Mut<'_, TextBuffer>, usize)> for CharLine {
    fn from((buffer, char_idx): (&Mut<'_, TextBuffer>, usize)) -> Self {
        Self::from((&**buffer, char_idx))
    }
}

pub(crate) struct WikiPrefix(pub Option<(u32, u32, String)>);

impl From<(&TextBuffer, usize)> for WikiPrefix {
    fn from((buffer, caret): (&TextBuffer, usize)) -> Self {
        let BufferCoords(line, col) = BufferCoords::from((buffer, caret));
        let text = LineSlice::from((&buffer.rope, line))
            .0
            .into_iter()
            .collect::<Vec<_>>();
        let Some(open) = (0..col.saturating_sub(1))
            .rev()
            .find(|offset| text[*offset] == '[' && text[*offset + 1] == '[')
        else {
            return Self(None);
        };
        let prefix = text[open + 2..col].iter().collect::<String>();
        if prefix.contains("]]") || prefix.contains('|') || prefix.contains('#') {
            return Self(None);
        }
        Self(Some((line as u32, open as u32 + 2, prefix)))
    }
}

struct CrlfNormalizedText(String);

impl From<&str> for CrlfNormalizedText {
    fn from(input: &str) -> Self {
        let mut out = String::with_capacity(input.len());
        let mut previous_cr = false;
        for ch in input.chars() {
            if ch == '\n' && !previous_cr {
                out.push('\r');
            }
            out.push(ch);
            previous_cr = ch == '\r';
        }
        Self(out)
    }
}

#[derive(Debug)]
pub struct LspEditedText(pub String);

impl TryFrom<(&TextBuffer, &[lsp_types::TextEdit])> for LspEditedText {
    type Error = LspEditError;

    fn try_from(
        (buffer, edits): (&TextBuffer, &[lsp_types::TextEdit]),
    ) -> Result<Self, Self::Error> {
        let preserve_crlf = BufferShape::detect(&buffer.rope).line_ending == FileLineEnding::Crlf;
        let mut ranges = Vec::with_capacity(edits.len());
        for edit in edits {
            let start = BufferOffset::from((buffer, edit.range.start)).0;
            let end = BufferOffset::from((buffer, edit.range.end)).0;
            if end < start {
                return Err(LspEditError::Inverted);
            }
            ranges.push((start, end, edit.new_text.as_str()));
        }
        ranges.sort_by_key(|(start, end, _)| (*start, *end));
        for pair in ranges.windows(2) {
            if pair[0].1 > pair[1].0 {
                return Err(LspEditError::Overlapping);
            }
        }
        let mut rope = buffer.rope.clone();
        for (start, end, text) in ranges.into_iter().rev() {
            let _ = RopeRemove::from((&mut rope, start..end));
            if preserve_crlf && text.contains('\n') {
                let _ =
                    RopeInsert::from((&mut rope, start, CrlfNormalizedText::from(text).0.as_str()));
            } else {
                let _ = RopeInsert::from((&mut rope, start, text));
            }
        }
        Ok(Self(rope.to_string()))
    }
}

pub struct NextGrapheme(pub usize);

impl From<(&TextBuffer, usize)> for NextGrapheme {
    fn from((buffer, char_idx): (&TextBuffer, usize)) -> Self {
        let len = CharLen::from(&buffer.rope).0;
        if char_idx >= len {
            return Self(len);
        }
        let line = CharLine::from((buffer, char_idx)).0;
        let line_start = LineToChar::from((&buffer.rope, line)).0;
        let line_str: String = LineSlice::from((&buffer.rope, line))
            .0
            .into_iter()
            .collect();
        let off = char_idx - line_start;
        let mut acc = 0usize;
        for g in line_str.graphemes(true) {
            let glen = g.chars().count();
            if acc <= off && off < acc + glen {
                return Self((line_start + acc + glen).min(len));
            }
            acc += glen;
        }
        Self((char_idx + 1).min(len))
    }
}

pub struct PrevGrapheme(pub usize);

impl From<(&TextBuffer, usize)> for PrevGrapheme {
    fn from((buffer, char_idx): (&TextBuffer, usize)) -> Self {
        if char_idx == 0 {
            return Self(0);
        }
        let char_idx = char_idx.min(CharLen::from(&buffer.rope).0);
        let line = CharLine::from((buffer, char_idx)).0;
        let line_start = LineToChar::from((&buffer.rope, line)).0;
        if char_idx == line_start {
            return Self(
                if char_idx >= 2
                    && CharAt::from((&buffer.rope, char_idx - 1)).0 == Some('\n')
                    && CharAt::from((&buffer.rope, char_idx - 2)).0 == Some('\r')
                {
                    char_idx - 2
                } else {
                    char_idx - 1
                },
            );
        }
        let line_str: String = LineSlice::from((&buffer.rope, line))
            .0
            .into_iter()
            .collect();
        let off = char_idx - line_start;
        let (mut acc, mut prev) = (0usize, 0usize);
        for g in line_str.graphemes(true) {
            let glen = g.chars().count();
            if acc + glen >= off {
                return Self(line_start + prev);
            }
            prev = acc + glen;
            acc += glen;
        }
        Self(line_start + prev)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prev_grapheme_keeps_crlf_together_and_accepts_zero_len_insert_at_replace_start() {
        let crlf = TextBuffer::sample("ab\r\ncd");
        assert_eq!(PrevGrapheme::from((&crlf, 4)).0, 2);
        assert_eq!(NextGrapheme::from((&crlf, 2)).0, 4);

        let buf = TextBuffer::sample("hello");
        let edited = LspEditedText::try_from((
            &buf,
            &[
                TextBuffer::edit((0, 1), (0, 4), "NEW"),
                TextBuffer::edit((0, 1), (0, 1), "pre_"),
            ][..],
        ))
        .expect("zero-length insert at replace start must not overlap")
        .0;
        assert_eq!(edited, "hpre_NEWo");
    }

    impl TextBuffer {
        fn sample(text: &str) -> Self {
            Self::from_text(PathBuf::from("a.txt"), "Plain Text".into(), text)
        }

        fn edit(start: (u32, u32), end: (u32, u32), new_text: &str) -> lsp_types::TextEdit {
            lsp_types::TextEdit {
                range: lsp_types::Range {
                    start: lsp_types::Position {
                        line: start.0,
                        character: start.1,
                    },
                    end: lsp_types::Position {
                        line: end.0,
                        character: end.1,
                    },
                },
                new_text: new_text.to_string(),
            }
        }
    }

    #[test]
    fn line_len_excludes_newline() {
        let b = TextBuffer::sample("ab\ncde\n");
        assert_eq!(crate::host::edit::buffer::LineLength::from((&b, 0)).0, 2);
        assert_eq!(crate::host::edit::buffer::LineLength::from((&b, 1)).0, 3);
    }

    #[test]
    fn coords_roundtrip() {
        let b = TextBuffer::sample("ab\ncde\n");
        assert_eq!(
            {
                let crate::host::edit::buffer::BufferCoords(line, col) =
                    crate::host::edit::buffer::BufferCoords::from((&b, 4));
                (line, col)
            },
            (1, 1)
        );
        assert_eq!(
            crate::host::edit::buffer::BufferOffset::from((
                &b,
                crate::host::edit::buffer::BufferCoords(1, 1)
            ))
            .0,
            4
        );
    }

    #[test]
    fn coords_to_char_clamps_col() {
        let b = TextBuffer::sample("ab\ncde\n");
        assert_eq!(
            crate::host::edit::buffer::BufferOffset::from((
                &b,
                crate::host::edit::buffer::BufferCoords(0, 99)
            ))
            .0,
            2
        );
    }

    #[test]
    fn insert_remove() {
        let mut b = TextBuffer::sample("ac");
        let _ = RopeInsert::from((&mut b.rope, 1, "b"));
        assert_eq!(b.rope.to_string(), "abc");
        let _ = RopeRemove::from((&mut b.rope, 1..2));
        assert_eq!(b.rope.to_string(), "ac");
    }

    #[test]
    fn next_grapheme_advances_one() {
        let b = TextBuffer::sample("あb");
        assert_eq!(NextGrapheme::from((&b, 0)).0, 1);
        assert_eq!(NextGrapheme::from((&b, 1)).0, 2);
        assert_eq!(NextGrapheme::from((&b, 2)).0, 2);
    }

    #[test]
    fn later_edits_do_not_shift_earlier_ones() {
        let b = TextBuffer::sample("one two three\n");
        let out = LspEditedText::try_from((
            &b,
            &[
                TextBuffer::edit((0, 0), (0, 3), "1"),
                TextBuffer::edit((0, 8), (0, 13), "3"),
                TextBuffer::edit((0, 4), (0, 7), "2"),
            ][..],
        ))
        .unwrap()
        .0;
        assert_eq!(out, "1 2 3\n");
        assert_eq!(
            b.rope.to_string(),
            "one two three\n",
            "source buffer is untouched"
        );
    }

    #[test]
    fn columns_are_utf16_not_chars() {
        let b = TextBuffer::sample("let 😀 = old;\n");
        let out = LspEditedText::try_from((&b, &[TextBuffer::edit((0, 9), (0, 12), "new")][..]))
            .unwrap()
            .0;
        assert_eq!(out, "let 😀 = new;\n");
    }

    #[test]
    fn overlapping_edits_are_refused() {
        let b = TextBuffer::sample("abcdef\n");
        let err = LspEditedText::try_from((
            &b,
            &[
                TextBuffer::edit((0, 0), (0, 4), "x"),
                TextBuffer::edit((0, 2), (0, 6), "y"),
            ][..],
        ))
        .unwrap_err();
        assert_eq!(err, LspEditError::Overlapping);
    }

    #[test]
    fn touching_edits_are_allowed() {
        let b = TextBuffer::sample("abcdef\n");
        let out = LspEditedText::try_from((
            &b,
            &[
                TextBuffer::edit((0, 0), (0, 3), "x"),
                TextBuffer::edit((0, 3), (0, 6), "y"),
            ][..],
        ))
        .unwrap()
        .0;
        assert_eq!(out, "xy\n");
    }

    #[test]
    fn insertion_past_the_last_line_appends() {
        let b = TextBuffer::sample("a\n");
        let out = LspEditedText::try_from((&b, &[TextBuffer::edit((9, 0), (9, 0), "b\n")][..]))
            .unwrap()
            .0;
        assert_eq!(out, "a\nb\n");
    }

    #[test]
    fn crlf_line_endings_survive_an_edit() {
        let b = TextBuffer::sample("one\r\ntwo\r\n");
        let out = LspEditedText::try_from((&b, &[TextBuffer::edit((1, 0), (1, 3), "2")][..]))
            .unwrap()
            .0;
        assert_eq!(out, "one\r\n2\r\n");
    }

    #[test]
    fn two_insertions_at_one_offset_keep_their_given_order() {
        let b = TextBuffer::sample("ac\n");
        let out = LspEditedText::try_from((
            &b,
            &[
                TextBuffer::edit((0, 1), (0, 1), "b1"),
                TextBuffer::edit((0, 1), (0, 1), "b2"),
            ][..],
        ))
        .unwrap()
        .0;
        assert_eq!(out, "ab1b2c\n");
    }

    #[test]
    fn position_past_eof_without_trailing_newline_maps_to_len_chars() {
        let b = TextBuffer::sample("a\nb");
        assert_eq!(
            crate::host::edit::buffer::BufferOffset::from((
                &b,
                lsp_types::Position {
                    line: 2,
                    character: 0,
                }
            ))
            .0,
            CharLen::from(&b.rope).0
        );
        let out = LspEditedText::try_from((&b, &[TextBuffer::edit((0, 0), (2, 0), "A\nB\n")][..]))
            .unwrap()
            .0;
        assert_eq!(out, "A\nB\n");
    }

    #[test]
    fn crlf_positions_clamping_utf16_and_multiline_edits_preserve_crlf() {
        let b = TextBuffer::sample("let 😀 = old;\r\nlet 🦀 = val;\r\n");
        assert_eq!(LineLength::from((&b, 0)).0, 12);
        assert_eq!(LineLength::from((&b, 1)).0, 12);
        assert_eq!(
            BufferOffset::from((
                &b,
                lsp_types::Position {
                    line: 0,
                    character: 99,
                },
            ))
            .0,
            12
        );
        assert_eq!(
            BufferOffset::from((
                &b,
                lsp_types::Position {
                    line: 1,
                    character: 0,
                },
            ))
            .0,
            14
        );

        let renamed = LspEditedText::try_from((
            &b,
            &[
                TextBuffer::edit((0, 9), (0, 12), "new"),
                TextBuffer::edit((1, 9), (1, 12), "res"),
            ][..],
        ))
        .unwrap()
        .0;
        assert_eq!(renamed, "let 😀 = new;\r\nlet 🦀 = res;\r\n");

        let joined = LspEditedText::try_from((&b, &[TextBuffer::edit((0, 13), (1, 0), " ")][..]))
            .unwrap()
            .0;
        assert_eq!(joined, "let 😀 = old; let 🦀 = val;\r\n");

        let multiline_lf =
            LspEditedText::try_from((&b, &[TextBuffer::edit((0, 0), (1, 13), "a\nb\r\nc")][..]))
                .unwrap()
                .0;
        assert_eq!(multiline_lf, "a\r\nb\r\nc\r\n");

        let lone_cr = TextBuffer::sample("ab\rcd");
        assert_eq!(
            crate::host::edit::buffer::LineLength::from((&lone_cr, 0)).0,
            2
        );
        assert_eq!(
            crate::host::edit::buffer::LineLength::from((&lone_cr, 1)).0,
            2
        );
    }
}
