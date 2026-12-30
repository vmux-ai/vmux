use crate::emulator::{
    EmulatorCellChar, EmulatorMetrics, EmulatorRow, FirstNonBlankCol, TerminalEmulator,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum CopyModeCharClass {
    Space,
    Word,
    Punct,
}

impl From<(&TerminalEmulator, u16, u16, bool)> for CopyModeCharClass {
    fn from((emulator, col, row, big_word): (&TerminalEmulator, u16, u16, bool)) -> Self {
        let Some(ch) = EmulatorCellChar::from((emulator, col, row)).0 else {
            return Self::Space;
        };
        if ch.is_whitespace() {
            Self::Space
        } else if big_word || ch.is_alphanumeric() || matches!(ch, '_' | '.' | '/' | '-') {
            Self::Word
        } else {
            Self::Punct
        }
    }
}

pub(super) struct WordMotion<'a>(
    pub(super) &'a TerminalEmulator,
    pub(super) (u16, u16),
    pub(super) (u16, u16),
    pub(super) bool,
    pub(super) bool,
);

impl From<WordMotion<'_>> for (u16, u16) {
    fn from(
        WordMotion(emulator, (cols, rows), (col, row), big_word, forward): WordMotion<'_>,
    ) -> Self {
        let stride = cols.max(1) as usize;
        let max_idx = (rows.max(1) as usize * stride).saturating_sub(1);
        let index_to_pos = |idx: usize| -> (u16, u16) {
            let clamped = idx.min(max_idx);
            ((clamped % stride) as u16, (clamped / stride) as u16)
        };
        let char_class = |idx: usize| -> CopyModeCharClass {
            let (c, r) = index_to_pos(idx);
            CopyModeCharClass::from((emulator, c, r, big_word))
        };
        let mut idx = row as usize * cols as usize + col as usize;
        if forward {
            idx = idx.min(max_idx);
            if idx >= max_idx {
                return index_to_pos(idx);
            }
            let cls = char_class(idx);
            if cls != CopyModeCharClass::Space {
                while idx < max_idx && char_class(idx + 1) == cls {
                    idx += 1;
                }
            }
            while idx < max_idx {
                idx += 1;
                if char_class(idx) != CopyModeCharClass::Space {
                    break;
                }
            }
            return index_to_pos(idx);
        }
        if idx == 0 {
            return index_to_pos(0);
        }
        idx -= 1;
        while idx > 0 && char_class(idx) == CopyModeCharClass::Space {
            idx -= 1;
        }
        let cls = char_class(idx);
        while idx > 0 && char_class(idx - 1) == cls {
            idx -= 1;
        }
        index_to_pos(idx)
    }
}

pub(super) struct WordEndMotion<'a>(
    pub(super) &'a TerminalEmulator,
    pub(super) (u16, u16),
    pub(super) (u16, u16),
    pub(super) bool,
    pub(super) bool,
);

impl From<WordEndMotion<'_>> for (u16, u16) {
    fn from(
        WordEndMotion(emulator, (cols, rows), (col, row), big_word, forward): WordEndMotion<'_>,
    ) -> Self {
        let stride = cols.max(1) as usize;
        let max_idx = (rows.max(1) as usize * stride).saturating_sub(1);
        let index_to_pos = |idx: usize| -> (u16, u16) {
            let clamped = idx.min(max_idx);
            ((clamped % stride) as u16, (clamped / stride) as u16)
        };
        let char_class = |idx: usize| -> CopyModeCharClass {
            let (c, r) = index_to_pos(idx);
            CopyModeCharClass::from((emulator, c, r, big_word))
        };
        let mut idx = row as usize * cols as usize + col as usize;
        if forward {
            idx = idx.min(max_idx);
            if idx >= max_idx {
                return index_to_pos(idx);
            }
            let cls = char_class(idx);
            if cls != CopyModeCharClass::Space && char_class(idx + 1) == cls {
                while idx < max_idx && char_class(idx + 1) == cls {
                    idx += 1;
                }
                return index_to_pos(idx);
            }
            while idx < max_idx {
                idx += 1;
                if char_class(idx) != CopyModeCharClass::Space {
                    break;
                }
            }
            let cls = char_class(idx);
            while idx < max_idx && char_class(idx + 1) == cls {
                idx += 1;
            }
            return index_to_pos(idx);
        }
        if idx == 0 {
            return index_to_pos(0);
        }
        let cur_cls = char_class(idx);
        if cur_cls != CopyModeCharClass::Space {
            while idx > 0 && char_class(idx - 1) == cur_cls {
                idx -= 1;
            }
        }
        if idx == 0 {
            return index_to_pos(0);
        }
        idx -= 1;
        while idx > 0 && char_class(idx) == CopyModeCharClass::Space {
            idx -= 1;
        }
        index_to_pos(idx)
    }
}

pub(super) struct ParagraphMotion<'a>(
    pub(super) &'a TerminalEmulator,
    pub(super) (u16, u16),
    pub(super) (u16, u16),
    pub(super) bool,
);

impl From<ParagraphMotion<'_>> for (u16, u16) {
    fn from(
        ParagraphMotion(emulator, (cols, rows), (col, row), forward): ParagraphMotion<'_>,
    ) -> Self {
        let row_is_blank = |r: u16| -> bool {
            let metrics = EmulatorMetrics::from(emulator);
            if (r as usize) >= metrics.rows {
                return true;
            }
            let line_idx = i32::from(r) - metrics.display_offset;
            EmulatorRow::from((emulator, line_idx))
                .0
                .is_none_or(|line| line.cells.iter().all(|cell| cell.ch.is_whitespace()))
        };
        if !forward {
            if row == 0 {
                return (col.min(cols.saturating_sub(1)), 0);
            }
            let mut target = row.saturating_sub(1);
            while target > 0 && row_is_blank(target) {
                target -= 1;
            }
            while target > 0 && !row_is_blank(target.saturating_sub(1)) {
                target -= 1;
            }
            return (FirstNonBlankCol::from((emulator, target)).0, target);
        }
        let max_row = rows.saturating_sub(1);
        if row >= max_row {
            return (col.min(cols.saturating_sub(1)), max_row);
        }
        let mut target = row + 1;
        while target < max_row && row_is_blank(target) {
            target += 1;
        }
        while target < max_row && !row_is_blank(target) {
            target += 1;
        }
        while target < max_row && row_is_blank(target) {
            target += 1;
        }
        (FirstNonBlankCol::from((emulator, target)).0, target)
    }
}
