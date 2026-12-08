use super::document::{Carets, Mode, Navigation, Revision, SearchState, Transaction, Viewport};
use super::undo::History;
use bevy::ecs::query::QueryData;
use bevy::prelude::*;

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

impl<'w, 's> EditCoreReadOnlyItem<'w, 's> {
    pub(crate) fn content_version(&self) -> uuid::Uuid {
        self.revision.content
    }

    pub fn view(&self) -> EditCoreReadOnlyItem<'_, '_> {
        EditCoreReadOnlyItem {
            buffer: self.buffer,
            carets: self.carets,
            mode: self.mode,
            viewport: self.viewport,
            revision: self.revision,
            history: self.history,
            transaction: self.transaction,
            search: self.search,
            navigation: self.navigation,
            registers: self.registers,
        }
    }

    pub fn primary(&self) -> Selection {
        self.carets.selections[self.carets.active.min(self.carets.selections.len() - 1)]
    }

    pub fn selected_lines(&self) -> (u32, u32) {
        let sel = self.primary();
        let (from, _) = crate::host::edit::buffer::TextBufferOps(self.buffer)
            .char_to_coords(sel.anchor.min(sel.head));
        let (to, _) = crate::host::edit::buffer::TextBufferOps(self.buffer)
            .char_to_coords(sel.anchor.max(sel.head));
        (from as u32, to as u32)
    }

    pub fn caret_count(&self) -> usize {
        self.carets.selections.len()
    }

    fn vis_col(&self, line_start: usize, col: usize) -> u32 {
        let s: String = self
            .buffer
            .rope
            .slice(line_start..line_start + col)
            .chars()
            .collect();
        DisplayCells::from(s.as_str()).width()
    }

    pub fn char_at_cell(&self, line: usize, cell: u32) -> usize {
        let line = line.min(
            crate::host::edit::buffer::TextBufferOps(self.buffer)
                .len_lines()
                .saturating_sub(1),
        );
        let text: String = self
            .buffer
            .rope
            .line(line)
            .chars()
            .filter(|ch| *ch != '\n' && *ch != '\r')
            .collect();
        DisplayCells::from(text.as_str()).char_at(cell)
    }

    pub fn cursor_pos(&self) -> CursorPos {
        self.cursor_pos_of(self.primary())
    }

    pub fn cursor_positions(&self) -> Vec<CursorPos> {
        let mut sorted: Vec<Selection> = self.carets.selections.clone();
        sorted.sort_by_key(|s| s.head);
        sorted.into_iter().map(|s| self.cursor_pos_of(s)).collect()
    }

    fn cursor_pos_of(&self, sel: Selection) -> CursorPos {
        let (line, col) =
            crate::host::edit::buffer::TextBufferOps(self.buffer).char_to_coords(sel.head);
        let line_start = crate::host::edit::buffer::TextBufferOps(self.buffer).line_to_char(line);
        CursorPos {
            line: line as u32,
            row: line as u32,
            col: self.vis_col(line_start, col),
            char_col: col as u32,
        }
    }

    pub fn visual_range(&self) -> std::ops::Range<usize> {
        self.visual_range_of(self.primary())
    }

    fn visual_range_of(&self, sel: Selection) -> std::ops::Range<usize> {
        let r = sel.range();
        match self.mode.value {
            EditMode::Visual => {
                r.start
                    ..crate::host::edit::buffer::BufferOps(self.buffer)
                        .next_grapheme(r.end)
                        .min(crate::host::edit::buffer::TextBufferOps(self.buffer).len_chars())
            }
            EditMode::VisualLine => self.expand_linewise(r),
            _ => r,
        }
    }

    pub fn sel_spans(&self, first: u32, rows: u16) -> Vec<SelSpan> {
        if self.carets.selections.len() == 1 {
            return self.sel_spans_of(self.primary(), first, rows);
        }
        let mut out = Vec::new();
        for sel in &self.carets.selections {
            out.extend(self.sel_spans_of(*sel, first, rows));
        }
        out
    }

    fn sel_spans_of(&self, sel: Selection, first: u32, rows: u16) -> Vec<SelSpan> {
        if sel.is_empty() && !self.mode.value.is_visual() {
            return Vec::new();
        }
        if rows == 0 {
            return Vec::new();
        }
        if self.mode.value == EditMode::VisualBlock {
            return self
                .block_rows()
                .into_iter()
                .filter_map(|row| {
                    let (line, _) = crate::host::edit::buffer::TextBufferOps(self.buffer)
                        .char_to_coords(row.start);
                    if line < first as usize || line >= first as usize + rows as usize {
                        return None;
                    }
                    let ls =
                        crate::host::edit::buffer::TextBufferOps(self.buffer).line_to_char(line);
                    Some(SelSpan {
                        line: line as u32,
                        row: line as u32,
                        start: self.vis_col(ls, row.start - ls),
                        end: self.vis_col(ls, row.end - ls),
                    })
                })
                .filter(|span| span.end > span.start)
                .collect();
        }
        let r = self.visual_range_of(sel);
        if r.start >= r.end {
            return Vec::new();
        }
        let (l0, _) = crate::host::edit::buffer::TextBufferOps(self.buffer).char_to_coords(r.start);
        let (l1, _) = crate::host::edit::buffer::TextBufferOps(self.buffer).char_to_coords(r.end);
        let mut out = Vec::new();
        let end_line = (first as usize + rows as usize)
            .min(crate::host::edit::buffer::TextBufferOps(self.buffer).len_lines());
        for line in (first as usize).max(l0)..end_line.min(l1 + 1) {
            let ls = crate::host::edit::buffer::TextBufferOps(self.buffer).line_to_char(line);
            let llen = crate::host::edit::buffer::TextBufferOps(self.buffer).line_len_chars(line);
            let sc = if line == l0 { r.start - ls } else { 0 };
            let ec = if line == l1 { r.end - ls } else { llen };
            let end = if line < l1 {
                u32::MAX
            } else {
                self.vis_col(ls, ec)
            };
            out.push(SelSpan {
                line: line as u32,
                row: line as u32,
                start: self.vis_col(ls, sc),
                end,
            });
        }
        out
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

    pub fn selected_lines(&self) -> (u32, u32) {
        self.view().selected_lines()
    }

    pub fn word_occurrences(
        &self,
    ) -> Option<(std::ops::Range<usize>, Vec<std::ops::Range<usize>>)> {
        self.view().word_occurrences()
    }

    pub fn caret_count(&self) -> usize {
        self.view().caret_count()
    }

    pub fn char_at_cell(&self, line: usize, cell: u32) -> usize {
        self.view().char_at_cell(line, cell)
    }

    pub fn cursor_pos(&self) -> CursorPos {
        self.view().cursor_pos()
    }

    pub fn cursor_positions(&self) -> Vec<CursorPos> {
        self.view().cursor_positions()
    }

    pub fn visual_range(&self) -> std::ops::Range<usize> {
        self.view().visual_range()
    }

    pub fn sel_spans(&self, first: u32, rows: u16) -> Vec<SelSpan> {
        self.view().sel_spans(first, rows)
    }

    fn resolve_motion(&self, from: usize, motion: Motion) -> usize {
        self.view().resolve_motion(from, motion)
    }

    pub fn search_matches(&self) -> Vec<std::ops::Range<usize>> {
        self.view().search_matches()
    }

    pub fn cached_search_matches(&self) -> &[std::ops::Range<usize>] {
        self.view().cached_search_matches()
    }

    fn search_step(&self, from: usize, reverse: bool) -> Option<usize> {
        self.view().search_step(from, reverse)
    }

    pub fn word_highlight_spans(&self, first: u32, rows: u16) -> Vec<SelSpan> {
        self.view().word_highlight_spans(first, rows)
    }

    pub fn search_spans(
        &self,
        matches: &[std::ops::Range<usize>],
        first: u32,
        rows: u16,
    ) -> Vec<SelSpan> {
        self.view().search_spans(matches, first, rows)
    }

    fn number_at_caret(&self) -> Option<(std::ops::Range<usize>, i64)> {
        self.view().number_at_caret()
    }

    fn word_under_cursor(&self) -> Option<String> {
        self.view().word_under_cursor()
    }

    fn normal_cursor_target(&self, at: usize) -> usize {
        self.view().normal_cursor_target(at)
    }

    fn first_non_blank(&self, from: usize) -> usize {
        self.view().first_non_blank(from)
    }

    fn word_prev(&self, from: usize, big: bool) -> usize {
        self.view().word_prev(from, big)
    }

    fn line_indent(&self, line: usize) -> String {
        self.view().line_indent(line)
    }

    fn outdent_width(&self, line: usize) -> usize {
        self.view().outdent_width(line)
    }

    fn expand_linewise(&self, r: std::ops::Range<usize>) -> std::ops::Range<usize> {
        self.view().expand_linewise(r)
    }

    pub fn block_rows(&self) -> Vec<std::ops::Range<usize>> {
        self.view().block_rows()
    }

    fn operator_span(&self, target: Target) -> Option<(Vec<std::ops::Range<usize>>, RegisterKind)> {
        self.view().operator_span(target)
    }

    fn ex_range(&self, range: ExRange) -> std::ops::Range<usize> {
        self.view().ex_range(range)
    }

    pub fn autoscroll(&self, top: u32, rows: u16) -> Option<u32> {
        self.view().autoscroll(top, rows)
    }

    pub fn autoscroll_rows(
        &self,
        top: u32,
        rows: u16,
        folds: &crate::fold::FoldState,
    ) -> Option<u32> {
        self.view().autoscroll_rows(top, rows, folds)
    }

    fn buf_insert(&mut self, at: usize, text: &str) {
        crate::host::edit::buffer::TextBufferMut(&mut self.buffer).insert(at, text);
        let n = text.chars().count();
        for mark in self.navigation.marks.values_mut() {
            if *mark > at {
                *mark += n;
            }
        }
        self.slide_inactive(|pos| if pos > at { pos + n } else { pos });
    }

    fn buf_remove(&mut self, range: std::ops::Range<usize>) {
        crate::host::edit::buffer::TextBufferMut(&mut self.buffer).remove(range.clone());
        let n = range.end - range.start;
        for mark in self.navigation.marks.values_mut() {
            if *mark >= range.end {
                *mark -= n;
            } else if *mark > range.start {
                *mark = range.start;
            }
        }
        self.slide_inactive(|pos| {
            if pos >= range.end {
                pos - n
            } else if pos > range.start {
                range.start
            } else {
                pos
            }
        });
    }

    fn slide_inactive(&mut self, shift: impl Fn(usize) -> usize) {
        if self.carets.selections.len() == 1 {
            return;
        }
        let active = self.carets.active;
        for (index, sel) in self.carets.selections.iter_mut().enumerate() {
            if index == active {
                continue;
            }
            sel.anchor = shift(sel.anchor);
            sel.head = shift(sel.head);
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
        let at = if self.mode.value == EditMode::Normal {
            self.normal_cursor_target(at)
        } else {
            at.min(crate::host::edit::buffer::TextBufferOps(&self.buffer).len_chars())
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
