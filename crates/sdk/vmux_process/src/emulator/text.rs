use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line},
    term::{TermMode, cell::Flags as CellFlags},
};
use vmux_ecs::event::{CursorShape, TermCursor, TermLine, TermSelectionRange};

use super::TerminalEmulator;
use super::render::TermRowRef;
use crate::capture::{CaptureFormatter, CaptureOptions};
use crate::runtime::ProcessRuntimeError;
use crate::viewport::ProcessSnapshot;

pub(crate) trait TerminalText {
    fn extract_selection_text(&self, sel: TermSelectionRange) -> Option<String>;

    fn extract_signed_selection_text(
        &self,
        start: (u16, i32),
        end: (u16, i32),
        is_block: bool,
    ) -> Option<String>;

    fn snapshot(&self) -> ProcessSnapshot;

    fn capture(&self, options: CaptureOptions) -> Result<String, ProcessRuntimeError>;

    fn visible_text(&self) -> String;

    fn full_text(&self) -> String;
}

impl TerminalText for TerminalEmulator {
    fn extract_selection_text(&self, sel: TermSelectionRange) -> Option<String> {
        self.extract_signed_selection_text(
            (sel.start_col, i32::from(sel.start_row)),
            (sel.end_col, i32::from(sel.end_row)),
            sel.is_block,
        )
    }

    fn extract_signed_selection_text(
        &self,
        start: (u16, i32),
        end: (u16, i32),
        is_block: bool,
    ) -> Option<String> {
        let grid = self.term.grid();
        let num_cols = grid.columns();
        let offset = grid.display_offset() as i32;
        let (sr, sc, er, ec) = if (start.1, start.0) <= (end.1, end.0) {
            (start.1, start.0, end.1, end.0)
        } else {
            (end.1, end.0, start.1, start.0)
        };
        let max_col = num_cols.saturating_sub(1);
        let top_line = grid.topmost_line().0;
        let bottom_line = grid.bottommost_line().0;
        let (block_lo, block_hi) = if is_block {
            (start.0.min(end.0) as usize, start.0.max(end.0) as usize)
        } else {
            (0, 0)
        };
        let mut lines = Vec::new();
        for row_idx in sr..=er {
            let line_idx = row_idx - offset;
            if line_idx > bottom_line {
                break;
            }
            if line_idx < top_line {
                continue;
            }
            let line = &grid[Line(line_idx)];
            let (lo, hi) = if is_block {
                (block_lo, block_hi)
            } else if sr == er {
                (sc as usize, ec as usize)
            } else if row_idx == sr {
                (sc as usize, max_col)
            } else if row_idx == er {
                (0, ec as usize)
            } else {
                (0, max_col)
            };
            let hi = hi.min(max_col);
            if lo > hi {
                lines.push(String::new());
                continue;
            }
            let mut text = String::new();
            for col in lo..=hi {
                let cell = &line[Column(col)];
                if cell.flags.contains(CellFlags::WIDE_CHAR_SPACER) {
                    continue;
                }
                text.push(cell.c);
            }
            while text.ends_with(' ') {
                text.pop();
            }
            lines.push(text);
        }
        if lines.is_empty() {
            None
        } else {
            Some(lines.join("\n"))
        }
    }

    fn snapshot(&self) -> ProcessSnapshot {
        let grid = self.term.grid();
        let num_lines = grid.screen_lines();
        let offset = grid.display_offset() as i32;
        let mut lines: Vec<TermLine> = Vec::with_capacity(num_lines);
        for row_idx in 0..num_lines {
            lines.push(
                TermRowRef {
                    term: &self.term,
                    row_idx,
                    offset,
                }
                .line(false),
            );
        }
        let point = grid.cursor.point;
        let cursor_char = grid[point.line][point.column].c.to_string();
        ProcessSnapshot {
            lines,
            cursor: TermCursor {
                col: point.column.0 as u16,
                row: point.line.0 as u32,
                shape: CursorShape::Block,
                visible: offset == 0 && self.term.mode().contains(TermMode::SHOW_CURSOR),
                ch: cursor_char,
            },
            cols: grid.columns() as u16,
            rows: num_lines as u16,
        }
    }

    fn capture(&self, options: CaptureOptions) -> Result<String, ProcessRuntimeError> {
        if options.alternate_screen && !self.term.mode().contains(TermMode::ALT_SCREEN) {
            return Err(ProcessRuntimeError::NoAlternateScreen);
        }
        let grid = self.term.grid();
        let num_cols = grid.columns();
        let top = grid.topmost_line().0;
        let bottom = grid.bottommost_line().0;
        let offset = grid.display_offset() as i32;
        let start = options.start_line.unwrap_or(-offset).clamp(top, bottom);
        let end = options
            .end_line
            .unwrap_or(bottom - offset)
            .clamp(top, bottom);
        if start > end {
            return Ok(String::new());
        }
        let mut rows = Vec::with_capacity((end - start + 1) as usize);
        for line_idx in start..=end {
            let row = &grid[Line(line_idx)];
            let wrapped = num_cols > 0
                && row[Column(num_cols - 1)]
                    .flags
                    .contains(CellFlags::WRAPLINE);
            let row_idx = (line_idx - top) as usize;
            let line = TermRowRef {
                term: &self.term,
                row_idx,
                offset: -top,
            }
            .line(options.escape_sequences);
            rows.push((line, wrapped));
        }
        Ok(CaptureFormatter {
            rows: &rows,
            options,
        }
        .format())
    }

    fn visible_text(&self) -> String {
        let grid = self.term.grid();
        let num_lines = grid.screen_lines();
        let offset = grid.display_offset() as i32;
        let mut rows = Vec::with_capacity(num_lines);
        for row_idx in 0..num_lines {
            let line = TermRowRef {
                term: &self.term,
                row_idx,
                offset,
            }
            .line(false);
            let mut text = String::new();
            for span in line.spans {
                text.push_str(&span.text);
            }
            rows.push(text);
        }
        rows.join("\n")
    }

    fn full_text(&self) -> String {
        let grid = self.term.grid();
        let num_cols = grid.columns();
        let top = grid.topmost_line().0;
        let bottom = grid.bottommost_line().0;
        let mut lines = Vec::new();
        for line_idx in top..=bottom {
            let row = &grid[Line(line_idx)];
            let mut text = String::with_capacity(num_cols);
            for col in 0..num_cols {
                let cell = &row[Column(col)];
                if cell.flags.contains(CellFlags::WIDE_CHAR_SPACER) {
                    continue;
                }
                text.push(cell.c);
            }
            lines.push(text.trim_end().to_string());
        }
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        lines.join("\n")
    }
}
