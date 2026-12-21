use bevy_ecs::prelude::*;
use vmux_api::protocol::CopyModeKey;
use vmux_ecs::event::{TermLine, TermSelectionRange};

use find::CopyModeFind;
use motion::{ParagraphMotion, WordEndMotion, WordMotion};
pub(crate) use scroll::CopyModeScroll;
use scroll::{CopyModeJumpOp, CopyModeScrollOp};
use search::CopyModeSearch;

use crate::driver::emulator::TerminalEmulator;
use crate::pty::PtyInputWriter;
use crate::viewport::ProcessViewport;

mod find;
mod motion;
mod scroll;
mod search;

#[derive(Component, Default, Clone, Copy)]
pub(crate) struct ProcessSelection(pub(crate) Option<TermSelectionRange>);

pub(crate) struct SelectionRead<'a>(pub(crate) &'a ProcessSelection);

impl SelectionRead<'_> {
    pub(crate) fn text(&self, emulator: &TerminalEmulator) -> Option<String> {
        emulator.extract_selection_text(self.0.0?)
    }
}

pub(crate) struct SelectionControl<'a>(pub(crate) &'a mut ProcessSelection);

impl SelectionControl<'_> {
    pub(crate) fn is_word_char(ch: char) -> bool {
        ch.is_alphanumeric() || matches!(ch, '_' | '.' | '/' | '-')
    }

    pub(crate) fn set(&mut self, range: Option<TermSelectionRange>, cols: u16, rows: u16) {
        self.0.0 = range.map(|value| Self::clamp_range(value, cols, rows));
    }

    pub(crate) fn extend_to(&mut self, col: u16, row: u16, cols: u16, rows: u16) {
        let col = col.min(cols.saturating_sub(1));
        let row = row.min(rows.saturating_sub(1));
        let range = match self.0.0.take() {
            Some(mut range) => {
                range.end_col = col;
                range.end_row = row;
                range
            }
            None => TermSelectionRange {
                start_col: col,
                start_row: row,
                end_col: col,
                end_row: row,
                is_block: false,
            },
        };
        self.0.0 = Some(range);
    }

    pub(crate) fn select_word_at(
        &mut self,
        emulator: &TerminalEmulator,
        col: u16,
        row: u16,
    ) -> bool {
        let Some((start_col, end_col)) = emulator.word_bounds_at(col, row, Self::is_word_char)
        else {
            return false;
        };
        self.0.0 = Some(TermSelectionRange {
            start_col,
            start_row: row,
            end_col,
            end_row: row,
            is_block: false,
        });
        true
    }

    pub(crate) fn select_line_at(&mut self, emulator: &TerminalEmulator, row: u16) -> bool {
        let Some(end_col) = emulator.line_end_col(row) else {
            return false;
        };
        self.0.0 = Some(TermSelectionRange {
            start_col: 0,
            start_row: row,
            end_col,
            end_row: row,
            is_block: false,
        });
        true
    }

    pub(crate) fn clear_on_output(&mut self, copy_mode_active: bool) {
        if !copy_mode_active && self.0.0.is_some() {
            self.0.0 = None;
        }
    }

    pub(crate) fn clear_on_changed_rows(
        &mut self,
        copy_mode_active: bool,
        full: bool,
        changed_lines: &[(u32, TermLine)],
    ) {
        if copy_mode_active || full {
            return;
        }
        let Some(selection) = self.0.0 else {
            return;
        };
        let lo = selection.start_row.min(selection.end_row) as u32;
        let hi = selection.start_row.max(selection.end_row) as u32;
        if changed_lines
            .iter()
            .any(|(row, _)| *row >= lo && *row <= hi)
        {
            self.0.0 = None;
        }
    }

    pub(crate) fn clamp_on_resize(&mut self, cols: u16, rows: u16) {
        if let Some(range) = self.0.0.take() {
            self.0.0 = Some(Self::clamp_range(range, cols, rows));
        }
    }

    fn clamp_range(mut range: TermSelectionRange, cols: u16, rows: u16) -> TermSelectionRange {
        let max_col = cols.saturating_sub(1);
        let max_row = rows.saturating_sub(1);
        range.start_col = range.start_col.min(max_col);
        range.end_col = range.end_col.min(max_col);
        range.start_row = range.start_row.min(max_row);
        range.end_row = range.end_row.min(max_row);
        range
    }
}

#[derive(Component, Default)]
pub(crate) struct ProcessCopyMode {
    pub(crate) state: Option<CopyModeState>,
}

pub(crate) struct CopyModeState {
    pub(crate) cursor: (u16, u16),
    anchor: (u16, i32),
    visual: Option<CopyModeVisualMode>,
    last_find: Option<CopyModeFind>,
    last_search: Option<CopyModeSearch>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CopyModeVisualMode {
    Character,
    Line,
    Block,
}

impl CopyModeState {
    fn enter(emulator: &TerminalEmulator, cols: u16, rows: u16) -> Self {
        let (col, row) = emulator.cursor_point();
        let cursor = (
            col.min(cols.saturating_sub(1)),
            row.min(rows.saturating_sub(1)),
        );
        Self {
            cursor,
            anchor: (cursor.0, i32::from(cursor.1)),
            visual: None,
            last_find: None,
            last_search: None,
        }
    }

    fn clamp(&mut self, cols: u16, rows: u16) {
        let (max_col, max_row) = (cols.saturating_sub(1), rows.saturating_sub(1));
        self.cursor = (self.cursor.0.min(max_col), self.cursor.1.min(max_row));
        self.anchor = (
            self.anchor.0.min(max_col),
            self.anchor.1.clamp(0, i32::from(max_row)),
        );
    }

    fn selection_range(&self, cols: u16) -> Option<TermSelectionRange> {
        let (ac, ar) = if self.anchor.1 < 0 {
            (0, 0)
        } else {
            (self.anchor.0, self.anchor.1.min(i32::from(u16::MAX)) as u16)
        };
        let (nc, nr) = self.cursor;
        match self.visual? {
            CopyModeVisualMode::Character => Some(TermSelectionRange {
                start_col: ac,
                start_row: ar,
                end_col: nc,
                end_row: nr,
                is_block: false,
            }),
            CopyModeVisualMode::Line => Some(TermSelectionRange {
                start_col: 0,
                start_row: ar.min(nr),
                end_col: cols.saturating_sub(1),
                end_row: ar.max(nr),
                is_block: false,
            }),
            CopyModeVisualMode::Block => Some(TermSelectionRange {
                start_col: ac,
                start_row: ar,
                end_col: nc,
                end_row: nr,
                is_block: true,
            }),
        }
    }

    fn selection_text(&self, emulator: &TerminalEmulator, cols: u16) -> Option<String> {
        let end = (self.cursor.0, i32::from(self.cursor.1));
        match self.visual? {
            CopyModeVisualMode::Character => {
                emulator.extract_signed_selection_text(self.anchor, end, false)
            }
            CopyModeVisualMode::Line => emulator.extract_signed_selection_text(
                (0, self.anchor.1.min(end.1)),
                (cols.saturating_sub(1), self.anchor.1.max(end.1)),
                false,
            ),
            CopyModeVisualMode::Block => {
                emulator.extract_signed_selection_text(self.anchor, end, true)
            }
        }
    }

    fn toggle_block(&mut self) {
        self.visual = match self.visual {
            Some(CopyModeVisualMode::Block) => Some(CopyModeVisualMode::Character),
            Some(_) => Some(CopyModeVisualMode::Block),
            None => {
                self.anchor = (self.cursor.0, i32::from(self.cursor.1));
                Some(CopyModeVisualMode::Block)
            }
        };
    }
}

pub(crate) struct CopyModeLifecycle<'a>(pub(crate) &'a mut ProcessCopyMode);

impl CopyModeLifecycle<'_> {
    pub(crate) fn enter(
        &mut self,
        emulator: &TerminalEmulator,
        cols: u16,
        rows: u16,
        selection: &mut ProcessSelection,
    ) {
        self.0.state = Some(CopyModeState::enter(emulator, cols, rows));
        selection.0 = None;
    }

    pub(crate) fn exit(&mut self) {
        self.0.state = None;
    }

    pub(crate) fn cancel(&mut self, selection: &mut ProcessSelection) {
        self.0.state = None;
        selection.0 = None;
    }

    pub(crate) fn clamp_on_resize(&mut self, cols: u16, rows: u16) {
        if let Some(state) = self.0.state.as_mut() {
            state.clamp(cols, rows);
        }
    }

    pub(crate) fn sync_selection(&self, cols: u16, selection: &mut ProcessSelection) {
        if let Some(state) = self.0.state.as_ref() {
            selection.0 = state.selection_range(cols);
        }
    }
}

pub(crate) struct CopyModeRead<'a>(pub(crate) &'a ProcessCopyMode);

impl CopyModeRead<'_> {
    pub(crate) fn selection_text(&self, emulator: &TerminalEmulator, cols: u16) -> Option<String> {
        self.0.state.as_ref()?.selection_text(emulator, cols)
    }
}

pub(crate) struct CopyModeDispatch<'a>(pub(crate) &'a mut ProcessCopyMode);

impl CopyModeDispatch<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_key(
        &mut self,
        key: CopyModeKey,
        emulator: &mut TerminalEmulator,
        pty_writer: &PtyInputWriter,
        cols: u16,
        rows: u16,
        selection: &mut ProcessSelection,
        viewport: &mut ProcessViewport,
    ) -> (bool, Option<String>) {
        match key {
            CopyModeKey::Exit if self.0.state.is_some() => {
                CopyModeLifecycle(self.0).cancel(selection);
                return (true, None);
            }
            CopyModeKey::Copy if self.0.state.is_some() => {
                let text = CopyModeRead(self.0).selection_text(emulator, cols);
                CopyModeLifecycle(self.0).cancel(selection);
                return (true, text);
            }
            _ => {}
        }
        let Some(state) = self.0.state.as_mut() else {
            return (false, None);
        };
        CopyModeKeyApply { cols, rows }.apply(state, key, emulator, pty_writer, viewport);
        selection.0 = state.selection_range(cols);
        (false, None)
    }
}

#[derive(Clone, Copy)]
struct CopyModeKeyApply {
    cols: u16,
    rows: u16,
}

impl CopyModeKeyApply {
    fn apply(
        self,
        state: &mut CopyModeState,
        key: CopyModeKey,
        emulator: &mut TerminalEmulator,
        pty_writer: &PtyInputWriter,
        viewport: &mut ProcessViewport,
    ) {
        let (cur_col, cur_row, last_find) = (state.cursor.0, state.cursor.1, state.last_find);
        let jump = CopyModeJumpOp {
            cols: self.cols,
            rows: self.rows,
        };
        match key {
            CopyModeKey::StartSelection => {
                state.anchor = (cur_col, i32::from(cur_row));
                state.visual = Some(CopyModeVisualMode::Character);
                return;
            }
            CopyModeKey::StartLineSelection => {
                state.anchor = (cur_col, i32::from(cur_row));
                state.visual = Some(CopyModeVisualMode::Line);
                return;
            }
            CopyModeKey::ToggleBlockSelection => {
                state.toggle_block();
                return;
            }
            CopyModeKey::SwapSelectionEnds => {
                self.swap_ends(state, emulator, pty_writer, viewport);
                return;
            }
            _ => {}
        }
        if let Some(outcome) = CopyModeSearch::resolve_target(
            &key,
            cur_col,
            cur_row,
            state.last_search.as_ref(),
            emulator,
        ) {
            if let Some(search) = outcome.updated {
                state.last_search = Some(search);
            }
            if let Some((col, target_line)) = outcome.target {
                let row = jump.scroll_to_line(state, target_line, emulator, pty_writer, viewport);
                state.cursor = (col, row);
            }
            return;
        }
        if let Some((pos, find)) =
            CopyModeFind::resolve_key(&key, cur_col, cur_row, last_find, emulator, self.cols)
        {
            state.cursor = pos;
            if let Some(find) = find {
                state.last_find = Some(find);
            }
            return;
        }
        state.cursor = CopyModeCursorMove {
            cols: self.cols,
            rows: self.rows,
        }
        .resolve(state, key, cur_col, cur_row, emulator, pty_writer, viewport);
    }

    fn swap_ends(
        self,
        state: &mut CopyModeState,
        emulator: &mut TerminalEmulator,
        pty_writer: &PtyInputWriter,
        viewport: &mut ProcessViewport,
    ) {
        if state.visual.is_none() {
            return;
        }
        let (old_cursor, old_anchor) = ((state.cursor.0, i32::from(state.cursor.1)), state.anchor);
        let max_row = i32::from(self.rows.saturating_sub(1));
        let delta = (-old_anchor.1).max(0) + (max_row - old_anchor.1).min(0);
        let actual = if delta != 0 {
            CopyModeScrollOp {
                cols: self.cols,
                rows: self.rows,
            }
            .scroll_viewport(state, delta, emulator, pty_writer, viewport)
        } else {
            0
        };
        let row = old_anchor.1.saturating_add(actual).clamp(0, max_row) as u16;
        state.cursor = (old_anchor.0, row);
        state.anchor = (old_cursor.0, old_cursor.1.saturating_add(actual));
    }
}

#[derive(Clone, Copy)]
struct CopyModeCursorMove {
    cols: u16,
    rows: u16,
}

impl CopyModeCursorMove {
    #[allow(clippy::too_many_arguments)]
    fn resolve(
        self,
        state: &mut CopyModeState,
        key: CopyModeKey,
        cur_col: u16,
        cur_row: u16,
        emulator: &mut TerminalEmulator,
        pty_writer: &PtyInputWriter,
        viewport: &mut ProcessViewport,
    ) -> (u16, u16) {
        let scroll = CopyModeScrollOp {
            cols: self.cols,
            rows: self.rows,
        };
        let jump = CopyModeJumpOp {
            cols: self.cols,
            rows: self.rows,
        };
        let (cols, rows) = (self.cols, self.rows);
        match key {
            CopyModeKey::Left => (cur_col.saturating_sub(1), cur_row),
            CopyModeKey::Right => ((cur_col + 1).min(cols.saturating_sub(1)), cur_row),
            CopyModeKey::Up => scroll.move_vertically(
                state,
                (cur_col, cur_row),
                -1,
                emulator,
                pty_writer,
                viewport,
            ),
            CopyModeKey::Down => {
                scroll.move_vertically(state, (cur_col, cur_row), 1, emulator, pty_writer, viewport)
            }
            CopyModeKey::PageUp => scroll.move_vertically(
                state,
                (cur_col, cur_row),
                -i32::from(rows / 2),
                emulator,
                pty_writer,
                viewport,
            ),
            CopyModeKey::PageDown => scroll.move_vertically(
                state,
                (cur_col, cur_row),
                i32::from(rows / 2),
                emulator,
                pty_writer,
                viewport,
            ),
            CopyModeKey::LineStart => (0, cur_row),
            CopyModeKey::LineEnd => (cols.saturating_sub(1), cur_row),
            CopyModeKey::LastNonBlank => (emulator.last_non_blank_col(cur_row), cur_row),
            CopyModeKey::FirstNonBlank => (emulator.first_non_blank_col(cur_row), cur_row),
            CopyModeKey::WordForward => {
                WordMotion::new(emulator, cols, rows).forward(cur_col, cur_row, false)
            }
            CopyModeKey::BigWordForward => {
                WordMotion::new(emulator, cols, rows).forward(cur_col, cur_row, true)
            }
            CopyModeKey::WordBackward => {
                WordMotion::new(emulator, cols, rows).backward(cur_col, cur_row, false)
            }
            CopyModeKey::BigWordBackward => {
                WordMotion::new(emulator, cols, rows).backward(cur_col, cur_row, true)
            }
            CopyModeKey::WordEndForward => {
                WordEndMotion::new(emulator, cols, rows).forward(cur_col, cur_row, false)
            }
            CopyModeKey::BigWordEndForward => {
                WordEndMotion::new(emulator, cols, rows).forward(cur_col, cur_row, true)
            }
            CopyModeKey::WordEndBackward => {
                WordEndMotion::new(emulator, cols, rows).backward(cur_col, cur_row, false)
            }
            CopyModeKey::BigWordEndBackward => {
                WordEndMotion::new(emulator, cols, rows).backward(cur_col, cur_row, true)
            }
            CopyModeKey::Top => jump.jump_edge(state, true, emulator, pty_writer, viewport),
            CopyModeKey::ScreenTop => (emulator.first_non_blank_col(0), 0),
            CopyModeKey::Bottom => jump.jump_edge(state, false, emulator, pty_writer, viewport),
            CopyModeKey::ScreenBottom => {
                let row = rows.saturating_sub(1);
                (emulator.first_non_blank_col(row), row)
            }
            CopyModeKey::ScreenMiddle => {
                let row = rows / 2;
                (emulator.first_non_blank_col(row), row)
            }
            CopyModeKey::PrevParagraph => {
                ParagraphMotion::new(emulator, cols, rows).prev(cur_col, cur_row)
            }
            CopyModeKey::NextParagraph => {
                ParagraphMotion::new(emulator, cols, rows).next(cur_col, cur_row)
            }
            _ => (cur_col, cur_row),
        }
    }
}
