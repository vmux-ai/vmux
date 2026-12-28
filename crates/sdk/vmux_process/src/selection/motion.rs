use super::SelectionBounds;
use crate::emulator::{EmulatorRow, TerminalEmulator};

#[derive(Clone, Copy, PartialEq, Eq)]
enum CopyModeCharClass {
    Space,
    Word,
    Punct,
}

pub(super) struct WordMotion<'a> {
    emulator: &'a TerminalEmulator,
    cols: u16,
    rows: u16,
}

impl<'a> WordMotion<'a> {
    pub(super) fn new(emulator: &'a TerminalEmulator, cols: u16, rows: u16) -> Self {
        Self {
            emulator,
            cols,
            rows,
        }
    }

    fn char_class(&self, col: u16, row: u16, big_word: bool) -> CopyModeCharClass {
        let Some(ch) = self.emulator.cell_char(col, row) else {
            return CopyModeCharClass::Space;
        };
        if ch.is_whitespace() {
            CopyModeCharClass::Space
        } else if big_word || SelectionBounds::is_word_char(ch) {
            CopyModeCharClass::Word
        } else {
            CopyModeCharClass::Punct
        }
    }

    fn pos_to_index(&self, col: u16, row: u16) -> usize {
        row as usize * self.cols as usize + col as usize
    }

    fn index_to_pos(&self, idx: usize) -> (u16, u16) {
        let cols = self.cols.max(1) as usize;
        let max_idx = (self.rows.max(1) as usize * cols).saturating_sub(1);
        let idx = idx.min(max_idx);
        ((idx % cols) as u16, (idx / cols) as u16)
    }

    pub(super) fn forward(&self, col: u16, row: u16, big_word: bool) -> (u16, u16) {
        let max_idx = (self.rows.max(1) as usize * self.cols.max(1) as usize).saturating_sub(1);
        let mut idx = self.pos_to_index(col, row).min(max_idx);
        if idx >= max_idx {
            return self.index_to_pos(idx);
        }
        let (c, r) = self.index_to_pos(idx);
        let cls = self.char_class(c, r, big_word);
        if cls != CopyModeCharClass::Space {
            while idx < max_idx {
                let (nc, nr) = self.index_to_pos(idx + 1);
                if self.char_class(nc, nr, big_word) != cls {
                    break;
                }
                idx += 1;
            }
        }
        while idx < max_idx {
            let (nc, nr) = self.index_to_pos(idx + 1);
            if self.char_class(nc, nr, big_word) != CopyModeCharClass::Space {
                idx += 1;
                break;
            }
            idx += 1;
        }
        self.index_to_pos(idx)
    }

    pub(super) fn backward(&self, col: u16, row: u16, big_word: bool) -> (u16, u16) {
        let mut idx = self.pos_to_index(col, row);
        if idx == 0 {
            return self.index_to_pos(0);
        }
        idx -= 1;
        while idx > 0 {
            let (c, r) = self.index_to_pos(idx);
            if self.char_class(c, r, big_word) != CopyModeCharClass::Space {
                break;
            }
            idx -= 1;
        }
        let (c, r) = self.index_to_pos(idx);
        let cls = self.char_class(c, r, big_word);
        while idx > 0 {
            let (pc, pr) = self.index_to_pos(idx - 1);
            if self.char_class(pc, pr, big_word) != cls {
                break;
            }
            idx -= 1;
        }
        self.index_to_pos(idx)
    }
}

pub(super) struct WordEndMotion<'a>(WordMotion<'a>);

impl<'a> WordEndMotion<'a> {
    pub(super) fn new(emulator: &'a TerminalEmulator, cols: u16, rows: u16) -> Self {
        Self(WordMotion::new(emulator, cols, rows))
    }

    pub(super) fn forward(&self, col: u16, row: u16, big_word: bool) -> (u16, u16) {
        let max_idx = (self.0.rows.max(1) as usize * self.0.cols.max(1) as usize).saturating_sub(1);
        let mut idx = self.0.pos_to_index(col, row).min(max_idx);
        if idx >= max_idx {
            return self.0.index_to_pos(idx);
        }
        let (c, r) = self.0.index_to_pos(idx);
        let cls = self.0.char_class(c, r, big_word);
        if cls != CopyModeCharClass::Space {
            let (nc, nr) = self.0.index_to_pos(idx + 1);
            if self.0.char_class(nc, nr, big_word) == cls {
                while idx < max_idx {
                    let (nc, nr) = self.0.index_to_pos(idx + 1);
                    if self.0.char_class(nc, nr, big_word) != cls {
                        break;
                    }
                    idx += 1;
                }
                return self.0.index_to_pos(idx);
            }
        }
        while idx < max_idx {
            let (nc, nr) = self.0.index_to_pos(idx + 1);
            if self.0.char_class(nc, nr, big_word) != CopyModeCharClass::Space {
                idx += 1;
                break;
            }
            idx += 1;
        }
        let (c, r) = self.0.index_to_pos(idx);
        let cls = self.0.char_class(c, r, big_word);
        while idx < max_idx {
            let (nc, nr) = self.0.index_to_pos(idx + 1);
            if self.0.char_class(nc, nr, big_word) != cls {
                break;
            }
            idx += 1;
        }
        self.0.index_to_pos(idx)
    }

    pub(super) fn backward(&self, col: u16, row: u16, big_word: bool) -> (u16, u16) {
        let mut idx = self.0.pos_to_index(col, row);
        if idx == 0 {
            return self.0.index_to_pos(0);
        }
        let (c, r) = self.0.index_to_pos(idx);
        let cur_cls = self.0.char_class(c, r, big_word);
        if cur_cls != CopyModeCharClass::Space {
            while idx > 0 {
                let (pc, pr) = self.0.index_to_pos(idx - 1);
                if self.0.char_class(pc, pr, big_word) != cur_cls {
                    break;
                }
                idx -= 1;
            }
        }
        if idx == 0 {
            return self.0.index_to_pos(0);
        }
        idx -= 1;
        while idx > 0 {
            let (c, r) = self.0.index_to_pos(idx);
            if self.0.char_class(c, r, big_word) != CopyModeCharClass::Space {
                break;
            }
            idx -= 1;
        }
        self.0.index_to_pos(idx)
    }
}

pub(super) struct ParagraphMotion<'a> {
    emulator: &'a TerminalEmulator,
    cols: u16,
    rows: u16,
}

impl<'a> ParagraphMotion<'a> {
    pub(super) fn new(emulator: &'a TerminalEmulator, cols: u16, rows: u16) -> Self {
        Self {
            emulator,
            cols,
            rows,
        }
    }

    fn row_is_blank(&self, row: u16) -> bool {
        let (_, screen_lines, _) = self.emulator.dimensions();
        if (row as usize) >= screen_lines {
            return true;
        }
        let line_idx = i32::from(row) - self.emulator.display_offset();
        EmulatorRow::from((self.emulator, line_idx))
            .0
            .is_none_or(|line| line.cells.iter().all(|cell| cell.ch.is_whitespace()))
    }

    pub(super) fn prev(&self, col: u16, row: u16) -> (u16, u16) {
        if row == 0 {
            return (col.min(self.cols.saturating_sub(1)), 0);
        }
        let mut target = row.saturating_sub(1);
        while target > 0 && self.row_is_blank(target) {
            target -= 1;
        }
        while target > 0 && !self.row_is_blank(target.saturating_sub(1)) {
            target -= 1;
        }
        (self.emulator.first_non_blank_col(target), target)
    }

    pub(super) fn next(&self, col: u16, row: u16) -> (u16, u16) {
        let max_row = self.rows.saturating_sub(1);
        if row >= max_row {
            return (col.min(self.cols.saturating_sub(1)), max_row);
        }
        let mut target = row + 1;
        while target < max_row && self.row_is_blank(target) {
            target += 1;
        }
        while target < max_row && !self.row_is_blank(target) {
            target += 1;
        }
        while target < max_row && self.row_is_blank(target) {
            target += 1;
        }
        (self.emulator.first_non_blank_col(target), target)
    }
}
