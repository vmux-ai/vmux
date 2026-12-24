use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line},
    term::cell::Flags as CellFlags,
};
use vmux_ecs::event::TermSelectionRange;

use super::TerminalEmulator;

#[derive(Clone, Copy)]
pub(crate) struct SignedSelection {
    pub(crate) start: (u16, i32),
    pub(crate) end: (u16, i32),
    pub(crate) is_block: bool,
}

impl From<TermSelectionRange> for SignedSelection {
    fn from(sel: TermSelectionRange) -> Self {
        Self {
            start: (sel.start_col, i32::from(sel.start_row)),
            end: (sel.end_col, i32::from(sel.end_row)),
            is_block: sel.is_block,
        }
    }
}

impl SignedSelection {
    pub(crate) fn extract(self, emulator: &TerminalEmulator) -> Option<String> {
        let grid = emulator.term.grid();
        let num_cols = grid.columns();
        let offset = grid.display_offset() as i32;
        let (sr, sc, er, ec) = if (self.start.1, self.start.0) <= (self.end.1, self.end.0) {
            (self.start.1, self.start.0, self.end.1, self.end.0)
        } else {
            (self.end.1, self.end.0, self.start.1, self.start.0)
        };
        let max_col = num_cols.saturating_sub(1);
        let top_line = grid.topmost_line().0;
        let bottom_line = grid.bottommost_line().0;
        let (block_lo, block_hi) = if self.is_block {
            (
                self.start.0.min(self.end.0) as usize,
                self.start.0.max(self.end.0) as usize,
            )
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
            let (lo, hi) = if self.is_block {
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
}

#[derive(Clone, Copy)]
pub(crate) struct CellSelection(pub(crate) u16, pub(crate) u16);

impl CellSelection {
    pub(crate) fn select_word(
        self,
        emulator: &TerminalEmulator,
        is_word: impl Fn(char) -> bool,
    ) -> Option<TermSelectionRange> {
        let grid = emulator.term.grid();
        let num_cols = grid.columns();
        if (self.1 as usize) >= grid.screen_lines() || (self.0 as usize) >= num_cols {
            return None;
        }
        let line = &grid[Line(self.1 as i32 - grid.display_offset() as i32)];
        let (mut start, mut end) = (self.0 as usize, self.0 as usize);
        if is_word(line[Column(start)].c) {
            while start > 0 && is_word(line[Column(start - 1)].c) {
                start -= 1;
            }
            while end + 1 < num_cols && is_word(line[Column(end + 1)].c) {
                end += 1;
            }
        }
        Some(TermSelectionRange {
            start_col: start as u16,
            start_row: self.1,
            end_col: end as u16,
            end_row: self.1,
            is_block: false,
        })
    }

    pub(crate) fn select_line(row: u16, emulator: &TerminalEmulator) -> Option<TermSelectionRange> {
        let grid = emulator.term.grid();
        if (row as usize) >= grid.screen_lines() {
            return None;
        }
        let line = &grid[Line(row as i32 - grid.display_offset() as i32)];
        let end_col = (0..grid.columns())
            .rev()
            .find(|&col| !line[Column(col)].c.is_whitespace())
            .unwrap_or(0) as u16;
        Some(TermSelectionRange {
            start_col: 0,
            start_row: row,
            end_col,
            end_row: row,
            is_block: false,
        })
    }
}
