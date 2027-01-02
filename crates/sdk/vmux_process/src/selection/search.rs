use regex::Regex;
use vmux_api::protocol::CopyModeKey;

use crate::emulator::{EmulatorMetrics, EmulatorRow, TerminalEmulator};
use crate::grid::CellFlags;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CopyModeSearch {
    pub(super) query: String,
    pub(super) forward: bool,
}

pub(super) struct CopyModeSearchOutcome {
    pub(super) target: Option<(u16, i32)>,
    pub(super) updated: Option<CopyModeSearch>,
}

pub(super) struct CopyModeSearchRequest<'a>(
    pub(super) &'a CopyModeKey,
    pub(super) u16,
    pub(super) u16,
    pub(super) Option<&'a CopyModeSearch>,
    pub(super) &'a TerminalEmulator,
);

impl From<CopyModeSearchRequest<'_>> for Option<CopyModeSearchOutcome> {
    fn from(
        CopyModeSearchRequest(key, cur_col, cur_row, last_search, emulator): CopyModeSearchRequest<
            '_,
        >,
    ) -> Self {
        match key {
            CopyModeKey::SearchForward(query) => {
                let state = CopyModeSearch {
                    query: query.clone(),
                    forward: true,
                };
                let target = GridSearch::from((emulator, query.as_str(), cur_col, cur_row, true)).0;
                Some(CopyModeSearchOutcome {
                    target,
                    updated: Some(state),
                })
            }
            CopyModeKey::SearchBackward(query) => {
                let state = CopyModeSearch {
                    query: query.clone(),
                    forward: false,
                };
                let target =
                    GridSearch::from((emulator, query.as_str(), cur_col, cur_row, false)).0;
                Some(CopyModeSearchOutcome {
                    target,
                    updated: Some(state),
                })
            }
            CopyModeKey::SearchNext | CopyModeKey::SearchPrev => {
                let repeat_same = matches!(key, CopyModeKey::SearchNext);
                let target = last_search.and_then(|last| {
                    let forward = if repeat_same {
                        last.forward
                    } else {
                        !last.forward
                    };
                    GridSearch::from((emulator, last.query.as_str(), cur_col, cur_row, forward)).0
                });
                Some(CopyModeSearchOutcome {
                    target,
                    updated: None,
                })
            }
            CopyModeKey::GotoLine(line_number) => {
                let metrics = EmulatorMetrics::from(emulator);
                let (top, bottom) = (metrics.top_line, metrics.bottom_line);
                let span = (bottom - top).max(0) as u32;
                let offset = line_number.saturating_sub(1).min(span) as i32;
                let target_line = (top + offset).clamp(top, bottom);
                let col = EmulatorRow::from((emulator, target_line))
                    .0
                    .and_then(|line| line.cells.iter().position(|cell| !cell.ch.is_whitespace()))
                    .map_or(0, |col| col as u16);
                Some(CopyModeSearchOutcome {
                    target: Some((col, target_line)),
                    updated: None,
                })
            }
            _ => None,
        }
    }
}

struct LineMatches(Vec<u16>);

impl From<(&TerminalEmulator, &Regex, i32)> for LineMatches {
    fn from((emulator, regex, line_idx): (&TerminalEmulator, &Regex, i32)) -> Self {
        let Some(row) = EmulatorRow::from((emulator, line_idx)).0 else {
            return Self(Vec::new());
        };
        let mut text = String::with_capacity(row.cells.len());
        let mut cols = Vec::with_capacity(row.cells.len());
        for (col, cell) in row.cells.iter().enumerate() {
            if (cell.flags & CellFlags::WIDE_CHAR_SPACER) != CellFlags::EMPTY {
                continue;
            }
            text.push(cell.ch);
            cols.push(col as u16);
        }
        if text.is_empty() {
            return Self(Vec::new());
        }
        let mut found = Vec::new();
        for matched in regex.find_iter(&text) {
            let Some(prefix) = text.get(..matched.start()) else {
                continue;
            };
            let char_idx = prefix.chars().count();
            if let Some(&col) = cols.get(char_idx) {
                found.push(col);
            }
        }
        Self(found)
    }
}

struct GridSearch(Option<(u16, i32)>);

impl From<(&TerminalEmulator, &str, u16, u16, bool)> for GridSearch {
    fn from(
        (emulator, query, cur_col, cur_row, forward): (&TerminalEmulator, &str, u16, u16, bool),
    ) -> Self {
        if query.is_empty() {
            return Self(None);
        }
        let Some(regex) = Regex::new(query)
            .ok()
            .or_else(|| Regex::new(&regex::escape(query)).ok())
        else {
            return Self(None);
        };
        let metrics = EmulatorMetrics::from(emulator);
        let (top, bottom) = (metrics.top_line, metrics.bottom_line);
        if top > bottom {
            return Self(None);
        }
        let cur_line = (i32::from(cur_row) - metrics.display_offset).clamp(top, bottom);
        if forward {
            if let Some(col) = LineMatches::from((emulator, &regex, cur_line))
                .0
                .into_iter()
                .find(|&col| col > cur_col)
            {
                return Self(Some((col, cur_line)));
            }
            for line_idx in (cur_line + 1)..=bottom {
                if let Some(&col) = LineMatches::from((emulator, &regex, line_idx)).0.first() {
                    return Self(Some((col, line_idx)));
                }
            }
            for line_idx in top..cur_line {
                if let Some(&col) = LineMatches::from((emulator, &regex, line_idx)).0.first() {
                    return Self(Some((col, line_idx)));
                }
            }
            return Self(
                LineMatches::from((emulator, &regex, cur_line))
                    .0
                    .into_iter()
                    .find(|&col| col <= cur_col)
                    .map(|col| (col, cur_line)),
            );
        }
        if let Some(col) = LineMatches::from((emulator, &regex, cur_line))
            .0
            .into_iter()
            .rev()
            .find(|&col| col < cur_col)
        {
            return Self(Some((col, cur_line)));
        }
        for line_idx in (top..cur_line).rev() {
            if let Some(&col) = LineMatches::from((emulator, &regex, line_idx)).0.last() {
                return Self(Some((col, line_idx)));
            }
        }
        for line_idx in ((cur_line + 1)..=bottom).rev() {
            if let Some(&col) = LineMatches::from((emulator, &regex, line_idx)).0.last() {
                return Self(Some((col, line_idx)));
            }
        }
        Self(
            LineMatches::from((emulator, &regex, cur_line))
                .0
                .into_iter()
                .rev()
                .find(|&col| col >= cur_col)
                .map(|col| (col, cur_line)),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use tokio::sync::broadcast;
    use vmux_api::protocol::CopyModeKey;

    use super::super::{
        CopyModeKeyApply, CopyModeKeyOutcome, CopyModeState, ProcessCopyMode, ProcessSelection,
    };
    use crate::emulator::TerminalEmulator;
    use crate::pty::PtyInputWriter;
    use crate::viewport::ProcessViewport;

    fn test_emulator(cols: u16, rows: u16, data: &[u8]) -> (TerminalEmulator, PtyInputWriter) {
        let (tx, _) = broadcast::channel(8);
        let writer = PtyInputWriter::from(Box::new(io::sink()) as Box<dyn io::Write + Send>);
        let mut emulator = TerminalEmulator::new(cols, rows, tx);
        emulator.advance_term_only(data);
        (emulator, writer)
    }

    #[test]
    fn search_forward_backward_next_prev_and_invalid_regex_fallback() {
        let (mut emu, mut writer) =
            test_emulator(30, 4, b"alpha [err] one\r\nbeta [err] two\r\ngamma");
        let mut cm = ProcessCopyMode {
            state: Some(CopyModeState::from((&emu, 30, 4))),
        };
        let mut sel = ProcessSelection::default();
        let mut vp = ProcessViewport::default();
        let apply = CopyModeKeyApply { cols: 30, rows: 4 };
        cm.state.as_mut().unwrap().cursor = (0, 0);

        let _ = CopyModeKeyOutcome::from((
            apply,
            &mut cm,
            CopyModeKey::SearchForward("[err".into()),
            &mut emu,
            &mut writer,
            &mut sel,
            &mut vp,
        ));
        assert_eq!(cm.state.as_ref().unwrap().cursor, (6, 0));

        let _ = CopyModeKeyOutcome::from((
            apply,
            &mut cm,
            CopyModeKey::SearchNext,
            &mut emu,
            &mut writer,
            &mut sel,
            &mut vp,
        ));
        assert_eq!(cm.state.as_ref().unwrap().cursor, (5, 1));

        let _ = CopyModeKeyOutcome::from((
            apply,
            &mut cm,
            CopyModeKey::SearchNext,
            &mut emu,
            &mut writer,
            &mut sel,
            &mut vp,
        ));
        assert_eq!(cm.state.as_ref().unwrap().cursor, (6, 0));

        let _ = CopyModeKeyOutcome::from((
            apply,
            &mut cm,
            CopyModeKey::SearchPrev,
            &mut emu,
            &mut writer,
            &mut sel,
            &mut vp,
        ));
        assert_eq!(cm.state.as_ref().unwrap().cursor, (5, 1));

        let _ = CopyModeKeyOutcome::from((
            apply,
            &mut cm,
            CopyModeKey::SearchBackward("alpha|gamma".into()),
            &mut emu,
            &mut writer,
            &mut sel,
            &mut vp,
        ));
        assert_eq!(cm.state.as_ref().unwrap().cursor, (0, 0));
    }

    #[test]
    fn goto_line_and_block_selection_copy_rectangular_region() {
        let (mut emu, mut writer) = test_emulator(20, 4, b"0123456789\r\nabcdefghij\r\nABCDEFGHIJ");
        let mut cm = ProcessCopyMode {
            state: Some(CopyModeState::from((&emu, 20, 4))),
        };
        let mut sel = ProcessSelection::default();
        let mut vp = ProcessViewport::default();
        let apply = CopyModeKeyApply { cols: 20, rows: 4 };

        let _ = CopyModeKeyOutcome::from((
            apply,
            &mut cm,
            CopyModeKey::GotoLine(1),
            &mut emu,
            &mut writer,
            &mut sel,
            &mut vp,
        ));
        assert_eq!(cm.state.as_ref().unwrap().cursor, (0, 0));

        for key in [
            CopyModeKey::Right,
            CopyModeKey::Right,
            CopyModeKey::ToggleBlockSelection,
            CopyModeKey::Down,
            CopyModeKey::Down,
            CopyModeKey::Right,
            CopyModeKey::Right,
        ] {
            let _ = CopyModeKeyOutcome::from((
                apply,
                &mut cm,
                key,
                &mut emu,
                &mut writer,
                &mut sel,
                &mut vp,
            ));
        }
        assert!(sel.0.unwrap().is_block);

        let CopyModeKeyOutcome(exited, copied) = CopyModeKeyOutcome::from((
            apply,
            &mut cm,
            CopyModeKey::Copy,
            &mut emu,
            &mut writer,
            &mut sel,
            &mut vp,
        ));
        assert!(exited);
        assert_eq!(copied.as_deref(), Some("234\ncde\nCDE"));
    }
}
