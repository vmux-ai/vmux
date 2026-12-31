use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use bevy_ecs::prelude::*;
use tokio::sync::broadcast;
use vmux_api::{
    CursorShape, MOD_ALT, MOD_CTRL, MOD_SHIFT, TermCursor, TermLine, TermSelectionRange,
    TermViewportPatch,
};
use vmux_ecs::scroll::{OVERSCAN_CAP, OVERSCAN_FLOOR, Overscan, ScrollWindow, TERMINAL_OVERSCAN_K};

use crate::emulator::{
    EmulatorCellChar, EmulatorMetrics, EmulatorRow, TermRowRef, TerminalEmulator,
};
use crate::grid::TerminalModes;
use crate::pty::PtyInputWriter;
use crate::selection::{ProcessCopyMode, ProcessSelection};

#[derive(Clone, Debug)]
pub enum Update {
    Viewport(TermViewportPatch),
    Exited { exit_code: Option<i32> },
    Title(String),
    Directory { cwd: String, ready: bool },
    Bell,
    ClipboardWrite(String),
    CommandLifecycle(CommandLifecycle),
    Mode(Mode),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    pub mouse_capture: bool,
    pub copy_mode: bool,
    pub alt_screen: bool,
    pub focus_reporting: bool,
}

impl From<(TerminalModes, bool)> for Mode {
    fn from((mode, copy_mode): (TerminalModes, bool)) -> Self {
        Self {
            mouse_capture: mode.mouse_report_click || mode.mouse_drag || mode.mouse_motion,
            copy_mode,
            alt_screen: mode.alt_screen,
            focus_reporting: mode.focus_in_out,
        }
    }
}

pub(crate) struct MouseWheelBytes(pub(crate) Vec<u8>);

impl From<(bool, u16, u16, u8)> for MouseWheelBytes {
    fn from((up, col, row, modifiers): (bool, u16, u16, u8)) -> Self {
        let cb = if up { 64u32 } else { 65 }
            + u32::from(modifiers & MOD_SHIFT != 0) * 4
            + u32::from(modifiers & MOD_ALT != 0) * 8
            + u32::from(modifiers & MOD_CTRL != 0) * 16;
        let (c, r) = (col.saturating_add(1), row.saturating_add(1));
        Self(format!("\x1b[<{cb};{c};{r}M").into_bytes())
    }
}

pub(crate) struct AlternateScrollBytes(pub(crate) &'static [u8]);

impl From<(bool, bool)> for AlternateScrollBytes {
    fn from((up, app_cursor): (bool, bool)) -> Self {
        Self(match (up, app_cursor) {
            (true, false) => b"\x1b[A",
            (false, false) => b"\x1b[B",
            (true, true) => b"\x1bOA",
            (false, true) => b"\x1bOB",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandLifecycle {
    Started,
    Ended { exit_code: Option<i32> },
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub lines: Vec<TermLine>,
    pub cursor: TermCursor,
    pub cols: u16,
    pub rows: u16,
}

impl From<&TerminalEmulator> for Snapshot {
    fn from(emulator: &TerminalEmulator) -> Self {
        let metrics = EmulatorMetrics::from(emulator);
        let (num_cols, num_lines, offset) = (metrics.cols, metrics.rows, metrics.display_offset);
        let mut lines: Vec<TermLine> = Vec::with_capacity(num_lines);
        for row_idx in 0..num_lines {
            lines.push(TermLine::from(TermRowRef {
                emulator,
                row_idx,
                offset,
                preserve_indexed: false,
            }));
        }
        let (cursor_col, cursor_row) = metrics.cursor;
        let cursor_char = EmulatorRow::from((emulator, i32::from(cursor_row)))
            .0
            .and_then(|row| row.cells.get(usize::from(cursor_col)))
            .map_or(' ', |cell| cell.ch)
            .to_string();
        Self {
            lines,
            cursor: TermCursor {
                col: cursor_col,
                row: u32::from(cursor_row),
                shape: CursorShape::Block,
                visible: offset == 0 && emulator.modes.cursor_visible,
                ch: cursor_char,
            },
            cols: num_cols as u16,
            rows: num_lines as u16,
        }
    }
}

#[derive(Component, Default)]
pub(crate) struct ProcessTerminalMode(pub(crate) Option<Mode>);

#[derive(Clone, Copy, Default)]
pub(crate) struct ViewportPace {
    heavy: bool,
    sent_at: Option<Instant>,
    keystroke_at: Option<Instant>,
}

impl ViewportPace {
    pub(crate) const HEAVY_OUTPUT_FRAME_INTERVAL: Duration = Duration::from_millis(100);
}

impl TryFrom<(&mut ViewportPace, Instant, bool, bool)> for ViewportPace {
    type Error = Option<Duration>;

    fn try_from(
        (pace, now, flush, keystroke): (&mut ViewportPace, Instant, bool, bool),
    ) -> Result<Self, Self::Error> {
        let keystroke_elapsed = pace.keystroke_at.is_none_or(|since| {
            now.saturating_duration_since(since) >= Self::HEAVY_OUTPUT_FRAME_INTERVAL
        });
        let sent_elapsed = pace.sent_at.is_none_or(|since| {
            now.saturating_duration_since(since) >= Self::HEAVY_OUTPUT_FRAME_INTERVAL
        });
        let escapes = keystroke && keystroke_elapsed;
        if keystroke {
            pace.keystroke_at = Some(now);
        }
        if flush || escapes || !pace.heavy || sent_elapsed {
            return Ok(*pace);
        }
        let delay = pace.sent_at.and_then(|since| {
            let elapsed = now.saturating_duration_since(since);
            (elapsed < Self::HEAVY_OUTPUT_FRAME_INTERVAL)
                .then(|| Self::HEAVY_OUTPUT_FRAME_INTERVAL - elapsed)
        });
        Err(delay)
    }
}

impl From<(ViewportPace, Instant, usize, u16)> for ViewportPace {
    fn from((mut pace, now, changed_rows, rows): (ViewportPace, Instant, usize, u16)) -> Self {
        pace.sent_at = Some(now);
        pace.heavy = changed_rows.saturating_mul(2) >= rows as usize;
        pace
    }
}

#[derive(Component)]
pub(crate) struct ProcessViewport {
    pub(crate) line_hashes: Vec<u64>,
    pub(crate) win_hashes: HashMap<u32, u64>,
    pub(crate) view_top: u32,
    pub(crate) following: bool,
    pub(crate) last_win: Option<(u32, u32)>,
    last_passthrough: bool,
    last_cursor: Option<(u16, u32)>,
    last_cursor_visible: Option<bool>,
    last_selection: Option<TermSelectionRange>,
    last_viewport_copy_mode: Option<bool>,
    pub(crate) output_dirty: bool,
    pub(crate) pace: ViewportPace,
}

impl Default for ProcessViewport {
    fn default() -> Self {
        Self {
            line_hashes: Vec::new(),
            win_hashes: HashMap::new(),
            view_top: 0,
            following: true,
            last_win: None,
            last_passthrough: false,
            last_cursor: None,
            last_cursor_visible: None,
            last_selection: None,
            last_viewport_copy_mode: None,
            output_dirty: false,
            pace: ViewportPace::default(),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ViewportFrame {
    num_cols: usize,
    num_lines: usize,
    total_rows: u32,
    offset: i32,
    passthrough: bool,
}

impl From<(&TerminalEmulator, &ProcessCopyMode)> for ViewportFrame {
    fn from((emulator, copy_mode): (&TerminalEmulator, &ProcessCopyMode)) -> Self {
        let mode = emulator.modes;
        let mouse_capture = mode.mouse_report_click || mode.mouse_drag || mode.mouse_motion;
        let passthrough = copy_mode.state.is_some() || mode.alt_screen || mouse_capture;
        let metrics = EmulatorMetrics::from(emulator);
        Self {
            num_cols: metrics.cols,
            num_lines: metrics.rows,
            total_rows: metrics.total_rows,
            offset: metrics.display_offset,
            passthrough,
        }
    }
}

impl
    TryFrom<(
        &mut ProcessViewport,
        (u16, bool, bool),
        &PtyInputWriter,
        &TerminalEmulator,
        &mut ProcessSelection,
        &ProcessCopyMode,
        &broadcast::Sender<Update>,
    )> for ViewportFrame
{
    type Error = Duration;

    fn try_from(
        (viewport, (rows, flush, got_data), pty_writer, emulator, selection, copy_mode, updates): (
            &mut ProcessViewport,
            (u16, bool, bool),
            &PtyInputWriter,
            &TerminalEmulator,
            &mut ProcessSelection,
            &ProcessCopyMode,
            &broadcast::Sender<Update>,
        ),
    ) -> Result<Self, Self::Error> {
        let frame = Self::from((emulator, copy_mode));
        if !viewport.output_dirty {
            return Ok(frame);
        }
        let now = Instant::now();
        let keystroke = got_data && pty_writer.input_pending.swap(false, Ordering::AcqRel);
        if let Err(delay) = ViewportPace::try_from((&mut viewport.pace, now, flush, keystroke)) {
            return match delay {
                Some(delay) => Err(delay),
                None => Ok(frame),
            };
        }
        let changed_rows =
            ViewportChangedRows::from((&mut *viewport, emulator, selection, copy_mode, updates)).0;
        viewport.output_dirty = false;
        viewport.pace = ViewportPace::from((viewport.pace, now, changed_rows, rows));
        Ok(frame)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ViewportChangedRows(pub(crate) usize);

impl
    From<(
        &mut ProcessViewport,
        &TerminalEmulator,
        &mut ProcessSelection,
        &ProcessCopyMode,
        &broadcast::Sender<Update>,
    )> for ViewportChangedRows
{
    fn from(
        (viewport, emulator, selection, copy_mode, updates): (
            &mut ProcessViewport,
            &TerminalEmulator,
            &mut ProcessSelection,
            &ProcessCopyMode,
            &broadcast::Sender<Update>,
        ),
    ) -> Self {
        let frame = ViewportFrame::from((emulator, copy_mode));
        if frame.passthrough != viewport.last_passthrough {
            viewport.line_hashes.clear();
            viewport.win_hashes.clear();
            viewport.last_win = None;
            viewport.last_passthrough = frame.passthrough;
        }
        Self(if frame.passthrough {
            ScreenViewport::from(ScreenInput(
                frame, viewport, emulator, selection, copy_mode, updates,
            ))
            .0
        } else {
            DocumentViewport::from(DocumentInput(
                frame,
                viewport,
                emulator,
                &*selection,
                updates,
            ))
            .0
        })
    }
}

struct ScreenInput<'a>(
    ViewportFrame,
    &'a mut ProcessViewport,
    &'a TerminalEmulator,
    &'a mut ProcessSelection,
    &'a ProcessCopyMode,
    &'a broadcast::Sender<Update>,
);

#[derive(Clone, Copy)]
struct ScreenViewport(usize);

impl<'a> From<ScreenInput<'a>> for ScreenViewport {
    fn from(
        ScreenInput(frame, viewport, emulator, selection, copy_mode, updates): ScreenInput<'a>,
    ) -> Self {
        let mode = emulator.modes;
        let full = viewport.line_hashes.len() != frame.num_lines;
        if full {
            viewport.line_hashes.resize(frame.num_lines, 0);
        }
        let mut changed_lines = Vec::new();
        for row_idx in 0..frame.num_lines {
            let row_ref = TermRowRef {
                emulator,
                row_idx,
                offset: frame.offset,
                preserve_indexed: false,
            };
            let hash = u64::from(row_ref);
            if full || hash != viewport.line_hashes[row_idx] {
                viewport.line_hashes[row_idx] = hash;
                changed_lines.push((row_idx as u32, TermLine::from(row_ref)));
            }
        }
        let in_copy_mode = copy_mode.state.is_some();
        if !in_copy_mode
            && !full
            && let Some(current) = selection.0
        {
            let lo = current.start_row.min(current.end_row) as u32;
            let hi = current.start_row.max(current.end_row) as u32;
            if changed_lines
                .iter()
                .any(|(row, _)| *row >= lo && *row <= hi)
            {
                selection.0 = None;
            }
        }

        let copy_cursor = copy_mode.state.as_ref().map(|state| state.cursor);
        let cursor_pos = copy_cursor.unwrap_or_else(|| EmulatorMetrics::from(emulator).cursor);
        let cursor_key = (cursor_pos.0, u32::from(cursor_pos.1));
        let cursor_visible = copy_cursor.is_some() || (frame.offset == 0 && mode.cursor_visible);
        if changed_lines.is_empty()
            && !full
            && viewport.last_cursor == Some(cursor_key)
            && viewport.last_cursor_visible == Some(cursor_visible)
            && selection.0 == viewport.last_selection
            && viewport.last_viewport_copy_mode == Some(in_copy_mode)
        {
            return Self(0);
        }

        let changed_rows = changed_lines.len();
        viewport.last_cursor = Some(cursor_key);
        viewport.last_cursor_visible = Some(cursor_visible);
        viewport.last_selection = selection.0;
        viewport.last_viewport_copy_mode = Some(in_copy_mode);
        let cursor_ch = if let Some((col, row)) = copy_cursor {
            EmulatorCellChar::from((emulator, col, row))
                .0
                .unwrap_or(' ')
                .to_string()
        } else {
            let (col, row) = EmulatorMetrics::from(emulator).cursor;
            EmulatorRow::from((emulator, i32::from(row)))
                .0
                .and_then(|line| line.cells.get(usize::from(col)))
                .map_or(' ', |cell| cell.ch)
                .to_string()
        };
        let patch = TermViewportPatch {
            changed_lines,
            cursor: TermCursor {
                col: cursor_pos.0,
                row: u32::from(cursor_pos.1),
                shape: CursorShape::Block,
                visible: cursor_visible,
                ch: cursor_ch,
            },
            cols: frame.num_cols as u16,
            rows: frame.num_lines as u16,
            selection: selection.0,
            copy_mode: in_copy_mode,
            full,
            first_row: 0,
            total_rows: frame.num_lines as u32,
            alt: mode.alt_screen,
            mouse: mode.mouse_report_click || mode.mouse_drag || mode.mouse_motion,
            evicted_total: 0,
        };
        let _ = updates.send(Update::Viewport(patch));
        Self(changed_rows)
    }
}

struct DocumentInput<'a>(
    ViewportFrame,
    &'a mut ProcessViewport,
    &'a TerminalEmulator,
    &'a ProcessSelection,
    &'a broadcast::Sender<Update>,
);

#[derive(Clone, Copy)]
struct DocumentViewport(usize);

impl<'a> From<DocumentInput<'a>> for DocumentViewport {
    fn from(
        DocumentInput(frame, viewport, emulator, selection, updates): DocumentInput<'a>,
    ) -> Self {
        let history = frame.total_rows.saturating_sub(frame.num_lines as u32);
        let visible = frame.num_lines as u16;
        let overscan = if viewport.following {
            0
        } else {
            Overscan::from((visible, TERMINAL_OVERSCAN_K, OVERSCAN_FLOOR, OVERSCAN_CAP)).0
        };
        let view_top = if viewport.following {
            history
        } else {
            <(u32, u32)>::from(ScrollWindow {
                total_lines: frame.total_rows,
                top_line: viewport.view_top,
                rows: visible as u32,
            })
            .0
        };
        let first_row = view_top.saturating_sub(overscan);
        let end_row = (view_top + u32::from(visible) + overscan).min(frame.total_rows);
        let offset = history as i32;

        let mut changed_lines = Vec::new();
        let mut live = HashMap::new();
        for doc_row in first_row..end_row {
            let row_ref = TermRowRef {
                emulator,
                row_idx: doc_row as usize,
                offset,
                preserve_indexed: false,
            };
            let hash = u64::from(row_ref);
            live.insert(doc_row, hash);
            if viewport.win_hashes.get(&doc_row) != Some(&hash) {
                changed_lines.push((doc_row, TermLine::from(row_ref)));
            }
        }
        let full = viewport.win_hashes.is_empty();
        viewport.win_hashes = live;

        let (cursor_col, cursor_row) = EmulatorMetrics::from(emulator).cursor;
        let cursor_doc_row = history + u32::from(cursor_row);
        let cursor_char = EmulatorRow::from((emulator, i32::from(cursor_row)))
            .0
            .and_then(|line| line.cells.get(usize::from(cursor_col)))
            .map_or(' ', |cell| cell.ch)
            .to_string();
        let cursor_visible = cursor_doc_row >= first_row
            && cursor_doc_row < end_row
            && emulator.modes.cursor_visible;
        let cursor_key = (cursor_col, cursor_doc_row);
        let win = (first_row, frame.total_rows);
        if changed_lines.is_empty()
            && !full
            && viewport.last_cursor == Some(cursor_key)
            && viewport.last_cursor_visible == Some(cursor_visible)
            && selection.0 == viewport.last_selection
            && viewport.last_win == Some(win)
        {
            return Self(0);
        }

        let changed_rows = changed_lines.len();
        viewport.last_cursor = Some(cursor_key);
        viewport.last_cursor_visible = Some(cursor_visible);
        viewport.last_selection = selection.0;
        viewport.last_win = Some(win);
        viewport.last_viewport_copy_mode = Some(false);
        let patch = TermViewportPatch {
            changed_lines,
            cursor: TermCursor {
                col: cursor_col,
                row: cursor_doc_row,
                shape: CursorShape::Block,
                visible: cursor_visible,
                ch: cursor_char,
            },
            cols: frame.num_cols as u16,
            rows: visible,
            selection: selection.0,
            copy_mode: false,
            full,
            first_row,
            total_rows: frame.total_rows,
            alt: false,
            mouse: false,
            evicted_total: 0,
        };
        let _ = updates.send(Update::Viewport(patch));
        Self(changed_rows)
    }
}
