use super::*;
use crate::edit::register::{RegisterDelete, RegisterYank};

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

    pub(super) fn expand_linewise(&self, r: std::ops::Range<usize>) -> std::ops::Range<usize> {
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

    pub(super) fn line_span(&self, from: usize, count: usize) -> std::ops::Range<usize> {
        let BufferCoords(l0, _) = (self.buffer, from).into();
        let last = l0
            .saturating_add(count.max(1).saturating_sub(1))
            .min(LineCount::from(&self.buffer.rope).0.saturating_sub(1));
        let start = LineStart::from((self.buffer, l0)).0;
        let end = if last + 1 < LineCount::from(&self.buffer.rope).0 {
            LineStart::from((self.buffer, last + 1)).0
        } else {
            CharLen::from(&self.buffer.rope).0
        };
        start..end
    }

    pub fn block_rows(&self) -> Vec<std::ops::Range<usize>> {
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

    pub(super) fn ex_range(&self, range: ExRange) -> std::ops::Range<usize> {
        match range {
            ExRange::CurrentLine => self.line_span(self.primary().head, 1),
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

impl EditCoreItem<'_, '_> {
    pub(crate) fn delete_lines(&mut self, range: ExRange) -> (bool, Option<RegisterValue>) {
        let mut text_changed = false;
        let span = self.ex_range(range);
        if span.start < span.end {
            let text = RopeSlice::from((&self.buffer.rope, span.clone())).to_string();
            let _ =
                RegisterDelete::from((&mut *self.registers, None, RegisterValue::linewise(text)));
            self.checkpoint(Group::Other);
            self.buf_remove(span.clone());
            let at = span.start.min(CharLen::from(&self.buffer.rope).0);
            self.set_caret(self.first_non_blank(at));
            text_changed = true;
        }
        (text_changed, None)
    }

    pub(crate) fn yank_lines(&mut self, range: ExRange) -> (bool, Option<RegisterValue>) {
        let mut yank = None;
        let span = self.ex_range(range);
        if span.start < span.end {
            let text = RopeSlice::from((&self.buffer.rope, span)).to_string();
            let value = RegisterValue::linewise(text);
            let _ = RegisterYank::from((&mut *self.registers, None, value.clone()));
            yank = Some(value);
        }
        (false, yank)
    }

    pub(crate) fn reshape_document(
        &mut self,
        shape: crate::shape::BufferShape,
    ) -> (bool, Option<RegisterValue>) {
        (self.reshape(shape), None)
    }

    pub(super) fn reshape(&mut self, to: crate::shape::BufferShape) -> bool {
        let source: String = RopeChars::from(&self.buffer.rope).collect();
        let from = crate::shape::BufferShape::detect(&self.buffer.rope).indent;
        let out = to.reindent(from, &source);
        if out == source {
            return false;
        }
        let line = self.cursor_pos().line as usize;
        self.checkpoint(Group::Other);
        self.buf_remove(0..CharLen::from(&self.buffer.rope).0);
        self.buf_insert(0, &out);
        let line = line.min(LineCount::from(&self.buffer.rope).0.saturating_sub(1));
        let at = LineStart::from((&self.buffer, line)).0;
        self.set_caret(self.first_non_blank(at));
        true
    }

    pub(super) fn apply_line_shift(
        &mut self,
        operator: Operator,
        range: std::ops::Range<usize>,
    ) -> (bool, Option<RegisterValue>) {
        let range = self.expand_linewise(range);
        let BufferCoords(l0, _) = (&self.buffer, range.start).into();
        let BufferCoords(l1, _) =
            (&self.buffer, range.end.saturating_sub(1).max(range.start)).into();
        self.checkpoint(Group::Other);
        for line in (l0..=l1).rev() {
            let base = LineStart::from((&self.buffer, line)).0;
            if operator == Operator::Indent {
                if LineLength::from((&self.buffer, line)).0 == 0 {
                    continue;
                }
                self.buf_insert(base, "\t");
            } else {
                let width = self.outdent_width(line);
                if width > 0 {
                    self.buf_remove(base..base + width);
                }
            }
        }
        let caret = self.first_non_blank(LineStart::from((&self.buffer, l0)).0);
        self.set_caret(caret);
        (true, None)
    }
}
