use alacritty_terminal::term::TermMode;

use super::ProcessCopyMode;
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
        let mut actual =
            crate::driver::emulator::TerminalEmulatorMut(emulator).scroll_display(delta);
        if actual == 0
            && let Some((bytes, scroll_rows)) =
                CopyModeAltScroll(emulator.mode()).bytes(delta, cols, rows)
        {
            pty_writer.write_bytes(&bytes);
            actual = scroll_rows;
        }
        if actual != 0 {
            ViewportControl(viewport).invalidate_screen_hashes();
            if let Some(state) = self.0.state.as_mut() {
                state.cursor.1 =
                    Self::offset_row(state.cursor.1, actual).min(rows.saturating_sub(1));
                state.anchor.1 = state.anchor.1.saturating_add(actual);
            }
        }
        actual
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn move_vertically(
        &mut self,
        col: u16,
        row: u16,
        delta: i32,
        emulator: &mut TerminalEmulator,
        pty_writer: &PtyInputWriter,
        cols: u16,
        rows: u16,
        viewport: &mut ProcessViewport,
    ) -> (u16, u16) {
        let max_row = rows.saturating_sub(1);
        if delta < 0 {
            let dist = (-delta) as u16;
            if row >= dist {
                return (col, row - dist);
            }
            let scrolled = self.scroll_viewport(
                i32::from(dist - row),
                emulator,
                pty_writer,
                cols,
                rows,
                viewport,
            );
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
            let scrolled = self.scroll_viewport(
                -i32::from(missing),
                emulator,
                pty_writer,
                cols,
                rows,
                viewport,
            );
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

struct CopyModeAltScroll(TermMode);

pub(super) struct CopyModeEdge<'a>(pub(super) &'a mut ProcessCopyMode);

impl CopyModeEdge<'_> {
    pub(super) fn jump(
        &mut self,
        top: bool,
        emulator: &mut TerminalEmulator,
        pty_writer: &PtyInputWriter,
        cols: u16,
        rows: u16,
        viewport: &mut ProcessViewport,
    ) -> (u16, u16) {
        let delta = if top { 1_000_000 } else { -1_000_000 };
        CopyModeScroll(self.0).scroll_viewport(delta, emulator, pty_writer, cols, rows, viewport);
        let row = if top { 0 } else { rows.saturating_sub(1) };
        (emulator.first_non_blank_col(row), row)
    }
}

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
