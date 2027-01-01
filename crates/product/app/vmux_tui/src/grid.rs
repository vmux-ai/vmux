#[cfg(any(feature = "runtime", test))]
use std::iter::Peekable;
#[cfg(any(feature = "runtime", test))]
use std::str::Chars;

use crate::theme::Rgb;
#[cfg(any(feature = "runtime", test))]
use crate::theme::{DisplayWidth, Palette};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TuiCell {
    pub ch: char,
    pub fg: Rgb,
    pub bg: Rgb,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub wide_continuation: bool,
}

impl From<(Rgb, Rgb)> for TuiCell {
    fn from((fg, bg): (Rgb, Rgb)) -> Self {
        Self {
            ch: ' ',
            fg,
            bg,
            bold: false,
            dim: false,
            italic: false,
            underline: false,
            wide_continuation: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct TuiGrid {
    pub cols: u16,
    pub rows: u16,
    pub cells: Vec<TuiCell>,
    pub cursor: Option<(u16, u16)>,
    pub default_fg: Rgb,
    pub default_bg: Rgb,
}

impl From<(u16, u16, Rgb, Rgb)> for TuiGrid {
    fn from((cols, rows, default_fg, default_bg): (u16, u16, Rgb, Rgb)) -> Self {
        let cols = cols.max(1);
        let rows = rows.max(1);
        let count = usize::from(cols) * usize::from(rows);
        Self {
            cols,
            rows,
            cells: vec![TuiCell::from((default_fg, default_bg)); count],
            cursor: None,
            default_fg,
            default_bg,
        }
    }
}

#[cfg(any(feature = "runtime", test))]
impl From<(&mut TuiGrid, u16, u16, Rgb, Rgb)> for AnsiApplied {
    fn from(
        (grid, cols, rows, default_fg, default_bg): (&mut TuiGrid, u16, u16, Rgb, Rgb),
    ) -> Self {
        let cols = cols.max(1);
        let rows = rows.max(1);
        grid.cols = cols;
        grid.rows = rows;
        grid.default_fg = default_fg;
        grid.default_bg = default_bg;
        let count = usize::from(cols) * usize::from(rows);
        grid.cells.clear();
        grid.cells
            .resize(count, TuiCell::from((default_fg, default_bg)));
        Self
    }
}

#[cfg(any(feature = "runtime", test))]
impl From<(&mut TuiGrid, Rgb, Rgb)> for AnsiApplied {
    fn from((grid, default_fg, default_bg): (&mut TuiGrid, Rgb, Rgb)) -> Self {
        grid.default_fg = default_fg;
        grid.default_bg = default_bg;
        grid.cells.fill(TuiCell::from((default_fg, default_bg)));
        Self
    }
}

#[cfg(any(feature = "runtime", test))]
impl From<(&mut TuiGrid, &str, Palette)> for AnsiApplied {
    fn from((grid, output, palette): (&mut TuiGrid, &str, Palette)) -> Self {
        let cursor_visible = grid.cursor.is_some();
        Self::from(AnsiCursor {
            grid,
            palette,
            pen: Pen::from((palette.fg, palette.bg)),
            col: 0,
            row: 0,
            cursor_visible,
            output,
        })
    }
}

#[cfg(any(feature = "runtime", test))]
#[derive(Clone, Copy)]
struct Pen {
    fg: Rgb,
    bg: Rgb,
    bold: bool,
    dim: bool,
    italic: bool,
    underline: bool,
    reverse: bool,
}

#[cfg(any(feature = "runtime", test))]
impl From<(Rgb, Rgb)> for Pen {
    fn from((fg, bg): (Rgb, Rgb)) -> Self {
        Self {
            fg,
            bg,
            bold: false,
            dim: false,
            italic: false,
            underline: false,
            reverse: false,
        }
    }
}

#[cfg(any(feature = "runtime", test))]
impl From<(Pen, char, bool)> for TuiCell {
    fn from((pen, ch, wide_continuation): (Pen, char, bool)) -> Self {
        let (fg, bg) = if pen.reverse {
            (pen.bg, pen.fg)
        } else {
            (pen.fg, pen.bg)
        };
        Self {
            ch,
            fg,
            bg,
            bold: pen.bold,
            dim: pen.dim,
            italic: pen.italic,
            underline: pen.underline,
            wide_continuation,
        }
    }
}

#[cfg(any(feature = "runtime", test))]
impl From<(Pen, &str, Palette)> for Pen {
    fn from((mut pen, params, palette): (Pen, &str, Palette)) -> Self {
        if params.is_empty() {
            return Self::from((palette.fg, palette.bg));
        }
        let nums: Vec<u16> = params
            .split(';')
            .map(|p| p.parse::<u16>().unwrap_or(0))
            .collect();
        let mut idx = 0usize;
        while idx < nums.len() {
            match nums[idx] {
                0 => pen = Self::from((palette.fg, palette.bg)),
                1 => pen.bold = true,
                2 => pen.dim = true,
                3 => pen.italic = true,
                4 => pen.underline = true,
                7 => pen.reverse = true,
                22 => {
                    pen.bold = false;
                    pen.dim = false;
                }
                23 => pen.italic = false,
                24 => pen.underline = false,
                27 => pen.reverse = false,
                30..=37 => pen.fg = Rgb::from((palette, (nums[idx] - 30) as u8)),
                38 | 48 => {
                    let is_fg = nums[idx] == 38;
                    let rest = &nums[idx + 1..];
                    let parsed = match rest.first().copied() {
                        Some(2) if rest.len() >= 4 => {
                            Some((Rgb(rest[1] as u8, rest[2] as u8, rest[3] as u8), 4))
                        }
                        Some(5) if rest.len() >= 2 => {
                            Some((Rgb::from((palette, rest[1] as u8)), 2))
                        }
                        _ => None,
                    };
                    if let Some((color, step)) = parsed {
                        if is_fg {
                            pen.fg = color;
                        } else {
                            pen.bg = color;
                        }
                        idx += step;
                    }
                }
                39 => pen.fg = palette.fg,
                40..=47 => pen.bg = Rgb::from((palette, (nums[idx] - 40) as u8)),
                49 => pen.bg = palette.bg,
                90..=97 => pen.fg = Rgb::from((palette, (nums[idx] - 90 + 8) as u8)),
                100..=107 => pen.bg = Rgb::from((palette, (nums[idx] - 100 + 8) as u8)),
                _ => {}
            }
            idx += 1;
        }
        pen
    }
}

#[cfg(any(feature = "runtime", test))]
struct WideCellWriter<'a> {
    grid: &'a mut TuiGrid,
    palette: Palette,
    col: u16,
    row: u16,
    ch: char,
    width: usize,
    pen: Pen,
}

#[cfg(any(feature = "runtime", test))]
impl From<WideCellWriter<'_>> for bool {
    fn from(writer: WideCellWriter<'_>) -> Self {
        let cols = usize::from(writer.grid.cols);
        let row = writer.row;
        let col = writer.col;
        if writer.width == 2 && col.saturating_add(1) >= writer.grid.cols {
            if col < writer.grid.cols
                && row < writer.grid.rows
                && let Some(cell) = writer
                    .grid
                    .cells
                    .get_mut(usize::from(row) * cols + usize::from(col))
            {
                *cell = TuiCell::from((writer.pen, ' ', false));
            }
            return false;
        }
        let next_col = col.checked_add(1);
        let after_col = if writer.width == 2 {
            next_col.and_then(|c| c.checked_add(1))
        } else {
            None
        };
        for (check_col, target_col) in [
            (Some(col), col.checked_sub(1)),
            (next_col, next_col),
            (after_col, after_col),
        ] {
            if let (Some(check), Some(target)) = (check_col, target_col)
                && check < writer.grid.cols
                && target < writer.grid.cols
                && row < writer.grid.rows
                && writer
                    .grid
                    .cells
                    .get(usize::from(row) * cols + usize::from(check))
                    .is_some_and(|cell| cell.wide_continuation)
                && let Some(cell) = writer
                    .grid
                    .cells
                    .get_mut(usize::from(row) * cols + usize::from(target))
            {
                *cell = TuiCell::from((writer.palette.fg, writer.palette.bg));
            }
        }
        if col < writer.grid.cols
            && row < writer.grid.rows
            && let Some(cell) = writer
                .grid
                .cells
                .get_mut(usize::from(row) * cols + usize::from(col))
        {
            *cell = TuiCell::from((writer.pen, writer.ch, false));
        }
        if writer.width == 2
            && let Some(next) = next_col
            && next < writer.grid.cols
            && row < writer.grid.rows
            && let Some(next_cell) = writer
                .grid
                .cells
                .get_mut(usize::from(row) * cols + usize::from(next))
        {
            *next_cell = TuiCell::from((writer.pen, ' ', true));
        }
        true
    }
}

#[cfg(any(feature = "runtime", test))]
struct AnsiCursor<'a> {
    grid: &'a mut TuiGrid,
    palette: Palette,
    pen: Pen,
    col: u16,
    row: u16,
    cursor_visible: bool,
    output: &'a str,
}

#[cfg(any(feature = "runtime", test))]
#[derive(Clone, Copy)]
pub(crate) struct AnsiApplied;

#[cfg(any(feature = "runtime", test))]
impl From<AnsiCursor<'_>> for AnsiApplied {
    fn from(mut cursor: AnsiCursor<'_>) -> Self {
        let mut chars = cursor.output.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\x1b' {
                let Some((params, cmd)) = AnsiEscape::from(&mut chars).0 else {
                    continue;
                };
                if let Some(priv_params) = params.strip_prefix('?') {
                    match (priv_params, cmd) {
                        ("25", 'h') => cursor.cursor_visible = true,
                        ("25", 'l') => cursor.cursor_visible = false,
                        _ => {}
                    }
                    continue;
                }
                match cmd {
                    'H' | 'f' => {
                        let mut parts = params.split(';');
                        let r = parts
                            .next()
                            .and_then(|v| v.parse::<u16>().ok())
                            .unwrap_or(1)
                            .saturating_sub(1);
                        let c = parts
                            .next()
                            .and_then(|v| v.parse::<u16>().ok())
                            .unwrap_or(1)
                            .saturating_sub(1);
                        cursor.row = r.min(cursor.grid.rows.saturating_sub(1));
                        cursor.col = c.min(cursor.grid.cols.saturating_sub(1));
                    }
                    'J' => {
                        let mode = params.parse::<u16>().unwrap_or(0);
                        if mode == 2 || mode == 3 {
                            let _ = Self::from((
                                &mut *cursor.grid,
                                cursor.palette.fg,
                                cursor.palette.bg,
                            ));
                        }
                    }
                    'K' => {
                        let mode = params.parse::<u16>().unwrap_or(0);
                        let (start, end) = match mode {
                            1 => (0, cursor.col.saturating_add(1).min(cursor.grid.cols)),
                            2 => (0, cursor.grid.cols),
                            _ => (cursor.col, cursor.grid.cols),
                        };
                        let cols = usize::from(cursor.grid.cols);
                        let row_off = usize::from(cursor.row) * cols;
                        if cursor.row < cursor.grid.rows {
                            for c in start..end {
                                if let Some(cell) =
                                    cursor.grid.cells.get_mut(row_off + usize::from(c))
                                {
                                    *cell = TuiCell::from((cursor.palette.fg, cursor.palette.bg));
                                }
                            }
                        }
                    }
                    'm' => cursor.pen = Pen::from((cursor.pen, params.as_str(), cursor.palette)),
                    _ => {}
                }
                continue;
            }
            if ch == '\r' {
                cursor.col = 0;
                continue;
            }
            if ch == '\n' {
                cursor.row = (cursor.row + 1).min(cursor.grid.rows.saturating_sub(1));
                continue;
            }
            let width = DisplayWidth::from(ch).0;
            if width == 0 {
                continue;
            }
            let wrote = bool::from(WideCellWriter {
                grid: cursor.grid,
                palette: cursor.palette,
                col: cursor.col,
                row: cursor.row,
                ch,
                width,
                pen: cursor.pen,
            });
            cursor.col = cursor
                .col
                .saturating_add(if wrote { width as u16 } else { 1 });
        }
        cursor.grid.cursor = cursor.cursor_visible.then_some((
            cursor.col.min(cursor.grid.cols.saturating_sub(1)),
            cursor.row.min(cursor.grid.rows.saturating_sub(1)),
        ));
        Self
    }
}

#[cfg(any(feature = "runtime", test))]
struct AnsiEscape(Option<(String, char)>);

#[cfg(any(feature = "runtime", test))]
impl From<&mut Peekable<Chars<'_>>> for AnsiEscape {
    fn from(chars: &mut Peekable<Chars<'_>>) -> Self {
        match chars.peek().copied() {
            Some('[') => {
                chars.next();
                let mut params = String::new();
                for next in chars.by_ref() {
                    if ('\x40'..='\x7e').contains(&next) {
                        return Self(Some((params, next)));
                    }
                    params.push(next);
                }
                Self(None)
            }
            Some(']') => {
                chars.next();
                while let Some(next) = chars.next() {
                    if next == '\x07' {
                        break;
                    }
                    if next == '\x1b' && chars.peek() == Some(&'\\') {
                        chars.next();
                        break;
                    }
                }
                Self(None)
            }
            _ => Self(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{Theme, ThemePreset};

    #[test]
    fn grid_applies_ansi_cursor_positions_truecolor_and_cursor_visibility() {
        let palette = Theme::from((ThemePreset::CatppuccinMocha, true)).palette;
        let mut grid = TuiGrid::from((20, 4, palette.fg, palette.bg));
        let frame = "\x1b[?25l\x1b[2J\x1b[1;3H\x1b[1;38;2;10;20;30;48;2;40;50;60mHi\x1b[0m\x1b[2;5H\x1b[?25h";
        let _ = AnsiApplied::from((&mut grid, frame, palette));
        let h = &grid.cells[2];
        assert_eq!(h.ch, 'H');
        assert!(h.bold);
        assert_eq!(h.fg, Rgb(10, 20, 30));
        assert_eq!(h.bg, Rgb(40, 50, 60));
        let i = &grid.cells[3];
        assert_eq!(i.ch, 'i');
        assert_eq!(grid.cursor, Some((4, 1)));
    }
}
