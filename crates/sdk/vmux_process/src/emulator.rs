use alacritty_terminal::{
    event::{Event as TermEvent, EventListener as TermEventListener},
    grid::{Dimensions, Scroll},
    index::{Column, Line},
    term::{Config as TermConfig, Term, TermMode},
    vte::ansi::Processor,
};
use bevy_ecs::prelude::*;
use bevy_platform::cell::SyncCell;
use tokio::sync::broadcast;
use vmux_ecs::event::TermLine;

pub(crate) use render::TermRowRef;
pub(crate) use selection_text::{CellSelection, SignedSelection};

use crate::cell_format::Osc52Payload;
use crate::pty::PtyInputWriter;
use crate::run_marker::{RunMarker, RunMarkerScanner};
use crate::shell_events::{ShellEvent, ShellEvents};
use crate::viewport::ProcessUpdate;

mod render;
mod selection_text;

#[derive(Component)]
pub(crate) struct ProcessEmulator(pub(crate) SyncCell<TerminalEmulator>);

#[derive(Clone)]
pub(crate) struct ServiceEventProxy {
    pub(crate) pty_writer: PtyInputWriter,
    pub(crate) update_tx: broadcast::Sender<ProcessUpdate>,
}

impl TermEventListener for ServiceEventProxy {
    fn send_event(&self, event: TermEvent) {
        match event {
            TermEvent::PtyWrite(text) => self.pty_writer.write_raw(text.as_bytes()),
            TermEvent::Title(title) => {
                let _ = self.update_tx.send(ProcessUpdate::Title(title));
            }
            TermEvent::Bell => {
                let _ = self.update_tx.send(ProcessUpdate::Bell);
            }
            TermEvent::ClipboardStore(_, text) => {
                let sanitized = Osc52Payload(&text).sanitize(TerminalEmulator::MAX_OSC52_BYTES);
                if !sanitized.is_empty() {
                    let _ = self
                        .update_tx
                        .send(ProcessUpdate::ClipboardWrite(sanitized));
                }
            }
            _ => {}
        }
    }
}

struct PtyDimensions {
    cols: u16,
    rows: u16,
}

impl Dimensions for PtyDimensions {
    fn total_lines(&self) -> usize {
        self.rows as usize
    }

    fn screen_lines(&self) -> usize {
        self.rows as usize
    }

    fn columns(&self) -> usize {
        self.cols as usize
    }
}

pub(crate) struct TerminalEmulator {
    pub(crate) term: Term<ServiceEventProxy>,
    processor: Processor,
    shell_events: ShellEvents,
    run_marker: RunMarkerScanner,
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
        let proxy = ServiceEventProxy {
            pty_writer,
            update_tx,
        };
        let dims = PtyDimensions {
            cols: cols.clamp(1, Self::MAX_COLS),
            rows: rows.clamp(1, Self::MAX_ROWS),
        };
        let config = TermConfig {
            scrolling_history: history_limit.min(Self::MAX_HISTORY_LIMIT),
            ..TermConfig::default()
        };
        Self {
            term: Term::new(config, &dims, proxy),
            processor: Processor::new(),
            shell_events: ShellEvents::new(),
            run_marker: RunMarkerScanner::new(),
        }
    }

    pub(crate) fn advance(&mut self, data: &[u8]) -> (Vec<ShellEvent>, Vec<RunMarker>) {
        self.processor.advance(&mut self.term, data);
        (self.shell_events.feed(data), self.run_marker.feed(data))
    }

    #[cfg(any(test, debug_assertions))]
    pub(crate) fn advance_term_only(&mut self, data: &[u8]) {
        self.processor.advance(&mut self.term, data);
    }

    pub(crate) fn resize(&mut self, cols: u16, rows: u16) {
        self.term.resize(PtyDimensions {
            cols: cols.clamp(1, Self::MAX_COLS),
            rows: rows.clamp(1, Self::MAX_ROWS),
        });
    }

    pub(crate) fn scroll_display(&mut self, delta: i32) -> i32 {
        let old_offset = self.term.grid().display_offset() as i32;
        self.term.scroll_display(Scroll::Delta(delta));
        self.term.grid().display_offset() as i32 - old_offset
    }

    pub(crate) fn mode(&self) -> TermMode {
        *self.term.mode()
    }

    pub(crate) fn display_offset(&self) -> i32 {
        self.term.grid().display_offset() as i32
    }

    pub(crate) fn dimensions(&self) -> (usize, usize, u32) {
        let g = self.term.grid();
        (g.columns(), g.screen_lines(), g.total_lines() as u32)
    }

    pub(crate) fn grid_bounds(&self) -> (i32, i32) {
        let grid = self.term.grid();
        (grid.topmost_line().0, grid.bottommost_line().0)
    }

    pub(crate) fn cursor_point(&self) -> (u16, u16) {
        let point = self.term.grid().cursor.point;
        (point.column.0 as u16, point.line.0 as u16)
    }

    pub(crate) fn cell_char(&self, col: u16, row: u16) -> Option<char> {
        let grid = self.term.grid();
        if (row as usize) >= grid.screen_lines() || (col as usize) >= grid.columns() {
            return None;
        }
        let offset = grid.display_offset() as i32;
        Some(grid[Line(row as i32 - offset)][Column(col as usize)].c)
    }

    pub(crate) fn first_non_blank_col(&self, row: u16) -> u16 {
        let grid = self.term.grid();
        if (row as usize) >= grid.screen_lines() {
            return 0;
        }
        let line = &grid[Line(row as i32 - grid.display_offset() as i32)];
        (0..grid.columns())
            .find(|&col| !line[Column(col)].c.is_whitespace())
            .map_or(0, |col| col as u16)
    }

    pub(crate) fn row_hash(&self, row_idx: usize, offset: i32) -> u64 {
        TermRowRef {
            term: &self.term,
            row_idx,
            offset,
        }
        .hash()
    }

    pub(crate) fn row_line(&self, row_idx: usize, offset: i32) -> TermLine {
        TermRowRef {
            term: &self.term,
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
