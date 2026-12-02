use crate::theme::Rgb;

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
