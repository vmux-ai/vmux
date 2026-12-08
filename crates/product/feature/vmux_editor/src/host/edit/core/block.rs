use super::*;

impl<'w, 's> EditCoreReadOnlyItem<'w, 's> {
    pub(super) fn number_at_caret(&self) -> Option<(std::ops::Range<usize>, i64)> {
        let (line, col) = crate::host::edit::buffer::TextBufferOps(self.buffer)
            .char_to_coords(self.primary().head);
        let base = crate::host::edit::buffer::TextBufferOps(self.buffer).line_to_char(line);
        let len = crate::host::edit::buffer::TextBufferOps(self.buffer).line_len_chars(line);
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
        let (line, _) =
            crate::host::edit::buffer::TextBufferOps(&self.buffer).char_to_coords(first.start);
        let col = if after {
            crate::host::edit::buffer::TextBufferOps(&self.buffer)
                .char_to_coords(first.end)
                .1
        } else {
            crate::host::edit::buffer::TextBufferOps(&self.buffer)
                .char_to_coords(first.start)
                .1
        };
        let lines = (0..rows.len()).map(|i| line + i).collect();
        self.carets.block_insert = Some((lines, col));
        self.mode.value = EditMode::Insert;
        self.set_caret(
            crate::host::edit::buffer::TextBufferOps(&self.buffer).coords_to_char(line, col),
        );
        (false, None)
    }

    pub(crate) fn finish_block(&mut self, text: String) -> (bool, Option<RegisterValue>) {
        let mut text_changed = false;
        if let Some((lines, col)) = self.carets.block_insert.take()
            && !text.is_empty()
        {
            self.checkpoint(Group::Other);
            for line in lines.into_iter().skip(1).rev() {
                if line >= crate::host::edit::buffer::TextBufferOps(&self.buffer).len_lines() {
                    continue;
                }
                let base =
                    crate::host::edit::buffer::TextBufferOps(&self.buffer).line_to_char(line);
                let len =
                    crate::host::edit::buffer::TextBufferOps(&self.buffer).line_len_chars(line);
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
                format!("{next:0width$}")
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
        if self.carets.selections.len() <= 1 {
            return;
        }
        let active = self.primary();
        let active_range = active.range();
        self.carets
            .selections
            .sort_by_key(|s| (s.range().start, s.range().end, s.head));
        let mut merged: Vec<Selection> = Vec::with_capacity(self.carets.selections.len());
        for sel in self.carets.selections.drain(..) {
            if let Some(prev) = merged.last_mut()
                && let Some(combined) = SelectionMerge(*prev).try_merge(sel)
            {
                *prev = combined;
                continue;
            }
            merged.push(sel);
        }
        self.carets.selections = merged;
        self.carets.active = self
            .carets
            .selections
            .iter()
            .position(|s| *s == active)
            .or_else(|| {
                self.carets.selections.iter().position(|s| {
                    let range = s.range();
                    range.start <= active_range.start && active_range.end <= range.end
                })
            })
            .unwrap_or(0);
    }
}

struct SelectionMerge(Selection);

impl SelectionMerge {
    fn try_merge(self, other: Selection) -> Option<Selection> {
        let a = self.0.range();
        let b = other.range();
        let overlaps = if a.is_empty() && b.is_empty() {
            self.0.head == other.head
        } else {
            b.start < a.end || (b.start == a.end && (a.is_empty() || b.is_empty()))
        };
        if !overlaps {
            return None;
        }
        let start = a.start.min(b.start);
        let end = a.end.max(b.end);
        Some(if self.0.head >= self.0.anchor {
            Selection {
                anchor: start,
                head: end,
            }
        } else {
            Selection {
                anchor: end,
                head: start,
            }
        })
    }
}

#[cfg(test)]
mod merge_tests {
    use super::*;

    #[test]
    fn selection_merge_combines_overlapping_ranges_with_distinct_heads() {
        let a = Selection { anchor: 1, head: 5 };
        let b = Selection { anchor: 3, head: 7 };
        assert_eq!(
            SelectionMerge(a).try_merge(b),
            Some(Selection { anchor: 1, head: 7 })
        );

        let rev_a = Selection { anchor: 5, head: 1 };
        let rev_b = Selection { anchor: 7, head: 3 };
        assert_eq!(
            SelectionMerge(rev_a).try_merge(rev_b),
            Some(Selection { anchor: 7, head: 1 })
        );

        let caret = Selection::caret(3);
        assert_eq!(SelectionMerge(a).try_merge(caret), Some(a));

        let adj = Selection { anchor: 5, head: 8 };
        assert_eq!(SelectionMerge(a).try_merge(adj), None);
    }
}
