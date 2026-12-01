use crate::grid::{TuiCell, TuiGrid};
use crate::theme::{Palette, Rgb, Theme};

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

    fn effective_colors(self) -> (Rgb, Rgb) {
        if self.reverse {
            (self.bg, self.fg)
        } else {
            (self.fg, self.bg)
        }
    }
}

impl TuiGrid {
    pub fn apply_ansi(&mut self, output: &str, palette: Palette) {
        let mut pen = Pen::reset(palette.fg, palette.bg);
        let mut col = 0u16;
        let mut row = 0u16;
        let mut cursor_visible = self.cursor.is_some();
        let mut chars = output.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '\x1b' {
                match chars.peek().copied() {
                    Some('[') => {
                        chars.next();
                        let mut params = String::new();
                        let mut final_byte = None;
                        for next in chars.by_ref() {
                            if ('\x40'..='\x7e').contains(&next) {
                                final_byte = Some(next);
                                break;
                            }
                            params.push(next);
                        }
                        if let Some(cmd) = final_byte {
                            self.apply_csi(
                                &params,
                                cmd,
                                palette,
                                &mut pen,
                                &mut col,
                                &mut row,
                                &mut cursor_visible,
                            );
                        }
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
                    }
                    _ => {}
                }
                continue;
            }
            if ch == '\r' {
                col = 0;
                continue;
            }
            if ch == '\n' {
                row = (row + 1).min(self.rows.saturating_sub(1));
                continue;
            }
            let width = Theme::char_width(ch);
            if width == 0 {
                continue;
            }
            let (fg, bg) = pen.effective_colors();
            if let Some(cell) = self.cell_mut(col, row) {
                *cell = TuiCell {
                    ch,
                    fg,
                    bg,
                    bold: pen.bold,
                    dim: pen.dim,
                    italic: pen.italic,
                    underline: pen.underline,
                    wide_continuation: false,
                };
            }
            if width == 2
                && let Some(next_cell) = self.cell_mut(col + 1, row)
            {
                *next_cell = TuiCell {
                    ch: ' ',
                    fg,
                    bg,
                    bold: pen.bold,
                    dim: pen.dim,
                    italic: pen.italic,
                    underline: pen.underline,
                    wide_continuation: true,
                };
            }
            col = col.saturating_add(width as u16);
        }
        self.cursor = cursor_visible.then_some((
            col.min(self.cols.saturating_sub(1)),
            row.min(self.rows.saturating_sub(1)),
        ));
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_csi(
        &mut self,
        params: &str,
        cmd: char,
        palette: Palette,
        pen: &mut Pen,
        col: &mut u16,
        row: &mut u16,
        cursor_visible: &mut bool,
    ) {
        if let Some(priv_params) = params.strip_prefix('?') {
            match (priv_params, cmd) {
                ("25", 'h') => *cursor_visible = true,
                ("25", 'l') => *cursor_visible = false,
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
                *row = r.min(self.rows.saturating_sub(1));
                *col = c.min(self.cols.saturating_sub(1));
            }
            'J' => {
                let mode = params.parse::<u16>().unwrap_or(0);
                if mode == 2 || mode == 3 {
                    self.clear(palette.fg, palette.bg);
                }
            }
            'K' => {
                let mode = params.parse::<u16>().unwrap_or(0);
                let (start, end) = match mode {
                    1 => (0, (*col + 1).min(self.cols)),
                    2 => (0, self.cols),
                    _ => (*col, self.cols),
                };
                for c in start..end {
                    if let Some(cell) = self.cell_mut(c, *row) {
                        *cell = TuiCell::blank(palette.fg, palette.bg);
                    }
                }
            }
            'm' => Self::apply_sgr(params, palette, pen),
            _ => {}
        }
    }

    fn apply_sgr(params: &str, palette: Palette, pen: &mut Pen) {
        if params.is_empty() {
            *pen = Pen::reset(palette.fg, palette.bg);
            return;
        }
        let nums: Vec<u16> = params
            .split(';')
            .map(|p| p.parse::<u16>().unwrap_or(0))
            .collect();
        let mut idx = 0usize;
        while idx < nums.len() {
            match nums[idx] {
                0 => *pen = Pen::reset(palette.fg, palette.bg),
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
                30..=37 => pen.fg = palette.ansi((nums[idx] - 30) as u8),
                38 => {
                    if let Some((color, step)) =
                        Self::parse_extended_color(&nums[idx + 1..], palette)
                    {
                        pen.fg = color;
                        idx += step;
                    }
                }
                39 => pen.fg = palette.fg,
                40..=47 => pen.bg = palette.ansi((nums[idx] - 40) as u8),
                48 => {
                    if let Some((color, step)) =
                        Self::parse_extended_color(&nums[idx + 1..], palette)
                    {
                        pen.bg = color;
                        idx += step;
                    }
                }
                49 => pen.bg = palette.bg,
                90..=97 => pen.fg = palette.ansi((nums[idx] - 90 + 8) as u8),
                100..=107 => pen.bg = palette.ansi((nums[idx] - 100 + 8) as u8),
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
