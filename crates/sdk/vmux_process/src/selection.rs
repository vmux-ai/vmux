use bevy_ecs::prelude::*;
use vmux_api::protocol::CopyModeKey;
use vmux_api::{TermLine, TermSelectionRange};

use find::{CopyModeFind, CopyModeFindOutcome};
use motion::{ParagraphMotion, WordEndMotion, WordMotion};
use scroll::CopyModeJumpOp;
pub(crate) use scroll::CopyModeScrollOp;
use search::{CopyModeSearch, CopyModeSearchOutcome, CopyModeSearchRequest};

use crate::emulator::{SignedSelection, TerminalEmulator};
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
}

impl From<(SelectionBounds, Option<TermSelectionRange>)> for ProcessSelection {
    fn from((bounds, range): (SelectionBounds, Option<TermSelectionRange>)) -> Self {
        let max_col = bounds.cols.saturating_sub(1);
        let max_row = bounds.rows.saturating_sub(1);
        Self(range.map(|mut value| {
            value.start_col = value.start_col.min(max_col);
            value.end_col = value.end_col.min(max_col);
            value.start_row = value.start_row.min(max_row);
            value.end_row = value.end_row.min(max_row);
            value
        }))
    }
}

impl From<(SelectionBounds, Option<TermSelectionRange>, u16, u16)> for ProcessSelection {
    fn from(
        (bounds, existing, col, row): (SelectionBounds, Option<TermSelectionRange>, u16, u16),
    ) -> Self {
        let col = col.min(bounds.cols.saturating_sub(1));
        let row = row.min(bounds.rows.saturating_sub(1));
        let range = match existing {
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
        Self(Some(range))
    }
}

#[derive(Component, Default)]
pub(crate) struct ProcessCopyMode {
    pub(crate) state: Option<CopyModeState>,
}

pub(crate) struct CopyModeState {
    pub(crate) cursor: (u16, u16),
    pub(crate) anchor: (u16, i32),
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

    pub(crate) fn selection_text(&self, emulator: &TerminalEmulator, cols: u16) -> Option<String> {
        let end = (self.cursor.0, i32::from(self.cursor.1));
        let selection = match self.visual? {
            CopyModeVisualMode::Character => SignedSelection {
                start: self.anchor,
                end,
                is_block: false,
            },
            CopyModeVisualMode::Line => SignedSelection {
                start: (0, self.anchor.1.min(end.1)),
                end: (cols.saturating_sub(1), self.anchor.1.max(end.1)),
                is_block: false,
            },
            CopyModeVisualMode::Block => SignedSelection {
                start: self.anchor,
                end,
                is_block: true,
            },
        };
        selection.extract(emulator)
    }
}

impl From<(&CopyModeState, u16)> for ProcessSelection {
    fn from((state, cols): (&CopyModeState, u16)) -> Self {
        let (ac, ar) = if state.anchor.1 < 0 {
            (0, 0)
        } else {
            (
                state.anchor.0,
                state.anchor.1.min(i32::from(u16::MAX)) as u16,
            )
        };
        let (nc, nr) = state.cursor;
        let range = match state.visual {
            None => None,
            Some(CopyModeVisualMode::Character) => Some(TermSelectionRange {
                start_col: ac,
                start_row: ar,
                end_col: nc,
                end_row: nr,
                is_block: false,
            }),
            Some(CopyModeVisualMode::Line) => Some(TermSelectionRange {
                start_col: 0,
                start_row: ar.min(nr),
                end_col: cols.saturating_sub(1),
                end_row: ar.max(nr),
                is_block: false,
            }),
            Some(CopyModeVisualMode::Block) => Some(TermSelectionRange {
                start_col: ac,
                start_row: ar,
                end_col: nc,
                end_row: nr,
                is_block: true,
            }),
        };
        Self(range)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CopyModeKeyApply {
    pub(crate) cols: u16,
    pub(crate) rows: u16,
}

impl CopyModeKeyApply {
    pub(crate) fn apply_key(
        self,
        copy_mode: &mut ProcessCopyMode,
        key: CopyModeKey,
        emulator: &mut TerminalEmulator,
        pty_writer: &PtyInputWriter,
        selection: &mut ProcessSelection,
        viewport: &mut ProcessViewport,
    ) -> (bool, Option<String>) {
        if matches!(key, CopyModeKey::Exit | CopyModeKey::Copy) && copy_mode.state.is_some() {
            let text = matches!(key, CopyModeKey::Copy)
                .then(|| {
                    copy_mode
                        .state
                        .as_ref()
                        .and_then(|state| state.selection_text(emulator, self.cols))
                })
                .flatten();
            copy_mode.state = None;
            selection.0 = None;
            return (true, text);
        }
        let Some(state) = copy_mode.state.as_mut() else {
            return (false, None);
        };
        let (size, pos, last_find) = ((self.cols, self.rows), state.cursor, state.last_find);
        let (cur_col, cur_row) = pos;
        match key {
            CopyModeKey::StartSelection => {
                state.anchor = (cur_col, i32::from(cur_row));
                state.visual = Some(CopyModeVisualMode::Character);
            }
            CopyModeKey::StartLineSelection => {
                state.anchor = (cur_col, i32::from(cur_row));
                state.visual = Some(CopyModeVisualMode::Line);
            }
            CopyModeKey::ToggleBlockSelection => {
                state.visual = match state.visual {
                    Some(CopyModeVisualMode::Block) => Some(CopyModeVisualMode::Character),
                    Some(_) => Some(CopyModeVisualMode::Block),
                    None => {
                        state.anchor = (cur_col, i32::from(cur_row));
                        Some(CopyModeVisualMode::Block)
                    }
                };
            }
            CopyModeKey::SwapSelectionEnds => {
                let op = CopyModeJumpOp::SwapEnds(size, state, emulator, pty_writer, viewport);
                let _ = <(u16, u16)>::from(op);
            }
            _ => {
                let req = CopyModeSearchRequest(
                    &key,
                    cur_col,
                    cur_row,
                    state.last_search.as_ref(),
                    emulator,
                );
                if let Some(outcome) = Option::<CopyModeSearchOutcome>::from(req) {
                    if let Some(search) = outcome.updated {
                        state.last_search = Some(search);
                    }
                    if let Some((col, line)) = outcome.target {
                        let op = CopyModeJumpOp::ScrollToLine(
                            size, state, col, line, emulator, pty_writer, viewport,
                        );
                        state.cursor = <(u16, u16)>::from(op);
                    }
                } else if let Some((found_pos, find)) = CopyModeFindOutcome::from((
                    &key, cur_col, cur_row, last_find, &*emulator, self.cols,
                ))
                .0
                {
                    state.cursor = found_pos;
                    if let Some(find) = find {
                        state.last_find = Some(find);
                    }
                } else {
                    let mv =
                        CopyModeCursorMove(size, state, key, pos, emulator, pty_writer, viewport);
                    state.cursor = mv.into();
                }
            }
        }
        *selection = ProcessSelection::from((&*state, self.cols));
        (false, None)
    }
}

struct CopyModeCursorMove<'a>(
    (u16, u16),
    &'a mut CopyModeState,
    CopyModeKey,
    (u16, u16),
    &'a mut TerminalEmulator,
    &'a PtyInputWriter,
    &'a mut ProcessViewport,
);

impl From<CopyModeCursorMove<'_>> for (u16, u16) {
    fn from(
        CopyModeCursorMove(
            (cols, rows),
            state,
            key,
            (cur_col, cur_row),
            emulator,
            pty_writer,
            viewport,
        ): CopyModeCursorMove<'_>,
    ) -> Self {
        let size = (cols, rows);
        let pos = (cur_col, cur_row);
        match key {
            CopyModeKey::Left => (cur_col.saturating_sub(1), cur_row),
            CopyModeKey::Right => ((cur_col + 1).min(cols.saturating_sub(1)), cur_row),
            CopyModeKey::Up => Self::from(CopyModeScrollOp(
                size, state, -1, emulator, pty_writer, viewport,
            )),
            CopyModeKey::Down => Self::from(CopyModeScrollOp(
                size, state, 1, emulator, pty_writer, viewport,
            )),
            CopyModeKey::PageUp => Self::from(CopyModeScrollOp(
                size,
                state,
                -i32::from(rows / 2),
                emulator,
                pty_writer,
                viewport,
            )),
            CopyModeKey::PageDown => Self::from(CopyModeScrollOp(
                size,
                state,
                i32::from(rows / 2),
                emulator,
                pty_writer,
                viewport,
            )),
            CopyModeKey::LineStart => (0, cur_row),
            CopyModeKey::LineEnd => (cols.saturating_sub(1), cur_row),
            CopyModeKey::LastNonBlank => {
                Self::from(CopyModeJumpOp::LastNonBlank(&*emulator, cur_row))
            }
            CopyModeKey::FirstNonBlank => (emulator.first_non_blank_col(cur_row), cur_row),
            CopyModeKey::WordForward => WordMotion(emulator, size, pos, false, true).into(),
            CopyModeKey::BigWordForward => WordMotion(emulator, size, pos, true, true).into(),
            CopyModeKey::WordBackward => WordMotion(emulator, size, pos, false, false).into(),
            CopyModeKey::BigWordBackward => WordMotion(emulator, size, pos, true, false).into(),
            CopyModeKey::WordEndForward => WordEndMotion(emulator, size, pos, false, true).into(),
            CopyModeKey::BigWordEndForward => WordEndMotion(emulator, size, pos, true, true).into(),
            CopyModeKey::WordEndBackward => WordEndMotion(emulator, size, pos, false, false).into(),
            CopyModeKey::BigWordEndBackward => {
                WordEndMotion(emulator, size, pos, true, false).into()
            }
            CopyModeKey::Top => Self::from(CopyModeJumpOp::JumpEdge(
                size, state, true, emulator, pty_writer, viewport,
            )),
            CopyModeKey::ScreenTop => (emulator.first_non_blank_col(0), 0),
            CopyModeKey::Bottom => Self::from(CopyModeJumpOp::JumpEdge(
                size, state, false, emulator, pty_writer, viewport,
            )),
            CopyModeKey::ScreenBottom => {
                let row = rows.saturating_sub(1);
                (emulator.first_non_blank_col(row), row)
            }
            CopyModeKey::ScreenMiddle => {
                let row = rows / 2;
                (emulator.first_non_blank_col(row), row)
            }
            CopyModeKey::PrevParagraph => ParagraphMotion(emulator, size, pos, false).into(),
            CopyModeKey::NextParagraph => ParagraphMotion(emulator, size, pos, true).into(),
            _ => pos,
        }
    }
}
