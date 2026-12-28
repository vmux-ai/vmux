use unicode_width::UnicodeWidthChar;

use super::cell::{CellFlags, TerminalGrid, TerminalModes, TerminalRow};
use super::osc::ExtendHyperlink;

#[derive(Clone, Copy)]
pub(super) struct DirtyRow;

impl From<(&mut TerminalGrid, usize)> for DirtyRow {
    fn from((grid, row): (&mut TerminalGrid, usize)) -> Self {
        let word = row / 64;
        if let Some(slot) = grid.dirty_lines.get_mut(word) {
            *slot |= 1u64 << (row % 64);
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct DirtyAll;

impl From<&mut TerminalGrid> for DirtyAll {
    fn from(grid: &mut TerminalGrid) -> Self {
        let row_count = usize::from(grid.rows);
        let words = row_count.div_ceil(64);
        if grid.dirty_lines.len() != words {
            grid.dirty_lines.resize(words, 0);
        }
        for row in 0..row_count {
            grid.dirty_lines[row / 64] |= 1u64 << (row % 64);
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct ClearWidePartner;

impl From<(&mut Vec<TerminalRow>, usize, usize, usize)> for ClearWidePartner {
    fn from((rows, row_idx, col_idx, cols): (&mut Vec<TerminalRow>, usize, usize, usize)) -> Self {
        let flags = match rows.get(row_idx).and_then(|r| r.cells.get(col_idx)) {
            Some(cell) => cell.flags,
            None => return Self,
        };
        let wide_mask = CellFlags::WIDE_CHAR | CellFlags::WIDE_CHAR_SPACER;
        if (flags & wide_mask) == CellFlags::EMPTY {
            return Self;
        }
        if (flags & CellFlags::WIDE_CHAR) != CellFlags::EMPTY {
            if col_idx + 1 < cols
                && let Some(next) = rows
                    .get_mut(row_idx)
                    .and_then(|r| r.cells.get_mut(col_idx + 1))
            {
                next.flags &= !CellFlags::WIDE_CHAR_SPACER;
                next.width = 1;
            }
        } else if col_idx > 0
            && let Some(prev) = rows
                .get_mut(row_idx)
                .and_then(|r| r.cells.get_mut(col_idx - 1))
        {
            prev.ch = ' ';
            prev.flags &= !CellFlags::WIDE_CHAR;
            prev.width = 1;
            prev.zerowidth = None;
            prev.hyperlink = None;
        }
        if col_idx <= 1
            && row_idx > 0
            && cols > 0
            && let Some(last) = rows
                .get_mut(row_idx - 1)
                .and_then(|r| r.cells.get_mut(cols - 1))
        {
            last.flags &= !CellFlags::LEADING_WIDE_CHAR_SPACER;
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct WriteCell;

impl From<(&mut TerminalGrid, bool, char, CellFlags, u8)> for WriteCell {
    fn from(
        (grid, alt_screen, ch, extra_flags, width): (&mut TerminalGrid, bool, char, CellFlags, u8),
    ) -> Self {
        let cols = usize::from(grid.cols);
        let active_link = grid
            .active_hyperlink
            .as_ref()
            .map(|link| link.url.clone().into_boxed_str());
        let screen = if alt_screen {
            &mut grid.alternate
        } else {
            &mut grid.primary
        };
        let row_idx = screen.cursor.row;
        let col_idx = screen.cursor.col;
        let fg = screen.cursor.fg;
        let bg = screen.cursor.bg;
        let underline_color = screen.cursor.underline_color;
        let flags = screen.cursor.flags | extra_flags;
        let _ = ClearWidePartner::from((&mut screen.rows, row_idx, col_idx, cols));
        if let Some(cell) = screen
            .rows
            .get_mut(row_idx)
            .and_then(|row| row.cells.get_mut(col_idx))
        {
            cell.ch = ch;
            cell.fg = fg;
            cell.bg = bg;
            cell.underline_color = underline_color;
            cell.flags = flags;
            cell.width = width;
            cell.zerowidth = None;
            cell.hyperlink = active_link;
        }
        let _ = DirtyRow::from((&mut *grid, row_idx));
        if width > 0 {
            let _ = ExtendHyperlink::from((grid, alt_screen, row_idx, col_idx, width));
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct ScrollUp;

impl From<(&mut TerminalGrid, bool, usize, usize)> for ScrollUp {
    fn from((grid, alt_screen, origin, lines): (&mut TerminalGrid, bool, usize, usize)) -> Self {
        let cols = usize::from(grid.cols);
        let region_end = grid.scroll_bottom.min(usize::from(grid.rows));
        if origin >= region_end || lines == 0 {
            return Self;
        }
        let region_len = region_end - origin;
        let count = lines.min(region_len);
        let max_scrollback = grid.max_scrollback;
        if !alt_screen && origin == 0 && max_scrollback > 0 {
            for idx in 0..count {
                if let Some(row) = grid.primary.rows.get(idx) {
                    grid.scrollback.push_back(row.clone());
                    while grid.scrollback.len() > max_scrollback {
                        grid.scrollback.pop_front();
                        grid.scrollback_evicted += 1;
                    }
                }
            }
            if grid.display_offset > 0 {
                grid.display_offset = grid
                    .display_offset
                    .saturating_add(count)
                    .min(grid.scrollback.len());
            }
        }
        let screen = if alt_screen {
            &mut grid.alternate
        } else {
            &mut grid.primary
        };
        let bg = screen.cursor.bg;
        let slice = &mut screen.rows[origin..region_end];
        slice.rotate_left(count);
        for row in &mut slice[region_len - count..] {
            *row = TerminalRow::from((cols, bg));
        }
        let _ = DirtyAll::from(grid);
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct ScrollDown;

impl From<(&mut TerminalGrid, bool, usize, usize)> for ScrollDown {
    fn from((grid, alt_screen, origin, lines): (&mut TerminalGrid, bool, usize, usize)) -> Self {
        let cols = usize::from(grid.cols);
        let region_end = grid.scroll_bottom.min(usize::from(grid.rows));
        if origin >= region_end || lines == 0 {
            return Self;
        }
        let region_len = region_end - origin;
        let count = lines.min(region_len);
        let screen = if alt_screen {
            &mut grid.alternate
        } else {
            &mut grid.primary
        };
        let bg = screen.cursor.bg;
        let slice = &mut screen.rows[origin..region_end];
        slice.rotate_right(count);
        for row in &mut slice[..count] {
            *row = TerminalRow::from((cols, bg));
        }
        let _ = DirtyAll::from(grid);
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct LineFeed;

impl From<(&mut TerminalGrid, bool)> for LineFeed {
    fn from((grid, alt_screen): (&mut TerminalGrid, bool)) -> Self {
        let rows = usize::from(grid.rows);
        let scroll_top = grid.scroll_top;
        let scroll_bottom = grid.scroll_bottom;
        let cursor_row = if alt_screen {
            grid.alternate.cursor.row
        } else {
            grid.primary.cursor.row
        };
        let next = cursor_row + 1;
        if next == scroll_bottom {
            let _ = ScrollUp::from((grid, alt_screen, scroll_top, 1));
        } else if next < rows {
            let screen = if alt_screen {
                &mut grid.alternate
            } else {
                &mut grid.primary
            };
            screen.cursor.row = next;
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct ReverseIndex;

impl From<(&mut TerminalGrid, bool)> for ReverseIndex {
    fn from((grid, alt_screen): (&mut TerminalGrid, bool)) -> Self {
        let scroll_top = grid.scroll_top;
        let cursor_row = if alt_screen {
            grid.alternate.cursor.row
        } else {
            grid.primary.cursor.row
        };
        if cursor_row == scroll_top {
            let _ = ScrollDown::from((grid, alt_screen, scroll_top, 1));
        } else {
            let screen = if alt_screen {
                &mut grid.alternate
            } else {
                &mut grid.primary
            };
            screen.cursor.row = cursor_row.saturating_sub(1);
        }
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct WrapLine;

impl From<(&mut TerminalGrid, bool, bool)> for WrapLine {
    fn from((grid, alt_screen, autowrap): (&mut TerminalGrid, bool, bool)) -> Self {
        if !autowrap {
            return Self;
        }
        let scroll_bottom = grid.scroll_bottom;
        let row_idx = {
            let screen = if alt_screen {
                &mut grid.alternate
            } else {
                &mut grid.primary
            };
            let row = screen.cursor.row;
            let col = screen.cursor.col;
            if let Some(cell) = screen.rows.get_mut(row).and_then(|r| r.cells.get_mut(col)) {
                cell.flags |= CellFlags::WRAPLINE;
            }
            row
        };
        if row_idx + 1 >= scroll_bottom {
            let _ = LineFeed::from((&mut *grid, alt_screen));
        } else {
            let screen = if alt_screen {
                &mut grid.alternate
            } else {
                &mut grid.primary
            };
            screen.cursor.row += 1;
        }
        let screen = if alt_screen {
            &mut grid.alternate
        } else {
            &mut grid.primary
        };
        screen.cursor.col = 0;
        screen.cursor.wrap_pending = false;
        let _ = DirtyRow::from((grid, row_idx));
        Self
    }
}

#[derive(Clone, Copy)]
struct AppendZeroWidth;

impl From<(&mut TerminalGrid, bool, char)> for AppendZeroWidth {
    fn from((grid, alt, ch): (&mut TerminalGrid, bool, char)) -> Self {
        let screen = if alt {
            &mut grid.alternate
        } else {
            &mut grid.primary
        };
        let row = screen.cursor.row;
        let mut col = screen.cursor.col;
        if !screen.cursor.wrap_pending {
            col = col.saturating_sub(1);
        }
        if let Some(cell) = screen.rows.get(row).and_then(|r| r.cells.get(col))
            && (cell.flags & CellFlags::WIDE_CHAR_SPACER) != CellFlags::EMPTY
        {
            col = col.saturating_sub(1);
        }
        if let Some(cell) = screen.rows.get_mut(row).and_then(|r| r.cells.get_mut(col)) {
            cell.zerowidth.get_or_insert_with(Vec::new).push(ch);
        }
        let _ = DirtyRow::from((grid, row));
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct PrintChar;

impl From<(&mut TerminalGrid, &TerminalModes, char)> for PrintChar {
    fn from((grid, modes, ch): (&mut TerminalGrid, &TerminalModes, char)) -> Self {
        let Some(width) = UnicodeWidthChar::width(ch) else {
            return Self;
        };
        let alt = modes.alt_screen;
        if width == 0 {
            let _ = AppendZeroWidth::from((grid, alt, ch));
            return Self;
        }
        let cols = usize::from(grid.cols);
        let wrap_pending = if alt {
            grid.alternate.cursor.wrap_pending
        } else {
            grid.primary.cursor.wrap_pending
        };
        if wrap_pending {
            let _ = WrapLine::from((&mut *grid, alt, modes.autowrap));
        }
        let cur_col = if alt {
            grid.alternate.cursor.col
        } else {
            grid.primary.cursor.col
        };
        if modes.insert && cur_col + width < cols {
            let screen = if alt {
                &mut grid.alternate
            } else {
                &mut grid.primary
            };
            let row = screen.cursor.row;
            if let Some(cells) = screen.rows.get_mut(row).map(|r| &mut r.cells) {
                for c in (cur_col..(cols - width)).rev() {
                    cells.swap(c + width, c);
                }
            }
        }
        if width == 1 {
            let _ = WriteCell::from((&mut *grid, alt, ch, CellFlags::EMPTY, 1));
        } else {
            if cur_col + 1 >= cols {
                if modes.autowrap {
                    let _ = WriteCell::from((
                        &mut *grid,
                        alt,
                        ' ',
                        CellFlags::LEADING_WIDE_CHAR_SPACER,
                        0,
                    ));
                    let _ = WrapLine::from((&mut *grid, alt, true));
                } else {
                    let screen = if alt {
                        &mut grid.alternate
                    } else {
                        &mut grid.primary
                    };
                    screen.cursor.wrap_pending = true;
                    return Self;
                }
            }
            let _ = WriteCell::from((&mut *grid, alt, ch, CellFlags::WIDE_CHAR, 2));
            let screen = if alt {
                &mut grid.alternate
            } else {
                &mut grid.primary
            };
            screen.cursor.col += 1;
            let _ = WriteCell::from((&mut *grid, alt, ' ', CellFlags::WIDE_CHAR_SPACER, 0));
        }
        let screen = if alt {
            &mut grid.alternate
        } else {
            &mut grid.primary
        };
        if screen.cursor.col + 1 < cols {
            screen.cursor.col += 1;
        } else {
            screen.cursor.wrap_pending = true;
        }
        Self
    }
}
