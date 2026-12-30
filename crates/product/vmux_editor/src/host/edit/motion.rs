use crate::edit::buffer::TextBuffer;
use crate::edit::command::Motion;
use crate::edit::text_object::CharClass as TextCharClass;
use crate::fold::{BufferLine, FoldView, SteppedLine};
use crate::host::edit::buffer::{
    BufferCoords, BufferOffset, LineLength, LineStart, NextGrapheme, PrevGrapheme,
};
use crate::rope::{CharAt, CharLen, LineCount};

pub(super) struct CharMatch(pub(super) Option<usize>);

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
                if CharAt::from((&buffer.rope, base + index)).0 == Some(ch) {
                    remaining -= 1;
                    if remaining == 0 {
                        return Self(Some(base + if till { index - 1 } else { index }));
                    }
                }
            }
        } else {
            for index in (0..column).rev() {
                if CharAt::from((&buffer.rope, base + index)).0 == Some(ch) {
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
    pub(super) buffer: &'a TextBuffer,
    pub(super) fold_view: &'a FoldView,
    pub(super) rows: u16,
    pub(super) top_row: u32,
}

pub(super) struct MotionTarget(pub(super) Option<usize>);

impl From<(&MotionResolver<'_>, usize, Motion)> for MotionTarget {
    fn from((resolver, from, motion): (&MotionResolver<'_>, usize, Motion)) -> Self {
        let b = resolver.buffer;
        let len = CharLen::from(&b.rope).0;
        Self(Some(match motion {
            Motion::Left => PrevGrapheme::from((b, from)).0,
            Motion::Right => NextGrapheme::from((b, from)).0.min(len),
            Motion::LeftBounded => LineLeft::from((b, from)).0,
            Motion::RightBounded => LineRight::from((b, from)).0,
            Motion::Up => VerticalTarget::from((b, resolver.fold_view, from, -1)).0,
            Motion::Down => VerticalTarget::from((b, resolver.fold_view, from, 1)).0,
            Motion::PageUp => {
                VerticalTarget::from((b, resolver.fold_view, from, -(resolver.rows.max(1) as i64)))
                    .0
            }
            Motion::PageDown => {
                VerticalTarget::from((b, resolver.fold_view, from, resolver.rows.max(1) as i64)).0
            }
            Motion::ParagraphPrev => PrevParagraph::from((b, from)).0,
            Motion::ParagraphNext => NextParagraph::from((b, from)).0,
            Motion::LineStart => LineStart::from((b, BufferCoords::from((b, from)).0)).0,
            Motion::FirstNonBlank => FirstNonBlank::from((b, from)).0,
            Motion::LineEnd => {
                let line = BufferCoords::from((b, from)).0;
                LineStart::from((b, line)).0 + LineLength::from((b, line)).0
            }
            Motion::DocStart => 0,
            Motion::DocEnd => len,
            Motion::GotoLine(line) => LineStart::from((b, line as usize)).0,
            Motion::WordNext => NextWord::from((b, from, false)).0,
            Motion::WordPrev => WordPrevTarget::from((b, from, false)).0,
            Motion::WordEnd => WordEnd::from((b, from, false)).0,
            Motion::BigWordNext => NextWord::from((b, from, true)).0,
            Motion::BigWordPrev => WordPrevTarget::from((b, from, true)).0,
            Motion::BigWordEnd => WordEnd::from((b, from, true)).0,
            Motion::WordEndPrev => PrevWordEnd::from((b, from, false)).0,
            Motion::BigWordEndPrev => PrevWordEnd::from((b, from, true)).0,
            Motion::LastNonBlank => LastNonBlank::from((b, from)).0,
            Motion::Column(column) => {
                let line = BufferCoords::from((b, from)).0;
                let start = LineStart::from((b, line)).0;
                (start + column.saturating_sub(1)).min(start + LineLength::from((b, line)).0)
            }
            Motion::HalfPageUp => {
                VerticalTarget::from((
                    b,
                    resolver.fold_view,
                    from,
                    -((resolver.rows.max(2) / 2) as i64),
                ))
                .0
            }
            Motion::HalfPageDown => {
                VerticalTarget::from((
                    b,
                    resolver.fold_view,
                    from,
                    (resolver.rows.max(2) / 2) as i64,
                ))
                .0
            }
            Motion::ScreenTop => ScreenLine::from((resolver, 0)).0,
            Motion::ScreenMiddle => {
                ScreenLine::from((resolver, resolver.rows.saturating_sub(1) / 2)).0
            }
            Motion::ScreenBottom => ScreenLine::from((resolver, resolver.rows.saturating_sub(1))).0,
            Motion::NextLineStart => {
                FirstNonBlank::from((b, VerticalTarget::from((b, resolver.fold_view, from, 1)).0)).0
            }
            Motion::PrevLineStart => {
                FirstNonBlank::from((b, VerticalTarget::from((b, resolver.fold_view, from, -1)).0))
                    .0
            }
            Motion::MatchPair => {
                let Some(pos) = MatchingBracket::from((b, from)).0 else {
                    return Self(None);
                };
                pos
            }
            Motion::FindChar { ch, forward, till } => {
                let Some(pos) = CharMatch::from((b, from, ch, forward, till, 1)).0 else {
                    return Self(None);
                };
                pos
            }
            Motion::SearchNext { .. } => return Self(None),
        }))
    }
}

pub(super) struct NormalCursorTarget(pub(super) usize);

impl From<(&TextBuffer, usize)> for NormalCursorTarget {
    fn from((buffer, at): (&TextBuffer, usize)) -> Self {
        let at = at.min(CharLen::from(&buffer.rope).0);
        let BufferCoords(line, _) = (buffer, at).into();
        let start = LineStart::from((buffer, line)).0;
        let end = start + LineLength::from((buffer, line)).0;
        Self(if start == end {
            start
        } else {
            at.clamp(start, PrevGrapheme::from((buffer, end)).0)
        })
    }
}

pub(super) struct FirstNonBlank(pub(super) usize);

impl From<(&TextBuffer, usize)> for FirstNonBlank {
    fn from((buffer, from): (&TextBuffer, usize)) -> Self {
        let BufferCoords(line, _) = (buffer, from).into();
        let base = LineStart::from((buffer, line)).0;
        let len = LineLength::from((buffer, line)).0;
        let rope = &buffer.rope;
        Self(
            (0..len)
                .find(|&i| !matches!(CharAt::from((rope, base + i)).0, Some(' ' | '\t')))
                .map_or(base, |i| base + i),
        )
    }
}

pub(super) struct WordPrevTarget(pub(super) usize);

impl From<(&TextBuffer, usize, bool)> for WordPrevTarget {
    fn from((buffer, from, big): (&TextBuffer, usize, bool)) -> Self {
        let mut index = from;
        while index > 0 && CharClass::from((buffer, index - 1, big)).0 == 0 {
            index -= 1;
        }
        if index == 0 {
            return Self(0);
        }
        let class = CharClass::from((buffer, index - 1, big)).0;
        while index > 0 && CharClass::from((buffer, index - 1, big)).0 == class {
            index -= 1;
        }
        Self(index)
    }
}

struct ScreenLine(usize);

impl From<(&MotionResolver<'_>, u16)> for ScreenLine {
    fn from((resolver, offset): (&MotionResolver<'_>, u16)) -> Self {
        let top = BufferLine::from((resolver.fold_view, resolver.top_row)).0;
        let line = SteppedLine::from((resolver.fold_view, top, offset as i64)).0;
        Self(
            FirstNonBlank::from((
                resolver.buffer,
                LineStart::from((resolver.buffer, line as usize)).0,
            ))
            .0,
        )
    }
}

struct LastNonBlank(usize);

impl From<(&TextBuffer, usize)> for LastNonBlank {
    fn from((buffer, from): (&TextBuffer, usize)) -> Self {
        let BufferCoords(line, _) = (buffer, from).into();
        let base = LineStart::from((buffer, line)).0;
        let len = LineLength::from((buffer, line)).0;
        let rope = &buffer.rope;
        Self(
            (0..len)
                .rev()
                .find(|&i| !matches!(CharAt::from((rope, base + i)).0, Some(' ' | '\t')))
                .map_or(base, |i| base + i),
        )
    }
}

struct MatchingBracket(Option<usize>);

impl From<(&TextBuffer, usize)> for MatchingBracket {
    fn from((buffer, from): (&TextBuffer, usize)) -> Self {
        const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
        let BufferCoords(line, _) = (buffer, from).into();
        let base = LineStart::from((buffer, line)).0;
        let len = LineLength::from((buffer, line)).0;
        for index in (from - base)..len {
            let at = base + index;
            let ch = CharAt::from((&buffer.rope, at)).0.unwrap_or('\0');
            for &(open, close) in &PAIRS {
                if ch == open || ch == close {
                    return Self(ScannedPair::from((buffer, at, open, close, ch == open)).0);
                }
            }
        }
        Self(None)
    }
}

struct ScannedPair(Option<usize>);

impl From<(&TextBuffer, usize, char, char, bool)> for ScannedPair {
    fn from((buffer, at, open, close, forward): (&TextBuffer, usize, char, char, bool)) -> Self {
        let len = CharLen::from(&buffer.rope).0;
        let mut depth = 0i32;
        let mut index = at as i64;
        loop {
            let Some(ch) = CharAt::from((&buffer.rope, index as usize)).0 else {
                return Self(None);
            };
            depth += i32::from(ch == open) - i32::from(ch == close);
            if depth == 0 && (ch == open || ch == close) && index as usize != at {
                return Self(Some(index as usize));
            }
            index += if forward { 1 } else { -1 };
            if index < 0 || index as usize >= len {
                return Self(None);
            }
        }
    }
}

struct VerticalTarget(usize);

impl From<(&TextBuffer, &FoldView, usize, i64)> for VerticalTarget {
    fn from((buffer, fold_view, from, delta): (&TextBuffer, &FoldView, usize, i64)) -> Self {
        let BufferCoords(line, column) = (buffer, from).into();
        let target = SteppedLine::from((fold_view, line as u32, delta)).0 as usize;
        Self(BufferOffset::from((buffer, BufferCoords(target, column))).0)
    }
}

struct LineLeft(usize);

impl From<(&TextBuffer, usize)> for LineLeft {
    fn from((buffer, from): (&TextBuffer, usize)) -> Self {
        let BufferCoords(line, column) = (buffer, from).into();
        let start = LineStart::from((buffer, line)).0;
        if column == 0 {
            return Self(start);
        }
        Self(PrevGrapheme::from((buffer, from)).0.max(start))
    }
}

struct LineRight(usize);

impl From<(&TextBuffer, usize)> for LineRight {
    fn from((buffer, from): (&TextBuffer, usize)) -> Self {
        let BufferCoords(line, _) = (buffer, from).into();
        let start = LineStart::from((buffer, line)).0;
        let end = start + LineLength::from((buffer, line)).0;
        if end == start {
            return Self(start);
        }
        let last = PrevGrapheme::from((buffer, end)).0;
        if from >= last {
            return Self(last);
        }
        Self(NextGrapheme::from((buffer, from)).0.min(last))
    }
}

struct PrevParagraph(usize);

impl From<(&TextBuffer, usize)> for PrevParagraph {
    fn from((buffer, from): (&TextBuffer, usize)) -> Self {
        let BufferCoords(current, _) = (buffer, from).into();
        if current == 0 {
            return Self(0);
        }
        let mut line = current - 1;
        while line > 0 && LineLength::from((buffer, line)).0 == 0 {
            line -= 1;
        }
        while line > 0 && LineLength::from((buffer, line - 1)).0 > 0 {
            line -= 1;
        }
        Self(LineStart::from((buffer, line)).0)
    }
}

struct NextParagraph(usize);

impl From<(&TextBuffer, usize)> for NextParagraph {
    fn from((buffer, from): (&TextBuffer, usize)) -> Self {
        let BufferCoords(current, _) = (buffer, from).into();
        let total = LineCount::from(&buffer.rope).0;
        let mut line = current.saturating_add(1);
        while line < total && LineLength::from((buffer, line)).0 > 0 {
            line += 1;
        }
        while line < total && LineLength::from((buffer, line)).0 == 0 {
            line += 1;
        }
        if line < total {
            return Self(LineStart::from((buffer, line)).0);
        }
        Self(from)
    }
}

struct CharClass(u8);

impl From<(&TextBuffer, usize, bool)> for CharClass {
    fn from((buffer, index, big): (&TextBuffer, usize, bool)) -> Self {
        let ch = CharAt::from((&buffer.rope, index)).0.unwrap_or(' ');
        Self(match big {
            true => u8::from(!ch.is_whitespace()),
            false => TextCharClass::from(ch).0,
        })
    }
}

struct NextWord(usize);

impl From<(&TextBuffer, usize, bool)> for NextWord {
    fn from((buffer, from, big): (&TextBuffer, usize, bool)) -> Self {
        let len = CharLen::from(&buffer.rope).0;
        let mut index = from;
        if index >= len {
            return Self(len);
        }
        let start_class = CharClass::from((buffer, index, big)).0;
        while index < len
            && CharClass::from((buffer, index, big)).0 == start_class
            && start_class != 0
        {
            index += 1;
        }
        while index < len && CharClass::from((buffer, index, big)).0 == 0 {
            index += 1;
        }
        Self(index)
    }
}

struct WordEnd(usize);

impl From<(&TextBuffer, usize, bool)> for WordEnd {
    fn from((buffer, from, big): (&TextBuffer, usize, bool)) -> Self {
        let len = CharLen::from(&buffer.rope).0;
        let mut index = (from + 1).min(len);
        while index < len && CharClass::from((buffer, index, big)).0 == 0 {
            index += 1;
        }
        if index >= len {
            return Self(len);
        }
        let class = CharClass::from((buffer, index, big)).0;
        while index + 1 < len && CharClass::from((buffer, index + 1, big)).0 == class {
            index += 1;
        }
        Self(index)
    }
}

struct PrevWordEnd(usize);

impl From<(&TextBuffer, usize, bool)> for PrevWordEnd {
    fn from((buffer, from, big): (&TextBuffer, usize, bool)) -> Self {
        let len = CharLen::from(&buffer.rope).0;
        if from == 0 || len == 0 {
            return Self(0);
        }
        let mut index = from.min(len - 1);
        let start = CharClass::from((buffer, index, big)).0;
        if start != 0 {
            while index > 0 && CharClass::from((buffer, index - 1, big)).0 == start {
                index -= 1;
            }
        }
        if index == 0 {
            return Self(0);
        }
        index -= 1;
        while index > 0 && CharClass::from((buffer, index, big)).0 == 0 {
            index -= 1;
        }
        Self(index)
    }
}
