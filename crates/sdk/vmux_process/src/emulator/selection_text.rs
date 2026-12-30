use vmux_api::TermSelectionRange;

use super::{EmulatorMetrics, EmulatorRow, TerminalEmulator};
use crate::grid::CellFlags;

#[derive(Clone, Copy)]
pub(crate) struct SignedSelection {
    pub(crate) start: (u16, i32),
    pub(crate) end: (u16, i32),
    pub(crate) is_block: bool,
}

impl From<TermSelectionRange> for SignedSelection {
    fn from(sel: TermSelectionRange) -> Self {
        Self {
            start: (sel.start_col, i32::from(sel.start_row)),
            end: (sel.end_col, i32::from(sel.end_row)),
            is_block: sel.is_block,
        }
    }
}

pub(crate) struct ExtractedSelection<'a>(
    pub(crate) SignedSelection,
    pub(crate) &'a TerminalEmulator,
);

impl From<ExtractedSelection<'_>> for Option<String> {
    fn from(ExtractedSelection(sel, emulator): ExtractedSelection<'_>) -> Self {
        let metrics = EmulatorMetrics::from(emulator);
        let num_cols = metrics.cols;
        let offset = metrics.display_offset;
        let (sr, sc, er, ec) = if (sel.start.1, sel.start.0) <= (sel.end.1, sel.end.0) {
            (sel.start.1, sel.start.0, sel.end.1, sel.end.0)
        } else {
            (sel.end.1, sel.end.0, sel.start.1, sel.start.0)
        };
        let max_col = num_cols.saturating_sub(1);
        let (top_line, bottom_line) = (metrics.top_line, metrics.bottom_line);
        let (block_lo, block_hi) = if sel.is_block {
            (
                sel.start.0.min(sel.end.0) as usize,
                sel.start.0.max(sel.end.0) as usize,
            )
        } else {
            (0, 0)
        };
        let mut lines = Vec::new();
        for row_idx in sr..=er {
            let line_idx = row_idx - offset;
            if line_idx > bottom_line {
                break;
            }
            if line_idx < top_line {
                continue;
            }
            let Some(line) = EmulatorRow::from((emulator, line_idx)).0 else {
                continue;
            };
            let (lo, hi) = if sel.is_block {
                (block_lo, block_hi)
            } else if sr == er {
                (sc as usize, ec as usize)
            } else if row_idx == sr {
                (sc as usize, max_col)
            } else if row_idx == er {
                (0, ec as usize)
            } else {
                (0, max_col)
            };
            let hi = hi.min(max_col);
            if lo > hi {
                lines.push(String::new());
                continue;
            }
            let mut text = String::new();
            for col in lo..=hi {
                let Some(cell) = line.cells.get(col) else {
                    break;
                };
                if (cell.flags & CellFlags::WIDE_CHAR_SPACER) != CellFlags::EMPTY {
                    continue;
                }
                text.push(cell.ch);
            }
            while text.ends_with(' ') {
                text.pop();
            }
            lines.push(text);
        }
        if lines.is_empty() {
            None
        } else {
            Some(lines.join("\n"))
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum CellSelection<'a> {
    Word(u16, u16, &'a TerminalEmulator),
    Line(u16, &'a TerminalEmulator),
}

impl From<CellSelection<'_>> for Option<TermSelectionRange> {
    fn from(selection: CellSelection<'_>) -> Self {
        match selection {
            CellSelection::Word(col, row, emulator) => {
                let is_word =
                    |ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '.' | '/' | '-');
                let metrics = EmulatorMetrics::from(emulator);
                let (num_cols, screen_lines) = (metrics.cols, metrics.rows);
                if (row as usize) >= screen_lines || (col as usize) >= num_cols {
                    return None;
                }
                let line_idx = i32::from(row) - metrics.display_offset;
                let line = EmulatorRow::from((emulator, line_idx)).0?;
                let (mut start, mut end) = (col as usize, col as usize);
                if line.cells.get(start).is_some_and(|item| is_word(item.ch)) {
                    while start > 0
                        && line
                            .cells
                            .get(start - 1)
                            .is_some_and(|item| is_word(item.ch))
                    {
                        start -= 1;
                    }
                    while end + 1 < num_cols
                        && line.cells.get(end + 1).is_some_and(|item| is_word(item.ch))
                    {
                        end += 1;
                    }
                }
                Some(TermSelectionRange {
                    start_col: start as u16,
                    start_row: row,
                    end_col: end as u16,
                    end_row: row,
                    is_block: false,
                })
            }
            CellSelection::Line(row, emulator) => {
                let metrics = EmulatorMetrics::from(emulator);
                if (row as usize) >= metrics.rows {
                    return None;
                }
                let line_idx = i32::from(row) - metrics.display_offset;
                let line = EmulatorRow::from((emulator, line_idx)).0?;
                let end_col = line
                    .cells
                    .iter()
                    .rposition(|cell| !cell.ch.is_whitespace())
                    .unwrap_or(0) as u16;
                Some(TermSelectionRange {
                    start_col: 0,
                    start_row: row,
                    end_col,
                    end_row: row,
                    is_block: false,
                })
            }
        }
    }
}
