use std::ops::Range;

use super::*;
use crate::edit::text_object::TextObjectSpan;
use crate::fold::SteppedLine;
use crate::host::editing::CaretToggled;
use crate::host::editing::document::{
    CaretsCollapsed, ObjectSelected, OccurrencesSelected, OverlappingCaretsMerged,
    VerticalCaretAdded,
};

impl<'w, 's> EditCoreReadOnlyItem<'w, 's> {
    pub fn word_highlight_spans(&self, first: u32, rows: u16) -> Vec<SelSpan> {
        if rows == 0 {
            return Vec::new();
        }
        const MAX_HIGHLIGHT_NEEDLE: usize = 256;
        let word = self.primary().range();
        if word.is_empty() || word.end - word.start > MAX_HIGHLIGHT_NEEDLE {
            return Vec::new();
        }
        let first_line = first as usize;
        let last_line = (first_line + rows as usize).min(LineCount::from(&self.buffer.rope).0);
        if first_line >= last_line {
            return Vec::new();
        }
        let band_start = LineStart::from((self.buffer, first_line)).0;
        let band_end = if last_line >= LineCount::from(&self.buffer.rope).0 {
            CharLen::from(&self.buffer.rope).0
        } else {
            LineStart::from((self.buffer, last_line)).0
        };
        let needle: Vec<char> = RopeSlice::from((&self.buffer.rope, word))
            .into_iter()
            .collect();
        if needle.iter().any(|&ch| ch == '\n' || ch == '\r') {
            return Vec::new();
        }
        let band: Vec<char> = RopeSlice::from((&self.buffer.rope, band_start..band_end))
            .into_iter()
            .collect();

        let mut out = Vec::new();
        let mut at = 0;
        while at + needle.len() <= band.len() {
            let found = band[at..at + needle.len()] == needle[..];
            let absolute = band_start + at;
            if found {
                let BufferCoords(line, column) = (self.buffer, absolute).into();
                let line_start = LineStart::from((self.buffer, line)).0;
                out.push(SelSpan {
                    line: line as u32,
                    row: line as u32,
                    start: self.vis_col(line_start, column),
                    end: self.vis_col(line_start, absolute + needle.len() - line_start),
                });
                at += needle.len();
                continue;
            }
            at += 1;
        }
        out
    }

    pub fn search_spans(&self, matches: &[Range<usize>], first: u32, rows: u16) -> Vec<SelSpan> {
        if !self.search.highlight || rows == 0 {
            return Vec::new();
        }
        let last_line = first as usize + rows as usize;
        let above = matches
            .partition_point(|m| BufferCoords::from((self.buffer, m.end)).0 < first as usize);
        let mut out = Vec::new();
        for m in matches[above..].iter().cloned() {
            let BufferCoords(l0, _) = (self.buffer, m.start).into();
            if l0 >= last_line {
                break;
            }
            let BufferCoords(l1, _) = (self.buffer, m.end).into();
            for line in l0..=l1 {
                if line < first as usize || line >= last_line {
                    continue;
                }
                let ls = LineStart::from((self.buffer, line)).0;
                let llen = LineLength::from((self.buffer, line)).0;
                let sc = if line == l0 { m.start - ls } else { 0 };
                let ec = if line == l1 { m.end - ls } else { llen };
                out.push(SelSpan {
                    line: line as u32,
                    row: line as u32,
                    start: self.vis_col(ls, sc),
                    end: self.vis_col(ls, ec),
                });
            }
        }
        out
    }
}

impl From<(&mut EditCoreItem<'_, '_>, crate::edit::TextObject)> for ObjectSelected {
    fn from((core, obj): (&mut EditCoreItem<'_, '_>, crate::edit::TextObject)) -> Self {
        if let Some(r) = TextObjectSpan::from((obj, &*core.buffer, core.primary().head)).0
            && r.start < r.end
        {
            core.set_active(Selection {
                anchor: r.start,
                head: PrevGrapheme::from((&*core.buffer, r.end)).0,
            });
        }
        Self
    }
}

impl From<&mut EditCoreItem<'_, '_>> for OccurrencesSelected {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        let Some((under_caret, found)) = core.word_occurrences() else {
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
        core.carets.selections.push(Selection::caret(at));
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
        let head = core.primary().head;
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
        let keep = core.primary();
        core.carets.selections = vec![keep];
        core.carets.active = 0;
        Self
    }
}
