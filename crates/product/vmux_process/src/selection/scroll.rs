use alacritty_terminal::term::TermMode;

use super::{CopyModeState, ProcessCopyMode};
use crate::driver::emulator::TerminalEmulator;
use crate::pty::PtyInputWriter;
use crate::viewport::{ProcessViewport, ViewportControl};

pub(crate) struct CopyModeScroll<'a>(pub(crate) &'a mut ProcessCopyMode);

impl CopyModeScroll<'_> {
    pub(crate) fn scroll_viewport(
        &mut self,
        delta: i32,
        emulator: &mut TerminalEmulator,
        pty_writer: &PtyInputWriter,
        cols: u16,
        rows: u16,
        viewport: &mut ProcessViewport,
    ) -> i32 {
        match self.0.state.as_mut() {
            Some(state) => CopyModeScrollOp { cols, rows }
                .scroll_viewport(state, delta, emulator, pty_writer, viewport),
            None => 0,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct CopyModeScrollOp {
    pub(super) cols: u16,
    pub(super) rows: u16,
}

impl CopyModeScrollOp {
    pub(super) fn scroll_viewport(
        self,
        state: &mut CopyModeState,
        delta: i32,
        emulator: &mut TerminalEmulator,
        pty_writer: &PtyInputWriter,
        viewport: &mut ProcessViewport,
    ) -> i32 {
        let mut actual =
            crate::driver::emulator::TerminalEmulatorMut(emulator).scroll_display(delta);
        if actual == 0
            && let Some((bytes, scroll_rows)) =
                CopyModeAltScroll(emulator.mode()).bytes(delta, self.cols, self.rows)
        {
            pty_writer.write_bytes(&bytes);
            actual = scroll_rows;
        }
        if actual != 0 {
            ViewportControl(viewport).invalidate_screen_hashes();
            state.cursor.1 =
                Self::offset_row(state.cursor.1, actual).min(self.rows.saturating_sub(1));
            state.anchor.1 = state.anchor.1.saturating_add(actual);
        }
        actual
    }

    pub(super) fn move_vertically(
        self,
        state: &mut CopyModeState,
        (col, row): (u16, u16),
        delta: i32,
        emulator: &mut TerminalEmulator,
        pty_writer: &PtyInputWriter,
        viewport: &mut ProcessViewport,
    ) -> (u16, u16) {
        let max_row = self.rows.saturating_sub(1);
        if delta < 0 {
            let dist = (-delta) as u16;
            if row >= dist {
                return (col, row - dist);
            }
            let scrolled =
                self.scroll_viewport(state, i32::from(dist - row), emulator, pty_writer, viewport);
            return (
                col,
                Self::offset_row(row, scrolled)
                    .saturating_sub(dist)
                    .min(max_row),
            );
        }
        if delta > 0 {
            let dist = delta as u16;
            if row.saturating_add(dist) <= max_row {
                return (col, row + dist);
            }
            let missing = row.saturating_add(dist).saturating_sub(max_row);
            let scrolled =
                self.scroll_viewport(state, -i32::from(missing), emulator, pty_writer, viewport);
            return (
                col,
                Self::offset_row(row, scrolled)
                    .saturating_add(dist)
                    .min(max_row),
            );
        }
        (col, row)
    }

    fn offset_row(row: u16, delta: i32) -> u16 {
        if delta >= 0 {
            row.saturating_add(delta as u16)
        } else {
            row.saturating_sub((-delta) as u16)
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct CopyModeJumpOp {
    pub(super) cols: u16,
    pub(super) rows: u16,
}

impl CopyModeJumpOp {
    pub(super) fn scroll_to_line(
        self,
        state: &mut CopyModeState,
        target_line: i32,
        emulator: &mut TerminalEmulator,
        pty_writer: &PtyInputWriter,
        viewport: &mut ProcessViewport,
    ) -> u16 {
        let current_offset = emulator.display_offset();
        let max_row = i32::from(self.rows.saturating_sub(1));
        let rel = target_line + current_offset;
        if rel >= 0 && rel <= max_row {
            return rel as u16;
        }
        let delta = (i32::from(self.rows / 2) - target_line).max(0) - current_offset;
        if delta != 0 {
            CopyModeScrollOp {
                cols: self.cols,
                rows: self.rows,
            }
            .scroll_viewport(state, delta, emulator, pty_writer, viewport);
        }
        (target_line + emulator.display_offset()).clamp(0, max_row) as u16
    }

    pub(super) fn jump_edge(
        self,
        state: &mut CopyModeState,
        top: bool,
        emulator: &mut TerminalEmulator,
        pty_writer: &PtyInputWriter,
        viewport: &mut ProcessViewport,
    ) -> (u16, u16) {
        let delta = if top { 1_000_000 } else { -1_000_000 };
        CopyModeScrollOp {
            cols: self.cols,
            rows: self.rows,
        }
        .scroll_viewport(state, delta, emulator, pty_writer, viewport);
        let row = if top { 0 } else { self.rows.saturating_sub(1) };
        (emulator.first_non_blank_col(row), row)
    }
}

struct CopyModeAltScroll(TermMode);

impl CopyModeAltScroll {
    fn bytes(&self, delta: i32, cols: u16, rows: u16) -> Option<(Vec<u8>, i32)> {
        if !self.0.contains(TermMode::ALT_SCREEN) {
            return None;
        }
        let button = match delta.cmp(&0) {
            std::cmp::Ordering::Greater => 64,
            std::cmp::Ordering::Less => 65,
            std::cmp::Ordering::Equal => return None,
        };
        let x = cols.saturating_div(2).saturating_add(1).max(1);
        let y = rows.saturating_div(2).saturating_add(1).max(1);
        let scroll_rows = match delta.cmp(&0) {
            std::cmp::Ordering::Greater => 2,
            std::cmp::Ordering::Less => -2,
            std::cmp::Ordering::Equal => 0,
        };
        Some((format!("\x1b[<{button};{x};{y}M").into_bytes(), scroll_rows))
    }
}
