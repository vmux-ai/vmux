use super::document::{Carets, Mode, Navigation, Revision, SearchState, Transaction, Viewport};
use super::undo::History;
use std::ops::Range;

use crate::host::edit::buffer::{
    BufferCoords, BufferOffset, CharLine, LineLength, LineStart, NextGrapheme, PrevGrapheme,
};
use bevy_ecs::query::QueryData;

use crate::edit::buffer::TextBuffer;
#[cfg(test)]
use crate::edit::command::EditCommand;
use crate::edit::command::{
    CursorPos, EditMode, Motion, MotionKind, Operator, SelSpan, Selection, Target,
    VerticalDirection,
};
use crate::edit::motion::{MotionResolver, NormalCursorTarget};
use crate::edit::register::{RegisterKind, RegisterValue, Registers};
use crate::edit::text_object::TextObjectKind;
use crate::rope::{
    CharAt, CharLen, LineCount, LineSlice, Rope, RopeChars, RopeInsert, RopeRemove, RopeSlice,
};
use crate::text::{CellCharIndex, DisplayCells};

use crate::edit::ex::ExRange;
pub(crate) use highlights::{SearchSpans, WordHighlightSpans};
use ranges::{BlockRows, LinewiseRange};

mod block;
mod block_ops;
mod delete;
mod highlights;
mod history;
mod lines;
mod marks;
mod motion;
mod operator_range;
mod put;
mod ranges;
mod search;
#[cfg(test)]
mod tests;
mod text_edit;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    Insert,
    Delete,
    Other,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EditOutcome {
    pub text_changed: bool,
    pub sel_changed: bool,
    pub mode_changed: bool,
    pub dirty_changed: bool,
    pub scroll_to: Option<u32>,
    pub yank: Option<RegisterValue>,
}

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct CaretMemory {
    preferred_vertical_col: Option<usize>,
    replaced: Vec<Option<char>>,
}

#[derive(QueryData)]
#[query_data(mutable)]
pub struct EditCore {
    pub buffer: &'static mut TextBuffer,
    pub carets: &'static mut Carets,
    pub mode: &'static mut Mode,
    pub viewport: &'static mut Viewport,
    pub revision: &'static mut Revision,
    pub history: &'static mut History,
    pub transaction: &'static mut Transaction,
    pub search: &'static mut SearchState,
    pub navigation: &'static mut Navigation,
    pub registers: &'static mut Registers,
}

impl<'a> From<&'a EditCoreItem<'_, '_>> for EditCoreReadOnlyItem<'a, 'a> {
    fn from(core: &'a EditCoreItem<'_, '_>) -> Self {
        Self {
            buffer: &core.buffer,
            carets: &core.carets,
            mode: &core.mode,
            viewport: &core.viewport,
            revision: &core.revision,
            history: &core.history,
            transaction: &core.transaction,
            search: &core.search,
            navigation: &core.navigation,
            registers: &core.registers,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct PrimarySelection(pub(crate) Selection);

impl From<&Carets> for PrimarySelection {
    fn from(carets: &Carets) -> Self {
        Self(carets.selections[carets.active.min(carets.selections.len() - 1)])
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SelectedLines(pub(crate) u32, pub(crate) u32);

impl From<(&TextBuffer, &Carets)> for SelectedLines {
    fn from((buffer, carets): (&TextBuffer, &Carets)) -> Self {
        let sel = PrimarySelection::from(carets).0;
        let BufferCoords(from, _) = (buffer, sel.anchor.min(sel.head)).into();
        let BufferCoords(to, _) = (buffer, sel.anchor.max(sel.head)).into();
        Self(from as u32, to as u32)
    }
}

#[derive(Clone, Copy)]
pub(super) struct VisualColumn(pub(super) u32);

impl From<(&TextBuffer, usize, usize)> for VisualColumn {
    fn from((buffer, line_start, col): (&TextBuffer, usize, usize)) -> Self {
        let s = RopeSlice::from((&buffer.rope, line_start..line_start + col)).to_string();
        Self(u32::from(DisplayCells::from(s.as_str())))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CaretCursorPos(pub(crate) CursorPos);

impl From<(&TextBuffer, Selection)> for CaretCursorPos {
    fn from((buffer, sel): (&TextBuffer, Selection)) -> Self {
        let BufferCoords(line, col) = (buffer, sel.head).into();
        let line_start = LineStart::from((buffer, line)).0;
        let prefix = RopeSlice::from((&buffer.rope, line_start..line_start + col)).to_string();
        Self(CursorPos {
            line: line as u32,
            row: line as u32,
            col: u32::from(DisplayCells::from(prefix.as_str())),
            char_col: col as u32,
        })
    }
}

impl From<&EditCoreReadOnlyItem<'_, '_>> for CaretCursorPos {
    fn from(core: &EditCoreReadOnlyItem<'_, '_>) -> Self {
        Self::from((core.buffer, PrimarySelection::from(core.carets).0))
    }
}

impl From<&EditCoreItem<'_, '_>> for CaretCursorPos {
    fn from(core: &EditCoreItem<'_, '_>) -> Self {
        Self::from((&*core.buffer, PrimarySelection::from(&*core.carets).0))
    }
}

pub(super) struct SelectionVisualRange(pub(super) Range<usize>);

impl From<(&EditCoreReadOnlyItem<'_, '_>, Selection)> for SelectionVisualRange {
    fn from((core, sel): (&EditCoreReadOnlyItem<'_, '_>, Selection)) -> Self {
        let r = Range::from(sel);
        Self(match core.mode.value {
            EditMode::Visual => {
                let end = NextGrapheme::from((core.buffer, r.end)).0;
                r.start..end.min(CharLen::from(&core.buffer.rope).0)
            }
            EditMode::VisualLine => LinewiseRange::from((core.buffer, r)).0,
            _ => r,
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CellChar(pub(crate) usize);

impl From<(&TextBuffer, usize, u32)> for CellChar {
    fn from((buffer, line, cell): (&TextBuffer, usize, u32)) -> Self {
        let line = line.min(LineCount::from(&buffer.rope).0.saturating_sub(1));
        let text: String = LineSlice::from((&buffer.rope, line))
            .0
            .into_iter()
            .filter(|c| !matches!(c, '\n' | '\r'))
            .collect();
        Self(CellCharIndex::from((text.as_str(), cell)).0)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CaretPositions;

impl From<(&TextBuffer, &[Selection], &mut Vec<CursorPos>)> for CaretPositions {
    fn from((buffer, selections, out): (&TextBuffer, &[Selection], &mut Vec<CursorPos>)) -> Self {
        let mut sorted: Vec<Selection> = selections.to_vec();
        sorted.sort_by_key(|s| s.head);
        out.extend(
            sorted
                .into_iter()
                .map(|s| CaretCursorPos::from((buffer, s)).0),
        );
        Self
    }
}

#[derive(Clone, Copy)]
pub(crate) struct VisibleSelSpans;

impl From<(&EditCoreReadOnlyItem<'_, '_>, u32, u16, &mut Vec<SelSpan>)> for VisibleSelSpans {
    fn from(
        (view, first, rows, out): (&EditCoreReadOnlyItem<'_, '_>, u32, u16, &mut Vec<SelSpan>),
    ) -> Self {
        if rows == 0 {
            return Self;
        }
        let selections = if view.carets.selections.len() == 1 {
            &view.carets.selections[..1]
        } else {
            &view.carets.selections
        };
        for &sel in selections {
            if sel.anchor == sel.head
                && !matches!(
                    view.mode.value,
                    EditMode::Visual | EditMode::VisualLine | EditMode::VisualBlock
                )
            {
                continue;
            }
            if view.mode.value == EditMode::VisualBlock {
                for row in BlockRows::from((view.buffer, view.carets)).0 {
                    let BufferCoords(line, _) = (view.buffer, row.start).into();
                    if line < first as usize || line >= first as usize + rows as usize {
                        continue;
                    }
                    let ls = LineStart::from((view.buffer, line)).0;
                    let start = VisualColumn::from((view.buffer, ls, row.start - ls)).0;
                    let end = VisualColumn::from((view.buffer, ls, row.end - ls)).0;
                    if end > start {
                        out.push(SelSpan {
                            line: line as u32,
                            row: line as u32,
                            start,
                            end,
                        });
                    }
                }
                continue;
            }
            let r = SelectionVisualRange::from((view, sel)).0;
            if r.start >= r.end {
                continue;
            }
            let BufferCoords(l0, _) = (view.buffer, r.start).into();
            let BufferCoords(l1, _) = (view.buffer, r.end).into();
            let end_line =
                (first as usize + rows as usize).min(LineCount::from(&view.buffer.rope).0);
            for line in (first as usize).max(l0)..end_line.min(l1 + 1) {
                let ls = LineStart::from((view.buffer, line)).0;
                let llen = LineLength::from((view.buffer, line)).0;
                let sc = if line == l0 { r.start - ls } else { 0 };
                let ec = if line == l1 { r.end - ls } else { llen };
                let end = if line < l1 {
                    u32::MAX
                } else {
                    VisualColumn::from((view.buffer, ls, ec)).0
                };
                out.push(SelSpan {
                    line: line as u32,
                    row: line as u32,
                    start: VisualColumn::from((view.buffer, ls, sc)).0,
                    end,
                });
            }
        }
        Self
    }
}

pub(super) struct BufferInserted;

impl From<(&mut EditCoreItem<'_, '_>, usize, &str)> for BufferInserted {
    fn from((core, at, text): (&mut EditCoreItem<'_, '_>, usize, &str)) -> Self {
        let pos = at.min(CharLen::from(&core.buffer.rope).0);
        let _ = RopeInsert::from((&mut core.buffer.rope, pos, text));
        let n = text.chars().count();
        for mark in core.navigation.marks.values_mut() {
            if *mark > at {
                *mark += n;
            }
        }
        if core.carets.selections.len() > 1 {
            let active = core.carets.active;
            for (index, sel) in core.carets.selections.iter_mut().enumerate() {
                if index != active {
                    if sel.anchor > at {
                        sel.anchor += n;
                    }
                    if sel.head > at {
                        sel.head += n;
                    }
                }
            }
        }
        Self
    }
}

pub(super) struct BufferRemoved;

impl From<(&mut EditCoreItem<'_, '_>, Range<usize>)> for BufferRemoved {
    fn from((core, range): (&mut EditCoreItem<'_, '_>, Range<usize>)) -> Self {
        let end = range.end.min(CharLen::from(&core.buffer.rope).0);
        let _ = RopeRemove::from((&mut core.buffer.rope, range.start.min(end)..end));
        let n = range.end - range.start;
        let shift = |p: usize| {
            if p >= range.end {
                p - n
            } else {
                p.min(range.start)
            }
        };
        for mark in core.navigation.marks.values_mut() {
            *mark = shift(*mark);
        }
        if core.carets.selections.len() > 1 {
            let active = core.carets.active;
            for (index, sel) in core.carets.selections.iter_mut().enumerate() {
                if index != active {
                    (sel.anchor, sel.head) = (shift(sel.anchor), shift(sel.head));
                }
            }
        }
        Self
    }
}

pub(crate) struct DocumentSaved;

impl From<&mut EditCoreItem<'_, '_>> for DocumentSaved {
    fn from(core: &mut EditCoreItem<'_, '_>) -> Self {
        core.revision.saved = Some(core.revision.current);
        core.revision.dirty = false;
        core.transaction.last_group = None;
        Self
    }
}

pub(super) struct ActiveSelectionSet;

impl From<(&mut Carets, Selection)> for ActiveSelectionSet {
    fn from((carets, sel): (&mut Carets, Selection)) -> Self {
        let at = carets.active.min(carets.selections.len() - 1);
        carets.selections[at] = sel;
        Self
    }
}

pub(super) struct CaretMemoryIndex(pub(super) usize);

impl From<&mut Carets> for CaretMemoryIndex {
    fn from(carets: &mut Carets) -> Self {
        if carets.memory.len() != carets.selections.len() {
            carets.memory = vec![CaretMemory::default(); carets.selections.len()];
        }
        Self(carets.active.min(carets.memory.len().saturating_sub(1)))
    }
}

pub(crate) struct CaretSet;

impl From<(&mut EditCoreItem<'_, '_>, usize)> for CaretSet {
    fn from((core, at): (&mut EditCoreItem<'_, '_>, usize)) -> Self {
        let slot = CaretMemoryIndex::from(&mut *core.carets).0;
        core.carets.memory[slot].preferred_vertical_col = None;
        let _ = CaretPlaced::from((core, at));
        Self
    }
}

pub(super) struct CaretPlaced;

impl From<(&mut EditCoreItem<'_, '_>, usize)> for CaretPlaced {
    fn from((core, at): (&mut EditCoreItem<'_, '_>, usize)) -> Self {
        let at = match core.mode.value {
            EditMode::Normal => NormalCursorTarget::from((&*core.buffer, at)).0,
            _ => at.min(CharLen::from(&core.buffer.rope).0),
        };
        let _ = ActiveSelectionSet::from((&mut *core.carets, Selection::from(at)));
        Self
    }
}

pub(super) struct CaretHeadSet;

impl From<(&mut EditCoreItem<'_, '_>, usize)> for CaretHeadSet {
    fn from((core, head): (&mut EditCoreItem<'_, '_>, usize)) -> Self {
        let anchor = PrimarySelection::from(&*core.carets).0.anchor;
        let _ = ActiveSelectionSet::from((&mut *core.carets, Selection { anchor, head }));
        Self
    }
}
