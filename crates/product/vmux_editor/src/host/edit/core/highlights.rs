use std::ops::Range;

use super::search::WordOccurrences;
use super::*;
use crate::edit::text_object::TextObjectSpan;
use crate::fold::SteppedLine;
use crate::host::editing::CaretToggled;
use crate::host::editing::document::{
    CaretsCollapsed, ObjectSelected, OccurrencesSelected, OverlappingCaretsMerged,
    VerticalCaretAdded,
};

#[derive(Clone, Copy)]
pub(crate) struct WordHighlightSpans;

impl From<(&EditCoreReadOnlyItem<'_, '_>, u32, u16, &mut Vec<SelSpan>)> for WordHighlightSpans {
    fn from(
        (core, first, rows, out): (&EditCoreReadOnlyItem<'_, '_>, u32, u16, &mut Vec<SelSpan>),
    ) -> Self {
        if rows == 0 {
            return Self;
        }
        const MAX_HIGHLIGHT_NEEDLE: usize = 256;
        let word = Range::from(PrimarySelection::from(core.carets).0);
        if word.is_empty() || word.end - word.start > MAX_HIGHLIGHT_NEEDLE {
            return Self;
        }
        let first_line = first as usize;
        let last_line = (first_line + rows as usize).min(LineCount::from(&core.buffer.rope).0);
        if first_line >= last_line {
            return Self;
        }
        let band_start = LineStart::from((core.buffer, first_line)).0;
        let band_end = if last_line >= LineCount::from(&core.buffer.rope).0 {
            CharLen::from(&core.buffer.rope).0
        } else {
            LineStart::from((core.buffer, last_line)).0
        };
        let needle: Vec<char> = RopeSlice::from((&core.buffer.rope, word))
            .into_iter()
            .collect();
        if needle.iter().any(|&ch| ch == '\n' || ch == '\r') {
            return Self;
        }
        let band: Vec<char> = RopeSlice::from((&core.buffer.rope, band_start..band_end))
            .into_iter()
            .collect();

        let mut at = 0;
        while at + needle.len() <= band.len() {
            let found = band[at..at + needle.len()] == needle[..];
            let absolute = band_start + at;
            if found {
                let BufferCoords(line, column) = (core.buffer, absolute).into();
                let line_start = LineStart::from((core.buffer, line)).0;
                out.push(SelSpan {
                    line: line as u32,
                    row: line as u32,
                    start: VisualColumn::from((core.buffer, line_start, column)).0,
                    end: VisualColumn::from((
                        core.buffer,
                        line_start,
                        absolute + needle.len() - line_start,
                    ))
                    .0,
                });
                at += needle.len();
                continue;
            }
            at += 1;
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SearchSpans;

impl
    From<(
        &EditCoreReadOnlyItem<'_, '_>,
        &[Range<usize>],
        u32,
        u16,
        &mut Vec<SelSpan>,
    )> for SearchSpans
{
    fn from(
        (core, matches, first, rows, out): (
            &EditCoreReadOnlyItem<'_, '_>,
            &[Range<usize>],
            u32,
            u16,
            &mut Vec<SelSpan>,
        ),
    ) -> Self {
        if !core.search.highlight || rows == 0 {
            return Self;
        }
        let last_line = first as usize + rows as usize;
        let above = matches
            .partition_point(|m| BufferCoords::from((core.buffer, m.end)).0 < first as usize);
        for m in matches[above..].iter().cloned() {
            let BufferCoords(l0, _) = (core.buffer, m.start).into();
            if l0 >= last_line {
                break;
            }
            let BufferCoords(l1, _) = (core.buffer, m.end).into();
            for line in l0..=l1 {
                if line < first as usize || line >= last_line {
                    continue;
                }
                let ls = LineStart::from((core.buffer, line)).0;
                let llen = LineLength::from((core.buffer, line)).0;
                let sc = if line == l0 { m.start - ls } else { 0 };
                let ec = if line == l1 { m.end - ls } else { llen };
                out.push(SelSpan {
                    line: line as u32,
                    row: line as u32,
                    start: VisualColumn::from((core.buffer, ls, sc)).0,
                    end: VisualColumn::from((core.buffer, ls, ec)).0,
                });
            }
        }
        Self
    }
}

impl From<(&mut EditCoreItem<'_, '_>, crate::edit::TextObject)> for ObjectSelected {
    fn from((core, obj): (&mut EditCoreItem<'_, '_>, crate::edit::TextObject)) -> Self {
        let head = PrimarySelection::from(&*core.carets).0.head;
        if let Some(r) = TextObjectSpan::from((obj, &*core.buffer, head)).0
            && r.start < r.end
        {
            let head = PrevGrapheme::from((&*core.buffer, r.end)).0;
            let _ = ActiveSelectionSet::from((
                &mut *core.carets,
                Selection {
                    anchor: r.start,
                    head,
                },
            ));
        }
        Self
    }
}

impl From<&mut EditCoreItem<'_, '_>> for OccurrencesSelected {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        let mut occurrences = None;
        let _ = WordOccurrences::from((&*core.buffer, &*core.carets, &mut occurrences));
        let Some((under_caret, found)) = occurrences else {
            return Self;
        };
        core.carets.active = found
            .iter()
            .position(|range| range.start == under_caret.start)
            .unwrap_or(0);
        core.carets.selections = found
            .into_iter()
            .map(|range| Selection {
                anchor: range.start,
                head: range.end,
            })
            .collect();
        Self
    }
}

impl From<(&mut EditCoreItem<'_, '_>, usize)> for CaretToggled {
    fn from((core, at): (&mut EditCoreItem<'_, '_>, usize)) -> Self {
        let at = at.min(CharLen::from(&core.buffer.rope).0);
        if let Some(index) = core.carets.selections.iter().position(|s| s.head == at) {
            if core.carets.selections.len() > 1 {
                core.carets.selections.remove(index);
                core.carets.active = core
                    .carets
                    .active
                    .saturating_sub((core.carets.active >= index) as usize);
            }
            return Self;
        }
        core.carets.selections.push(Selection::from(at));
        core.carets.active = core.carets.selections.len() - 1;
        let _ = OverlappingCaretsMerged::from(core);
        Self
    }
}

impl From<(&mut EditCoreItem<'_, '_>, VerticalDirection)> for VerticalCaretAdded {
    fn from((core, direction): (&mut EditCoreItem<'_, '_>, VerticalDirection)) -> Self {
        let delta = match direction {
            VerticalDirection::Up => -1,
            VerticalDirection::Down => 1,
        };
        let head = PrimarySelection::from(&*core.carets).0.head;
        let BufferCoords(line, col) = (&core.buffer, head).into();
        let row = SteppedLine::from((&core.viewport.fold_view, line as u32, delta)).0 as usize;
        if row == line {
            return Self;
        }
        let target = BufferOffset::from((&core.buffer, BufferCoords(row, col))).0;
        let _ = CaretToggled::from((core, target));
        Self
    }
}

impl From<&mut EditCoreItem<'_, '_>> for CaretsCollapsed {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        let keep = PrimarySelection::from(&*core.carets).0;
        core.carets.selections = vec![keep];
        core.carets.active = 0;
        Self
    }
}
