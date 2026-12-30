use super::history::CheckpointRecorded;
use super::*;
use crate::edit::register::{RegisterDelete, RegisterYank};
use crate::host::editing::document::{DocumentReshaped, LinesDeleted};
use crate::shape::{BufferShape, ReindentedText};

impl<'w, 's> EditCoreReadOnlyItem<'w, 's> {
    pub(super) fn line_indent(&self, line: usize) -> String {
        let base = LineStart::from((self.buffer, line)).0;
        let llen = LineLength::from((self.buffer, line)).0;
        let mut out = String::new();
        for i in 0..llen {
            let Some(ch) = CharAt::from((&self.buffer.rope, base + i)).0 else {
                break;
            };
            if ch == ' ' || ch == '\t' {
                out.push(ch);
            } else {
                break;
            }
        }
        out
    }

    pub(super) fn outdent_width(&self, line: usize) -> usize {
        let base = LineStart::from((self.buffer, line)).0;
        let llen = LineLength::from((self.buffer, line)).0;
        if llen == 0 {
            return 0;
        }
        if CharAt::from((&self.buffer.rope, base)).0 == Some('\t') {
            return 1;
        }
        let mut n = 0;
        while n < llen.min(4) && CharAt::from((&self.buffer.rope, base + n)).0 == Some(' ') {
            n += 1;
        }
        n
    }

    pub(super) fn expand_linewise(&self, r: Range<usize>) -> Range<usize> {
        let BufferCoords(l0, _) = (self.buffer, r.start).into();
        let BufferCoords(l1, _) = (self.buffer, r.end.max(r.start)).into();
        let start = LineStart::from((self.buffer, l0)).0;
        let end = if l1 + 1 < LineCount::from(&self.buffer.rope).0 {
            LineStart::from((self.buffer, l1 + 1)).0
        } else {
            CharLen::from(&self.buffer.rope).0
        };
        start..end
    }

    pub fn block_rows(&self) -> Vec<Range<usize>> {
        let sel = self.primary();
        let BufferCoords(l0, c0) = (self.buffer, sel.anchor).into();
        let BufferCoords(l1, c1) = (self.buffer, sel.head).into();
        let (first, last) = (l0.min(l1), l0.max(l1));
        let (left, right) = (c0.min(c1), c0.max(c1) + 1);
        (first..=last)
            .map(|line| {
                let base = LineStart::from((self.buffer, line)).0;
                let len = LineLength::from((self.buffer, line)).0;
                let start = base + left.min(len);
                let end = base + right.min(len);
                start..end.max(start)
            })
            .collect()
    }

    pub(super) fn ex_range(&self, range: ExRange) -> Range<usize> {
        match range {
            ExRange::CurrentLine => {
                let at = self.primary().head;
                self.expand_linewise(at..at)
            }
            ExRange::WholeFile => 0..CharLen::from(&self.buffer.rope).0,
            ExRange::Selection => self.expand_linewise(self.primary().range()),
            ExRange::Lines(first, last) => {
                let total = LineCount::from(&self.buffer.rope).0.saturating_sub(1);
                let (first, last) = (first.min(total), last.min(total));
                let (first, last) = (first.min(last), first.max(last));
                let start = LineStart::from((self.buffer, first)).0;
                let end = if last + 1 < LineCount::from(&self.buffer.rope).0 {
                    LineStart::from((self.buffer, last + 1)).0
                } else {
                    CharLen::from(&self.buffer.rope).0
                };
                start..end
            }
        }
    }
}

impl From<(&mut EditCoreItem<'_, '_>, ExRange)> for LinesDeleted {
    fn from((core, range): (&mut EditCoreItem<'_, '_>, ExRange)) -> Self {
        let mut text_changed = false;
        let span = core.ex_range(range);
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
            core.buf_remove(span.clone());
            let at = span.start.min(CharLen::from(&core.buffer.rope).0);
            core.set_caret(core.first_non_blank(at));
            text_changed = true;
        }
        Self(text_changed)
    }
}

impl From<(&mut EditCoreItem<'_, '_>, ExRange)> for EditOutcome {
    fn from((core, range): (&mut EditCoreItem<'_, '_>, ExRange)) -> Self {
        let mut yank = None;
        let span = core.ex_range(range);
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
        let from = BufferShape::detect(&core.buffer.rope).indent;
        let out = ReindentedText::from((&to, from, source.as_str())).0;
        if out == source {
            return Self(false);
        }
        let line = core.cursor_pos().line as usize;
        let _ = CheckpointRecorded::from((&mut *core, Group::Other));
        core.buf_remove(0..CharLen::from(&core.buffer.rope).0);
        core.buf_insert(0, &out);
        let line = line.min(LineCount::from(&core.buffer.rope).0.saturating_sub(1));
        let at = LineStart::from((&core.buffer, line)).0;
        core.set_caret(core.first_non_blank(at));
        Self(true)
    }
}

pub(super) struct LineShift(pub(super) (bool, Option<RegisterValue>));

impl From<(&mut EditCoreItem<'_, '_>, Operator, Range<usize>)> for LineShift {
    fn from((core, operator, range): (&mut EditCoreItem<'_, '_>, Operator, Range<usize>)) -> Self {
        let range = core.expand_linewise(range);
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
                core.buf_insert(base, "\t");
            } else {
                let width = core.outdent_width(line);
                if width > 0 {
                    core.buf_remove(base..base + width);
                }
            }
        }
        let caret = core.first_non_blank(LineStart::from((&core.buffer, l0)).0);
        core.set_caret(caret);
        Self((true, None))
    }
}
