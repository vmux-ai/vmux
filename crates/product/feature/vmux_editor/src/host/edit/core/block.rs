use std::ops::Range;

use super::*;

impl<'w, 's> EditCoreReadOnlyItem<'w, 's> {
    pub(super) fn number_at_caret(&self) -> Option<(Range<usize>, i64)> {
        let BufferCoords(line, col) = (self.buffer, self.primary().head).into();
        let base = LineStart::from((self.buffer, line)).0;
        let len = LineLength::from((self.buffer, line)).0;
        let digit = |i: usize| {
            CharAt::from((&self.buffer.rope, base + i))
                .0
                .is_some_and(|c| c.is_ascii_digit())
        };
        let mut start = (col..len).find(|i| digit(*i))?;
        while start > 0 && digit(start - 1) {
            start -= 1;
        }
        let mut end = start;
        while end < len && digit(end) {
            end += 1;
        }
        let negative =
            start > 0 && CharAt::from((&self.buffer.rope, base + start - 1)).0 == Some('-');
        let text: String = RopeSlice::from((&self.buffer.rope, base + start..base + end))
            .into_iter()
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
        let BufferCoords(line, _) = (&self.buffer, first.start).into();
        let edge = if after { first.end } else { first.start };
        let col = BufferCoords::from((&self.buffer, edge)).1;
        let lines = (0..rows.len()).map(|i| line + i).collect();
        self.carets.block_insert = Some((lines, col));
        self.mode.value = EditMode::Insert;
        self.set_caret(BufferOffset::from((&self.buffer, BufferCoords(line, col))).0);
        (false, None)
    }

    pub(crate) fn finish_block(&mut self, text: String) -> (bool, Option<RegisterValue>) {
        let mut text_changed = false;
        if let Some((lines, col)) = self.carets.block_insert.take()
            && !text.is_empty()
        {
            self.checkpoint(Group::Other);
            for line in lines.into_iter().skip(1).rev() {
                if line >= LineCount::from(&self.buffer.rope).0 {
                    continue;
                }
                let base = LineStart::from((&self.buffer, line)).0;
                let len = LineLength::from((&self.buffer, line)).0;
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
            let digits: String = RopeSlice::from((&self.buffer.rope, span.clone()))
                .into_iter()
                .collect();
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
                && let Some(combined) = SelectionMerge::from((*prev, sel)).0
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

struct SelectionMerge(Option<Selection>);

impl From<(Selection, Selection)> for SelectionMerge {
    fn from((first, other): (Selection, Selection)) -> Self {
        let a = first.range();
        let b = other.range();
        let overlaps = if a.is_empty() && b.is_empty() {
            first.head == other.head
        } else {
            b.start < a.end || (b.start == a.end && (a.is_empty() || b.is_empty()))
        };
        if !overlaps {
            return Self(None);
        }
        let start = a.start.min(b.start);
        let end = a.end.max(b.end);
        Self(Some(if first.head >= first.anchor {
            Selection {
                anchor: start,
                head: end,
            }
        } else {
            Selection {
                anchor: end,
                head: start,
            }
        }))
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
            SelectionMerge::from((a, b)).0,
            Some(Selection { anchor: 1, head: 7 })
        );

        let rev_a = Selection { anchor: 5, head: 1 };
        let rev_b = Selection { anchor: 7, head: 3 };
        assert_eq!(
            SelectionMerge::from((rev_a, rev_b)).0,
            Some(Selection { anchor: 7, head: 1 })
        );

        let caret = Selection::caret(3);
        assert_eq!(SelectionMerge::from((a, caret)).0, Some(a));

        let adj = Selection { anchor: 5, head: 8 };
        assert_eq!(SelectionMerge::from((a, adj)).0, None);
    }
}
