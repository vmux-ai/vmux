use super::buffer::{DirtyAll, DirtyRow};
use super::cell::{
    CellFlags, ScreenBuffer, TerminalCell, TerminalColor, TerminalGrid, TerminalModes, TerminalRow,
};

#[derive(Clone, Copy)]
pub(super) struct ClearLine;

impl From<(&mut TerminalGrid, bool, u16)> for ClearLine {
    fn from((grid, alt_screen, mode): (&mut TerminalGrid, bool, u16)) -> Self {
        let cols = usize::from(grid.cols);
        let screen = if alt_screen {
            &mut grid.alternate
        } else {
            &mut grid.primary
        };
        let row = screen.cursor.row;
        let col = screen.cursor.col;
        let bg = screen.cursor.bg;
        let (left, right) = match mode {
            0 if screen.cursor.wrap_pending => return Self,
            0 => (col, cols),
            1 => (0, (col + 1).min(cols)),
            2 => (0, cols),
            _ => return Self,
        };
        if let Some(cells) = screen.rows.get_mut(row).map(|r| &mut r.cells) {
            for cell in &mut cells[left..right] {
                *cell = TerminalCell::from(bg);
            }
        }
        let _ = DirtyRow::from((grid, row));
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct ClearScreen;

impl From<(&mut TerminalGrid, bool, u16)> for ClearScreen {
    fn from((grid, alt_screen, mode): (&mut TerminalGrid, bool, u16)) -> Self {
        let cols = usize::from(grid.cols);
        let row_count = usize::from(grid.rows);
        if mode == 3 {
            grid.scrollback.clear();
            grid.display_offset = 0;
            let _ = DirtyAll::from(grid);
            return Self;
        }
        let screen = if alt_screen {
            &mut grid.alternate
        } else {
            &mut grid.primary
        };
        let row = screen.cursor.row;
        let col = screen.cursor.col;
        let bg = screen.cursor.bg;
        match mode {
            0 => {
                if let Some(cells) = screen.rows.get_mut(row).map(|r| &mut r.cells) {
                    for cell in &mut cells[col.min(cols)..cols] {
                        *cell = TerminalCell::from(bg);
                    }
                }
                for r in (row + 1)..row_count {
                    if let Some(line) = screen.rows.get_mut(r) {
                        *line = TerminalRow::from((cols, bg));
                    }
                }
            }
            1 => {
                for r in 0..row {
                    if let Some(line) = screen.rows.get_mut(r) {
                        *line = TerminalRow::from((cols, bg));
                    }
                }
                if let Some(cells) = screen.rows.get_mut(row).map(|r| &mut r.cells) {
                    let end = (col + 1).min(cols);
                    for cell in &mut cells[..end] {
                        *cell = TerminalCell::from(bg);
                    }
                }
            }
            2 => {
                for r in 0..row_count {
                    if let Some(line) = screen.rows.get_mut(r) {
                        *line = TerminalRow::from((cols, bg));
                    }
                }
            }
            _ => return Self,
        }
        let _ = DirtyAll::from(grid);
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct EraseChars;

impl From<(&mut TerminalGrid, bool, usize)> for EraseChars {
    fn from((grid, alt_screen, count): (&mut TerminalGrid, bool, usize)) -> Self {
        let cols = usize::from(grid.cols);
        let screen = if alt_screen {
            &mut grid.alternate
        } else {
            &mut grid.primary
        };
        let row = screen.cursor.row;
        let start = screen.cursor.col.min(cols);
        let end = start.saturating_add(count).min(cols);
        let bg = screen.cursor.bg;
        if let Some(cells) = screen.rows.get_mut(row).map(|r| &mut r.cells) {
            for cell in &mut cells[start..end] {
                *cell = TerminalCell::from(bg);
            }
        }
        let _ = DirtyRow::from((grid, row));
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct InsertChars;

impl From<(&mut TerminalGrid, bool, usize)> for InsertChars {
    fn from((grid, alt_screen, count): (&mut TerminalGrid, bool, usize)) -> Self {
        let cols = usize::from(grid.cols);
        let screen = if alt_screen {
            &mut grid.alternate
        } else {
            &mut grid.primary
        };
        let row = screen.cursor.row;
        let source = screen.cursor.col.min(cols);
        let count = count.min(cols - source);
        let dest = source + count;
        let moved = cols - dest;
        let bg = screen.cursor.bg;
        if let Some(cells) = screen.rows.get_mut(row).map(|r| &mut r.cells) {
            for offset in (0..moved).rev() {
                cells.swap(dest + offset, source + offset);
            }
            for cell in &mut cells[source..dest] {
                *cell = TerminalCell::from(bg);
            }
        }
        let _ = DirtyRow::from((grid, row));
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct DeleteChars;

impl From<(&mut TerminalGrid, bool, usize)> for DeleteChars {
    fn from((grid, alt_screen, count): (&mut TerminalGrid, bool, usize)) -> Self {
        let cols = usize::from(grid.cols);
        if cols == 0 {
            return Self;
        }
        let screen = if alt_screen {
            &mut grid.alternate
        } else {
            &mut grid.primary
        };
        let row = screen.cursor.row;
        let start = screen.cursor.col.min(cols - 1);
        let count = count.min(cols - start);
        let end = (start + count).min(cols);
        let moved = cols - end;
        let bg = screen.cursor.bg;
        if let Some(cells) = screen.rows.get_mut(row).map(|r| &mut r.cells) {
            for offset in 0..moved {
                cells.swap(start + offset, end + offset);
            }
            for cell in &mut cells[cols - count..cols] {
                *cell = TerminalCell::from(bg);
            }
        }
        let _ = DirtyRow::from((grid, row));
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct SwapAltScreen;

impl From<(&mut TerminalGrid, &mut TerminalModes, bool)> for SwapAltScreen {
    fn from((grid, modes, enter_alt): (&mut TerminalGrid, &mut TerminalModes, bool)) -> Self {
        if modes.alt_screen == enter_alt {
            return Self;
        }
        let cols = usize::from(grid.cols);
        let rows = usize::from(grid.rows);
        if enter_alt {
            let bg = grid.primary.cursor.bg;
            grid.alternate.cursor = grid.primary.cursor.clone();
            grid.primary.saved_cursor = grid.primary.cursor.clone();
            for row in &mut grid.alternate.rows {
                *row = TerminalRow::from((cols, bg));
            }
            grid.alternate
                .rows
                .resize_with(rows, || TerminalRow::from((cols, bg)));
            grid.alternate.kitty_keyboard_stack.clear();
        }
        modes.alt_screen = enter_alt;
        grid.display_offset = 0;
        modes.kitty_keyboard_flags = if enter_alt {
            grid.alternate
                .kitty_keyboard_stack
                .last()
                .copied()
                .unwrap_or(0)
        } else {
            grid.primary
                .kitty_keyboard_stack
                .last()
                .copied()
                .unwrap_or(0)
        };
        let _ = DirtyAll::from(grid);
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct ResetGrid;

impl From<(&mut TerminalGrid, &mut TerminalModes)> for ResetGrid {
    fn from((grid, modes): (&mut TerminalGrid, &mut TerminalModes)) -> Self {
        let cols = usize::from(grid.cols);
        let rows = usize::from(grid.rows);
        grid.primary = ScreenBuffer::from((cols, rows));
        grid.alternate = ScreenBuffer::from((cols, rows));
        grid.scrollback.clear();
        grid.display_offset = 0;
        grid.scroll_top = 0;
        grid.scroll_bottom = rows;
        grid.tab_stops = vec![false; cols];
        let mut index = 0;
        while index < cols {
            grid.tab_stops[index] = true;
            index += 8;
        }
        grid.title = None;
        grid.active_hyperlink = None;
        *modes = TerminalModes::default();
        let _ = DirtyAll::from(grid);
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct ResetCursorAttrs;

impl From<&mut ScreenBuffer> for ResetCursorAttrs {
    fn from(screen: &mut ScreenBuffer) -> Self {
        screen.cursor.fg = TerminalColor::Default;
        screen.cursor.bg = TerminalColor::Default;
        screen.cursor.underline_color = None;
        screen.cursor.flags = CellFlags::EMPTY;
        Self
    }
}
