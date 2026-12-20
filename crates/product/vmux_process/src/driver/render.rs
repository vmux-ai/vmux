use alacritty_terminal::{
    event::EventListener as TermEventListener,
    grid::Dimensions,
    index::{Column, Line},
    term::{Term, cell::Flags as CellFlags},
    vte::ansi::{Color, NamedColor},
};
use vmux_ecs::event::{
    FLAG_BOLD, FLAG_DIM, FLAG_INVERSE, FLAG_ITALIC, FLAG_STRIKETHROUGH, FLAG_UNDERLINE, TermColor,
    TermLine, TermSpan,
};

pub(crate) struct TermRow;

impl TermRow {
    pub(crate) fn hash<T: TermEventListener>(term: &Term<T>, row_idx: usize, offset: i32) -> u64 {
        let mut hash = 0xcbf29ce484222325;
        let grid = term.grid();
        let num_cols = grid.columns();
        let row = &grid[Line(row_idx as i32 - offset)];
        for col_idx in 0..num_cols {
            let cell = &row[Column(col_idx)];
            Self::mix_hash(&mut hash, cell.c as u32 as u64);
            Self::mix_color(&mut hash, &cell.fg);
            Self::mix_color(&mut hash, &cell.bg);
            Self::mix_hash(&mut hash, cell.flags.bits() as u64);
        }
        hash
    }

    pub(crate) fn line<T: TermEventListener>(
        term: &Term<T>,
        row_idx: usize,
        offset: i32,
        preserve_indexed: bool,
    ) -> TermLine {
        let grid = term.grid();
        let num_cols = grid.columns();
        let row = &grid[Line(row_idx as i32 - offset)];
        let (mut spans, mut text) = (Vec::new(), String::new());
        let (mut cur_fg, mut cur_bg, mut cur_flags) =
            (TermColor::Default, TermColor::Default, 0u16);
        let (mut span_col_start, mut span_grid_cols) = (0u16, 0u16);

        for col_idx in 0..num_cols {
            let cell = &row[Column(col_idx)];
            if cell.flags.contains(CellFlags::WIDE_CHAR_SPACER) {
                span_grid_cols += 1;
                continue;
            }
            let fg = Self::color_to_term_color(&cell.fg, preserve_indexed);
            let bg = Self::color_to_term_color(&cell.bg, preserve_indexed);
            let flags = Self::cell_flags_to_u16(cell.flags);
            if fg != cur_fg || bg != cur_bg || flags != cur_flags {
                if !text.is_empty() {
                    spans.push(TermSpan {
                        text: std::mem::take(&mut text),
                        fg: cur_fg,
                        bg: cur_bg,
                        flags: cur_flags,
                        col: span_col_start,
                        grid_cols: span_grid_cols,
                    });
                    span_col_start = col_idx as u16;
                    span_grid_cols = 0;
                }
                cur_fg = fg;
                cur_bg = bg;
                cur_flags = flags;
            }
            text.push(cell.c);
            span_grid_cols += 1;
        }
        if !text.is_empty() {
            spans.push(TermSpan {
                text,
                fg: cur_fg,
                bg: cur_bg,
                flags: cur_flags,
                col: span_col_start,
                grid_cols: span_grid_cols,
            });
        }
        TermLine {
            spans,
            links: Vec::new(),
        }
    }

    fn mix_hash(hash: &mut u64, value: u64) {
        *hash ^= value;
        *hash = hash.wrapping_mul(0x100000001b3);
    }

    fn mix_color(hash: &mut u64, color: &Color) {
        match color {
            Color::Named(color) => {
                Self::mix_hash(hash, 0);
                Self::mix_hash(hash, *color as u8 as u64);
            }
            Color::Spec(rgb) => {
                Self::mix_hash(hash, 1);
                Self::mix_hash(hash, rgb.r as u64);
                Self::mix_hash(hash, rgb.g as u64);
                Self::mix_hash(hash, rgb.b as u64);
            }
            Color::Indexed(index) => {
                Self::mix_hash(hash, 2);
                Self::mix_hash(hash, *index as u64);
            }
        }
    }

    fn color_to_term_color(color: &Color, preserve_indexed: bool) -> TermColor {
        match color {
            Color::Named(named) => match named {
                NamedColor::Foreground
                | NamedColor::DimForeground
                | NamedColor::BrightForeground
                | NamedColor::Background
                | NamedColor::Cursor => TermColor::Default,
                other => TermColor::Indexed(Self::named_to_ansi_index(other)),
            },
            Color::Indexed(idx) if preserve_indexed || *idx < 16 => TermColor::Indexed(*idx),
            Color::Indexed(idx) => {
                let [r, g, b] = Self::ansi_256_to_rgb(*idx);
                TermColor::Rgb(r, g, b)
            }
            Color::Spec(rgb) => TermColor::Rgb(rgb.r, rgb.g, rgb.b),
        }
    }

    pub(crate) fn named_to_ansi_index(named: &NamedColor) -> u8 {
        match named {
            NamedColor::Black | NamedColor::DimBlack => 0,
            NamedColor::Red | NamedColor::DimRed => 1,
            NamedColor::Green | NamedColor::DimGreen => 2,
            NamedColor::Yellow | NamedColor::DimYellow => 3,
            NamedColor::Blue | NamedColor::DimBlue => 4,
            NamedColor::Magenta | NamedColor::DimMagenta => 5,
            NamedColor::Cyan | NamedColor::DimCyan => 6,
            NamedColor::White | NamedColor::DimWhite => 7,
            NamedColor::BrightBlack => 8,
            NamedColor::BrightRed => 9,
            NamedColor::BrightGreen => 10,
            NamedColor::BrightYellow => 11,
            NamedColor::BrightBlue => 12,
            NamedColor::BrightMagenta => 13,
            NamedColor::BrightCyan => 14,
            NamedColor::BrightWhite => 15,
            _ => 7,
        }
    }

    pub(crate) fn cell_flags_to_u16(flags: CellFlags) -> u16 {
        let mut f = 0u16;
        if flags.contains(CellFlags::BOLD) {
            f |= FLAG_BOLD;
        }
        if flags.contains(CellFlags::ITALIC) {
            f |= FLAG_ITALIC;
        }
        if flags.contains(CellFlags::UNDERLINE) {
            f |= FLAG_UNDERLINE;
        }
        if flags.contains(CellFlags::STRIKEOUT) {
            f |= FLAG_STRIKETHROUGH;
        }
        if flags.contains(CellFlags::DIM) {
            f |= FLAG_DIM;
        }
        if flags.contains(CellFlags::INVERSE) {
            f |= FLAG_INVERSE;
        }
        f
    }

    fn ansi_256_to_rgb(idx: u8) -> [u8; 3] {
        const CUBE: [u8; 6] = [0, 95, 135, 175, 215, 255];
        if idx < 16 {
            return [0, 0, 0];
        }
        if idx < 232 {
            let i = usize::from(idx - 16);
            [CUBE[i / 36], CUBE[(i % 36) / 6], CUBE[i % 6]]
        } else {
            let v = 8 + (idx - 232) * 10;
            [v, v, v]
        }
    }
}
