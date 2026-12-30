use std::ops::Range;

use super::history::CheckpointRecorded;
use super::ranges::BlockRows;
use super::*;
use crate::host::editing::document::{
    BlockInsertFinished, BlockInsertStarted, NumberIncremented, OverlappingCaretsMerged,
};

pub(super) struct NumberAtCaret(pub(super) Option<(Range<usize>, i64)>);

impl From<(&TextBuffer, &Carets)> for NumberAtCaret {
    fn from((buffer, carets): (&TextBuffer, &Carets)) -> Self {
        let BufferCoords(line, col) = (buffer, PrimarySelection::from(carets).0.head).into();
        let base = LineStart::from((buffer, line)).0;
        let len = LineLength::from((buffer, line)).0;
        let digit = |i: usize| {
            CharAt::from((&buffer.rope, base + i))
                .0
                .is_some_and(|c| c.is_ascii_digit())
        };
        let Some(mut start) = (col..len).find(|i| digit(*i)) else {
            return Self(None);
        };
        while start > 0 && digit(start - 1) {
            start -= 1;
        }
        let mut end = start;
        while end < len && digit(end) {
            end += 1;
        }
        let negative = start > 0 && CharAt::from((&buffer.rope, base + start - 1)).0 == Some('-');
        let text: String = RopeSlice::from((&buffer.rope, base + start..base + end))
            .into_iter()
            .collect();
        let Ok(magnitude) = text.parse::<i64>() else {
            return Self(None);
        };
        let span_start = if negative { start - 1 } else { start };
        let value = if negative { -magnitude } else { magnitude };
        Self(Some((base + span_start..base + end, value)))
    }
}

impl From<(&mut EditCoreItem<'_, '_>, bool)> for BlockInsertStarted {
    fn from((core, after): (&mut EditCoreItem<'_, '_>, bool)) -> Self {
        let rows = BlockRows::from((&*core.buffer, &*core.carets)).0;
        let Some(first) = rows.first().cloned() else {
            return Self(false);
        };
        let BufferCoords(line, _) = (&core.buffer, first.start).into();
        let edge = if after { first.end } else { first.start };
        let col = BufferCoords::from((&core.buffer, edge)).1;
        let lines = (0..rows.len()).map(|i| line + i).collect();
        core.carets.block_insert = Some((lines, col));
        core.mode.value = EditMode::Insert;
        let target = BufferOffset::from((&core.buffer, BufferCoords(line, col))).0;
        let _ = CaretSet::from((core, target));
        Self(false)
    }
}

impl From<(&mut EditCoreItem<'_, '_>, &str)> for BlockInsertFinished {
    fn from((core, text): (&mut EditCoreItem<'_, '_>, &str)) -> Self {
        let mut text_changed = false;
        if let Some((lines, col)) = core.carets.block_insert.take()
            && !text.is_empty()
        {
            let _ = CheckpointRecorded::from((&mut *core, Group::Other));
            for line in lines.into_iter().skip(1).rev() {
                if line >= LineCount::from(&core.buffer.rope).0 {
                    continue;
                }
                let base = LineStart::from((&core.buffer, line)).0;
                let len = LineLength::from((&core.buffer, line)).0;
                if col > len {
                    continue;
                }
                let _ = BufferInserted::from((&mut *core, base + col, text));
            }
            text_changed = true;
        }
        Self(text_changed)
    }
}

impl From<(&mut EditCoreItem<'_, '_>, i64)> for NumberIncremented {
    fn from((core, delta): (&mut EditCoreItem<'_, '_>, i64)) -> Self {
        let mut text_changed = false;
        if let Some((span, value)) = NumberAtCaret::from((&*core.buffer, &*core.carets)).0 {
            let width = span.end - span.start;
            let digits: String = RopeSlice::from((&core.buffer.rope, span.clone()))
                .into_iter()
                .collect();
            let padded = digits.starts_with('0') && digits.len() > 1;
            let next = value.saturating_add(delta);
            let text = if padded {
                format!("{next:0width$}")
            } else {
                next.to_string()
            };
            let _ = CheckpointRecorded::from((&mut *core, Group::Other));
            let _ = BufferRemoved::from((&mut *core, span.clone()));
            let _ = BufferInserted::from((&mut *core, span.start, text.as_str()));
            let _ = CaretSet::from((&mut *core, span.start + text.chars().count() - 1));
            text_changed = true;
        }
        Self(text_changed)
    }
}

impl From<&mut EditCoreItem<'_, '_>> for OverlappingCaretsMerged {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        if core.carets.selections.len() <= 1 {
            return Self;
        }
        let active = PrimarySelection::from(&*core.carets).0;
        let active_range = Range::from(active);
        core.carets.selections.sort_by_key(|s| {
            let range = Range::from(*s);
            (range.start, range.end, s.head)
        });
        let mut merged: Vec<Selection> = Vec::with_capacity(core.carets.selections.len());
        for sel in core.carets.selections.drain(..) {
            if let Some(prev) = merged.last_mut()
                && let Some(combined) = SelectionMerge::from((*prev, sel)).0
            {
                *prev = combined;
                continue;
            }
            merged.push(sel);
        }
        core.carets.selections = merged;
        core.carets.active = core
            .carets
            .selections
            .iter()
            .position(|s| *s == active)
            .or_else(|| {
                core.carets.selections.iter().position(|s| {
                    let range = Range::from(*s);
                    range.start <= active_range.start && active_range.end <= range.end
                })
            })
            .unwrap_or(0);
        Self
    }
}

struct SelectionMerge(Option<Selection>);

impl From<(Selection, Selection)> for SelectionMerge {
    fn from((first, other): (Selection, Selection)) -> Self {
        let a = Range::from(first);
        let b = Range::from(other);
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

        let caret = Selection::from(3);
        assert_eq!(SelectionMerge::from((a, caret)).0, Some(a));

        let adj = Selection { anchor: 5, head: 8 };
        assert_eq!(SelectionMerge::from((a, adj)).0, None);
    }
}
