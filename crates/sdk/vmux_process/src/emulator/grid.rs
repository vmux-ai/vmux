use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line},
    term::cell::Flags as CellFlags,
};

use super::TerminalEmulator;

pub(crate) trait TerminalGrid {
    fn line_text_with_cols(&self, line_idx: i32) -> (String, Vec<u16>);

    fn first_non_blank_col_at_line(&self, line_idx: i32) -> u16;

    fn cursor_char(&self, copy_cursor: Option<(u16, u16)>) -> String;

    fn document_cursor(&self, history: u32) -> (u16, u32, String);

    fn cell_char(&self, col: u16, row: u16) -> Option<char>;

    fn row_is_blank(&self, row: u16) -> bool;

    fn first_non_blank_col(&self, row: u16) -> u16;

    fn last_non_blank_col(&self, row: u16) -> u16;

    fn word_bounds_at(
        &self,
        col: u16,
        row: u16,
        is_word: impl Fn(char) -> bool,
    ) -> Option<(u16, u16)>;

    fn line_end_col(&self, row: u16) -> Option<u16>;
}

impl TerminalGrid for TerminalEmulator {
    fn line_text_with_cols(&self, line_idx: i32) -> (String, Vec<u16>) {
        let grid = self.term.grid();
        let num_cols = grid.columns();
        let top = grid.topmost_line().0;
        let bottom = grid.bottommost_line().0;
        if line_idx < top || line_idx > bottom {
            return (String::new(), Vec::new());
        }
        let row = &grid[Line(line_idx)];
        let mut text = String::with_capacity(num_cols);
        let mut cols = Vec::with_capacity(num_cols);
        for col in 0..num_cols {
            let cell = &row[Column(col)];
            if cell.flags.contains(CellFlags::WIDE_CHAR_SPACER) {
                continue;
            }
            text.push(cell.c);
            cols.push(col as u16);
        }
        (text, cols)
    }

    fn first_non_blank_col_at_line(&self, line_idx: i32) -> u16 {
        let grid = self.term.grid();
        let num_cols = grid.columns();
        let top = grid.topmost_line().0;
        let bottom = grid.bottommost_line().0;
        if line_idx < top || line_idx > bottom {
            return 0;
        }
        let line = &grid[Line(line_idx)];
        for col in 0..num_cols {
            if !line[Column(col)].c.is_whitespace() {
                return col as u16;
            }
        }
        0
    }

    fn cursor_char(&self, copy_cursor: Option<(u16, u16)>) -> String {
        let grid = self.term.grid();
        let num_lines = grid.screen_lines();
        let num_cols = grid.columns();
        let offset = grid.display_offset() as i32;
        if let Some((col, row)) = copy_cursor {
            if (row as usize) < num_lines && (col as usize) < num_cols {
                let cursor_row = &grid[Line(row as i32 - offset)];
                cursor_row[Column(col as usize)].c.to_string()
            } else {
                " ".to_string()
            }
        } else {
            let point = grid.cursor.point;
            grid[point.line][point.column].c.to_string()
        }
    }

    fn document_cursor(&self, history: u32) -> (u16, u32, String) {
        let grid = self.term.grid();
        let point = grid.cursor.point;
        let doc_row = history + point.line.0 as u32;
        let col = point.column.0 as u16;
        let ch = grid[point.line][point.column].c.to_string();
        (col, doc_row, ch)
    }

    fn cell_char(&self, col: u16, row: u16) -> Option<char> {
        let grid = self.term.grid();
        if (row as usize) >= grid.screen_lines() || (col as usize) >= grid.columns() {
            return None;
        }
        let offset = grid.display_offset() as i32;
        Some(grid[Line(row as i32 - offset)][Column(col as usize)].c)
    }

    fn row_is_blank(&self, row: u16) -> bool {
        let grid = self.term.grid();
        let num_cols = grid.columns();
        if (row as usize) >= grid.screen_lines() {
            return true;
        }
        let offset = grid.display_offset() as i32;
        let line = &grid[Line(row as i32 - offset)];
        (0..num_cols).all(|col| line[Column(col)].c.is_whitespace())
    }

    fn first_non_blank_col(&self, row: u16) -> u16 {
        let grid = self.term.grid();
        let num_cols = grid.columns();
        if (row as usize) >= grid.screen_lines() {
            return 0;
        }
        let offset = grid.display_offset() as i32;
        let line = &grid[Line(row as i32 - offset)];
        for col in 0..num_cols {
            if !line[Column(col)].c.is_whitespace() {
                return col as u16;
            }
        }
        0
    }

    fn last_non_blank_col(&self, row: u16) -> u16 {
        let grid = self.term.grid();
        let num_cols = grid.columns();
        if (row as usize) >= grid.screen_lines() {
            return 0;
        }
        let offset = grid.display_offset() as i32;
        let line = &grid[Line(row as i32 - offset)];
        for col in (0..num_cols).rev() {
            if !line[Column(col)].c.is_whitespace() {
                return col as u16;
            }
        }
        0
    }

    fn word_bounds_at(
        &self,
        col: u16,
        row: u16,
        is_word: impl Fn(char) -> bool,
    ) -> Option<(u16, u16)> {
        let grid = self.term.grid();
        let num_cols = grid.columns();
        if (row as usize) >= grid.screen_lines() || (col as usize) >= num_cols {
            return None;
        }
        let offset = grid.display_offset() as i32;
        let line = &grid[Line(row as i32 - offset)];
        if !is_word(line[Column(col as usize)].c) {
            return Some((col, col));
        }
        let mut start = col as usize;
        let mut end = col as usize;
        while start > 0 && is_word(line[Column(start - 1)].c) {
            start -= 1;
        }
        while end + 1 < num_cols && is_word(line[Column(end + 1)].c) {
            end += 1;
        }
        Some((start as u16, end as u16))
    }

    fn line_end_col(&self, row: u16) -> Option<u16> {
        let grid = self.term.grid();
        let num_cols = grid.columns();
        if (row as usize) >= grid.screen_lines() {
            return None;
        }
        let offset = grid.display_offset() as i32;
        let line = &grid[Line(row as i32 - offset)];
        let mut end = 0usize;
        for col in 0..num_cols {
            if !line[Column(col)].c.is_whitespace() {
                end = col;
            }
        }
        Some(end as u16)
    }
}
