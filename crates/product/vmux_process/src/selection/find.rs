use vmux_api::protocol::CopyModeKey;

use crate::driver::emulator::TerminalEmulator;

#[derive(Clone, Copy)]
pub(super) struct CopyModeFind {
    target: char,
    direction: CopyModeFindDirection,
    till: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CopyModeFindDirection {
    Forward,
    Backward,
}

impl CopyModeFind {
    fn new(target: char, direction: CopyModeFindDirection, till: bool) -> Self {
        Self {
            target,
            direction,
            till,
        }
    }

    fn reversed(self) -> Self {
        let direction = match self.direction {
            CopyModeFindDirection::Forward => CopyModeFindDirection::Backward,
            CopyModeFindDirection::Backward => CopyModeFindDirection::Forward,
        };
        Self { direction, ..self }
    }

    pub(super) fn resolve_key(
        key: CopyModeKey,
        cur_col: u16,
        cur_row: u16,
        last_find: Option<Self>,
        emulator: &TerminalEmulator,
        cols: u16,
    ) -> Option<((u16, u16), Option<Self>)> {
        let find = match key {
            CopyModeKey::FindForward(target) => {
                Self::new(target, CopyModeFindDirection::Forward, false)
            }
            CopyModeKey::FindBackward(target) => {
                Self::new(target, CopyModeFindDirection::Backward, false)
            }
            CopyModeKey::TillForward(target) => {
                Self::new(target, CopyModeFindDirection::Forward, true)
            }
            CopyModeKey::TillBackward(target) => {
                Self::new(target, CopyModeFindDirection::Backward, true)
            }
            CopyModeKey::RepeatFind => {
                let pos = last_find
                    .and_then(|find| find.on_line(emulator, cols, cur_col, cur_row))
                    .unwrap_or((cur_col, cur_row));
                return Some((pos, None));
            }
            CopyModeKey::RepeatFindReverse => {
                let pos = last_find
                    .and_then(|find| find.reversed().on_line(emulator, cols, cur_col, cur_row))
                    .unwrap_or((cur_col, cur_row));
                return Some((pos, None));
            }
            _ => return None,
        };
        let pos = find
            .on_line(emulator, cols, cur_col, cur_row)
            .unwrap_or((cur_col, cur_row));
        Some((pos, Some(find)))
    }

    fn on_line(
        self,
        emulator: &TerminalEmulator,
        cols: u16,
        col: u16,
        row: u16,
    ) -> Option<(u16, u16)> {
        let max_col = cols.saturating_sub(1);
        match self.direction {
            CopyModeFindDirection::Forward => {
                for target_col in col.saturating_add(1)..=max_col {
                    if emulator.cell_char(target_col, row) == Some(self.target) {
                        let col = if self.till {
                            target_col.saturating_sub(1)
                        } else {
                            target_col
                        };
                        return Some((col, row));
                    }
                }
            }
            CopyModeFindDirection::Backward => {
                for target_col in (0..col).rev() {
                    if emulator.cell_char(target_col, row) == Some(self.target) {
                        let col = if self.till {
                            (target_col + 1).min(max_col)
                        } else {
                            target_col
                        };
                        return Some((col, row));
                    }
                }
            }
        }
        None
    }
}
