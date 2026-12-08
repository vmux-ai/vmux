use std::iter::Peekable;
use std::str::Chars;

use crate::theme::{Palette, Rgb, Theme};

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

impl TuiCell {
    pub const fn blank(fg: Rgb, bg: Rgb) -> Self {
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

impl TuiGrid {
    pub fn new(cols: u16, rows: u16, default_fg: Rgb, default_bg: Rgb) -> Self {
        let cols = cols.max(1);
        let rows = rows.max(1);
        let count = usize::from(cols) * usize::from(rows);
        Self {
            cols,
            rows,
            cells: vec![TuiCell::blank(default_fg, default_bg); count],
            cursor: None,
            default_fg,
            default_bg,
        }
    }

    pub fn resize(&mut self, cols: u16, rows: u16, default_fg: Rgb, default_bg: Rgb) {
        let cols = cols.max(1);
        let rows = rows.max(1);
        self.cols = cols;
        self.rows = rows;
        self.default_fg = default_fg;
        self.default_bg = default_bg;
        let count = usize::from(cols) * usize::from(rows);
        self.cells.clear();
        self.cells
            .resize(count, TuiCell::blank(default_fg, default_bg));
    }

    pub fn clear(&mut self, default_fg: Rgb, default_bg: Rgb) {
        self.default_fg = default_fg;
        self.default_bg = default_bg;
        self.cells.fill(TuiCell::blank(default_fg, default_bg));
    }

    pub fn cell(&self, col: u16, row: u16) -> Option<&TuiCell> {
        if col >= self.cols || row >= self.rows {
            return None;
        }
        self.cells
            .get(usize::from(row) * usize::from(self.cols) + usize::from(col))
    }

    pub fn cell_mut(&mut self, col: u16, row: u16) -> Option<&mut TuiCell> {
        if col >= self.cols || row >= self.rows {
            return None;
        }
        let cols = usize::from(self.cols);
        self.cells
            .get_mut(usize::from(row) * cols + usize::from(col))
    }

    pub fn apply_ansi(&mut self, output: &str, palette: Palette) {
        let cursor_visible = self.cursor.is_some();
        let mut cursor = AnsiCursor {
            grid: self,
            palette,
            pen: Pen::reset(palette.fg, palette.bg),
            col: 0,
            row: 0,
            cursor_visible,
        };
        cursor.apply(output);
    }
}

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

impl Pen {
    fn reset(fg: Rgb, bg: Rgb) -> Self {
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

    fn cell(self, ch: char, wide_continuation: bool) -> TuiCell {
        let (fg, bg) = if self.reverse {
            (self.bg, self.fg)
        } else {
            (self.fg, self.bg)
        };
        TuiCell {
            ch,
            fg,
            bg,
            bold: self.bold,
            dim: self.dim,
            italic: self.italic,
            underline: self.underline,
            wide_continuation,
        }
    }

    fn apply_sgr(&mut self, params: &str, palette: Palette) {
        if params.is_empty() {
            *self = Self::reset(palette.fg, palette.bg);
            return;
        }
        let nums: Vec<u16> = params
            .split(';')
            .map(|p| p.parse::<u16>().unwrap_or(0))
            .collect();
        let mut idx = 0usize;
        while idx < nums.len() {
            match nums[idx] {
                0 => *self = Self::reset(palette.fg, palette.bg),
                1 => self.bold = true,
                2 => self.dim = true,
                3 => self.italic = true,
                4 => self.underline = true,
                7 => self.reverse = true,
                22 => {
                    self.bold = false;
                    self.dim = false;
                }
                23 => self.italic = false,
                24 => self.underline = false,
                27 => self.reverse = false,
                30..=37 => self.fg = palette.ansi((nums[idx] - 30) as u8),
                38 => {
                    if let Some((color, step)) =
                        Self::parse_extended_color(&nums[idx + 1..], palette)
                    {
                        self.fg = color;
                        idx += step;
                    }
                }
                39 => self.fg = palette.fg,
                40..=47 => self.bg = palette.ansi((nums[idx] - 40) as u8),
                48 => {
                    if let Some((color, step)) =
                        Self::parse_extended_color(&nums[idx + 1..], palette)
                    {
                        self.bg = color;
                        idx += step;
                    }
                }
                49 => self.bg = palette.bg,
                90..=97 => self.fg = palette.ansi((nums[idx] - 90 + 8) as u8),
                100..=107 => self.bg = palette.ansi((nums[idx] - 100 + 8) as u8),
                _ => {}
            }
            idx += 1;
        }
    }

    fn parse_extended_color(rest: &[u16], palette: Palette) -> Option<(Rgb, usize)> {
        match rest.first().copied()? {
            2 if rest.len() >= 4 => Some((Rgb(rest[1] as u8, rest[2] as u8, rest[3] as u8), 4)),
            5 if rest.len() >= 2 => Some((palette.ansi(rest[1] as u8), 2)),
            _ => None,
        }
    }
}

struct AnsiCursor<'a> {
    grid: &'a mut TuiGrid,
    palette: Palette,
    pen: Pen,
    col: u16,
    row: u16,
    cursor_visible: bool,
}

impl AnsiCursor<'_> {
    fn apply(&mut self, output: &str) {
        let mut chars = output.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\x1b' {
                if let Some((params, cmd)) = AnsiEscape::consume(&mut chars) {
                    self.apply_csi(&params, cmd);
                }
                continue;
            }
            if ch == '\r' {
                self.col = 0;
                continue;
            }
            if ch == '\n' {
                self.row = (self.row + 1).min(self.grid.rows.saturating_sub(1));
                continue;
            }
            let width = Theme::char_width(ch);
            if width == 0 {
                continue;
            }
            if width == 2 && self.col.saturating_add(1) >= self.grid.cols {
                if let Some(cell) = self.grid.cell_mut(self.col, self.row) {
                    *cell = self.pen.cell(' ', false);
                }
                self.col = self.col.saturating_add(1);
                continue;
            }
            let erase_left = self
                .grid
                .cell(self.col, self.row)
                .is_some_and(|cell| cell.wide_continuation);
            if erase_left
                && self.col > 0
                && let Some(prev) = self.grid.cell_mut(self.col - 1, self.row)
            {
                *prev = TuiCell::blank(self.palette.fg, self.palette.bg);
            }
            let erase_right = self
                .col
                .checked_add(1)
                .and_then(|c| self.grid.cell(c, self.row))
                .is_some_and(|cell| cell.wide_continuation);
            if erase_right
                && let Some(next_col) = self.col.checked_add(1)
                && let Some(next) = self.grid.cell_mut(next_col, self.row)
            {
                *next = TuiCell::blank(self.palette.fg, self.palette.bg);
            }
            if let Some(cell) = self.grid.cell_mut(self.col, self.row) {
                *cell = self.pen.cell(ch, false);
            }
            if width == 2
                && let Some(next_col) = self.col.checked_add(1)
            {
                if let Some(after_col) = next_col.checked_add(1)
                    && self
                        .grid
                        .cell(after_col, self.row)
                        .is_some_and(|cell| cell.wide_continuation)
                    && let Some(after) = self.grid.cell_mut(after_col, self.row)
                {
                    *after = TuiCell::blank(self.palette.fg, self.palette.bg);
                }
                if let Some(next_cell) = self.grid.cell_mut(next_col, self.row) {
                    *next_cell = self.pen.cell(' ', true);
                }
            }
            self.col = self.col.saturating_add(width as u16);
        }
        self.grid.cursor = self.cursor_visible.then_some((
            self.col.min(self.grid.cols.saturating_sub(1)),
            self.row.min(self.grid.rows.saturating_sub(1)),
        ));
    }

    fn apply_csi(&mut self, params: &str, cmd: char) {
        if let Some(priv_params) = params.strip_prefix('?') {
            match (priv_params, cmd) {
                ("25", 'h') => self.cursor_visible = true,
                ("25", 'l') => self.cursor_visible = false,
                _ => {}
            }
            return;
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
                self.row = r.min(self.grid.rows.saturating_sub(1));
                self.col = c.min(self.grid.cols.saturating_sub(1));
            }
            'J' => {
                let mode = params.parse::<u16>().unwrap_or(0);
                if mode == 2 || mode == 3 {
                    self.grid.clear(self.palette.fg, self.palette.bg);
                }
            }
            'K' => {
                let mode = params.parse::<u16>().unwrap_or(0);
                let (start, end) = match mode {
                    1 => (0, self.col.saturating_add(1).min(self.grid.cols)),
                    2 => (0, self.grid.cols),
                    _ => (self.col, self.grid.cols),
                };
                for c in start..end {
                    if let Some(cell) = self.grid.cell_mut(c, self.row) {
                        *cell = TuiCell::blank(self.palette.fg, self.palette.bg);
                    }
                }
            }
            'm' => self.pen.apply_sgr(params, self.palette),
            _ => {}
        }
    }
}

#[derive(Clone, Copy)]
struct AnsiEscape(#[allow(dead_code)] char);

impl AnsiEscape {
    fn consume(chars: &mut Peekable<Chars<'_>>) -> Option<(String, char)> {
        match chars.peek().copied() {
            Some('[') => {
                chars.next();
                let mut params = String::new();
                for next in chars.by_ref() {
                    if ('\x40'..='\x7e').contains(&next) {
                        return Some((params, next));
                    }
                    params.push(next);
                }
                None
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
                None
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{Theme, ThemePreset};

    #[test]
    fn grid_applies_ansi_cursor_positions_truecolor_and_cursor_visibility() {
        let palette = Theme::new(ThemePreset::CatppuccinMocha, true).palette();
        let mut grid = TuiGrid::new(20, 4, palette.fg, palette.bg);
        let frame = "\x1b[?25l\x1b[2J\x1b[1;3H\x1b[1;38;2;10;20;30;48;2;40;50;60mHi\x1b[0m\x1b[2;5H\x1b[?25h";
        grid.apply_ansi(frame, palette);
        let h = grid.cell(2, 0).unwrap();
        assert_eq!(h.ch, 'H');
        assert!(h.bold);
        assert_eq!(h.fg, Rgb(10, 20, 30));
        assert_eq!(h.bg, Rgb(40, 50, 60));
        let i = grid.cell(3, 0).unwrap();
        assert_eq!(i.ch, 'i');
        assert_eq!(grid.cursor, Some((4, 1)));
    }
}
