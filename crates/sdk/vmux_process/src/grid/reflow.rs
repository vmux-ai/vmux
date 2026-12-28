use std::collections::VecDeque;
use std::mem;

use super::buffer::DirtyAll;
use super::cell::{CellFlags, TerminalCell, TerminalColor, TerminalGrid, TerminalRow};

#[derive(Clone, Copy)]
pub(crate) struct ReflowResize;

impl From<(&mut TerminalGrid, u16, u16)> for ReflowResize {
    fn from((grid, cols, rows): (&mut TerminalGrid, u16, u16)) -> Self {
        let new_cols = cols.max(1);
        let new_rows = rows.max(1);
        if grid.cols == new_cols && grid.rows == new_rows {
            return Self;
        }
        let col_count = usize::from(new_cols);
        let row_count = usize::from(new_rows);
        let _ = ReflowPrimary::from((&mut *grid, col_count, row_count));
        let _ = ResizeAlternate::from((&mut *grid, col_count, row_count));
        grid.cols = new_cols;
        grid.rows = new_rows;
        grid.scroll_top = 0;
        grid.scroll_bottom = row_count;
        grid.tab_stops = vec![false; col_count];
        let mut idx = 0;
        while idx < col_count {
            grid.tab_stops[idx] = true;
            idx += 8;
        }
        let _ = DirtyAll::from(grid);
        Self
    }
}

#[derive(Clone, Copy)]
struct ExtractLogicalLine;

impl
    From<(
        &[TerminalRow],
        &mut usize,
        usize,
        usize,
        bool,
        &mut Vec<TerminalCell>,
        &mut Option<usize>,
    )> for ExtractLogicalLine
{
    fn from(
        (
            all_rows,
            row_idx,
            cursor_global_row,
            cursor_col,
            wrap_pending,
            logical_cells,
            cursor_offset,
        ): (
            &[TerminalRow],
            &mut usize,
            usize,
            usize,
            bool,
            &mut Vec<TerminalCell>,
            &mut Option<usize>,
        ),
    ) -> Self {
        logical_cells.clear();
        *cursor_offset = None;
        while *row_idx < all_rows.len() {
            let row = &all_rows[*row_idx];
            let wrapped = row
                .cells
                .last()
                .is_some_and(|c| (c.flags & CellFlags::WRAPLINE) != CellFlags::EMPTY);
            let mut row_end = row.cells.len();
            if !wrapped {
                while row_end > 0 {
                    let cell = &row.cells[row_end - 1];
                    if cell.ch == ' '
                        && cell.flags == CellFlags::EMPTY
                        && cell.bg == TerminalColor::Default
                        && cell.hyperlink.is_none()
                    {
                        row_end -= 1;
                    } else {
                        break;
                    }
                }
            }
            if *row_idx == cursor_global_row {
                let target = if wrap_pending {
                    row.cells.len()
                } else {
                    cursor_col.min(row.cells.len())
                };
                *cursor_offset = Some(logical_cells.len() + target);
                if target > row_end {
                    row_end = target;
                }
            }
            for cell in &row.cells[..row_end] {
                if (cell.flags & CellFlags::LEADING_WIDE_CHAR_SPACER) != CellFlags::EMPTY {
                    continue;
                }
                let mut cleaned = cell.clone();
                cleaned.flags &= !CellFlags::WRAPLINE;
                logical_cells.push(cleaned);
            }
            *row_idx += 1;
            if !wrapped {
                break;
            }
        }
        Self
    }
}

#[derive(Clone, Copy)]
struct ReflowPrimary;

impl From<(&mut TerminalGrid, usize, usize)> for ReflowPrimary {
    fn from((grid, new_cols, new_rows): (&mut TerminalGrid, usize, usize)) -> Self {
        let sb_len = grid.scrollback.len();
        let cursor_global_row = sb_len + grid.primary.cursor.row;
        let cursor_col = grid.primary.cursor.col;
        let wrap_pending = grid.primary.cursor.wrap_pending;
        let mut all_rows: Vec<TerminalRow> = grid.scrollback.drain(..).collect();
        all_rows.append(&mut grid.primary.rows);
        let mut last_used = cursor_global_row.min(all_rows.len().saturating_sub(1));
        for (idx, row) in all_rows.iter().enumerate() {
            let non_blank = row.cells.iter().any(|c| {
                c.ch != ' '
                    || c.flags != CellFlags::EMPTY
                    || c.bg != TerminalColor::Default
                    || c.hyperlink.is_some()
            });
            if non_blank && idx > last_used {
                last_used = idx;
            }
        }
        all_rows.truncate(last_used + 1);
        let mut out_rows: Vec<TerminalRow> = Vec::new();
        let mut new_cursor_row = 0usize;
        let mut new_cursor_col = 0usize;
        let mut new_wrap_pending = false;
        let mut row_idx = 0usize;
        let mut logical_cells = Vec::new();
        let mut cursor_offset = None;
        while row_idx < all_rows.len() {
            let _ = ExtractLogicalLine::from((
                all_rows.as_slice(),
                &mut row_idx,
                cursor_global_row,
                cursor_col,
                wrap_pending,
                &mut logical_cells,
                &mut cursor_offset,
            ));
            let _ = WrapLogicalLine::from((
                logical_cells.as_slice(),
                new_cols,
                cursor_offset,
                &mut out_rows,
                &mut new_cursor_row,
                &mut new_cursor_col,
                &mut new_wrap_pending,
            ));
        }
        if out_rows.len() > new_rows {
            let overflow = out_rows.len() - new_rows;
            let mut visible = out_rows.split_off(overflow);
            let mut new_sb: VecDeque<TerminalRow> = out_rows.into();
            while new_sb.len() > grid.max_scrollback {
                new_sb.pop_front();
                grid.scrollback_evicted += 1;
            }
            grid.scrollback = new_sb;
            grid.primary.rows = mem::take(&mut visible);
            grid.primary.cursor.row = new_cursor_row
                .saturating_sub(overflow)
                .min(new_rows.saturating_sub(1));
        } else {
            while out_rows.len() < new_rows {
                out_rows.push(TerminalRow::from(new_cols));
            }
            grid.scrollback.clear();
            grid.primary.rows = out_rows;
            grid.primary.cursor.row = new_cursor_row.min(new_rows.saturating_sub(1));
        }
        grid.primary.cursor.col = new_cursor_col.min(new_cols.saturating_sub(1));
        grid.primary.cursor.wrap_pending = new_wrap_pending;
        grid.primary.saved_cursor.row = grid
            .primary
            .saved_cursor
            .row
            .min(new_rows.saturating_sub(1));
        grid.primary.saved_cursor.col = grid
            .primary
            .saved_cursor
            .col
            .min(new_cols.saturating_sub(1));
        grid.display_offset = grid.display_offset.min(grid.scrollback.len());
        Self
    }
}

#[derive(Clone, Copy)]
struct WrapLogicalLine;

impl
    From<(
        &[TerminalCell],
        usize,
        Option<usize>,
        &mut Vec<TerminalRow>,
        &mut usize,
        &mut usize,
        &mut bool,
    )> for WrapLogicalLine
{
    fn from(
        (cells, new_cols, cursor_offset, out_rows, out_row, out_col, out_wrap): (
            &[TerminalCell],
            usize,
            Option<usize>,
            &mut Vec<TerminalRow>,
            &mut usize,
            &mut usize,
            &mut bool,
        ),
    ) -> Self {
        if cells.is_empty() {
            if cursor_offset.is_some() {
                *out_row = out_rows.len();
                *out_col = 0;
                *out_wrap = false;
            }
            out_rows.push(TerminalRow::from(new_cols));
            return Self;
        }
        let mut current = TerminalRow::from(new_cols);
        let mut col = 0usize;
        let mut idx = 0usize;
        let mut cursor_placed = false;
        while idx < cells.len() {
            if cursor_offset == Some(idx) {
                *out_row = out_rows.len();
                *out_col = col.min(new_cols.saturating_sub(1));
                *out_wrap = false;
                cursor_placed = true;
            }
            let cell = &cells[idx];
            if (cell.flags & CellFlags::WIDE_CHAR_SPACER) != CellFlags::EMPTY {
                idx += 1;
                continue;
            }
            let is_wide = (cell.flags & CellFlags::WIDE_CHAR) != CellFlags::EMPTY;
            if is_wide && new_cols >= 2 && col + 1 >= new_cols {
                if let Some(last) = current.cells.get_mut(new_cols - 1) {
                    *last = TerminalCell::default();
                    last.flags = CellFlags::LEADING_WIDE_CHAR_SPACER | CellFlags::WRAPLINE;
                    last.width = 0;
                }
                out_rows.push(current);
                current = TerminalRow::from(new_cols);
                col = 0;
                if cursor_offset == Some(idx) {
                    *out_row = out_rows.len();
                    *out_col = 0;
                    *out_wrap = false;
                    cursor_placed = true;
                }
            } else if col >= new_cols {
                if let Some(last) = current.cells.last_mut() {
                    last.flags |= CellFlags::WRAPLINE;
                }
                out_rows.push(current);
                current = TerminalRow::from(new_cols);
                col = 0;
                if cursor_offset == Some(idx) {
                    *out_row = out_rows.len();
                    *out_col = 0;
                    *out_wrap = false;
                    cursor_placed = true;
                }
            }
            current.cells[col] = cell.clone();
            col += 1;
            if is_wide && col < new_cols {
                let spacer = cells
                    .get(idx + 1)
                    .filter(|c| (c.flags & CellFlags::WIDE_CHAR_SPACER) != CellFlags::EMPTY)
                    .cloned()
                    .unwrap_or_else(|| TerminalCell {
                        flags: CellFlags::WIDE_CHAR_SPACER,
                        width: 0,
                        ..TerminalCell::default()
                    });
                current.cells[col] = spacer;
                col += 1;
                idx += 2;
            } else {
                idx += 1;
            }
        }
        if let Some(target) = cursor_offset
            && !cursor_placed
            && target >= cells.len()
        {
            *out_row = out_rows.len();
            if col >= new_cols {
                *out_col = new_cols.saturating_sub(1);
                *out_wrap = true;
            } else {
                *out_col = col;
                *out_wrap = false;
            }
        }
        out_rows.push(current);
        Self
    }
}

#[derive(Clone, Copy)]
struct ResizeAlternate;

impl From<(&mut TerminalGrid, usize, usize)> for ResizeAlternate {
    fn from((grid, new_cols, new_rows): (&mut TerminalGrid, usize, usize)) -> Self {
        for row in &mut grid.alternate.rows {
            row.cells.resize_with(new_cols, TerminalCell::default);
            if let Some(last) = row.cells.last_mut()
                && (last.flags & CellFlags::WIDE_CHAR) != CellFlags::EMPTY
            {
                *last = TerminalCell::default();
            }
        }
        grid.alternate
            .rows
            .resize_with(new_rows, || TerminalRow::from(new_cols));
        grid.alternate.cursor.row = grid.alternate.cursor.row.min(new_rows.saturating_sub(1));
        grid.alternate.cursor.col = grid.alternate.cursor.col.min(new_cols.saturating_sub(1));
        grid.alternate.cursor.wrap_pending = false;
        grid.alternate.saved_cursor.row = grid
            .alternate
            .saved_cursor
            .row
            .min(new_rows.saturating_sub(1));
        grid.alternate.saved_cursor.col = grid
            .alternate
            .saved_cursor
            .col
            .min(new_cols.saturating_sub(1));
        Self
    }
}
