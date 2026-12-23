use alacritty_terminal::{
    event::EventListener as TermEventListener,
    grid::Dimensions,
    index::{Column, Line},
    term::{Term, cell::Flags as CellFlags},
    vte::ansi::{Color, NamedColor},
};
use vmux_ecs::event::{TermColor, TermLine};

use crate::cell_format::{TermCellFlags, TermLineBuilder, TermLineCell};

pub(crate) struct TermRowRef<'a, T> {
    pub(crate) term: &'a Term<T>,
    pub(crate) row_idx: usize,
    pub(crate) offset: i32,
}

impl<T: TermEventListener> TermRowRef<'_, T> {
    pub(super) fn hash(&self) -> u64 {
        let mut hash = 0xcbf29ce484222325;
        let grid = self.term.grid();
        let num_cols = grid.columns();
        let row = &grid[Line(self.row_idx as i32 - self.offset)];
        for col_idx in 0..num_cols {
            let cell = &row[Column(col_idx)];
            Self::mix_hash(&mut hash, cell.c as u32 as u64);
            Self::mix_color(&mut hash, &cell.fg);
            Self::mix_color(&mut hash, &cell.bg);
            Self::mix_hash(&mut hash, cell.flags.bits() as u64);
            if let Some(ul) = cell.underline_color() {
                Self::mix_hash(&mut hash, 1);
                Self::mix_color(&mut hash, &ul);
            } else {
                Self::mix_hash(&mut hash, 0);
            }
            if let Some(link) = cell.hyperlink() {
                Self::mix_hash(&mut hash, 1);
                for byte in link.uri().as_bytes() {
                    Self::mix_hash(&mut hash, u64::from(*byte));
                }
            } else {
                Self::mix_hash(&mut hash, 0);
            }
        }
        hash
    }

    pub(crate) fn line(&self, preserve_indexed: bool) -> TermLine {
        let grid = self.term.grid();
        let num_cols = grid.columns();
        let row = &grid[Line(self.row_idx as i32 - self.offset)];
        let mut builder = TermLineBuilder::default();
        for col_idx in 0..num_cols {
            let cell = &row[Column(col_idx)];
            let link = cell.hyperlink();
            builder.push(TermLineCell {
                col_idx,
                ch: cell.c,
                fg: TermColor::from(CellColor(cell.fg, preserve_indexed)),
                bg: TermColor::from(CellColor(cell.bg, preserve_indexed)),
                flags: u16::from(TermCellFlags(cell.flags)),
                underline_color: cell
                    .underline_color()
                    .map(|color| TermColor::from(CellColor(color, preserve_indexed))),
                wide_spacer: cell.flags.contains(CellFlags::WIDE_CHAR_SPACER),
                hyperlink: link.as_ref().map(|h| h.uri()),
            });
        }
        builder.finish()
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
}

struct CellColor(Color, bool);

impl From<CellColor> for TermColor {
    fn from(CellColor(color, preserve_indexed): CellColor) -> Self {
        match color {
            Color::Named(named) => match named {
                NamedColor::Foreground
                | NamedColor::DimForeground
                | NamedColor::BrightForeground
                | NamedColor::Background
                | NamedColor::Cursor => Self::Default,
                NamedColor::Black | NamedColor::DimBlack => Self::Indexed(0),
                NamedColor::Red | NamedColor::DimRed => Self::Indexed(1),
                NamedColor::Green | NamedColor::DimGreen => Self::Indexed(2),
                NamedColor::Yellow | NamedColor::DimYellow => Self::Indexed(3),
                NamedColor::Blue | NamedColor::DimBlue => Self::Indexed(4),
                NamedColor::Magenta | NamedColor::DimMagenta => Self::Indexed(5),
                NamedColor::Cyan | NamedColor::DimCyan => Self::Indexed(6),
                NamedColor::White | NamedColor::DimWhite => Self::Indexed(7),
                NamedColor::BrightBlack => Self::Indexed(8),
                NamedColor::BrightRed => Self::Indexed(9),
                NamedColor::BrightGreen => Self::Indexed(10),
                NamedColor::BrightYellow => Self::Indexed(11),
                NamedColor::BrightBlue => Self::Indexed(12),
                NamedColor::BrightMagenta => Self::Indexed(13),
                NamedColor::BrightCyan => Self::Indexed(14),
                NamedColor::BrightWhite => Self::Indexed(15),
            },
            Color::Indexed(idx) if preserve_indexed || idx < 16 => Self::Indexed(idx),
            Color::Indexed(idx) if idx < 232 => {
                const CUBE: [u8; 6] = [0, 95, 135, 175, 215, 255];
                let i = usize::from(idx - 16);
                Self::Rgb(CUBE[i / 36], CUBE[(i % 36) / 6], CUBE[i % 6])
            }
            Color::Indexed(idx) => {
                let v = 8 + (idx - 232) * 10;
                Self::Rgb(v, v, v)
            }
            Color::Spec(rgb) => Self::Rgb(rgb.r, rgb.g, rgb.b),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use tokio::sync::broadcast;
    use vmux_ecs::event::{FLAG_HIDDEN, FLAG_UNDERCURL};

    use super::*;
    use crate::emulator::TerminalEmulator;
    use crate::pty::PtyInputWriter;

    #[test]
    fn extracts_osc8_hyperlinks_and_filters_disallowed_schemes() {
        let (tx, _) = broadcast::channel(8);
        let writer = PtyInputWriter::new(Box::new(io::sink()));
        let mut emu = TerminalEmulator::new(60, 4, writer, tx);
        emu.advance_term_only(
            b"\x1b]8;;https://vmux.ai/docs\x1b\\docs\x1b]8;;\x1b\\ \x1b]8;;javascript:alert(1)\x1b\\bad\x1b]8;;\x1b\\",
        );
        let line = emu.row_line(0, 0);
        assert_eq!(line.links.len(), 1);
        assert_eq!(line.links[0].url, "https://vmux.ai/docs");
        assert_eq!(line.links[0].start_col, 0);
        assert_eq!(line.links[0].end_col, 3);
    }

    #[test]
    fn extracts_undercurl_colored_underline_and_hidden_sgr_flags() {
        let (tx, _) = broadcast::channel(8);
        let writer = PtyInputWriter::new(Box::new(io::sink()));
        let mut emu = TerminalEmulator::new(40, 4, writer, tx);
        emu.advance_term_only(b"\x1b[4:3;58;2;255;0;128merr\x1b[0m \x1b[8msec\x1b[0m");
        let line = emu.row_line(0, 0);
        let err_span = line
            .spans
            .iter()
            .find(|span| span.text.contains("err"))
            .unwrap();
        assert_ne!(err_span.flags & FLAG_UNDERCURL, 0);
        assert_eq!(err_span.underline_color, Some(TermColor::Rgb(255, 0, 128)));
        let sec_span = line
            .spans
            .iter()
            .find(|span| span.text.contains("sec"))
            .unwrap();
        assert_ne!(sec_span.flags & FLAG_HIDDEN, 0);
    }
}
