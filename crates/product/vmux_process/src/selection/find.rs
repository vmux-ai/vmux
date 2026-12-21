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
        key: &CopyModeKey,
        cur_col: u16,
        cur_row: u16,
        last_find: Option<Self>,
        emulator: &TerminalEmulator,
        cols: u16,
    ) -> Option<((u16, u16), Option<Self>)> {
        let find = match *key {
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
                    .and_then(|find| LineSearch(find).find(emulator, cols, cur_col, cur_row, true))
                    .unwrap_or((cur_col, cur_row));
                return Some((pos, None));
            }
            CopyModeKey::RepeatFindReverse => {
                let pos = last_find
                    .and_then(|find| {
                        LineSearch(find.reversed()).find(emulator, cols, cur_col, cur_row, true)
                    })
                    .unwrap_or((cur_col, cur_row));
                return Some((pos, None));
            }
            _ => return None,
        };
        let pos = LineSearch(find).find(emulator, cols, cur_col, cur_row, false);
        Some((pos.unwrap_or((cur_col, cur_row)), Some(find)))
    }
}

struct LineSearch(CopyModeFind);

impl LineSearch {
    fn find(
        self,
        emulator: &TerminalEmulator,
        cols: u16,
        col: u16,
        row: u16,
        repeat: bool,
    ) -> Option<(u16, u16)> {
        let max_col = cols.saturating_sub(1);
        match self.0.direction {
            CopyModeFindDirection::Forward => {
                let skip_adjacent = repeat
                    && self.0.till
                    && col < max_col
                    && emulator.cell_char(col + 1, row) == Some(self.0.target);
                let start = if skip_adjacent {
                    col.saturating_add(2)
                } else {
                    col.saturating_add(1)
                };
                for target_col in start..=max_col {
                    if emulator.cell_char(target_col, row) == Some(self.0.target) {
                        let col = if self.0.till {
                            target_col.saturating_sub(1)
                        } else {
                            target_col
                        };
                        return Some((col, row));
                    }
                }
            }
            CopyModeFindDirection::Backward => {
                let skip_adjacent = repeat
                    && self.0.till
                    && col > 0
                    && emulator.cell_char(col - 1, row) == Some(self.0.target);
                let end = if skip_adjacent {
                    col.saturating_sub(1)
                } else {
                    col
                };
                for target_col in (0..end).rev() {
                    if emulator.cell_char(target_col, row) == Some(self.0.target) {
                        let col = if self.0.till {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use tokio::sync::broadcast;

    use crate::driver::emulator::TerminalEmulatorMut;
    use crate::pty::PtyInputWriter;

    #[test]
    fn repeat_find_advances_past_adjacent_till_target() {
        let (tx, _) = broadcast::channel(8);
        let writer = PtyInputWriter::new(Box::new(io::sink()));
        let mut emulator = TerminalEmulator::new(20, 2, writer, tx);
        TerminalEmulatorMut(&mut emulator).advance_term_only(b"foo_bar_baz");
        let ((col1, row1), last) =
            CopyModeFind::resolve_key(&CopyModeKey::TillForward('_'), 0, 0, None, &emulator, 20)
                .unwrap();
        assert_eq!((col1, row1), (2, 0));

        let ((col2, row2), _) =
            CopyModeFind::resolve_key(&CopyModeKey::RepeatFind, col1, row1, last, &emulator, 20)
                .unwrap();
        assert_eq!((col2, row2), (6, 0));

        let ((col3, row3), _) = CopyModeFind::resolve_key(
            &CopyModeKey::RepeatFindReverse,
            col2,
            row2,
            last,
            &emulator,
            20,
        )
        .unwrap();
        assert_eq!((col3, row3), (4, 0));
    }
}
