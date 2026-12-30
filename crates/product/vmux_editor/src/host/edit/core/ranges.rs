use super::history::CheckpointRecorded;
use super::*;
use crate::edit::motion::FirstNonBlank;
use crate::edit::register::{RegisterDelete, RegisterYank};
use crate::host::editing::document::{DocumentReshaped, LinesDeleted};
use crate::shape::{BufferShape, ReindentedText};

pub(super) struct LineIndent(pub(super) String);

impl From<(&TextBuffer, usize)> for LineIndent {
    fn from((buffer, line): (&TextBuffer, usize)) -> Self {
        let base = LineStart::from((buffer, line)).0;
        let llen = LineLength::from((buffer, line)).0;
        let mut out = String::new();
        for i in 0..llen {
            let Some(ch) = CharAt::from((&buffer.rope, base + i)).0 else {
                break;
            };
            if ch == ' ' || ch == '\t' {
                out.push(ch);
            } else {
                break;
            }
        }
        Self(out)
    }
}

struct OutdentWidth(usize);

impl From<(&TextBuffer, usize)> for OutdentWidth {
    fn from((buffer, line): (&TextBuffer, usize)) -> Self {
        let base = LineStart::from((buffer, line)).0;
        let llen = LineLength::from((buffer, line)).0;
        if llen == 0 {
            return Self(0);
        }
        if CharAt::from((&buffer.rope, base)).0 == Some('\t') {
            return Self(1);
        }
        let mut n = 0;
        while n < llen.min(4) && CharAt::from((&buffer.rope, base + n)).0 == Some(' ') {
            n += 1;
        }
        Self(n)
    }
}

pub(super) struct LinewiseRange(pub(super) Range<usize>);

impl From<(&TextBuffer, Range<usize>)> for LinewiseRange {
    fn from((buffer, r): (&TextBuffer, Range<usize>)) -> Self {
        let BufferCoords(l0, _) = (buffer, r.start).into();
        let BufferCoords(l1, _) = (buffer, r.end.max(r.start)).into();
        let start = LineStart::from((buffer, l0)).0;
        let end = if l1 + 1 < LineCount::from(&buffer.rope).0 {
            LineStart::from((buffer, l1 + 1)).0
        } else {
            CharLen::from(&buffer.rope).0
        };
        Self(start..end)
    }
}

pub(super) struct BlockRows(pub(super) Vec<Range<usize>>);

impl From<(&TextBuffer, &Carets)> for BlockRows {
    fn from((buffer, carets): (&TextBuffer, &Carets)) -> Self {
        let sel = PrimarySelection::from(carets).0;
        let BufferCoords(l0, c0) = (buffer, sel.anchor).into();
        let BufferCoords(l1, c1) = (buffer, sel.head).into();
        let (first, last) = (l0.min(l1), l0.max(l1));
        let (left, right) = (c0.min(c1), c0.max(c1) + 1);
        Self(
            (first..=last)
                .map(|line| {
                    let base = LineStart::from((buffer, line)).0;
                    let len = LineLength::from((buffer, line)).0;
                    let start = base + left.min(len);
                    let end = base + right.min(len);
                    start..end.max(start)
                })
                .collect(),
        )
    }
}

pub(super) struct ResolvedExRange(pub(super) Range<usize>);

impl From<(&TextBuffer, &Carets, ExRange)> for ResolvedExRange {
    fn from((buffer, carets, range): (&TextBuffer, &Carets, ExRange)) -> Self {
        Self(match range {
            ExRange::CurrentLine => {
                let at = PrimarySelection::from(carets).0.head;
                LinewiseRange::from((buffer, at..at)).0
            }
            ExRange::WholeFile => 0..CharLen::from(&buffer.rope).0,
            ExRange::Selection => {
                LinewiseRange::from((buffer, Range::from(PrimarySelection::from(carets).0))).0
            }
            ExRange::Lines(first, last) => {
                let total = LineCount::from(&buffer.rope).0.saturating_sub(1);
                let (first, last) = (first.min(total), last.min(total));
                let (first, last) = (first.min(last), first.max(last));
                let start = LineStart::from((buffer, first)).0;
                let end = if last + 1 < LineCount::from(&buffer.rope).0 {
                    LineStart::from((buffer, last + 1)).0
                } else {
                    CharLen::from(&buffer.rope).0
                };
                start..end
            }
        })
    }
}

impl From<(&mut EditCoreItem<'_, '_>, ExRange)> for LinesDeleted {
    fn from((core, range): (&mut EditCoreItem<'_, '_>, ExRange)) -> Self {
        let mut text_changed = false;
        let span = ResolvedExRange::from((&*core.buffer, &*core.carets, range)).0;
        if span.start < span.end {
            let text = RopeSlice::from((&core.buffer.rope, span.clone())).to_string();
            let _ = RegisterDelete::from((
                &mut *core.registers,
                None,
                RegisterValue {
                    text,
                    kind: RegisterKind::Linewise,
                },
            ));
            let _ = CheckpointRecorded::from((&mut *core, Group::Other));
            let _ = BufferRemoved::from((&mut *core, span.clone()));
            let at = span.start.min(CharLen::from(&core.buffer.rope).0);
            let target = FirstNonBlank::from((&*core.buffer, at)).0;
            let _ = CaretSet::from((&mut *core, target));
            text_changed = true;
        }
        Self(text_changed)
    }
}

impl From<(&mut EditCoreItem<'_, '_>, ExRange)> for EditOutcome {
    fn from((core, range): (&mut EditCoreItem<'_, '_>, ExRange)) -> Self {
        let mut yank = None;
        let span = ResolvedExRange::from((&*core.buffer, &*core.carets, range)).0;
        if span.start < span.end {
            let text = RopeSlice::from((&core.buffer.rope, span)).to_string();
            let value = RegisterValue {
                text,
                kind: RegisterKind::Linewise,
            };
            let _ = RegisterYank::from((&mut *core.registers, None, value.clone()));
            yank = Some(value);
        }
        Self {
            yank,
            ..Self::default()
        }
    }
}

impl From<(&mut EditCoreItem<'_, '_>, BufferShape)> for DocumentReshaped {
    fn from((core, to): (&mut EditCoreItem<'_, '_>, BufferShape)) -> Self {
        let source: String = RopeChars::from(&core.buffer.rope).collect();
        let from = BufferShape::from(&core.buffer.rope).indent;
        let out = ReindentedText::from((&to, from, source.as_str())).0;
        if out == source {
            return Self(false);
        }
        let line = CaretCursorPos::from((&*core.buffer, PrimarySelection::from(&*core.carets).0))
            .0
            .line as usize;
        let _ = CheckpointRecorded::from((&mut *core, Group::Other));
        let len = CharLen::from(&core.buffer.rope).0;
        let _ = BufferRemoved::from((&mut *core, 0..len));
        let _ = BufferInserted::from((&mut *core, 0, out.as_str()));
        let line = line.min(LineCount::from(&core.buffer.rope).0.saturating_sub(1));
        let at = LineStart::from((&core.buffer, line)).0;
        let target = FirstNonBlank::from((&*core.buffer, at)).0;
        let _ = CaretSet::from((&mut *core, target));
        Self(true)
    }
}

pub(super) struct LineShift(pub(super) (bool, Option<RegisterValue>));

impl From<(&mut EditCoreItem<'_, '_>, Operator, Range<usize>)> for LineShift {
    fn from((core, operator, range): (&mut EditCoreItem<'_, '_>, Operator, Range<usize>)) -> Self {
        let range = LinewiseRange::from((&*core.buffer, range)).0;
        let BufferCoords(l0, _) = (&core.buffer, range.start).into();
        let BufferCoords(l1, _) =
            (&core.buffer, range.end.saturating_sub(1).max(range.start)).into();
        let _ = CheckpointRecorded::from((&mut *core, Group::Other));
        for line in (l0..=l1).rev() {
            let base = LineStart::from((&core.buffer, line)).0;
            if operator == Operator::Indent {
                if LineLength::from((&core.buffer, line)).0 == 0 {
                    continue;
                }
                let _ = BufferInserted::from((&mut *core, base, "\t"));
            } else {
                let width = OutdentWidth::from((&*core.buffer, line)).0;
                if width > 0 {
                    let _ = BufferRemoved::from((&mut *core, base..base + width));
                }
            }
        }
        let start = LineStart::from((&core.buffer, l0)).0;
        let caret = FirstNonBlank::from((&*core.buffer, start)).0;
        let _ = CaretSet::from((&mut *core, caret));
        Self((true, None))
    }
}
