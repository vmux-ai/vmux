use std::cmp::Ordering;

use super::CopyModeState;
use crate::emulator::{
    EmulatorMetrics, EmulatorRow, EmulatorScrolled, FirstNonBlankCol, TerminalEmulator,
};
use crate::grid::TerminalModes;
use crate::pty::{PtyBytesWritten, PtyInputWriter};
use crate::viewport::ProcessViewport;

pub(crate) struct CopyModeScrollOp<'a>(
    pub(crate) (u16, u16),
    pub(crate) &'a mut CopyModeState,
    pub(crate) i32,
    pub(crate) &'a mut TerminalEmulator,
    pub(crate) &'a mut PtyInputWriter,
    pub(crate) &'a mut ProcessViewport,
);

impl From<CopyModeScrollOp<'_>> for i32 {
    fn from(
        CopyModeScrollOp((cols, rows), state, delta, emulator, pty_writer, viewport): CopyModeScrollOp<'_>,
    ) -> Self {
        let mut actual = EmulatorScrolled::from((&mut *emulator, delta)).0;
        if actual == 0
            && let Some((bytes, scroll_rows)) =
                Option::from(CopyModeAltScroll(emulator.modes, delta, cols, rows))
        {
            let _ = PtyBytesWritten::from((pty_writer, bytes.as_slice()));
            actual = scroll_rows;
        }
        if actual != 0 {
            viewport.line_hashes.clear();
            let shifted = if actual >= 0 {
                state.cursor.1.saturating_add(actual as u16)
            } else {
                state.cursor.1.saturating_sub((-actual) as u16)
            };
            state.cursor.1 = shifted.min(rows.saturating_sub(1));
            state.anchor.1 = state.anchor.1.saturating_add(actual);
        }
        actual
    }
}

impl From<CopyModeScrollOp<'_>> for (u16, u16) {
    fn from(
        CopyModeScrollOp(size, state, delta, emulator, pty_writer, viewport): CopyModeScrollOp<'_>,
    ) -> Self {
        let (col, row) = state.cursor;
        let max_row = size.1.saturating_sub(1);
        if delta < 0 {
            let dist = (-delta) as u16;
            if row >= dist {
                return (col, row - dist);
            }
            let scrolled = i32::from(CopyModeScrollOp(
                size,
                state,
                i32::from(dist - row),
                emulator,
                pty_writer,
                viewport,
            ));
            let shifted = if scrolled >= 0 {
                row.saturating_add(scrolled as u16)
            } else {
                row.saturating_sub((-scrolled) as u16)
            };
            return (col, shifted.saturating_sub(dist).min(max_row));
        }
        if delta > 0 {
            let dist = delta as u16;
            if row.saturating_add(dist) <= max_row {
                return (col, row + dist);
            }
            let missing = row.saturating_add(dist).saturating_sub(max_row);
            let scrolled = i32::from(CopyModeScrollOp(
                size,
                state,
                -i32::from(missing),
                emulator,
                pty_writer,
                viewport,
            ));
            let shifted = if scrolled >= 0 {
                row.saturating_add(scrolled as u16)
            } else {
                row.saturating_sub((-scrolled) as u16)
            };
            return (col, shifted.saturating_add(dist).min(max_row));
        }
        (col, row)
    }
}

pub(super) enum CopyModeJumpOp<'a> {
    ScrollToLine(
        (u16, u16),
        &'a mut CopyModeState,
        u16,
        i32,
        &'a mut TerminalEmulator,
        &'a mut PtyInputWriter,
        &'a mut ProcessViewport,
    ),
    JumpEdge(
        (u16, u16),
        &'a mut CopyModeState,
        bool,
        &'a mut TerminalEmulator,
        &'a mut PtyInputWriter,
        &'a mut ProcessViewport,
    ),
    SwapEnds(
        (u16, u16),
        &'a mut CopyModeState,
        &'a mut TerminalEmulator,
        &'a mut PtyInputWriter,
        &'a mut ProcessViewport,
    ),
    LastNonBlank(&'a TerminalEmulator, u16),
}

impl From<CopyModeJumpOp<'_>> for (u16, u16) {
    fn from(op: CopyModeJumpOp<'_>) -> Self {
        match op {
            CopyModeJumpOp::ScrollToLine(
                size,
                state,
                col,
                target_line,
                emulator,
                pty_writer,
                viewport,
            ) => {
                let current_offset = EmulatorMetrics::from(&*emulator).display_offset;
                let max_row = i32::from(size.1.saturating_sub(1));
                let rel = target_line + current_offset;
                if rel >= 0 && rel <= max_row {
                    return (col, rel as u16);
                }
                let delta = (i32::from(size.1 / 2) - target_line).max(0) - current_offset;
                if delta != 0 {
                    let _ = i32::from(CopyModeScrollOp(
                        size, state, delta, emulator, pty_writer, viewport,
                    ));
                }
                (
                    col,
                    (target_line + EmulatorMetrics::from(&*emulator).display_offset)
                        .clamp(0, max_row) as u16,
                )
            }
            CopyModeJumpOp::JumpEdge(size, state, top, emulator, pty_writer, viewport) => {
                let delta = if top { 1_000_000 } else { -1_000_000 };
                let _ = i32::from(CopyModeScrollOp(
                    size, state, delta, emulator, pty_writer, viewport,
                ));
                let row = if top { 0 } else { size.1.saturating_sub(1) };
                (FirstNonBlankCol::from((&*emulator, row)).0, row)
            }
            CopyModeJumpOp::SwapEnds(size, state, emulator, pty_writer, viewport) => {
                if state.visual.is_none() {
                    return state.cursor;
                }
                let (old_cursor, old_anchor) =
                    ((state.cursor.0, i32::from(state.cursor.1)), state.anchor);
                let max_row = i32::from(size.1.saturating_sub(1));
                let delta = (-old_anchor.1).max(0) + (max_row - old_anchor.1).min(0);
                let actual = if delta != 0 {
                    i32::from(CopyModeScrollOp(
                        size, state, delta, emulator, pty_writer, viewport,
                    ))
                } else {
                    0
                };
                let row = old_anchor.1.saturating_add(actual).clamp(0, max_row) as u16;
                state.cursor = (old_anchor.0, row);
                state.anchor = (old_cursor.0, old_cursor.1.saturating_add(actual));
                state.cursor
            }
            CopyModeJumpOp::LastNonBlank(emulator, row) => {
                let metrics = EmulatorMetrics::from(emulator);
                if (row as usize) >= metrics.rows {
                    return (0, row);
                }
                let line_idx = i32::from(row) - metrics.display_offset;
                let col = EmulatorRow::from((emulator, line_idx))
                    .0
                    .and_then(|line| line.cells.iter().rposition(|cell| !cell.ch.is_whitespace()))
                    .map_or(0, |col| col as u16);
                (col, row)
            }
        }
    }
}

#[derive(Clone, Copy)]
struct CopyModeAltScroll(TerminalModes, i32, u16, u16);

impl From<CopyModeAltScroll> for Option<(Vec<u8>, i32)> {
    fn from(CopyModeAltScroll(modes, delta, cols, rows): CopyModeAltScroll) -> Self {
        if !modes.alt_screen {
            return None;
        }
        let button = match delta.cmp(&0) {
            Ordering::Greater => 64,
            Ordering::Less => 65,
            Ordering::Equal => return None,
        };
        let x = cols.saturating_div(2).saturating_add(1).max(1);
        let y = rows.saturating_div(2).saturating_add(1).max(1);
        let scroll_rows = match delta.cmp(&0) {
            Ordering::Greater => 2,
            Ordering::Less => -2,
            Ordering::Equal => 0,
        };
        Some((format!("\x1b[<{button};{x};{y}M").into_bytes(), scroll_rows))
    }
}
