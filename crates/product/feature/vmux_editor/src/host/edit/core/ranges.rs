use super::*;

impl<'w, 's> EditCoreReadOnlyItem<'w, 's> {
    pub(super) fn line_indent(&self, line: usize) -> String {
        let base = crate::host::edit::buffer::TextBufferOps(self.buffer).line_to_char(line);
        let llen = crate::host::edit::buffer::TextBufferOps(self.buffer).line_len_chars(line);
        let mut out = String::new();
        for i in 0..llen {
            let ch = self.buffer.rope.char(base + i);
            if ch == ' ' || ch == '\t' {
                out.push(ch);
            } else {
                break;
            }
        }
        out
    }

    pub(super) fn outdent_width(&self, line: usize) -> usize {
        let base = crate::host::edit::buffer::TextBufferOps(self.buffer).line_to_char(line);
        let llen = crate::host::edit::buffer::TextBufferOps(self.buffer).line_len_chars(line);
        if llen == 0 {
            return 0;
        }
        if self.buffer.rope.char(base) == '\t' {
            return 1;
        }
        let mut n = 0;
        while n < llen.min(4) && self.buffer.rope.char(base + n) == ' ' {
            n += 1;
        }
        n
    }

    pub(super) fn expand_linewise(&self, r: std::ops::Range<usize>) -> std::ops::Range<usize> {
        let (l0, _) = crate::host::edit::buffer::TextBufferOps(self.buffer).char_to_coords(r.start);
        let (l1, _) = crate::host::edit::buffer::TextBufferOps(self.buffer)
            .char_to_coords(r.end.max(r.start));
        let start = crate::host::edit::buffer::TextBufferOps(self.buffer).line_to_char(l0);
        let end = if l1 + 1 < crate::host::edit::buffer::TextBufferOps(self.buffer).len_lines() {
            crate::host::edit::buffer::TextBufferOps(self.buffer).line_to_char(l1 + 1)
        } else {
            crate::host::edit::buffer::TextBufferOps(self.buffer).len_chars()
        };
        start..end
    }

    pub(super) fn line_span(&self, from: usize, count: usize) -> std::ops::Range<usize> {
        let (l0, _) = crate::host::edit::buffer::TextBufferOps(self.buffer).char_to_coords(from);
        let last = l0.saturating_add(count.max(1).saturating_sub(1)).min(
            crate::host::edit::buffer::TextBufferOps(self.buffer)
                .len_lines()
                .saturating_sub(1),
        );
        let start = crate::host::edit::buffer::TextBufferOps(self.buffer).line_to_char(l0);
        let end = if last + 1 < crate::host::edit::buffer::TextBufferOps(self.buffer).len_lines() {
            crate::host::edit::buffer::TextBufferOps(self.buffer).line_to_char(last + 1)
        } else {
            crate::host::edit::buffer::TextBufferOps(self.buffer).len_chars()
        };
        start..end
    }

    pub fn block_rows(&self) -> Vec<std::ops::Range<usize>> {
        let sel = self.primary();
        let (l0, c0) =
            crate::host::edit::buffer::TextBufferOps(self.buffer).char_to_coords(sel.anchor);
        let (l1, c1) =
            crate::host::edit::buffer::TextBufferOps(self.buffer).char_to_coords(sel.head);
        let (first, last) = (l0.min(l1), l0.max(l1));
        let (left, right) = (c0.min(c1), c0.max(c1) + 1);
        (first..=last)
            .map(|line| {
                let base = crate::host::edit::buffer::TextBufferOps(self.buffer).line_to_char(line);
                let len =
                    crate::host::edit::buffer::TextBufferOps(self.buffer).line_len_chars(line);
                let start = base + left.min(len);
                let end = base + right.min(len);
                start..end.max(start)
            })
            .collect()
    }

    pub(super) fn ex_range(&self, range: ExRange) -> std::ops::Range<usize> {
        match range {
            ExRange::CurrentLine => self.line_span(self.primary().head, 1),
            ExRange::WholeFile => {
                0..crate::host::edit::buffer::TextBufferOps(self.buffer).len_chars()
            }
            ExRange::Selection => self.expand_linewise(self.primary().range()),
            ExRange::Lines(first, last) => {
                let total = crate::host::edit::buffer::TextBufferOps(self.buffer)
                    .len_lines()
                    .saturating_sub(1);
                let (first, last) = (first.min(total), last.min(total));
                let (first, last) = (first.min(last), first.max(last));
                let start =
                    crate::host::edit::buffer::TextBufferOps(self.buffer).line_to_char(first);
                let end = if last + 1
                    < crate::host::edit::buffer::TextBufferOps(self.buffer).len_lines()
                {
                    crate::host::edit::buffer::TextBufferOps(self.buffer).line_to_char(last + 1)
                } else {
                    crate::host::edit::buffer::TextBufferOps(self.buffer).len_chars()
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
            let text: String = self.buffer.rope.slice(span.clone()).chars().collect();
            crate::edit::register::RegistersMut(&mut self.registers)
                .write_delete(None, RegisterValue::linewise(text));
            self.checkpoint(Group::Other);
            self.buf_remove(span.clone());
            let at = span
                .start
                .min(crate::host::edit::buffer::TextBufferOps(&self.buffer).len_chars());
            self.set_caret(self.first_non_blank(at));
            text_changed = true;
        }
        (text_changed, None)
    }

    pub(crate) fn yank_lines(&mut self, range: ExRange) -> (bool, Option<RegisterValue>) {
        let mut yank = None;
        let span = self.ex_range(range);
        if span.start < span.end {
            let text: String = self.buffer.rope.slice(span).chars().collect();
            let value = RegisterValue::linewise(text);
            crate::edit::register::RegistersMut(&mut self.registers)
                .write_yank(None, value.clone());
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
        let source: String = self.buffer.rope.chars().collect();
        let from = crate::shape::BufferShape::detect(&self.buffer.rope).indent;
        let out = to.reindent(from, &source);
        if out == source {
            return false;
        }
        let line = self.cursor_pos().line as usize;
        self.checkpoint(Group::Other);
        self.buf_remove(0..crate::host::edit::buffer::TextBufferOps(&self.buffer).len_chars());
        self.buf_insert(0, &out);
        let line = line.min(
            crate::host::edit::buffer::TextBufferOps(&self.buffer)
                .len_lines()
                .saturating_sub(1),
        );
        let at = crate::host::edit::buffer::TextBufferOps(&self.buffer).line_to_char(line);
        self.set_caret(self.first_non_blank(at));
        true
    }

    pub(super) fn apply_line_shift(
        &mut self,
        operator: Operator,
        range: std::ops::Range<usize>,
    ) -> (bool, Option<RegisterValue>) {
        let range = self.expand_linewise(range);
        let (l0, _) =
            crate::host::edit::buffer::TextBufferOps(&self.buffer).char_to_coords(range.start);
        let (l1, _) = crate::host::edit::buffer::TextBufferOps(&self.buffer)
            .char_to_coords(range.end.saturating_sub(1).max(range.start));
        self.checkpoint(Group::Other);
        for line in (l0..=l1).rev() {
            let base = crate::host::edit::buffer::TextBufferOps(&self.buffer).line_to_char(line);
            if operator == Operator::Indent {
                if crate::host::edit::buffer::TextBufferOps(&self.buffer).line_len_chars(line) == 0
                {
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
        let caret = self.first_non_blank(
            crate::host::edit::buffer::TextBufferOps(&self.buffer).line_to_char(l0),
        );
        self.set_caret(caret);
        (true, None)
    }
}
