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
use crate::edit::motion::MotionResolver;
use crate::edit::register::{RegisterKind, RegisterValue, Registers};
use crate::edit::text_object::TextObjectKind;
use crate::rope::{
    CharAt, CharLen, LineCount, LineSlice, Rope, RopeChars, RopeInsert, RopeRemove, RopeSlice,
};
use crate::text::DisplayCells;

use crate::edit::ex::ExRange;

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

struct CaretCursorPos(CursorPos);

impl From<(&TextBuffer, Selection)> for CaretCursorPos {
    fn from((buffer, sel): (&TextBuffer, Selection)) -> Self {
        let BufferCoords(line, col) = (buffer, sel.head).into();
        let line_start = LineStart::from((buffer, line)).0;
        let prefix = RopeSlice::from((&buffer.rope, line_start..line_start + col)).to_string();
        Self(CursorPos {
            line: line as u32,
            row: line as u32,
            col: DisplayCells::from(prefix.as_str()).width(),
            char_col: col as u32,
        })
    }
}

struct SelectionVisualRange(Range<usize>);

impl From<(&EditCoreReadOnlyItem<'_, '_>, Selection)> for SelectionVisualRange {
    fn from((core, sel): (&EditCoreReadOnlyItem<'_, '_>, Selection)) -> Self {
        let r = sel.range();
        Self(match core.mode.value {
            EditMode::Visual => {
                let end = NextGrapheme::from((core.buffer, r.end)).0;
                r.start..end.min(CharLen::from(&core.buffer.rope).0)
            }
            EditMode::VisualLine => core.expand_linewise(r),
            _ => r,
        })
    }
}

struct CellChar(usize);

impl From<(&TextBuffer, usize, u32)> for CellChar {
    fn from((buffer, line, cell): (&TextBuffer, usize, u32)) -> Self {
        let line = line.min(LineCount::from(&buffer.rope).0.saturating_sub(1));
        let text: String = LineSlice::from((&buffer.rope, line))
            .0
            .into_iter()
            .filter(|c| !matches!(c, '\n' | '\r'))
            .collect();
        Self(DisplayCells::from(text.as_str()).char_at(cell))
    }
}

struct CaretPositions(Vec<CursorPos>);

impl From<(&TextBuffer, &[Selection])> for CaretPositions {
    fn from((buffer, selections): (&TextBuffer, &[Selection])) -> Self {
        let mut sorted: Vec<Selection> = selections.to_vec();
        sorted.sort_by_key(|s| s.head);
        Self(
            sorted
                .into_iter()
                .map(|s| CaretCursorPos::from((buffer, s)).0)
                .collect(),
        )
    }
}

struct VisibleSelSpans(Vec<SelSpan>);

impl From<(&EditCoreReadOnlyItem<'_, '_>, u32, u16)> for VisibleSelSpans {
    fn from((view, first, rows): (&EditCoreReadOnlyItem<'_, '_>, u32, u16)) -> Self {
        if rows == 0 {
            return Self(Vec::new());
        }
        let selections = if view.carets.selections.len() == 1 {
            &view.carets.selections[..1]
        } else {
            &view.carets.selections
        };
        let mut out = Vec::new();
        for &sel in selections {
            if sel.is_empty() && !view.mode.value.is_visual() {
                continue;
            }
            if view.mode.value == EditMode::VisualBlock {
                for row in view.block_rows() {
                    let BufferCoords(line, _) = (view.buffer, row.start).into();
                    if line < first as usize || line >= first as usize + rows as usize {
                        continue;
                    }
                    let ls = LineStart::from((view.buffer, line)).0;
                    let start = view.vis_col(ls, row.start - ls);
                    let end = view.vis_col(ls, row.end - ls);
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
                    view.vis_col(ls, ec)
                };
                out.push(SelSpan {
                    line: line as u32,
                    row: line as u32,
                    start: view.vis_col(ls, sc),
                    end,
                });
            }
        }
        Self(out)
    }
}

struct BufferInserted;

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

impl<'w, 's> EditCoreReadOnlyItem<'w, 's> {
    pub(crate) fn content_version(&self) -> uuid::Uuid {
        self.revision.content
    }

    pub fn primary(&self) -> Selection {
        self.carets.selections[self.carets.active.min(self.carets.selections.len() - 1)]
    }

    pub fn selected_lines(&self) -> (u32, u32) {
        let sel = self.primary();
        let BufferCoords(from, _) = (self.buffer, sel.anchor.min(sel.head)).into();
        let BufferCoords(to, _) = (self.buffer, sel.anchor.max(sel.head)).into();
        (from as u32, to as u32)
    }

    #[cfg(test)]
    pub fn caret_count(&self) -> usize {
        self.carets.selections.len()
    }

    fn vis_col(&self, line_start: usize, col: usize) -> u32 {
        let s = RopeSlice::from((&self.buffer.rope, line_start..line_start + col)).to_string();
        DisplayCells::from(s.as_str()).width()
    }

    pub fn cursor_pos(&self) -> CursorPos {
        CaretCursorPos::from((self.buffer, self.primary())).0
    }

    pub fn visual_range(&self) -> Range<usize> {
        SelectionVisualRange::from((self, self.primary())).0
    }
}

impl EditCoreItem<'_, '_> {
    pub fn view(&self) -> EditCoreReadOnlyItem<'_, '_> {
        EditCoreReadOnlyItem {
            buffer: &self.buffer,
            carets: &self.carets,
            mode: &self.mode,
            viewport: &self.viewport,
            revision: &self.revision,
            history: &self.history,
            transaction: &self.transaction,
            search: &self.search,
            navigation: &self.navigation,
            registers: &self.registers,
        }
    }

    pub fn primary(&self) -> Selection {
        self.view().primary()
    }

    pub fn word_occurrences(&self) -> Option<(Range<usize>, Vec<Range<usize>>)> {
        self.view().word_occurrences()
    }

    #[cfg(test)]
    pub fn caret_count(&self) -> usize {
        self.view().caret_count()
    }

    pub fn char_at_cell(&self, line: usize, cell: u32) -> usize {
        CellChar::from((&*self.buffer, line, cell)).0
    }

    pub fn cursor_pos(&self) -> CursorPos {
        self.view().cursor_pos()
    }

    pub fn cursor_positions(&self) -> Vec<CursorPos> {
        CaretPositions::from((&*self.buffer, self.carets.selections.as_slice())).0
    }

    pub fn sel_spans(&self, first: u32, rows: u16) -> Vec<SelSpan> {
        VisibleSelSpans::from((&self.view(), first, rows)).0
    }

    fn resolve_motion(&self, from: usize, motion: Motion) -> usize {
        self.view().resolve_motion(from, motion)
    }

    pub fn search_matches(&self) -> Vec<Range<usize>> {
        self.view().search_matches()
    }

    pub fn cached_search_matches(&self) -> &[Range<usize>] {
        self.view().cached_search_matches()
    }

    fn search_step(&self, from: usize, reverse: bool) -> Option<usize> {
        self.view().search_step(from, reverse)
    }

    pub fn word_highlight_spans(&self, first: u32, rows: u16) -> Vec<SelSpan> {
        self.view().word_highlight_spans(first, rows)
    }

    pub fn search_spans(&self, matches: &[Range<usize>], first: u32, rows: u16) -> Vec<SelSpan> {
        self.view().search_spans(matches, first, rows)
    }

    fn number_at_caret(&self) -> Option<(Range<usize>, i64)> {
        self.view().number_at_caret()
    }

    fn word_under_cursor(&self) -> Option<String> {
        self.view().word_under_cursor()
    }

    fn first_non_blank(&self, from: usize) -> usize {
        self.view().first_non_blank(from)
    }

    #[cfg(test)]
    fn word_prev(&self, from: usize, big: bool) -> usize {
        self.view().word_prev(from, big)
    }

    fn line_indent(&self, line: usize) -> String {
        self.view().line_indent(line)
    }

    fn outdent_width(&self, line: usize) -> usize {
        self.view().outdent_width(line)
    }

    fn expand_linewise(&self, r: Range<usize>) -> Range<usize> {
        self.view().expand_linewise(r)
    }

    pub fn block_rows(&self) -> Vec<Range<usize>> {
        self.view().block_rows()
    }

    fn operator_span(&self, target: Target) -> Option<(Vec<Range<usize>>, RegisterKind)> {
        self.view().operator_span(target)
    }

    fn ex_range(&self, range: ExRange) -> Range<usize> {
        self.view().ex_range(range)
    }

    #[cfg(test)]
    pub fn autoscroll(&self, top: u32, rows: u16) -> Option<u32> {
        self.view().autoscroll(top, rows)
    }

    fn buf_insert(&mut self, at: usize, text: &str) {
        let _ = BufferInserted::from((self, at, text));
    }

    fn buf_remove(&mut self, range: Range<usize>) {
        let end = range.end.min(CharLen::from(&self.buffer.rope).0);
        let _ = RopeRemove::from((&mut self.buffer.rope, range.start.min(end)..end));
        let n = range.end - range.start;
        let shift = |p: usize| {
            if p >= range.end {
                p - n
            } else {
                p.min(range.start)
            }
        };
        for mark in self.navigation.marks.values_mut() {
            *mark = shift(*mark);
        }
        if self.carets.selections.len() > 1 {
            let active = self.carets.active;
            for (index, sel) in self.carets.selections.iter_mut().enumerate() {
                if index != active {
                    (sel.anchor, sel.head) = (shift(sel.anchor), shift(sel.head));
                }
            }
        }
    }

    pub fn mark_saved(&mut self) {
        self.revision.saved = Some(self.revision.current);
        self.revision.dirty = false;
        self.transaction.last_group = None;
    }

    fn set_active(&mut self, sel: Selection) {
        let at = self.carets.active.min(self.carets.selections.len() - 1);
        self.carets.selections[at] = sel;
    }

    fn memory(&mut self) -> &mut CaretMemory {
        if self.carets.memory.len() != self.carets.selections.len() {
            self.carets.memory = vec![CaretMemory::default(); self.carets.selections.len()];
        }
        let at = self
            .carets
            .active
            .min(self.carets.memory.len().saturating_sub(1));
        &mut self.carets.memory[at]
    }

    pub fn set_caret(&mut self, at: usize) {
        self.memory().preferred_vertical_col = None;
        self.place_caret(at);
    }

    fn place_caret(&mut self, at: usize) {
        let at = match self.mode.value {
            EditMode::Normal => self.view().normal_cursor_target(at),
            _ => at.min(CharLen::from(&self.buffer.rope).0),
        };
        self.set_active(Selection::caret(at));
    }

    fn set_head(&mut self, head: usize) {
        let anchor = self.primary().anchor;
        self.set_active(Selection { anchor, head });
    }

    fn break_group(&mut self) {
        self.transaction.last_group = None;
    }
}
