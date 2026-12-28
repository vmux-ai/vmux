use std::mem;

use vmux_ecs::time::Instant;
use vte::{Params, Perform};

use super::apc::AdvanceWithApc;
use super::buffer::{DirtyAll, DirtyRow, LineFeed, PrintChar, ReverseIndex, WrapLine};
use super::cell::{
    MAX_SYNC_BUFFER_BYTES, TerminalCell, TerminalGrid, TerminalModes, TerminalParser,
};
use super::csi::{CsiCursorOp, CsiEditOp, CsiModeOp, CsiQueryOp, CsiTabSaveOp};
use super::erase::ResetGrid;
use super::keyboard::CsiKittyOp;
use super::osc::OscDispatch;
use super::sgr::CsiSgrOp;
use super::sixel::{SixelDecoderState, SixelHook, SixelPut, SixelUnhook};

const END_SYNC_SEQ: &[u8] = b"\x1b[?2026l";

pub(super) struct TerminalPerformer<'a> {
    pub(super) grid: &'a mut TerminalGrid,
    pub(super) modes: &'a mut TerminalModes,
    pub(super) sixel: &'a mut SixelDecoderState,
    pub(super) now: Instant,
}

impl Perform for TerminalPerformer<'_> {
    fn print(&mut self, c: char) {
        let _ = PrintChar::from((&mut *self.grid, &*self.modes, c));
    }

    fn execute(&mut self, byte: u8) {
        let _ = ExecuteControl::from((&mut *self.grid, &*self.modes, byte));
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], ignore: bool, byte: u8) {
        let _ = EscDispatch::from((
            &mut *self.grid,
            &mut *self.modes,
            intermediates,
            ignore,
            byte,
        ));
    }

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], ignore: bool, action: char) {
        if ignore {
            return;
        }
        match action {
            'A' | 'B' | 'C' | 'D' | 'E' | 'F' | 'G' | '`' | 'H' | 'f' | 'd' | 'e' | 'a' => {
                let _ = CsiCursorOp::from((
                    &mut *self.grid,
                    &*self.modes,
                    params,
                    intermediates,
                    action,
                ));
            }
            'I' | 'Z' | 's' => {
                let _ = CsiTabSaveOp::from((
                    &mut *self.grid,
                    &*self.modes,
                    params,
                    intermediates,
                    action,
                ));
            }
            'u' => {
                if intermediates.is_empty() {
                    let _ = CsiTabSaveOp::from((
                        &mut *self.grid,
                        &*self.modes,
                        params,
                        intermediates,
                        action,
                    ));
                } else {
                    let _ = CsiKittyOp::from((
                        &mut *self.grid,
                        &mut *self.modes,
                        params,
                        intermediates,
                    ));
                }
            }
            'J' | 'K' | 'X' | 'L' | 'M' | '@' | 'P' | 'S' | 'T' | 'g' | 'r' => {
                let _ =
                    CsiEditOp::from((&mut *self.grid, &*self.modes, params, intermediates, action));
            }
            'm' if intermediates.is_empty() => {
                let _ = CsiSgrOp::from((&mut *self.grid, self.modes.alt_screen, params));
            }
            'h' | 'l' => {
                let _ = CsiModeOp::from((
                    &mut *self.grid,
                    &mut *self.modes,
                    params,
                    intermediates,
                    action == 'h',
                    self.now,
                ));
            }
            'n' | 'c' => {
                let _ = CsiQueryOp::from((
                    &mut *self.grid,
                    &*self.modes,
                    params,
                    intermediates,
                    action,
                ));
            }
            _ => {}
        }
    }

    fn hook(&mut self, _params: &Params, intermediates: &[u8], ignore: bool, action: char) {
        if !ignore && intermediates.is_empty() && action == 'q' {
            let _ = SixelHook::from(&mut *self.sixel);
        }
    }

    fn put(&mut self, byte: u8) {
        let _ = SixelPut::from((&mut *self.sixel, byte));
    }

    fn unhook(&mut self) {
        let _ = SixelUnhook::from((&mut *self.sixel, &mut *self.grid, self.modes.alt_screen));
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        let _ = OscDispatch::from((&mut *self.grid, self.modes.alt_screen, params));
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FeedStream;

impl
    From<(
        &mut TerminalParser,
        &mut TerminalGrid,
        &mut TerminalModes,
        Instant,
        &[u8],
    )> for FeedStream
{
    fn from(
        (parser, grid, modes, now, input): (
            &mut TerminalParser,
            &mut TerminalGrid,
            &mut TerminalModes,
            Instant,
            &[u8],
        ),
    ) -> Self {
        let mut owned = Vec::new();
        let mut offset = 0usize;
        let mut use_owned = false;
        loop {
            let remaining = if use_owned {
                &owned[offset..]
            } else {
                &input[offset..]
            };
            if remaining.is_empty() {
                break;
            }
            if modes.sync_output_2026 {
                grid.sync_pending_bytes.extend_from_slice(remaining);
                offset = if use_owned { owned.len() } else { input.len() };
                if let Some(pos) = grid
                    .sync_pending_bytes
                    .windows(END_SYNC_SEQ.len())
                    .position(|w| w == END_SYNC_SEQ)
                {
                    let trailing = grid.sync_pending_bytes.split_off(pos + END_SYNC_SEQ.len());
                    let frame = mem::take(&mut grid.sync_pending_bytes);
                    modes.sync_output_2026 = false;
                    grid.sync_started_at = None;
                    let _ = AdvanceWithApc::from((
                        &mut *parser,
                        &mut *grid,
                        &mut *modes,
                        now,
                        frame.as_slice(),
                    ));
                    if !trailing.is_empty() {
                        owned = trailing;
                        offset = 0;
                        use_owned = true;
                    }
                } else if grid.sync_pending_bytes.len() >= MAX_SYNC_BUFFER_BYTES {
                    let frame = mem::take(&mut grid.sync_pending_bytes);
                    modes.sync_output_2026 = false;
                    grid.sync_started_at = None;
                    let _ = AdvanceWithApc::from((
                        &mut *parser,
                        &mut *grid,
                        &mut *modes,
                        now,
                        frame.as_slice(),
                    ));
                }
            } else if let Some(rel) = remaining.iter().position(|&b| b == b'h') {
                let chunk = &remaining[..=rel];
                let _ = AdvanceWithApc::from((&mut *parser, &mut *grid, &mut *modes, now, chunk));
                offset += rel + 1;
            } else {
                let _ =
                    AdvanceWithApc::from((&mut *parser, &mut *grid, &mut *modes, now, remaining));
                offset += remaining.len();
            }
        }
        Self
    }
}

#[derive(Clone, Copy)]
struct ExecuteControl;

impl From<(&mut TerminalGrid, &TerminalModes, u8)> for ExecuteControl {
    fn from((grid, modes, byte): (&mut TerminalGrid, &TerminalModes, u8)) -> Self {
        let alt = modes.alt_screen;
        match byte {
            0x07 => {
                grid.pending_bells = grid.pending_bells.saturating_add(1);
            }
            0x08 => {
                let screen = if alt {
                    &mut grid.alternate
                } else {
                    &mut grid.primary
                };
                if screen.cursor.col > 0 {
                    screen.cursor.col -= 1;
                    screen.cursor.wrap_pending = false;
                }
            }
            0x09 => {
                let cols = usize::from(grid.cols);
                let wrap_pending = if alt {
                    grid.alternate.cursor.wrap_pending
                } else {
                    grid.primary.cursor.wrap_pending
                };
                if wrap_pending {
                    let _ = WrapLine::from((grid, alt, modes.autowrap));
                    return Self;
                }
                let screen = if alt {
                    &mut grid.alternate
                } else {
                    &mut grid.primary
                };
                let row = screen.cursor.row;
                let col = screen.cursor.col;
                if let Some(cell) = screen.rows.get_mut(row).and_then(|r| r.cells.get_mut(col))
                    && cell.ch == ' '
                {
                    cell.ch = '\t';
                }
                while screen.cursor.col + 1 < cols {
                    screen.cursor.col += 1;
                    if grid
                        .tab_stops
                        .get(screen.cursor.col)
                        .copied()
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
                let _ = DirtyRow::from((grid, row));
            }
            0x0A..=0x0C => {
                let _ = LineFeed::from((&mut *grid, alt));
                if modes.linefeed_newline {
                    let screen = if alt {
                        &mut grid.alternate
                    } else {
                        &mut grid.primary
                    };
                    screen.cursor.col = 0;
                    screen.cursor.wrap_pending = false;
                }
            }
            0x0D => {
                let screen = if alt {
                    &mut grid.alternate
                } else {
                    &mut grid.primary
                };
                screen.cursor.col = 0;
                screen.cursor.wrap_pending = false;
            }
            _ => {}
        }
        Self
    }
}

#[derive(Clone, Copy)]
struct EscDispatch;

impl From<(&mut TerminalGrid, &mut TerminalModes, &[u8], bool, u8)> for EscDispatch {
    fn from(
        (grid, modes, intermediates, ignore, byte): (
            &mut TerminalGrid,
            &mut TerminalModes,
            &[u8],
            bool,
            u8,
        ),
    ) -> Self {
        if ignore {
            return Self;
        }
        let alt = modes.alt_screen;
        if intermediates == b"#" && byte == b'8' {
            let screen = if alt {
                &mut grid.alternate
            } else {
                &mut grid.primary
            };
            for row in &mut screen.rows {
                for cell in &mut row.cells {
                    *cell = TerminalCell::default();
                    cell.ch = 'E';
                }
            }
            let _ = DirtyAll::from(grid);
            return Self;
        }
        if !intermediates.is_empty() {
            return Self;
        }
        match byte {
            b'7' => {
                let screen = if alt {
                    &mut grid.alternate
                } else {
                    &mut grid.primary
                };
                screen.saved_cursor = screen.cursor.clone();
            }
            b'8' => {
                let rows = usize::from(grid.rows);
                let cols = usize::from(grid.cols);
                let screen = if alt {
                    &mut grid.alternate
                } else {
                    &mut grid.primary
                };
                screen.cursor = screen.saved_cursor.clone();
                screen.cursor.row = screen.cursor.row.min(rows.saturating_sub(1));
                screen.cursor.col = screen.cursor.col.min(cols.saturating_sub(1));
            }
            b'D' => {
                let _ = LineFeed::from((grid, alt));
            }
            b'E' => {
                let _ = LineFeed::from((&mut *grid, alt));
                let screen = if alt {
                    &mut grid.alternate
                } else {
                    &mut grid.primary
                };
                screen.cursor.col = 0;
                screen.cursor.wrap_pending = false;
            }
            b'H' => {
                let col = if alt {
                    grid.alternate.cursor.col
                } else {
                    grid.primary.cursor.col
                };
                if let Some(slot) = grid.tab_stops.get_mut(col) {
                    *slot = true;
                }
            }
            b'M' => {
                let _ = ReverseIndex::from((grid, alt));
            }
            b'c' => {
                let _ = ResetGrid::from((grid, modes));
            }
            _ => {}
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct GotoPos;

impl From<(&mut TerminalGrid, &TerminalModes, isize, usize)> for GotoPos {
    fn from((grid, modes, line, col): (&mut TerminalGrid, &TerminalModes, isize, usize)) -> Self {
        let rows = usize::from(grid.rows);
        let cols = usize::from(grid.cols);
        let (y_offset, max_y) = if modes.origin {
            (
                grid.scroll_top as isize,
                grid.scroll_bottom.saturating_sub(1) as isize,
            )
        } else {
            (0isize, rows.saturating_sub(1) as isize)
        };
        let target_row = (line + y_offset).clamp(0, max_y) as usize;
        let target_col = col.min(cols.saturating_sub(1));
        let screen = if modes.alt_screen {
            &mut grid.alternate
        } else {
            &mut grid.primary
        };
        screen.cursor.row = target_row;
        screen.cursor.col = target_col;
        screen.cursor.wrap_pending = false;
        Self
    }
}
