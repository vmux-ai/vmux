use super::*;

impl<'w, 's> EditCoreReadOnlyItem<'w, 's> {
    pub(super) fn number_at_caret(&self) -> Option<(std::ops::Range<usize>, i64)> {
        let (line, col) = self.buffer.char_to_coords(self.primary().head);
        let base = self.buffer.line_to_char(line);
        let len = self.buffer.line_len_chars(line);
        let digit = |i: usize| self.buffer.rope.char(base + i).is_ascii_digit();
        let mut start = (col..len).find(|i| digit(*i))?;
        while start > 0 && digit(start - 1) {
            start -= 1;
        }
        let mut end = start;
        while end < len && digit(end) {
            end += 1;
        }
        let negative = start > 0 && self.buffer.rope.char(base + start - 1) == '-';
        let text: String = self
            .buffer
            .rope
            .slice(base + start..base + end)
            .chars()
            .collect();
        let magnitude = text.parse::<i64>().ok()?;
        let span_start = if negative { start - 1 } else { start };
        let value = if negative { -magnitude } else { magnitude };
        Some((base + span_start..base + end, value))
    }
}

impl EditCoreItem<'_, '_> {
    pub(crate) fn begin_block(&mut self, after: bool) -> (bool, Option<RegisterValue>) {
        let rows = self.block_rows();
        let Some(first) = rows.first().cloned() else {
            return (false, None);
        };
        let (line, _) = self.buffer.char_to_coords(first.start);
        let col = if after {
            self.buffer.char_to_coords(first.end).1
        } else {
            self.buffer.char_to_coords(first.start).1
        };
        let lines = (0..rows.len()).map(|i| line + i).collect();
        self.carets.block_insert = Some((lines, col));
        self.mode.value = EditMode::Insert;
        self.set_caret(self.buffer.coords_to_char(line, col));
        (false, None)
    }

    pub(crate) fn finish_block(&mut self, text: String) -> (bool, Option<RegisterValue>) {
        let mut text_changed = false;
        if let Some((lines, col)) = self.carets.block_insert.take()
            && !text.is_empty()
        {
            self.checkpoint(Group::Other);
            for line in lines.into_iter().skip(1).rev() {
                if line >= self.buffer.len_lines() {
                    continue;
                }
                let base = self.buffer.line_to_char(line);
                let len = self.buffer.line_len_chars(line);
                if col > len {
                    continue;
                }
                self.buf_insert(base + col, &text);
            }
            text_changed = true;
        }
        (text_changed, None)
    }

    pub(crate) fn increment(&mut self, delta: i64) -> (bool, Option<RegisterValue>) {
        let mut text_changed = false;
        if let Some((span, value)) = self.number_at_caret() {
            let width = span.end - span.start;
            let digits: String = self.buffer.rope.slice(span.clone()).chars().collect();
            let padded = digits.starts_with('0') && digits.len() > 1;
            let next = value.saturating_add(delta);
            let text = if padded {
                format!("{:0>width$}", next, width = width)
            } else {
                next.to_string()
            };
            self.checkpoint(Group::Other);
            self.buf_remove(span.clone());
            self.buf_insert(span.start, &text);
            self.set_caret(span.start + text.chars().count() - 1);
            text_changed = true;
        }
        (text_changed, None)
    }

    pub(crate) fn merge_overlapping_carets(&mut self) {
        if self.carets.selections.len() == 1 {
            return;
        }
        let active = self.primary();
        self.carets
            .selections
            .sort_by_key(|s| (s.range().start, s.head));
        let mut merged: Vec<Selection> = Vec::with_capacity(self.carets.selections.len());
        for sel in self.carets.selections.drain(..) {
            match merged.last() {
                Some(prev) if prev.range().end >= sel.range().start && prev.head == sel.head => {}
                Some(prev) if prev.head == sel.head && prev.anchor == sel.anchor => {}
                _ => merged.push(sel),
            }
        }
        self.carets.selections = merged;
        self.carets.active = self
            .carets
            .selections
            .iter()
            .position(|s| *s == active)
            .unwrap_or(0);
    }
}
