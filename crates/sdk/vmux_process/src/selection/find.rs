use vmux_api::protocol::CopyModeKey;

use crate::emulator::{EmulatorCellChar, TerminalEmulator};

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

pub(super) struct CopyModeFindOutcome(pub(super) Option<((u16, u16), Option<CopyModeFind>)>);

impl
    From<(
        &CopyModeKey,
        u16,
        u16,
        Option<CopyModeFind>,
        &TerminalEmulator,
        u16,
    )> for CopyModeFindOutcome
{
    fn from(
        (key, cur_col, cur_row, last_find, emulator, cols): (
            &CopyModeKey,
            u16,
            u16,
            Option<CopyModeFind>,
            &TerminalEmulator,
            u16,
        ),
    ) -> Self {
        let find = match *key {
            CopyModeKey::FindForward(target) => CopyModeFind {
                target,
                direction: CopyModeFindDirection::Forward,
                till: false,
            },
            CopyModeKey::FindBackward(target) => CopyModeFind {
                target,
                direction: CopyModeFindDirection::Backward,
                till: false,
            },
            CopyModeKey::TillForward(target) => CopyModeFind {
                target,
                direction: CopyModeFindDirection::Forward,
                till: true,
            },
            CopyModeKey::TillBackward(target) => CopyModeFind {
                target,
                direction: CopyModeFindDirection::Backward,
                till: true,
            },
            CopyModeKey::RepeatFind => {
                let pos = last_find
                    .and_then(|find| {
                        LineSearch::from((find, emulator, cols, cur_col, cur_row, true)).0
                    })
                    .unwrap_or((cur_col, cur_row));
                return Self(Some((pos, None)));
            }
            CopyModeKey::RepeatFindReverse => {
                let pos = last_find
                    .and_then(|find| {
                        let direction = match find.direction {
                            CopyModeFindDirection::Forward => CopyModeFindDirection::Backward,
                            CopyModeFindDirection::Backward => CopyModeFindDirection::Forward,
                        };
                        let reversed = CopyModeFind { direction, ..find };
                        LineSearch::from((reversed, emulator, cols, cur_col, cur_row, true)).0
                    })
                    .unwrap_or((cur_col, cur_row));
                return Self(Some((pos, None)));
            }
            _ => return Self(None),
        };
        let pos = LineSearch::from((find, emulator, cols, cur_col, cur_row, false)).0;
        Self(Some((pos.unwrap_or((cur_col, cur_row)), Some(find))))
    }
}

struct LineSearch(Option<(u16, u16)>);

impl From<(CopyModeFind, &TerminalEmulator, u16, u16, u16, bool)> for LineSearch {
    fn from(
        (find, emulator, cols, col, row, repeat): (
            CopyModeFind,
            &TerminalEmulator,
            u16,
            u16,
            u16,
            bool,
        ),
    ) -> Self {
        let max_col = cols.saturating_sub(1);
        match find.direction {
            CopyModeFindDirection::Forward => {
                let skip_adjacent = repeat
                    && find.till
                    && col < max_col
                    && EmulatorCellChar::from((emulator, col + 1, row)).0 == Some(find.target);
                let start = if skip_adjacent {
                    col.saturating_add(2)
                } else {
                    col.saturating_add(1)
                };
                for target_col in start..=max_col {
                    if EmulatorCellChar::from((emulator, target_col, row)).0 == Some(find.target) {
                        let col = if find.till {
                            target_col.saturating_sub(1)
                        } else {
                            target_col
                        };
                        return Self(Some((col, row)));
                    }
                }
            }
            CopyModeFindDirection::Backward => {
                let skip_adjacent = repeat
                    && find.till
                    && col > 0
                    && EmulatorCellChar::from((emulator, col - 1, row)).0 == Some(find.target);
                let end = if skip_adjacent {
                    col.saturating_sub(1)
                } else {
                    col
                };
                for target_col in (0..end).rev() {
                    if EmulatorCellChar::from((emulator, target_col, row)).0 == Some(find.target) {
                        let col = if find.till {
                            (target_col + 1).min(max_col)
                        } else {
                            target_col
                        };
                        return Self(Some((col, row)));
                    }
                }
            }
        }
        Self(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use tokio::sync::broadcast;

    use crate::pty::PtyInputWriter;

    #[test]
    fn repeat_find_advances_past_adjacent_till_target() {
        let (tx, _) = broadcast::channel(8);
        let writer = PtyInputWriter::from(Box::new(io::sink()) as Box<dyn io::Write + Send>);
        let mut emulator = TerminalEmulator::new(20, 2, writer, tx);
        emulator.advance_term_only(b"foo_bar_baz");
        let ((col1, row1), last) =
            CopyModeFindOutcome::from((&CopyModeKey::TillForward('_'), 0, 0, None, &emulator, 20))
                .0
                .unwrap();
        assert_eq!((col1, row1), (2, 0));

        let ((col2, row2), _) =
            CopyModeFindOutcome::from((&CopyModeKey::RepeatFind, col1, row1, last, &emulator, 20))
                .0
                .unwrap();
        assert_eq!((col2, row2), (6, 0));

        let ((col3, row3), _) = CopyModeFindOutcome::from((
            &CopyModeKey::RepeatFindReverse,
            col2,
            row2,
            last,
            &emulator,
            20,
        ))
        .0
        .unwrap();
        assert_eq!((col3, row3), (4, 0));
    }
}
