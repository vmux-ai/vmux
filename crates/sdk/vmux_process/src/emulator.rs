use std::io::{self, Write};

use bevy_ecs::prelude::*;
use bevy_platform::cell::SyncCell;
use tokio::sync::broadcast;
use vmux_ecs::time::{Clock, Instant};

pub(crate) use render::TermRowRef;
pub(crate) use selection_text::{CellSelection, ExtractedSelection, SignedSelection};

use crate::cell_format::Osc52Payload;
use crate::grid::{
    FeedStream, FlushActiveHyperlink, ReflowResize, TerminalGrid, TerminalModes, TerminalParser,
    TerminalRow,
};
use crate::pty::PtyInputWriter;
use crate::run_marker::RunMarkerScanner;
use crate::shell_events::ShellEvents;
use crate::viewport::Update;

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
pub(crate) struct EmulatorMetrics {
    pub(crate) cols: usize,
    pub(crate) rows: usize,
    pub(crate) total_rows: u32,
    pub(crate) top_line: i32,
    pub(crate) bottom_line: i32,
    pub(crate) display_offset: i32,
    pub(crate) cursor: (u16, u16),
}

impl From<&TerminalEmulator> for EmulatorMetrics {
    fn from(emulator: &TerminalEmulator) -> Self {
        let history = EmulatorHistoryLen::from(emulator).0;
        let cols = usize::from(emulator.grid.cols);
        let rows = usize::from(emulator.grid.rows);
        let screen = if emulator.modes.alt_screen {
            &emulator.grid.alternate
        } else {
            &emulator.grid.primary
        };
        Self {
            cols,
            rows,
            total_rows: (history + rows) as u32,
            top_line: -(history as i32),
            bottom_line: i32::from(emulator.grid.rows) - 1,
            display_offset: emulator.grid.display_offset.min(history) as i32,
            cursor: (screen.cursor.col as u16, screen.cursor.row as u16),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct EmulatorResized;

impl From<(&mut TerminalEmulator, u16, u16)> for EmulatorResized {
    fn from((emulator, cols, rows): (&mut TerminalEmulator, u16, u16)) -> Self {
        let _ = FlushActiveHyperlink::from(&mut emulator.grid);
        let _ = ReflowResize::from((
            &mut emulator.grid,
            cols.clamp(1, TerminalEmulator::MAX_COLS),
            rows.clamp(1, TerminalEmulator::MAX_ROWS),
        ));
        Self
    }
}

#[derive(Clone, Copy)]
pub(crate) struct EmulatorScrolled(pub(crate) i32);

impl From<(&mut TerminalEmulator, i32)> for EmulatorScrolled {
    fn from((emulator, delta): (&mut TerminalEmulator, i32)) -> Self {
        let metrics = EmulatorMetrics::from(&*emulator);
        let old = metrics.display_offset;
        let history = EmulatorHistoryLen::from(&*emulator).0 as i64;
        let next = (i64::from(old) + i64::from(delta)).clamp(0, history) as usize;
        emulator.grid.display_offset = next;
        Self(next as i32 - old)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct EmulatorCellChar(pub(crate) Option<char>);

impl From<(&TerminalEmulator, u16, u16)> for EmulatorCellChar {
    fn from((emulator, col, row): (&TerminalEmulator, u16, u16)) -> Self {
        let line_idx = i32::from(row) - EmulatorMetrics::from(emulator).display_offset;
        Self(
            (row < emulator.grid.rows && col < emulator.grid.cols)
                .then(|| EmulatorRow::from((emulator, line_idx)).0)
                .flatten()
                .and_then(|line| line.cells.get(usize::from(col)))
                .map(|cell| cell.ch),
        )
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FirstNonBlankCol(pub(crate) u16);

impl From<(&TerminalEmulator, u16)> for FirstNonBlankCol {
    fn from((emulator, row): (&TerminalEmulator, u16)) -> Self {
        let line_idx = i32::from(row) - EmulatorMetrics::from(emulator).display_offset;
        Self(
            (row < emulator.grid.rows)
                .then(|| EmulatorRow::from((emulator, line_idx)).0)
                .flatten()
                .and_then(|line| line.cells.iter().position(|cell| !cell.ch.is_whitespace()))
                .map_or(0, |col| col as u16),
        )
    }
}

impl Write for TerminalEmulator {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let now = Instant::from(&*self.clock);
        let _ = FeedStream::from((&mut self.parser, &mut self.grid, &mut self.modes, now, data));
        for reply in self.grid.pending_replies.drain(..) {
            if let Ok(mut writer) = self.pty_writer.writer.lock() {
                let _ = writer.write_all(&reply);
            }
        }
        for title in self.grid.pending_titles.drain(..) {
            let _ = self.update_tx.send(Update::Title(title));
        }
        let bells = self.grid.pending_bells;
        self.grid.pending_bells = 0;
        for _ in 0..bells {
            let _ = self.update_tx.send(Update::Bell);
        }
        for text in self.grid.pending_clipboard_writes.drain(..) {
            let sanitized = String::from(Osc52Payload(&text, Self::MAX_OSC52_BYTES));
            if !sanitized.is_empty() {
                let _ = self.update_tx.send(Update::ClipboardWrite(sanitized));
            }
        }
        self.grid.pending_osc133.clear();
        self.grid.pending_hyperlinks.clear();
        self.grid.pending_images.clear();
        self.grid.pending_image_deletes.clear();
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) struct TerminalEmulator {
    pub(crate) grid: TerminalGrid,
    pub(crate) parser: TerminalParser,
    pub(crate) modes: TerminalModes,
    clock: Clock,
    pty_writer: PtyInputWriter,
    update_tx: broadcast::Sender<Update>,
    pub(crate) shell_events: ShellEvents,
    pub(crate) run_marker: RunMarkerScanner,
}

impl From<(u16, u16, usize, PtyInputWriter, broadcast::Sender<Update>)> for TerminalEmulator {
    fn from(
        (cols, rows, history_limit, pty_writer, update_tx): (
            u16,
            u16,
            usize,
            PtyInputWriter,
            broadcast::Sender<Update>,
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
            shell_events: ShellEvents::default(),
            run_marker: RunMarkerScanner::default(),
        }
    }
}

impl TerminalEmulator {
    pub(crate) const MAX_COLS: u16 = 1000;
    pub(crate) const MAX_ROWS: u16 = 500;
    pub(crate) const DEFAULT_HISTORY_LIMIT: usize = 10_000;
    pub(crate) const MAX_HISTORY_LIMIT: usize = 100_000;
    pub(crate) const MAX_OSC52_BYTES: usize = 1024 * 1024;
}

#[cfg(test)]
impl TerminalEmulator {
    pub(crate) fn new(
        cols: u16,
        rows: u16,
        pty_writer: PtyInputWriter,
        update_tx: broadcast::Sender<Update>,
    ) -> Self {
        Self::from((
            cols,
            rows,
            Self::DEFAULT_HISTORY_LIMIT,
            pty_writer,
            update_tx,
        ))
    }

    pub(crate) fn advance_term_only(&mut self, data: &[u8]) {
        let _ = self.write(data);
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    #[test]
    fn osc52_emits_clipboard_write_and_never_reads_clipboard() {
        let (tx, mut rx) = broadcast::channel(16);
        let writer = PtyInputWriter::from(Box::new(io::sink()) as Box<dyn io::Write + Send>);
        let mut emu = TerminalEmulator::new(40, 4, writer, tx);
        emu.advance_term_only(b"\x1b]52;c;aGVsbG8=\x07");
        let update = rx.try_recv().expect("expected ClipboardWrite");
        assert!(matches!(update, Update::ClipboardWrite(text) if text == "hello"));

        emu.advance_term_only(b"\x1b]52;c;?\x07");
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn history_limit_controls_scrollback_capacity() {
        let (tx, _) = broadcast::channel(8);
        let writer = PtyInputWriter::from(Box::new(io::sink()) as Box<dyn io::Write + Send>);
        let mut emu = TerminalEmulator::from((20, 4, 5, writer, tx));
        for i in 0..30 {
            emu.advance_term_only(format!("line-{i}\r\n").as_bytes());
        }
        let metrics = EmulatorMetrics::from(&emu);
        assert_eq!(metrics.rows, 4);
        assert_eq!(metrics.total_rows, 9);
    }
}
