use bevy_ecs::prelude::*;
use vmux_api::protocol::CopyModeKey;
use vmux_ecs::event::{TermLine, TermSelectionRange};

use find::CopyModeFind;
use motion::{ParagraphMotion, WordEndMotion, WordMotion};
use scroll::CopyModeJumpOp;
pub(crate) use scroll::CopyModeScrollOp;
use search::CopyModeSearch;

use crate::emulator::{TerminalEmulator, TerminalGrid, TerminalText};
use crate::pty::PtyInputWriter;
use crate::viewport::ProcessViewport;

mod find;
mod motion;
mod scroll;
mod search;

#[derive(Component, Default, Clone, Copy)]
pub(crate) struct ProcessSelection(pub(crate) Option<TermSelectionRange>);

#[derive(Clone, Copy)]
pub(crate) struct SelectionBounds {
    pub(crate) cols: u16,
    pub(crate) rows: u16,
}

impl SelectionBounds {
    pub(crate) fn is_word_char(ch: char) -> bool {
        ch.is_alphanumeric() || matches!(ch, '_' | '.' | '/' | '-')
    }

    pub(crate) fn set(self, selection: &mut ProcessSelection, range: Option<TermSelectionRange>) {
        selection.0 = range.map(|value| self.clamp_range(value));
    }

    pub(crate) fn extend_to(self, selection: &mut ProcessSelection, col: u16, row: u16) {
        let col = col.min(self.cols.saturating_sub(1));
        let row = row.min(self.rows.saturating_sub(1));
        let range = match selection.0.take() {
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
        selection.0 = Some(range);
    }

    pub(crate) fn select_word_at(
        selection: &mut ProcessSelection,
        emulator: &TerminalEmulator,
        col: u16,
        row: u16,
    ) -> bool {
        let Some((start_col, end_col)) = emulator.word_bounds_at(col, row, Self::is_word_char)
        else {
            return false;
        };
        selection.0 = Some(TermSelectionRange {
            start_col,
            start_row: row,
            end_col,
            end_row: row,
            is_block: false,
        });
        true
    }

    pub(crate) fn select_line_at(
        selection: &mut ProcessSelection,
        emulator: &TerminalEmulator,
        row: u16,
    ) -> bool {
        let Some(end_col) = emulator.line_end_col(row) else {
            return false;
        };
        selection.0 = Some(TermSelectionRange {
            start_col: 0,
            start_row: row,
            end_col,
            end_row: row,
            is_block: false,
        });
        true
    }

    pub(crate) fn clear_on_changed_rows(
        selection: &mut ProcessSelection,
        copy_mode_active: bool,
        full: bool,
        changed_lines: &[(u32, TermLine)],
    ) {
        if copy_mode_active || full {
            return;
        }
        let Some(current) = selection.0 else {
            return;
        };
        let lo = current.start_row.min(current.end_row) as u32;
        let hi = current.start_row.max(current.end_row) as u32;
        if changed_lines
            .iter()
            .any(|(row, _)| *row >= lo && *row <= hi)
        {
            selection.0 = None;
        }
    }

    pub(crate) fn clamp_selection(self, selection: &mut ProcessSelection) {
        if let Some(range) = selection.0.take() {
            selection.0 = Some(self.clamp_range(range));
        }
    }

    fn clamp_range(self, mut range: TermSelectionRange) -> TermSelectionRange {
        let max_col = self.cols.saturating_sub(1);
        let max_row = self.rows.saturating_sub(1);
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
    pub(crate) fn enter(emulator: &TerminalEmulator, cols: u16, rows: u16) -> Self {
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

    pub(crate) fn clamp(&mut self, cols: u16, rows: u16) {
        let (max_col, max_row) = (cols.saturating_sub(1), rows.saturating_sub(1));
        self.cursor = (self.cursor.0.min(max_col), self.cursor.1.min(max_row));
        self.anchor = (
            self.anchor.0.min(max_col),
            self.anchor.1.clamp(0, i32::from(max_row)),
        );
    }

    pub(crate) fn selection_range(&self, cols: u16) -> Option<TermSelectionRange> {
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

    pub(crate) fn selection_text(&self, emulator: &TerminalEmulator, cols: u16) -> Option<String> {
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

#[derive(Clone, Copy)]
pub(crate) struct CopyModeKeyApply {
    pub(crate) cols: u16,
    pub(crate) rows: u16,
}

impl CopyModeKeyApply {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_key(
        self,
        copy_mode: &mut ProcessCopyMode,
        key: CopyModeKey,
        emulator: &mut TerminalEmulator,
        pty_writer: &PtyInputWriter,
        selection: &mut ProcessSelection,
        viewport: &mut ProcessViewport,
    ) -> (bool, Option<String>) {
        match key {
            CopyModeKey::Exit if copy_mode.state.is_some() => {
                copy_mode.state = None;
                selection.0 = None;
                return (true, None);
            }
            CopyModeKey::Copy if copy_mode.state.is_some() => {
                let text = copy_mode
                    .state
                    .as_ref()
                    .and_then(|state| state.selection_text(emulator, self.cols));
                copy_mode.state = None;
                selection.0 = None;
                return (true, text);
            }
            _ => {}
        }
        let Some(state) = copy_mode.state.as_mut() else {
            return (false, None);
        };
        let (cur_col, cur_row, last_find) = (state.cursor.0, state.cursor.1, state.last_find);
        let jump = CopyModeJumpOp {
            cols: self.cols,
            rows: self.rows,
        };
        match key {
            CopyModeKey::StartSelection => {
                state.anchor = (cur_col, i32::from(cur_row));
                state.visual = Some(CopyModeVisualMode::Character);
            }
            CopyModeKey::StartLineSelection => {
                state.anchor = (cur_col, i32::from(cur_row));
                state.visual = Some(CopyModeVisualMode::Line);
            }
            CopyModeKey::ToggleBlockSelection => state.toggle_block(),
            CopyModeKey::SwapSelectionEnds => {
                jump.swap_ends(state, emulator, pty_writer, viewport);
            }
            _ => {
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
                        let row =
                            jump.scroll_to_line(state, target_line, emulator, pty_writer, viewport);
                        state.cursor = (col, row);
                    }
                } else if let Some((pos, find)) = CopyModeFind::resolve_key(
                    &key, cur_col, cur_row, last_find, emulator, self.cols,
                ) {
                    state.cursor = pos;
                    if let Some(find) = find {
                        state.last_find = Some(find);
                    }
                } else {
                    state.cursor = CopyModeCursorMove {
                        cols: self.cols,
                        rows: self.rows,
                    }
                    .resolve(state, key, cur_col, cur_row, emulator, pty_writer, viewport);
                }
            }
        }
        selection.0 = state.selection_range(self.cols);
        (false, None)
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
