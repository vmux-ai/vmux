use std::path::PathBuf;

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;
use vmux_ecs::event::FileEncoding;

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
            rope: Rope::from_str(text),
            path,
            language,
            encoding: FileEncoding::Utf8,
        }
    }
}

#[derive(Clone, Copy)]
pub struct TextBufferOps<'a>(pub &'a TextBuffer);

impl TextBufferOps<'_> {
    pub(crate) fn wiki_prefix(self, caret: usize) -> Option<(u32, u32, String)> {
        let (line, col) = self.char_to_coords(caret);
        let text = self.0.rope.line(line).chars().collect::<Vec<_>>();
        let open = (0..col.saturating_sub(1))
            .rev()
            .find(|offset| text[*offset] == '[' && text[*offset + 1] == '[')?;
        let prefix = text[open + 2..col].iter().collect::<String>();
        if prefix.contains("]]") || prefix.contains('|') || prefix.contains('#') {
            return None;
        }
        Some((line as u32, open as u32 + 2, prefix))
    }

    pub fn len_chars(self) -> usize {
        self.0.rope.len_chars()
    }

    pub fn len_lines(self) -> usize {
        self.0.rope.len_lines().max(1)
    }

    pub fn char_to_line(self, char_idx: usize) -> usize {
        self.0.rope.char_to_line(char_idx.min(self.len_chars()))
    }

    pub fn line_to_char(self, line: usize) -> usize {
        let line = line.min(self.len_lines().saturating_sub(1));
        self.0.rope.line_to_char(line)
    }

    pub fn line_len_chars(self, line: usize) -> usize {
        if line >= self.len_lines() {
            return 0;
        }
        let slice = self.0.rope.line(line);
        let mut n = slice.len_chars();
        if n > 0 && slice.char(n - 1) == '\n' {
            n -= 1;
            n -= usize::from(n > 0 && slice.char(n - 1) == '\r');
        }
        n
    }

    pub fn char_to_coords(self, char_idx: usize) -> (usize, usize) {
        let char_idx = char_idx.min(self.len_chars());
        let line = self.char_to_line(char_idx);
        let col = char_idx - self.0.rope.line_to_char(line);
        (line, col)
    }

    pub fn coords_to_char(self, line: usize, col: usize) -> usize {
        let line = line.min(self.len_lines().saturating_sub(1));
        let base = self.0.rope.line_to_char(line);
        base + col.min(self.line_len_chars(line))
    }

    pub fn lsp_position_to_char(self, position: lsp_types::Position) -> usize {
        let line = position.line as usize;
        if line >= self.len_lines() {
            return self.len_chars();
        }
        let base = self.0.rope.line_to_char(line);
        let len = self.line_len_chars(line);
        let (mut utf16, mut chars) = (0u32, 0usize);
        for ch in self.0.rope.line(line).chars().take(len) {
            if utf16 >= position.character {
                break;
            }
            utf16 += ch.len_utf16() as u32;
            chars += 1;
        }
        base + chars.min(len)
    }

    pub fn text(self) -> String {
        self.0.rope.to_string()
    }
}

pub struct TextBufferMut<'a>(pub &'a mut TextBuffer);

impl TextBufferMut<'_> {
    pub fn insert(&mut self, char_idx: usize, text: &str) {
        let len = TextBufferOps(self.0).len_chars();
        self.0.rope.insert(char_idx.min(len), text);
    }

    pub fn remove(&mut self, range: std::ops::Range<usize>) {
        let end = range.end.min(TextBufferOps(self.0).len_chars());
        let start = range.start.min(end);
        self.0.rope.remove(start..end);
    }
}

#[derive(Clone, Copy)]
pub struct BufferOps<'a>(pub &'a TextBuffer);

impl BufferOps<'_> {
    pub fn with_lsp_edits(self, edits: &[lsp_types::TextEdit]) -> Result<String, LspEditError> {
        let ops = TextBufferOps(self.0);
        let mut ranges = Vec::with_capacity(edits.len());
        for edit in edits {
            let start = ops.lsp_position_to_char(edit.range.start);
            let end = ops.lsp_position_to_char(edit.range.end);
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
        let mut rope = self.0.rope.clone();
        for (start, end, text) in ranges.into_iter().rev() {
            rope.remove(start..end);
            rope.insert(start, text);
        }
        Ok(rope.to_string())
    }

    pub fn next_grapheme(self, char_idx: usize) -> usize {
        let ops = TextBufferOps(self.0);
        let len = ops.len_chars();
        if char_idx >= len {
            return len;
        }
        let line = ops.char_to_line(char_idx);
        let line_start = self.0.rope.line_to_char(line);
        let line_str: String = self.0.rope.line(line).chars().collect();
        let off = char_idx - line_start;
        let mut acc = 0usize;
        for g in line_str.graphemes(true) {
            let glen = g.chars().count();
            if acc <= off && off < acc + glen {
                return (line_start + acc + glen).min(len);
            }
            acc += glen;
        }
        (char_idx + 1).min(len)
    }

    pub fn prev_grapheme(self, char_idx: usize) -> usize {
        if char_idx == 0 {
            return 0;
        }
        let ops = TextBufferOps(self.0);
        let char_idx = char_idx.min(ops.len_chars());
        let line = ops.char_to_line(char_idx);
        let line_start = self.0.rope.line_to_char(line);
        if char_idx == line_start {
            return if char_idx >= 2
                && self.0.rope.char(char_idx - 1) == '\n'
                && self.0.rope.char(char_idx - 2) == '\r'
            {
                char_idx - 2
            } else {
                char_idx - 1
            };
        }
        let line_str: String = self.0.rope.line(line).chars().collect();
        let off = char_idx - line_start;
        let (mut acc, mut prev) = (0usize, 0usize);
        for g in line_str.graphemes(true) {
            let glen = g.chars().count();
            if acc + glen >= off {
                return line_start + prev;
            }
            prev = acc + glen;
            acc += glen;
        }
        line_start + prev
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prev_grapheme_keeps_crlf_together_and_accepts_zero_len_insert_at_replace_start() {
        let crlf = TextBuffer::sample("ab\r\ncd");
        assert_eq!(BufferOps(&crlf).prev_grapheme(4), 2);
        assert_eq!(BufferOps(&crlf).next_grapheme(2), 4);

        let buf = TextBuffer::sample("hello");
        let edited = BufferOps(&buf)
            .with_lsp_edits(&[
                TextBuffer::edit((0, 1), (0, 4), "NEW"),
                TextBuffer::edit((0, 1), (0, 1), "pre_"),
            ])
            .expect("zero-length insert at replace start must not overlap");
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
        assert_eq!(TextBufferOps(&b).line_len_chars(0), 2);
        assert_eq!(TextBufferOps(&b).line_len_chars(1), 3);
    }

    #[test]
    fn coords_roundtrip() {
        let b = TextBuffer::sample("ab\ncde\n");
        assert_eq!(TextBufferOps(&b).char_to_coords(4), (1, 1));
        assert_eq!(TextBufferOps(&b).coords_to_char(1, 1), 4);
    }

    #[test]
    fn coords_to_char_clamps_col() {
        let b = TextBuffer::sample("ab\ncde\n");
        assert_eq!(TextBufferOps(&b).coords_to_char(0, 99), 2);
    }

    #[test]
    fn insert_remove() {
        let mut b = TextBuffer::sample("ac");
        TextBufferMut(&mut b).insert(1, "b");
        assert_eq!(TextBufferOps(&b).text(), "abc");
        TextBufferMut(&mut b).remove(1..2);
        assert_eq!(TextBufferOps(&b).text(), "ac");
    }

    #[test]
    fn next_grapheme_advances_one() {
        let b = TextBuffer::sample("あb");
        assert_eq!(BufferOps(&b).next_grapheme(0), 1);
        assert_eq!(BufferOps(&b).next_grapheme(1), 2);
        assert_eq!(BufferOps(&b).next_grapheme(2), 2);
    }

    #[test]
    fn later_edits_do_not_shift_earlier_ones() {
        let b = TextBuffer::sample("one two three\n");
        let out = BufferOps(&b)
            .with_lsp_edits(&[
                TextBuffer::edit((0, 0), (0, 3), "1"),
                TextBuffer::edit((0, 8), (0, 13), "3"),
                TextBuffer::edit((0, 4), (0, 7), "2"),
            ])
            .unwrap();
        assert_eq!(out, "1 2 3\n");
        assert_eq!(
            TextBufferOps(&b).text(),
            "one two three\n",
            "source buffer is untouched"
        );
    }

    #[test]
    fn columns_are_utf16_not_chars() {
        let b = TextBuffer::sample("let 😀 = old;\n");
        let out = BufferOps(&b)
            .with_lsp_edits(&[TextBuffer::edit((0, 9), (0, 12), "new")])
            .unwrap();
        assert_eq!(out, "let 😀 = new;\n");
    }

    #[test]
    fn overlapping_edits_are_refused() {
        let b = TextBuffer::sample("abcdef\n");
        let err = BufferOps(&b)
            .with_lsp_edits(&[
                TextBuffer::edit((0, 0), (0, 4), "x"),
                TextBuffer::edit((0, 2), (0, 6), "y"),
            ])
            .unwrap_err();
        assert_eq!(err, LspEditError::Overlapping);
    }

    #[test]
    fn touching_edits_are_allowed() {
        let b = TextBuffer::sample("abcdef\n");
        let out = BufferOps(&b)
            .with_lsp_edits(&[
                TextBuffer::edit((0, 0), (0, 3), "x"),
                TextBuffer::edit((0, 3), (0, 6), "y"),
            ])
            .unwrap();
        assert_eq!(out, "xy\n");
    }

    #[test]
    fn insertion_past_the_last_line_appends() {
        let b = TextBuffer::sample("a\n");
        let out = BufferOps(&b)
            .with_lsp_edits(&[TextBuffer::edit((9, 0), (9, 0), "b\n")])
            .unwrap();
        assert_eq!(out, "a\nb\n");
    }

    #[test]
    fn crlf_line_endings_survive_an_edit() {
        let b = TextBuffer::sample("one\r\ntwo\r\n");
        let out = BufferOps(&b)
            .with_lsp_edits(&[TextBuffer::edit((1, 0), (1, 3), "2")])
            .unwrap();
        assert_eq!(out, "one\r\n2\r\n");
    }

    #[test]
    fn two_insertions_at_one_offset_keep_their_given_order() {
        let b = TextBuffer::sample("ac\n");
        let out = BufferOps(&b)
            .with_lsp_edits(&[
                TextBuffer::edit((0, 1), (0, 1), "b1"),
                TextBuffer::edit((0, 1), (0, 1), "b2"),
            ])
            .unwrap();
        assert_eq!(out, "ab1b2c\n");
    }

    #[test]
    fn position_past_eof_without_trailing_newline_maps_to_len_chars() {
        let b = TextBuffer::sample("a\nb");
        assert_eq!(
            TextBufferOps(&b).lsp_position_to_char(lsp_types::Position {
                line: 2,
                character: 0,
            }),
            TextBufferOps(&b).len_chars()
        );
        let out = BufferOps(&b)
            .with_lsp_edits(&[TextBuffer::edit((0, 0), (2, 0), "A\nB\n")])
            .unwrap();
        assert_eq!(out, "A\nB\n");
    }
}
