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

use crate::emulator::{EmulatorRow, TermRowRef, TerminalEmulator};
use crate::grid::TerminalModes;
use crate::pty::PtyInputWriter;
use crate::selection::{ProcessCopyMode, ProcessSelection, SelectionBounds};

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

impl Mode {
    pub(crate) fn sgr_mouse_wheel_bytes(up: bool, col: u16, row: u16, modifiers: u8) -> Vec<u8> {
        let cb = if up { 64u32 } else { 65 }
            + u32::from(modifiers & MOD_SHIFT != 0) * 4
            + u32::from(modifiers & MOD_ALT != 0) * 8
            + u32::from(modifiers & MOD_CTRL != 0) * 16;
        let (c, r) = (col.saturating_add(1), row.saturating_add(1));
        format!("\x1b[<{cb};{c};{r}M").into_bytes()
    }

    pub(crate) fn alternate_scroll_bytes(up: bool, app_cursor: bool) -> &'static [u8] {
        match (up, app_cursor) {
            (true, false) => b"\x1b[A",
            (false, false) => b"\x1b[B",
            (true, true) => b"\x1bOA",
            (false, true) => b"\x1bOB",
        }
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
        let (num_cols, num_lines, _) = emulator.dimensions();
        let offset = emulator.display_offset();
        let mut lines: Vec<TermLine> = Vec::with_capacity(num_lines);
        for row_idx in 0..num_lines {
            lines.push(
                TermRowRef {
                    emulator,
                    row_idx,
                    offset,
                }
                .line(false),
            );
        }
        let (cursor_col, cursor_row) = emulator.cursor_point();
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
        let mode = emulator.mode();
        let mouse_capture = mode.mouse_report_click || mode.mouse_drag || mode.mouse_motion;
        let passthrough = copy_mode.state.is_some() || mode.alt_screen || mouse_capture;
        let (num_cols, num_lines, total_rows) = emulator.dimensions();
        Self {
            num_cols,
            num_lines,
            total_rows,
            offset: emulator.display_offset(),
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
        let changed_rows = Self::apply(viewport, emulator, selection, copy_mode, updates);
        viewport.output_dirty = false;
        viewport.pace = ViewportPace::from((viewport.pace, now, changed_rows, rows));
        Ok(frame)
    }
}

impl ViewportFrame {
    pub(crate) fn apply(
        viewport: &mut ProcessViewport,
        emulator: &TerminalEmulator,
        selection: &mut ProcessSelection,
        copy_mode: &ProcessCopyMode,
        updates: &broadcast::Sender<Update>,
    ) -> usize {
        let frame = Self::from((emulator, copy_mode));
        if frame.passthrough != viewport.last_passthrough {
            viewport.line_hashes.clear();
            viewport.win_hashes.clear();
            viewport.last_win = None;
            viewport.last_passthrough = frame.passthrough;
        }
        if frame.passthrough {
            ScreenViewport::from((frame, viewport, emulator, selection, copy_mode, updates)).0
        } else {
            DocumentViewport::from((frame, viewport, emulator, &*selection, updates)).0
        }
    }
}

#[derive(Clone, Copy)]
struct ScreenViewport(usize);

impl
    From<(
        ViewportFrame,
        &mut ProcessViewport,
        &TerminalEmulator,
        &mut ProcessSelection,
        &ProcessCopyMode,
        &broadcast::Sender<Update>,
    )> for ScreenViewport
{
    fn from(
        (frame, viewport, emulator, selection, copy_mode, updates): (
            ViewportFrame,
            &mut ProcessViewport,
            &TerminalEmulator,
            &mut ProcessSelection,
            &ProcessCopyMode,
            &broadcast::Sender<Update>,
        ),
    ) -> Self {
        let mode = emulator.mode();
        let full = viewport.line_hashes.len() != frame.num_lines;
        if full {
            viewport.line_hashes.resize(frame.num_lines, 0);
        }
        let mut changed_lines = Vec::new();
        for row_idx in 0..frame.num_lines {
            let hash = emulator.row_hash(row_idx, frame.offset);
            if full || hash != viewport.line_hashes[row_idx] {
                viewport.line_hashes[row_idx] = hash;
                changed_lines.push((row_idx as u32, emulator.row_line(row_idx, frame.offset)));
            }
        }
        let in_copy_mode = copy_mode.state.is_some();
        SelectionBounds::clear_on_changed_rows(selection, in_copy_mode, full, &changed_lines);

        let copy_cursor = copy_mode.state.as_ref().map(|state| state.cursor);
        let cursor_pos = copy_cursor.unwrap_or_else(|| emulator.cursor_point());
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
            emulator.cell_char(col, row).unwrap_or(' ').to_string()
        } else {
            let (col, row) = emulator.cursor_point();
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

#[derive(Clone, Copy)]
struct DocumentViewport(usize);

impl
    From<(
        ViewportFrame,
        &mut ProcessViewport,
        &TerminalEmulator,
        &ProcessSelection,
        &broadcast::Sender<Update>,
    )> for DocumentViewport
{
    fn from(
        (frame, viewport, emulator, selection, updates): (
            ViewportFrame,
            &mut ProcessViewport,
            &TerminalEmulator,
            &ProcessSelection,
            &broadcast::Sender<Update>,
        ),
    ) -> Self {
        let history = frame.total_rows.saturating_sub(frame.num_lines as u32);
        let visible = frame.num_lines as u16;
        let overscan = if viewport.following {
            0
        } else {
            Overscan::new(visible, TERMINAL_OVERSCAN_K, OVERSCAN_FLOOR, OVERSCAN_CAP).rows()
        };
        let view_top = if viewport.following {
            history
        } else {
            ScrollWindow::new(frame.total_rows, viewport.view_top, visible).top()
        };
        let first_row = view_top.saturating_sub(overscan);
        let end_row = (view_top + u32::from(visible) + overscan).min(frame.total_rows);
        let offset = history as i32;

        let mut changed_lines = Vec::new();
        let mut live = HashMap::new();
        for doc_row in first_row..end_row {
            let hash = emulator.row_hash(doc_row as usize, offset);
            live.insert(doc_row, hash);
            if viewport.win_hashes.get(&doc_row) != Some(&hash) {
                changed_lines.push((doc_row, emulator.row_line(doc_row as usize, offset)));
            }
        }
        let full = viewport.win_hashes.is_empty();
        viewport.win_hashes = live;

        let (cursor_col, cursor_row) = emulator.cursor_point();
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
