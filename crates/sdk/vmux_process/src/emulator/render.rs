use vmux_api::{TermColor, TermLine};

use super::{EmulatorRow, TerminalEmulator};
use crate::cell_format::{TermCellFlags, TermLineCell, TermLineCells};
use crate::grid::{CellFlags, TerminalColor};

#[derive(Clone, Copy)]
pub(crate) struct TermRowRef<'a> {
    pub(crate) emulator: &'a TerminalEmulator,
    pub(crate) row_idx: usize,
    pub(crate) offset: i32,
    pub(crate) preserve_indexed: bool,
}

impl From<TermRowRef<'_>> for u64 {
    fn from(row_ref: TermRowRef<'_>) -> Self {
        let mut hash = 0xcbf29ce484222325u64;
        let line_idx = row_ref.row_idx as i32 - row_ref.offset;
        let Some(row) = EmulatorRow::from((row_ref.emulator, line_idx)).0 else {
            return hash;
        };
        let mut mix = |value: u64| {
            hash ^= value;
            hash = hash.wrapping_mul(0x100000001b3);
        };
        for cell in &row.cells {
            mix(cell.ch as u32 as u64);
            for color in [cell.fg, cell.bg] {
                match color {
                    TerminalColor::Default => mix(0),
                    TerminalColor::Rgb(r, g, b) => {
                        mix(1);
                        mix(u64::from(r));
                        mix(u64::from(g));
                        mix(u64::from(b));
                    }
                    TerminalColor::Indexed(index) => {
                        mix(2);
                        mix(u64::from(index));
                    }
                }
            }
            mix(u64::from(cell.flags.0));
            if let Some(ul) = cell.underline_color {
                mix(1);
                match ul {
                    TerminalColor::Default => mix(0),
                    TerminalColor::Rgb(r, g, b) => {
                        mix(1);
                        mix(u64::from(r));
                        mix(u64::from(g));
                        mix(u64::from(b));
                    }
                    TerminalColor::Indexed(index) => {
                        mix(2);
                        mix(u64::from(index));
                    }
                }
            } else {
                mix(0);
            }
            if let Some(uri) = cell.hyperlink.as_deref() {
                mix(1);
                for byte in uri.as_bytes() {
                    mix(u64::from(*byte));
                }
            } else {
                mix(0);
            }
        }
        hash
    }
}

impl From<TermRowRef<'_>> for TermLine {
    fn from(row_ref: TermRowRef<'_>) -> Self {
        let line_idx = row_ref.row_idx as i32 - row_ref.offset;
        let Some(row) = EmulatorRow::from((row_ref.emulator, line_idx)).0 else {
            return Self::from(TermLineCells(&[]));
        };
        let preserve_indexed = row_ref.preserve_indexed;
        let cells: Vec<TermLineCell<'_>> = row
            .cells
            .iter()
            .enumerate()
            .map(|(col_idx, cell)| TermLineCell {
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
            })
            .collect();
        Self::from(TermLineCells(&cells))
    }
}

#[derive(Clone, Copy)]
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
    use vmux_api::{FLAG_HIDDEN, FLAG_UNDERCURL};

    use super::*;
    use crate::emulator::TerminalEmulator;
    use crate::pty::PtyInputWriter;

    #[test]
    fn extracts_osc8_hyperlinks_and_filters_disallowed_schemes() {
        let (tx, _) = broadcast::channel(8);
        let writer = PtyInputWriter::from(Box::new(io::sink()) as Box<dyn io::Write + Send>);
        let mut emu = TerminalEmulator::new(60, 4, writer, tx);
        emu.advance_term_only(
            b"\x1b]8;;https://vmux.ai/docs\x1b\\docs\x1b]8;;\x1b\\ \x1b]8;;javascript:alert(1)\x1b\\bad\x1b]8;;\x1b\\",
        );
        let line = TermLine::from(TermRowRef {
            emulator: &emu,
            row_idx: 0,
            offset: 0,
            preserve_indexed: false,
        });
        assert_eq!(line.links.len(), 1);
        assert_eq!(line.links[0].url, "https://vmux.ai/docs");
        assert_eq!(line.links[0].start_col, 0);
        assert_eq!(line.links[0].end_col, 3);
    }

    #[test]
    fn extracts_undercurl_colored_underline_and_hidden_sgr_flags() {
        let (tx, _) = broadcast::channel(8);
        let writer = PtyInputWriter::from(Box::new(io::sink()) as Box<dyn io::Write + Send>);
        let mut emu = TerminalEmulator::new(40, 4, writer, tx);
        emu.advance_term_only(b"\x1b[4:3;58;2;255;0;128merr\x1b[0m \x1b[8msec\x1b[0m");
        let line = TermLine::from(TermRowRef {
            emulator: &emu,
            row_idx: 0,
            offset: 0,
            preserve_indexed: false,
        });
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
