use std::collections::HashMap;
use std::time::{Duration, Instant};

use alacritty_terminal::term::TermMode;
use bevy_ecs::prelude::*;
use tokio::sync::broadcast;
use vmux_api::protocol::{CommandLifecycleKind, ProcessId, ServiceMessage};
use vmux_ecs::event::{
    CursorShape, MOD_ALT, MOD_CTRL, MOD_SHIFT, TermCursor, TermLine, TermSelectionRange,
    TermViewportPatch,
};
use vmux_ecs::scroll::{OVERSCAN_CAP, OVERSCAN_FLOOR, Overscan, ScrollWindow, TERMINAL_OVERSCAN_K};

use crate::driver::emulator::TerminalEmulator;
use crate::pty::PtyInputWriter;
use crate::selection::{ProcessCopyMode, ProcessSelection, SelectionControl};

#[derive(Clone, Debug)]
pub enum ProcessUpdate {
    Viewport(TermViewportPatch),
    Exited { exit_code: Option<i32> },
    Title(String),
    Directory { cwd: String, ready: bool },
    Bell,
    CommandLifecycle(ProcessCommandLifecycle),
    Mode(ProcessMode),
}

impl ProcessUpdate {
    pub fn into_service_message(self, process_id: ProcessId) -> ServiceMessage {
        match self {
            Self::Viewport(patch) => ServiceMessage::ViewportPatch {
                process_id,
                changed_lines: patch.changed_lines,
                cursor: patch.cursor,
                cols: patch.cols,
                rows: patch.rows,
                selection: patch.selection,
                copy_mode: patch.copy_mode,
                full: patch.full,
                first_row: patch.first_row,
                total_rows: patch.total_rows,
                alt: patch.alt,
                mouse: patch.mouse,
                evicted_total: patch.evicted_total,
            },
            Self::Exited { exit_code } => ServiceMessage::ProcessExited {
                process_id,
                exit_code,
            },
            Self::Title(title) => ServiceMessage::ProcessTitle { process_id, title },
            Self::Directory { cwd, ready } => ServiceMessage::ProcessDirectory {
                process_id,
                cwd,
                ready,
            },
            Self::Bell => ServiceMessage::Bell { process_id },
            Self::CommandLifecycle(lifecycle) => ServiceMessage::CommandLifecycle {
                process_id,
                kind: match lifecycle {
                    ProcessCommandLifecycle::Started => CommandLifecycleKind::Started,
                    ProcessCommandLifecycle::Ended { exit_code } => {
                        CommandLifecycleKind::Ended { exit_code }
                    }
                },
            },
            Self::Mode(mode) => ServiceMessage::TerminalMode {
                process_id,
                mouse_capture: mode.mouse_capture,
                copy_mode: mode.copy_mode,
                alt_screen: mode.alt_screen,
                focus_reporting: mode.focus_reporting,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessMode {
    pub mouse_capture: bool,
    pub copy_mode: bool,
    pub alt_screen: bool,
    pub focus_reporting: bool,
}

impl From<(TermMode, bool)> for ProcessMode {
    fn from((mode, copy_mode): (TermMode, bool)) -> Self {
        Self {
            mouse_capture: mode.intersects(TermMode::MOUSE_MODE),
            copy_mode,
            alt_screen: mode.contains(TermMode::ALT_SCREEN),
            focus_reporting: mode.contains(TermMode::FOCUS_IN_OUT),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessCommandLifecycle {
    Started,
    Ended { exit_code: Option<i32> },
}

#[derive(Clone, Debug)]
pub struct ProcessSnapshot {
    pub lines: Vec<TermLine>,
    pub cursor: TermCursor,
    pub cols: u16,
    pub rows: u16,
}

impl ProcessSnapshot {
    pub fn into_service_message(self, process_id: ProcessId) -> ServiceMessage {
        ServiceMessage::Snapshot {
            process_id,
            lines: self.lines,
            cursor: self.cursor,
            cols: self.cols,
            rows: self.rows,
        }
    }
}

#[derive(Component, Default)]
pub(crate) struct ProcessTerminalMode(pub(crate) Option<ProcessMode>);

pub(crate) struct TerminalModeBroadcaster<'a>(pub(crate) &'a mut ProcessTerminalMode);

impl TerminalModeBroadcaster<'_> {
    pub(crate) fn maybe_broadcast(
        &mut self,
        mode: TermMode,
        copy_mode: bool,
        updates: &broadcast::Sender<ProcessUpdate>,
    ) {
        let current = ProcessMode::from((mode, copy_mode));
        if self.0.0 != Some(current) {
            self.0.0 = Some(current);
            let _ = updates.send(ProcessUpdate::Mode(current));
        }
    }
}

#[derive(Default)]
pub(crate) struct ViewportPace {
    heavy: bool,
    sent_at: Option<Instant>,
    keystroke_at: Option<Instant>,
}

impl ViewportPace {
    pub(crate) const HEAVY_OUTPUT_FRAME_INTERVAL: Duration = Duration::from_millis(100);

    pub(crate) fn admits(&mut self, now: Instant, flush: bool, keystroke: bool) -> bool {
        let escapes = keystroke && Self::interval_passed(self.keystroke_at, now);
        if keystroke {
            self.keystroke_at = Some(now);
        }
        flush || escapes || !self.heavy || Self::interval_passed(self.sent_at, now)
    }

    pub(crate) fn sent(&mut self, now: Instant, changed_rows: usize, rows: u16) {
        self.sent_at = Some(now);
        self.heavy = changed_rows.saturating_mul(2) >= rows as usize;
    }

    pub(crate) fn retry_delay(&self, now: Instant) -> Option<Duration> {
        if !self.heavy {
            return None;
        }
        let elapsed = now.saturating_duration_since(self.sent_at?);
        (elapsed < Self::HEAVY_OUTPUT_FRAME_INTERVAL)
            .then(|| Self::HEAVY_OUTPUT_FRAME_INTERVAL - elapsed)
    }

    fn interval_passed(since: Option<Instant>, now: Instant) -> bool {
        since.is_none_or(|since| {
            now.saturating_duration_since(since) >= Self::HEAVY_OUTPUT_FRAME_INTERVAL
        })
    }
}

#[derive(Component)]
pub(crate) struct ProcessViewport {
    line_hashes: Vec<u64>,
    win_hashes: HashMap<u32, u64>,
    view_top: u32,
    following: bool,
    last_win: Option<(u32, u32)>,
    last_passthrough: bool,
    last_cursor: Option<(u16, u32)>,
    last_cursor_visible: Option<bool>,
    last_selection: Option<TermSelectionRange>,
    last_viewport_copy_mode: Option<bool>,
    output_dirty: bool,
    pace: ViewportPace,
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

pub(crate) struct ViewportControl<'a>(pub(crate) &'a mut ProcessViewport);

impl ViewportControl<'_> {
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

    pub(crate) fn invalidate_on_resize(&mut self) {
        self.0.line_hashes.clear();
        self.0.win_hashes.clear();
        self.0.last_win = None;
    }

    pub(crate) fn invalidate_screen_hashes(&mut self) {
        self.0.line_hashes.clear();
    }

    pub(crate) fn scroll_window(&mut self, top_row: u32, follow: bool) {
        self.0.following = follow;
        self.0.view_top = top_row;
        self.0.win_hashes.clear();
        self.0.last_win = None;
    }

    pub(crate) fn mark_output_dirty(&mut self) {
        self.0.output_dirty = true;
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn maybe_sync_output(
        &mut self,
        rows: u16,
        flush: bool,
        got_data: bool,
        pty_writer: &PtyInputWriter,
        emulator: &TerminalEmulator,
        selection: &mut ProcessSelection,
        copy_mode: &ProcessCopyMode,
        updates: &broadcast::Sender<ProcessUpdate>,
    ) -> Option<Duration> {
        if !self.0.output_dirty {
            return None;
        }
        let now = Instant::now();
        let keystroke = pty_writer.take_keystroke(got_data);
        if !self.0.pace.admits(now, flush, keystroke) {
            return self.0.pace.retry_delay(now);
        }
        let changed_rows = self.sync(emulator, selection, copy_mode, updates);
        self.0.output_dirty = false;
        self.0.pace.sent(now, changed_rows, rows);
        None
    }

    pub(crate) fn sync(
        &mut self,
        emulator: &TerminalEmulator,
        selection: &mut ProcessSelection,
        copy_mode: &ProcessCopyMode,
        updates: &broadcast::Sender<ProcessUpdate>,
    ) -> usize {
        let mode = emulator.mode();
        let passthrough = copy_mode.state.is_some()
            || mode.contains(TermMode::ALT_SCREEN)
            || mode.intersects(TermMode::MOUSE_MODE);
        if passthrough != self.0.last_passthrough {
            self.0.line_hashes.clear();
            self.0.win_hashes.clear();
            self.0.last_win = None;
            self.0.last_passthrough = passthrough;
        }
        if passthrough {
            ScreenViewportSync(self.0).sync(emulator, selection, copy_mode, updates)
        } else {
            DocumentViewportSync(self.0).sync(emulator, selection, updates)
        }
    }
}

struct ScreenViewportSync<'a>(&'a mut ProcessViewport);

impl ScreenViewportSync<'_> {
    fn sync(
        &mut self,
        emulator: &TerminalEmulator,
        selection: &mut ProcessSelection,
        copy_mode: &ProcessCopyMode,
        updates: &broadcast::Sender<ProcessUpdate>,
    ) -> usize {
        let (num_cols, num_lines, _) = emulator.dimensions();
        let offset = emulator.display_offset();
        let mode = emulator.mode();
        let alt = mode.contains(TermMode::ALT_SCREEN);
        let mouse = mode.intersects(TermMode::MOUSE_MODE);

        let full = self.0.line_hashes.len() != num_lines;
        if self.0.line_hashes.len() != num_lines {
            self.0.line_hashes.resize(num_lines, 0);
        }
        let mut changed_lines = Vec::new();
        for row_idx in 0..num_lines {
            let hash = emulator.row_hash(row_idx, offset);
            if full || hash != self.0.line_hashes[row_idx] {
                self.0.line_hashes[row_idx] = hash;
                changed_lines.push((row_idx as u32, emulator.row_line(row_idx, offset)));
            }
        }
        let in_copy_mode = copy_mode.state.is_some();
        SelectionControl(selection).clear_on_changed_rows(in_copy_mode, full, &changed_lines);

        let copy_cursor = copy_mode.state.as_ref().map(|state| state.cursor);
        let cursor_pos = copy_cursor.unwrap_or_else(|| emulator.cursor_point());
        let cursor_key = (cursor_pos.0, u32::from(cursor_pos.1));
        let cursor_visible =
            copy_cursor.is_some() || (offset == 0 && mode.contains(TermMode::SHOW_CURSOR));
        let cursor_moved = self.0.last_cursor != Some(cursor_key);
        let cursor_vis_changed = self.0.last_cursor_visible != Some(cursor_visible);
        let selection_changed = selection.0 != self.0.last_selection;
        let copy_mode_changed = self.0.last_viewport_copy_mode != Some(in_copy_mode);
        if changed_lines.is_empty()
            && !full
            && !cursor_moved
            && !cursor_vis_changed
            && !selection_changed
            && !copy_mode_changed
        {
            return 0;
        }

        let changed_rows = changed_lines.len();
        self.0.last_cursor = Some(cursor_key);
        self.0.last_cursor_visible = Some(cursor_visible);
        self.0.last_selection = selection.0;
        self.0.last_viewport_copy_mode = Some(in_copy_mode);
        let patch = TermViewportPatch {
            changed_lines,
            cursor: TermCursor {
                col: cursor_pos.0,
                row: cursor_pos.1 as u32,
                shape: CursorShape::Block,
                visible: cursor_visible,
                ch: emulator.cursor_char(copy_cursor),
            },
            cols: num_cols as u16,
            rows: num_lines as u16,
            selection: selection.0,
            copy_mode: in_copy_mode,
            full,
            first_row: 0,
            total_rows: num_lines as u32,
            alt,
            mouse,
            evicted_total: 0,
        };
        let _ = updates.send(ProcessUpdate::Viewport(patch));
        changed_rows
    }
}

struct DocumentViewportSync<'a>(&'a mut ProcessViewport);

impl DocumentViewportSync<'_> {
    fn sync(
        &mut self,
        emulator: &TerminalEmulator,
        selection: &ProcessSelection,
        updates: &broadcast::Sender<ProcessUpdate>,
    ) -> usize {
        let (num_cols, screen, total_rows) = emulator.dimensions();
        let history = total_rows.saturating_sub(screen as u32);
        let visible = screen as u16;
        let overscan = if self.0.following {
            0
        } else {
            Overscan::new(visible, TERMINAL_OVERSCAN_K, OVERSCAN_FLOOR, OVERSCAN_CAP).rows()
        };
        let view_top = if self.0.following {
            history
        } else {
            ScrollWindow::new(total_rows, self.0.view_top, visible).top()
        };
        let first_row = view_top.saturating_sub(overscan);
        let end_row = (view_top + visible as u32 + overscan).min(total_rows);
        let offset = history as i32;

        let mut changed_lines = Vec::new();
        let mut live = HashMap::new();
        for doc_row in first_row..end_row {
            let hash = emulator.row_hash(doc_row as usize, offset);
            live.insert(doc_row, hash);
            if self.0.win_hashes.get(&doc_row) != Some(&hash) {
                changed_lines.push((doc_row, emulator.row_line(doc_row as usize, offset)));
            }
        }
        let full = self.0.win_hashes.is_empty();
        self.0.win_hashes = live;

        let (cursor_col, cursor_doc_row, cursor_char) = emulator.document_cursor(history);
        let cursor_in_window = cursor_doc_row >= first_row && cursor_doc_row < end_row;
        let cursor_visible = cursor_in_window && emulator.mode().contains(TermMode::SHOW_CURSOR);
        let cursor_key = (cursor_col, cursor_doc_row);
        let cursor_moved = self.0.last_cursor != Some(cursor_key);
        let cursor_vis_changed = self.0.last_cursor_visible != Some(cursor_visible);
        let selection_changed = selection.0 != self.0.last_selection;
        let win = (first_row, total_rows);
        let win_changed = self.0.last_win != Some(win);
        if changed_lines.is_empty()
            && !full
            && !cursor_moved
            && !cursor_vis_changed
            && !selection_changed
            && !win_changed
        {
            return 0;
        }

        let changed_rows = changed_lines.len();
        self.0.last_cursor = Some(cursor_key);
        self.0.last_cursor_visible = Some(cursor_visible);
        self.0.last_selection = selection.0;
        self.0.last_win = Some(win);
        self.0.last_viewport_copy_mode = Some(false);
        let patch = TermViewportPatch {
            changed_lines,
            cursor: TermCursor {
                col: cursor_col,
                row: cursor_doc_row,
                shape: CursorShape::Block,
                visible: cursor_visible,
                ch: cursor_char,
            },
            cols: num_cols as u16,
            rows: visible,
            selection: selection.0,
            copy_mode: false,
            full,
            first_row,
            total_rows,
            alt: false,
            mouse: false,
            evicted_total: 0,
        };
        let _ = updates.send(ProcessUpdate::Viewport(patch));
        changed_rows
    }
}
