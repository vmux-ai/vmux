use crate::edit::buffer::TextBuffer;
use crate::edit::command::Motion;
use crate::edit::text_object::TextObjectKind;
use crate::fold::FoldView;
use crate::host::edit::buffer::{
    BufferCoords, BufferOffset, LineLength, LineStart, NextGrapheme, PrevGrapheme,
};

struct CharMatch(Option<usize>);

impl From<(&TextBuffer, usize, char, bool, bool, usize)> for CharMatch {
    fn from(
        (buffer, from, ch, forward, till, count): (&TextBuffer, usize, char, bool, bool, usize),
    ) -> Self {
        let BufferCoords(line, _) = (buffer, from).into();
        let base = LineStart::from((buffer, line)).0;
        let len = LineLength::from((buffer, line)).0;
        let column = from - base;
        let mut remaining = count.max(1);
        if forward {
            for index in (column + 1)..len {
                if buffer.rope.char(base + index) == ch {
                    remaining -= 1;
                    if remaining == 0 {
                        return Self(Some(base + if till { index - 1 } else { index }));
                    }
                }
            }
        } else {
            for index in (0..column).rev() {
                if buffer.rope.char(base + index) == ch {
                    remaining -= 1;
                    if remaining == 0 {
                        return Self(Some(base + if till { index + 1 } else { index }));
                    }
                }
            }
        }
        Self(None)
    }
}

pub(super) struct MotionResolver<'a> {
    buffer: &'a TextBuffer,
    fold_view: &'a FoldView,
    rows: u16,
    top_row: u32,
}

impl<'a> MotionResolver<'a> {
    pub(super) fn new(
        buffer: &'a TextBuffer,
        fold_view: &'a FoldView,
        rows: u16,
        top_row: u32,
    ) -> Self {
        Self {
            buffer,
            fold_view,
            rows,
            top_row,
        }
    }

    pub(super) fn resolve(&self, from: usize, motion: Motion) -> Option<usize> {
        let b = self.buffer;
        let len = b.rope.len_chars();
        Some(match motion {
            Motion::Left => PrevGrapheme::from((b, from)).0,
            Motion::Right => NextGrapheme::from((b, from)).0.min(len),
            Motion::LeftBounded => self.line_left(from),
            Motion::RightBounded => self.line_right(from),
            Motion::Up => self.vertical(from, -1),
            Motion::Down => self.vertical(from, 1),
            Motion::PageUp => self.vertical(from, -(self.rows.max(1) as i64)),
            Motion::PageDown => self.vertical(from, self.rows.max(1) as i64),
            Motion::ParagraphPrev => self.paragraph_prev(from),
            Motion::ParagraphNext => self.paragraph_next(from),
            Motion::LineStart => LineStart::from((b, BufferCoords::from((b, from)).0)).0,
            Motion::FirstNonBlank => self.first_non_blank(from),
            Motion::LineEnd => {
                let line = BufferCoords::from((b, from)).0;
                LineStart::from((b, line)).0 + LineLength::from((b, line)).0
            }
            Motion::DocStart => 0,
            Motion::DocEnd => len,
            Motion::GotoLine(line) => LineStart::from((b, line as usize)).0,
            Motion::WordNext => self.word_next(from, false),
            Motion::WordPrev => self.word_prev(from, false),
            Motion::WordEnd => self.word_end(from, false),
            Motion::BigWordNext => self.word_next(from, true),
            Motion::BigWordPrev => self.word_prev(from, true),
            Motion::BigWordEnd => self.word_end(from, true),
            Motion::WordEndPrev => self.word_end_prev(from, false),
            Motion::BigWordEndPrev => self.word_end_prev(from, true),
            Motion::LastNonBlank => self.last_non_blank(from),
            Motion::Column(column) => {
                let line = BufferCoords::from((b, from)).0;
                let start = LineStart::from((b, line)).0;
                (start + column.saturating_sub(1)).min(start + LineLength::from((b, line)).0)
            }
            Motion::HalfPageUp => self.vertical(from, -((self.rows.max(2) / 2) as i64)),
            Motion::HalfPageDown => self.vertical(from, (self.rows.max(2) / 2) as i64),
            Motion::ScreenTop => self.screen_line(0),
            Motion::ScreenMiddle => self.screen_line(self.rows.saturating_sub(1) / 2),
            Motion::ScreenBottom => self.screen_line(self.rows.saturating_sub(1)),
            Motion::NextLineStart => self.first_non_blank(self.vertical(from, 1)),
            Motion::PrevLineStart => self.first_non_blank(self.vertical(from, -1)),
            Motion::MatchPair => self.match_pair(from)?,
            Motion::FindChar { ch, forward, till } => self.find_char(from, ch, forward, till, 1)?,
            Motion::SearchNext { .. } => return None,
        })
    }

    pub(super) fn normal_cursor_target(&self, at: usize) -> usize {
        let at = at.min(self.buffer.rope.len_chars());
        let BufferCoords(line, _) = (self.buffer, at).into();
        let start = LineStart::from((self.buffer, line)).0;
        let end = start + LineLength::from((self.buffer, line)).0;
        if start == end {
            start
        } else {
            at.clamp(start, PrevGrapheme::from((self.buffer, end)).0)
        }
    }

    pub(super) fn first_non_blank(&self, from: usize) -> usize {
        let BufferCoords(line, _) = (self.buffer, from).into();
        let base = LineStart::from((self.buffer, line)).0;
        let len = LineLength::from((self.buffer, line)).0;
        (0..len)
            .find(|&i| !matches!(self.buffer.rope.char(base + i), ' ' | '\t'))
            .map_or(base, |i| base + i)
    }

    pub(super) fn word_prev(&self, from: usize, big: bool) -> usize {
        let mut index = from;
        while index > 0 && self.char_class(index - 1, big) == 0 {
            index -= 1;
        }
        if index == 0 {
            return 0;
        }
        let class = self.char_class(index - 1, big);
        while index > 0 && self.char_class(index - 1, big) == class {
            index -= 1;
        }
        index
    }

    fn screen_line(&self, offset: u16) -> usize {
        let top = self.fold_view.row_to_buffer(self.top_row);
        let line = self.fold_view.step_rows(top, offset as i64);
        self.first_non_blank(LineStart::from((self.buffer, line as usize)).0)
    }

    fn last_non_blank(&self, from: usize) -> usize {
        let BufferCoords(line, _) = (self.buffer, from).into();
        let base = LineStart::from((self.buffer, line)).0;
        let len = LineLength::from((self.buffer, line)).0;
        let mut index = len;
        while index > 0 {
            let ch = self.buffer.rope.char(base + index - 1);
            if ch != ' ' && ch != '\t' {
                return base + index - 1;
            }
            index -= 1;
        }
        base
    }

    fn match_pair(&self, from: usize) -> Option<usize> {
        const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
        let BufferCoords(line, _) = (self.buffer, from).into();
        let base = LineStart::from((self.buffer, line)).0;
        let len = LineLength::from((self.buffer, line)).0;
        let column = from - base;
        for index in column..len {
            let at = base + index;
            let ch = self.buffer.rope.char(at);
            if let Some((open, close)) = PAIRS.iter().find(|(open, _)| *open == ch) {
                return self.scan_pair(at, *open, *close, true);
            }
            if let Some((open, close)) = PAIRS.iter().find(|(_, close)| *close == ch) {
                return self.scan_pair(at, *open, *close, false);
            }
        }
        None
    }

    fn scan_pair(&self, at: usize, open: char, close: char, forward: bool) -> Option<usize> {
        let len = self.buffer.rope.len_chars();
        let mut depth = 0i32;
        let mut index = at as i64;
        loop {
            let ch = self.buffer.rope.char(index as usize);
            depth += i32::from(ch == open) - i32::from(ch == close);
            if depth == 0 && (ch == open || ch == close) && index as usize != at {
                return Some(index as usize);
            }
            index += if forward { 1 } else { -1 };
            if index < 0 || index as usize >= len {
                return None;
            }
        }
    }

    pub(super) fn find_char(
        &self,
        from: usize,
        ch: char,
        forward: bool,
        till: bool,
        count: usize,
    ) -> Option<usize> {
        CharMatch::from((self.buffer, from, ch, forward, till, count)).0
    }

    fn vertical(&self, from: usize, delta: i64) -> usize {
        let BufferCoords(line, column) = (self.buffer, from).into();
        let target = self.fold_view.step_rows(line as u32, delta) as usize;
        BufferOffset::from((self.buffer, BufferCoords(target, column))).0
    }

    fn line_left(&self, from: usize) -> usize {
        let BufferCoords(line, column) = (self.buffer, from).into();
        let start = LineStart::from((self.buffer, line)).0;
        if column == 0 {
            start
        } else {
            PrevGrapheme::from((self.buffer, from)).0.max(start)
        }
    }

    fn line_right(&self, from: usize) -> usize {
        let BufferCoords(line, _) = (self.buffer, from).into();
        let start = LineStart::from((self.buffer, line)).0;
        let end = start + LineLength::from((self.buffer, line)).0;
        if end == start {
            return start;
        }
        let last = PrevGrapheme::from((self.buffer, end)).0;
        if from >= last {
            last
        } else {
            NextGrapheme::from((self.buffer, from)).0.min(last)
        }
    }

    fn paragraph_prev(&self, from: usize) -> usize {
        let BufferCoords(current, _) = (self.buffer, from).into();
        if current == 0 {
            return 0;
        }
        let mut line = current - 1;
        while line > 0 && LineLength::from((self.buffer, line)).0 == 0 {
            line -= 1;
        }
        while line > 0 && LineLength::from((self.buffer, line - 1)).0 > 0 {
            line -= 1;
        }
        LineStart::from((self.buffer, line)).0
    }

    fn paragraph_next(&self, from: usize) -> usize {
        let BufferCoords(current, _) = (self.buffer, from).into();
        let total = self.buffer.rope.len_lines().max(1);
        let mut line = current.saturating_add(1);
        while line < total && LineLength::from((self.buffer, line)).0 > 0 {
            line += 1;
        }
        while line < total && LineLength::from((self.buffer, line)).0 == 0 {
            line += 1;
        }
        if line < total {
            return LineStart::from((self.buffer, line)).0;
        }
        from
    }

    fn char_class(&self, index: usize, big: bool) -> u8 {
        let ch = self.buffer.rope.char(index);
        if big {
            if ch.is_whitespace() { 0 } else { 1 }
        } else {
            TextObjectKind::char_class(ch)
        }
    }

    fn word_next(&self, from: usize, big: bool) -> usize {
        let len = self.buffer.rope.len_chars();
        let mut index = from;
        if index >= len {
            return len;
        }
        let start_class = self.char_class(index, big);
        while index < len && self.char_class(index, big) == start_class && start_class != 0 {
            index += 1;
        }
        while index < len && self.char_class(index, big) == 0 {
            index += 1;
        }
        index
    }

    fn word_end(&self, from: usize, big: bool) -> usize {
        let len = self.buffer.rope.len_chars();
        let mut index = (from + 1).min(len);
        while index < len && self.char_class(index, big) == 0 {
            index += 1;
        }
        if index >= len {
            return len;
        }
        let class = self.char_class(index, big);
        while index + 1 < len && self.char_class(index + 1, big) == class {
            index += 1;
        }
        index
    }

    fn word_end_prev(&self, from: usize, big: bool) -> usize {
        let len = self.buffer.rope.len_chars();
        if from == 0 || len == 0 {
            return 0;
        }
        let mut index = from.min(len - 1);
        let start = self.char_class(index, big);
        if start != 0 {
            while index > 0 && self.char_class(index - 1, big) == start {
                index -= 1;
            }
        }
        if index == 0 {
            return 0;
        }
        index -= 1;
        while index > 0 && self.char_class(index, big) == 0 {
            index -= 1;
        }
        index
    }
}
