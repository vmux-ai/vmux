use vmux_ecs::event::{TermColor, TermLine};

use super::{EmulatorRow, TerminalEmulator};
use crate::cell_format::{TermCellFlags, TermLineBuilder, TermLineCell};
use crate::grid::{CellFlags, TerminalColor};

pub(crate) struct TermRowRef<'a> {
    pub(crate) emulator: &'a TerminalEmulator,
    pub(crate) row_idx: usize,
    pub(crate) offset: i32,
}

impl TermRowRef<'_> {
    pub(super) fn hash(&self) -> u64 {
        let mut hash = 0xcbf29ce484222325;
        let line_idx = self.row_idx as i32 - self.offset;
        let Some(row) = EmulatorRow::from((self.emulator, line_idx)).0 else {
            return hash;
        };
        for cell in &row.cells {
            Self::mix_hash(&mut hash, cell.ch as u32 as u64);
            Self::mix_color(&mut hash, &cell.fg);
            Self::mix_color(&mut hash, &cell.bg);
            Self::mix_hash(&mut hash, u64::from(cell.flags.0));
            if let Some(ul) = cell.underline_color {
                Self::mix_hash(&mut hash, 1);
                Self::mix_color(&mut hash, &ul);
            } else {
                Self::mix_hash(&mut hash, 0);
            }
            if let Some(uri) = cell.hyperlink.as_deref() {
                Self::mix_hash(&mut hash, 1);
                for byte in uri.as_bytes() {
                    Self::mix_hash(&mut hash, u64::from(*byte));
                }
            } else {
                Self::mix_hash(&mut hash, 0);
            }
        }
        hash
    }

    pub(crate) fn line(&self, preserve_indexed: bool) -> TermLine {
        let line_idx = self.row_idx as i32 - self.offset;
        let Some(row) = EmulatorRow::from((self.emulator, line_idx)).0 else {
            return TermLineBuilder::default().finish();
        };
        let mut builder = TermLineBuilder::default();
        for (col_idx, cell) in row.cells.iter().enumerate() {
            builder.push(TermLineCell {
                col_idx,
                ch: cell.ch,
                fg: TermColor::from(CellColor(cell.fg, preserve_indexed)),
                bg: TermColor::from(CellColor(cell.bg, preserve_indexed)),
                flags: u16::from(TermCellFlags(cell.flags)),
                underline_color: cell
                    .underline_color
                    .map(|color| TermColor::from(CellColor(color, preserve_indexed))),
                wide_spacer: (cell.flags & CellFlags::WIDE_CHAR_SPACER) != CellFlags::EMPTY,
                hyperlink: cell.hyperlink.as_deref(),
            });
        }
        builder.finish()
    }

    fn mix_hash(hash: &mut u64, value: u64) {
        *hash ^= value;
        *hash = hash.wrapping_mul(0x100000001b3);
    }

    fn mix_color(hash: &mut u64, color: &TerminalColor) {
        match *color {
            TerminalColor::Default => {
                Self::mix_hash(hash, 0);
            }
            TerminalColor::Rgb(r, g, b) => {
                Self::mix_hash(hash, 1);
                Self::mix_hash(hash, u64::from(r));
                Self::mix_hash(hash, u64::from(g));
                Self::mix_hash(hash, u64::from(b));
            }
            TerminalColor::Indexed(index) => {
                Self::mix_hash(hash, 2);
                Self::mix_hash(hash, u64::from(index));
            }
        }
    }
}

struct CellColor(TerminalColor, bool);

impl From<CellColor> for TermColor {
    fn from(CellColor(color, preserve_indexed): CellColor) -> Self {
        match color {
            TerminalColor::Default => Self::Default,
            TerminalColor::Indexed(idx) if preserve_indexed || idx < 16 => Self::Indexed(idx),
            TerminalColor::Indexed(idx) if idx < 232 => {
                const CUBE: [u8; 6] = [0, 95, 135, 175, 215, 255];
                let i = usize::from(idx - 16);
                Self::Rgb(CUBE[i / 36], CUBE[(i % 36) / 6], CUBE[i % 6])
            }
            TerminalColor::Indexed(idx) => {
                let v = 8 + (idx - 232) * 10;
                Self::Rgb(v, v, v)
            }
            TerminalColor::Rgb(r, g, b) => Self::Rgb(r, g, b),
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
