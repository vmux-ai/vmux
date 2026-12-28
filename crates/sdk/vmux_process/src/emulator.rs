use bevy_ecs::prelude::*;
use bevy_platform::cell::SyncCell;
use tokio::sync::broadcast;
use vmux_ecs::event::TermLine;
use vmux_ecs::time::Clock;

pub(crate) use render::TermRowRef;
pub(crate) use selection_text::{CellSelection, SignedSelection};

use crate::cell_format::Osc52Payload;
use crate::grid::{
    FeedStream, FlushActiveHyperlink, ReflowResize, TerminalGrid, TerminalModes, TerminalParser,
    TerminalRow,
};
use crate::pty::PtyInputWriter;
use crate::run_marker::{RunMarker, RunMarkerScanner};
use crate::shell_events::{ShellEvent, ShellEvents};
use crate::viewport::ProcessUpdate;

mod render;
mod selection_text;

#[derive(Component)]
pub(crate) struct ProcessEmulator(pub(crate) SyncCell<TerminalEmulator>);

pub(crate) struct EmulatorRow<'a>(pub(crate) Option<&'a TerminalRow>);

impl<'a> From<(&'a TerminalEmulator, i32)> for EmulatorRow<'a> {
    fn from((emulator, line_idx): (&'a TerminalEmulator, i32)) -> Self {
        let row = if emulator.modes.alt_screen {
            usize::try_from(line_idx)
                .ok()
                .and_then(|idx| emulator.grid.alternate.rows.get(idx))
        } else if line_idx < 0 {
            let sb_len = emulator.grid.scrollback.len();
            let offset = line_idx.unsigned_abs() as usize;
            sb_len
                .checked_sub(offset)
                .and_then(|idx| emulator.grid.scrollback.get(idx))
        } else {
            emulator.grid.primary.rows.get(line_idx as usize)
        };
        Self(row)
    }
}

#[derive(Clone, Copy)]
struct EmulatorHistoryLen(usize);

impl From<&TerminalEmulator> for EmulatorHistoryLen {
    fn from(emulator: &TerminalEmulator) -> Self {
        Self(if emulator.modes.alt_screen {
            0
        } else {
            emulator.grid.scrollback.len()
        })
    }
}

#[derive(Clone, Copy)]
struct DrainGridEvents;

impl From<&mut TerminalEmulator> for DrainGridEvents {
    fn from(emulator: &mut TerminalEmulator) -> Self {
        for reply in emulator.grid.pending_replies.drain(..) {
            emulator.pty_writer.write_raw(&reply);
        }
        for title in emulator.grid.pending_titles.drain(..) {
            let _ = emulator.update_tx.send(ProcessUpdate::Title(title));
        }
        let bells = emulator.grid.pending_bells;
        emulator.grid.pending_bells = 0;
        for _ in 0..bells {
            let _ = emulator.update_tx.send(ProcessUpdate::Bell);
        }
        for text in emulator.grid.pending_clipboard_writes.drain(..) {
            let sanitized = Osc52Payload(&text).sanitize(TerminalEmulator::MAX_OSC52_BYTES);
            if !sanitized.is_empty() {
                let _ = emulator
                    .update_tx
                    .send(ProcessUpdate::ClipboardWrite(sanitized));
            }
        }
        emulator.grid.pending_osc133.clear();
        emulator.grid.pending_hyperlinks.clear();
        emulator.grid.pending_images.clear();
        emulator.grid.pending_image_deletes.clear();
        Self
    }
}

#[derive(Clone, Copy)]
struct FeedEmulator;

impl From<(&mut TerminalEmulator, &[u8])> for FeedEmulator {
    fn from((emulator, data): (&mut TerminalEmulator, &[u8])) -> Self {
        let now = emulator.clock.now();
        let _ = FeedStream::from((
            &mut emulator.parser,
            &mut emulator.grid,
            &mut emulator.modes,
            now,
            data,
        ));
        let _ = DrainGridEvents::from(emulator);
        Self
    }
}

pub(crate) struct TerminalEmulator {
    pub(crate) grid: TerminalGrid,
    pub(crate) parser: TerminalParser,
    pub(crate) modes: TerminalModes,
    clock: Clock,
    pty_writer: PtyInputWriter,
    update_tx: broadcast::Sender<ProcessUpdate>,
    shell_events: ShellEvents,
    run_marker: RunMarkerScanner,
}

impl
    From<(
        u16,
        u16,
        usize,
        PtyInputWriter,
        broadcast::Sender<ProcessUpdate>,
    )> for TerminalEmulator
{
    fn from(
        (cols, rows, history_limit, pty_writer, update_tx): (
            u16,
            u16,
            usize,
            PtyInputWriter,
            broadcast::Sender<ProcessUpdate>,
        ),
    ) -> Self {
        let grid = TerminalGrid::from((
            cols.clamp(1, Self::MAX_COLS),
            rows.clamp(1, Self::MAX_ROWS),
            history_limit.min(Self::MAX_HISTORY_LIMIT),
        ));
        Self {
            grid,
            parser: TerminalParser::default(),
            modes: TerminalModes::default(),
            clock: Clock::default(),
            pty_writer,
            update_tx,
            shell_events: ShellEvents::new(),
            run_marker: RunMarkerScanner::new(),
        }
    }
}

impl TerminalEmulator {
    pub(crate) const MAX_COLS: u16 = 1000;
    pub(crate) const MAX_ROWS: u16 = 500;
    pub(crate) const DEFAULT_HISTORY_LIMIT: usize = 10_000;
    pub(crate) const MAX_HISTORY_LIMIT: usize = 100_000;
    pub(crate) const MAX_OSC52_BYTES: usize = 1024 * 1024;

    #[cfg(test)]
    pub(crate) fn new(
        cols: u16,
        rows: u16,
        pty_writer: PtyInputWriter,
        update_tx: broadcast::Sender<ProcessUpdate>,
    ) -> Self {
        Self::with_history_limit(
            cols,
            rows,
            Self::DEFAULT_HISTORY_LIMIT,
            pty_writer,
            update_tx,
        )
    }

    pub(crate) fn with_history_limit(
        cols: u16,
        rows: u16,
        history_limit: usize,
        pty_writer: PtyInputWriter,
        update_tx: broadcast::Sender<ProcessUpdate>,
    ) -> Self {
        Self::from((cols, rows, history_limit, pty_writer, update_tx))
    }

    pub(crate) fn advance(&mut self, data: &[u8]) -> (Vec<ShellEvent>, Vec<RunMarker>) {
        let _ = FeedEmulator::from((&mut *self, data));
        (self.shell_events.feed(data), self.run_marker.feed(data))
    }

    #[cfg(any(test, debug_assertions))]
    pub(crate) fn advance_term_only(&mut self, data: &[u8]) {
        let _ = FeedEmulator::from((self, data));
    }

    pub(crate) fn resize(&mut self, cols: u16, rows: u16) {
        let _ = FlushActiveHyperlink::from(&mut self.grid);
        let _ = ReflowResize::from((
            &mut self.grid,
            cols.clamp(1, Self::MAX_COLS),
            rows.clamp(1, Self::MAX_ROWS),
        ));
    }

    pub(crate) fn scroll_display(&mut self, delta: i32) -> i32 {
        let old = self.display_offset();
        let history = EmulatorHistoryLen::from(&*self).0 as i64;
        let next = (i64::from(old) + i64::from(delta)).clamp(0, history) as usize;
        self.grid.display_offset = next;
        next as i32 - old
    }

    pub(crate) fn mode(&self) -> TerminalModes {
        self.modes
    }

    pub(crate) fn display_offset(&self) -> i32 {
        self.grid
            .display_offset
            .min(EmulatorHistoryLen::from(self).0) as i32
    }

    pub(crate) fn dimensions(&self) -> (usize, usize, u32) {
        let (cols, screen) = (usize::from(self.grid.cols), usize::from(self.grid.rows));
        (
            cols,
            screen,
            (EmulatorHistoryLen::from(self).0 + screen) as u32,
        )
    }

    pub(crate) fn grid_bounds(&self) -> (i32, i32) {
        (
            -(EmulatorHistoryLen::from(self).0 as i32),
            i32::from(self.grid.rows) - 1,
        )
    }

    pub(crate) fn cursor_point(&self) -> (u16, u16) {
        let screen = if self.modes.alt_screen {
            &self.grid.alternate
        } else {
            &self.grid.primary
        };
        (screen.cursor.col as u16, screen.cursor.row as u16)
    }

    pub(crate) fn cell_char(&self, col: u16, row: u16) -> Option<char> {
        let line_idx = i32::from(row) - self.display_offset();
        (row < self.grid.rows && col < self.grid.cols)
            .then(|| EmulatorRow::from((self, line_idx)).0)
            .flatten()
            .and_then(|line| line.cells.get(usize::from(col)))
            .map(|cell| cell.ch)
    }

    pub(crate) fn first_non_blank_col(&self, row: u16) -> u16 {
        let line_idx = i32::from(row) - self.display_offset();
        (row < self.grid.rows)
            .then(|| EmulatorRow::from((self, line_idx)).0)
            .flatten()
            .and_then(|line| line.cells.iter().position(|cell| !cell.ch.is_whitespace()))
            .map_or(0, |col| col as u16)
    }

    pub(crate) fn row_hash(&self, row_idx: usize, offset: i32) -> u64 {
        TermRowRef {
            emulator: self,
            row_idx,
            offset,
        }
        .hash()
    }

    pub(crate) fn row_line(&self, row_idx: usize, offset: i32) -> TermLine {
        TermRowRef {
            emulator: self,
            row_idx,
            offset,
        }
        .line(false)
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    #[test]
    fn osc52_emits_clipboard_write_and_never_reads_clipboard() {
        let (tx, mut rx) = broadcast::channel(16);
        let writer = PtyInputWriter::new(Box::new(io::sink()));
        let mut emu = TerminalEmulator::new(40, 4, writer, tx);
        emu.advance_term_only(b"\x1b]52;c;aGVsbG8=\x07");
        let update = rx.try_recv().expect("expected ClipboardWrite");
        assert!(matches!(update, ProcessUpdate::ClipboardWrite(text) if text == "hello"));

        emu.advance_term_only(b"\x1b]52;c;?\x07");
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn history_limit_controls_scrollback_capacity() {
        let (tx, _) = broadcast::channel(8);
        let writer = PtyInputWriter::new(Box::new(io::sink()));
        let mut emu = TerminalEmulator::with_history_limit(20, 4, 5, writer, tx);
        for i in 0..30 {
            emu.advance_term_only(format!("line-{i}\r\n").as_bytes());
        }
        let (_, screen, total) = emu.dimensions();
        assert_eq!(screen, 4);
        assert_eq!(total, 9);
    }
}
