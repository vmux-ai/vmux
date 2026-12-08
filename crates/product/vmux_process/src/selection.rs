use bevy_ecs::prelude::*;
use vmux_api::protocol::CopyModeKey;
use vmux_ecs::event::{TermLine, TermSelectionRange};

use find::CopyModeFind;
use motion::{ParagraphMotion, WordEndMotion, WordMotion};
pub(crate) use scroll::CopyModeScroll;

use crate::driver::emulator::TerminalEmulator;
use crate::pty::PtyInputWriter;
use crate::viewport::ProcessViewport;

mod find;
mod motion;
mod scroll;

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
}

#[derive(Clone, Copy)]
pub(crate) enum CopyModeVisualMode {
    Character,
    Line,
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
        let (col, row) = emulator.cursor_point();
        let cursor = (
            col.min(cols.saturating_sub(1)),
            row.min(rows.saturating_sub(1)),
        );
        self.0.state = Some(CopyModeState {
            cursor,
            anchor: (cursor.0, i32::from(cursor.1)),
            visual: None,
            last_find: None,
        });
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
        let Some(state) = self.0.state.as_mut() else {
            return;
        };
        let max_col = cols.saturating_sub(1);
        let max_row = rows.saturating_sub(1);
        state.cursor.0 = state.cursor.0.min(max_col);
        state.cursor.1 = state.cursor.1.min(max_row);
        state.anchor.0 = state.anchor.0.min(max_col);
        state.anchor.1 = state.anchor.1.clamp(0, i32::from(max_row));
    }

    pub(crate) fn sync_selection(&self, cols: u16, selection: &mut ProcessSelection) {
        let Some(state) = self.0.state.as_ref() else {
            return;
        };
        let (ac, ar) = if state.anchor.1 < 0 {
            (0, 0)
        } else {
            (
                state.anchor.0,
                state.anchor.1.min(i32::from(u16::MAX)) as u16,
            )
        };
        let (new_col, new_row) = state.cursor;
        selection.0 = match state.visual {
            Some(CopyModeVisualMode::Character) => Some(TermSelectionRange {
                start_col: ac,
                start_row: ar,
                end_col: new_col,
                end_row: new_row,
                is_block: false,
            }),
            Some(CopyModeVisualMode::Line) => Some(TermSelectionRange {
                start_col: 0,
                start_row: ar.min(new_row),
                end_col: cols.saturating_sub(1),
                end_row: ar.max(new_row),
                is_block: false,
            }),
            None => None,
        };
    }
}

pub(crate) struct CopyModeRead<'a>(pub(crate) &'a ProcessCopyMode);

impl CopyModeRead<'_> {
    pub(crate) fn selection_text(&self, emulator: &TerminalEmulator, cols: u16) -> Option<String> {
        let state = self.0.state.as_ref()?;
        match state.visual? {
            CopyModeVisualMode::Character => emulator.extract_signed_selection_text(
                state.anchor,
                (state.cursor.0, i32::from(state.cursor.1)),
                false,
            ),
            CopyModeVisualMode::Line => emulator.extract_signed_selection_text(
                (0, state.anchor.1.min(i32::from(state.cursor.1))),
                (
                    cols.saturating_sub(1),
                    state.anchor.1.max(i32::from(state.cursor.1)),
                ),
                false,
            ),
        }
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
        let Some(state) = self.0.state.as_ref() else {
            return (false, None);
        };
        let (cur_col, cur_row, last_find) = (state.cursor.0, state.cursor.1, state.last_find);
        match key {
            CopyModeKey::Exit => {
                CopyModeLifecycle(self.0).cancel(selection);
                return (true, None);
            }
            CopyModeKey::Copy => {
                let text = CopyModeRead(self.0).selection_text(emulator, cols);
                CopyModeLifecycle(self.0).cancel(selection);
                return (true, text);
            }
            CopyModeKey::StartSelection => {
                if let Some(state) = self.0.state.as_mut() {
                    state.anchor = (state.cursor.0, i32::from(state.cursor.1));
                    state.visual = Some(CopyModeVisualMode::Character);
                }
                CopyModeLifecycle(self.0).sync_selection(cols, selection);
                return (false, None);
            }
            CopyModeKey::StartLineSelection => {
                if let Some(state) = self.0.state.as_mut() {
                    state.anchor = (state.cursor.0, i32::from(state.cursor.1));
                    state.visual = Some(CopyModeVisualMode::Line);
                }
                CopyModeLifecycle(self.0).sync_selection(cols, selection);
                return (false, None);
            }
            CopyModeKey::SwapSelectionEnds => {
                let swap = self.0.state.as_ref().and_then(|s| {
                    s.visual
                        .map(|_| ((s.cursor.0, i32::from(s.cursor.1)), s.anchor))
                });
                if let Some((old_cursor, old_anchor)) = swap {
                    let max_row = i32::from(rows.saturating_sub(1));
                    let delta = (-old_anchor.1).max(0) + (max_row - old_anchor.1).min(0);
                    let actual = if delta != 0 {
                        CopyModeScroll(self.0)
                            .scroll_viewport(delta, emulator, pty_writer, cols, rows, viewport)
                    } else {
                        0
                    };
                    if let Some(state) = self.0.state.as_mut() {
                        let row = old_anchor.1.saturating_add(actual).clamp(0, max_row) as u16;
                        state.cursor = (old_anchor.0, row);
                        state.anchor = (old_cursor.0, old_cursor.1.saturating_add(actual));
                    }
                }
                CopyModeLifecycle(self.0).sync_selection(cols, selection);
                return (false, None);
            }
            _ => {}
        }

        let (new_pos, last_find_update) = CopyModeMotion(self.0).resolve(
            key, cur_col, cur_row, last_find, emulator, pty_writer, cols, rows, viewport,
        );
        if let Some(state) = self.0.state.as_mut() {
            state.cursor = new_pos;
            if let Some(find) = last_find_update {
                state.last_find = Some(find);
            }
        }
        CopyModeLifecycle(self.0).sync_selection(cols, selection);
        (false, None)
    }
}

struct CopyModeMotion<'a>(&'a mut ProcessCopyMode);

impl CopyModeMotion<'_> {
    #[allow(clippy::too_many_arguments)]
    fn resolve(
        &mut self,
        key: CopyModeKey,
        cur_col: u16,
        cur_row: u16,
        last_find: Option<CopyModeFind>,
        emulator: &mut TerminalEmulator,
        pty_writer: &PtyInputWriter,
        cols: u16,
        rows: u16,
        viewport: &mut ProcessViewport,
    ) -> ((u16, u16), Option<CopyModeFind>) {
        if let Some(result) =
            CopyModeFind::resolve_key(key, cur_col, cur_row, last_find, emulator, cols)
        {
            return result;
        }
        let pos =
            match key {
                CopyModeKey::Left => (cur_col.saturating_sub(1), cur_row),
                CopyModeKey::Right => ((cur_col + 1).min(cols.saturating_sub(1)), cur_row),
                CopyModeKey::Up => CopyModeScroll(self.0).move_vertically(
                    cur_col, cur_row, -1, emulator, pty_writer, cols, rows, viewport,
                ),
                CopyModeKey::Down => CopyModeScroll(self.0).move_vertically(
                    cur_col, cur_row, 1, emulator, pty_writer, cols, rows, viewport,
                ),
                CopyModeKey::PageUp => CopyModeScroll(self.0).move_vertically(
                    cur_col,
                    cur_row,
                    -i32::from(rows / 2),
                    emulator,
                    pty_writer,
                    cols,
                    rows,
                    viewport,
                ),
                CopyModeKey::PageDown => CopyModeScroll(self.0).move_vertically(
                    cur_col,
                    cur_row,
                    i32::from(rows / 2),
                    emulator,
                    pty_writer,
                    cols,
                    rows,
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
                CopyModeKey::Top => scroll::CopyModeEdge(self.0)
                    .jump(true, emulator, pty_writer, cols, rows, viewport),
                CopyModeKey::ScreenTop => (emulator.first_non_blank_col(0), 0),
                CopyModeKey::Bottom => scroll::CopyModeEdge(self.0)
                    .jump(false, emulator, pty_writer, cols, rows, viewport),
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
            };
        (pos, None)
    }
}
