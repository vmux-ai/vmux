use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line},
    term::cell::Flags as CellFlags,
};
use regex::Regex;
use vmux_api::protocol::CopyModeKey;

use crate::emulator::TerminalEmulator;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CopyModeSearch {
    pub(super) query: String,
    pub(super) forward: bool,
}

pub(super) struct CopyModeSearchOutcome {
    pub(super) target: Option<(u16, i32)>,
    pub(super) updated: Option<CopyModeSearch>,
}

pub(super) struct GridSearch<'a>(pub(super) &'a TerminalEmulator);

impl CopyModeSearch {
    pub(super) fn resolve_target(
        key: &CopyModeKey,
        cur_col: u16,
        cur_row: u16,
        last_search: Option<&Self>,
        emulator: &TerminalEmulator,
    ) -> Option<CopyModeSearchOutcome> {
        match key {
            CopyModeKey::SearchForward(query) => {
                let state = Self {
                    query: query.clone(),
                    forward: true,
                };
                let target = GridSearch(emulator).find(query, cur_col, cur_row, true);
                Some(CopyModeSearchOutcome {
                    target,
                    updated: Some(state),
                })
            }
            CopyModeKey::SearchBackward(query) => {
                let state = Self {
                    query: query.clone(),
                    forward: false,
                };
                let target = GridSearch(emulator).find(query, cur_col, cur_row, false);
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
                    GridSearch(emulator).find(&last.query, cur_col, cur_row, forward)
                });
                Some(CopyModeSearchOutcome {
                    target,
                    updated: None,
                })
            }
            CopyModeKey::GotoLine(line_number) => {
                let target = Self::goto_line_target(emulator, *line_number);
                Some(CopyModeSearchOutcome {
                    target: Some(target),
                    updated: None,
                })
            }
            _ => None,
        }
    }

    fn goto_line_target(emulator: &TerminalEmulator, line_number: u32) -> (u16, i32) {
        let (top, bottom) = emulator.grid_bounds();
        let span = (bottom - top).max(0) as u32;
        let offset = line_number.saturating_sub(1).min(span) as i32;
        let target_line = (top + offset).clamp(top, bottom);
        let grid = emulator.term.grid();
        let col = if target_line < grid.topmost_line().0 || target_line > grid.bottommost_line().0 {
            0
        } else {
            let line = &grid[Line(target_line)];
            (0..grid.columns())
                .find(|&col| !line[Column(col)].c.is_whitespace())
                .map_or(0, |col| col as u16)
        };
        (col, target_line)
    }
}

impl GridSearch<'_> {
    fn compile(query: &str) -> Option<Regex> {
        if query.is_empty() {
            return None;
        }
        Regex::new(query)
            .ok()
            .or_else(|| Regex::new(&regex::escape(query)).ok())
    }

    fn matches_in_line(&self, regex: &Regex, line_idx: i32) -> Vec<u16> {
        let grid = self.0.term.grid();
        let num_cols = grid.columns();
        if line_idx < grid.topmost_line().0 || line_idx > grid.bottommost_line().0 {
            return Vec::new();
        }
        let row = &grid[Line(line_idx)];
        let mut text = String::with_capacity(num_cols);
        let mut cols = Vec::with_capacity(num_cols);
        for col in 0..num_cols {
            let cell = &row[Column(col)];
            if cell.flags.contains(CellFlags::WIDE_CHAR_SPACER) {
                continue;
            }
            text.push(cell.c);
            cols.push(col as u16);
        }
        if text.is_empty() {
            return Vec::new();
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
        found
    }

    fn find(&self, query: &str, cur_col: u16, cur_row: u16, forward: bool) -> Option<(u16, i32)> {
        let regex = Self::compile(query)?;
        let (top, bottom) = self.0.grid_bounds();
        if top > bottom {
            return None;
        }
        let cur_line = (i32::from(cur_row) - self.0.display_offset()).clamp(top, bottom);
        if forward {
            if let Some(col) = self
                .matches_in_line(&regex, cur_line)
                .into_iter()
                .find(|&col| col > cur_col)
            {
                return Some((col, cur_line));
            }
            for line_idx in (cur_line + 1)..=bottom {
                if let Some(&col) = self.matches_in_line(&regex, line_idx).first() {
                    return Some((col, line_idx));
                }
            }
            for line_idx in top..cur_line {
                if let Some(&col) = self.matches_in_line(&regex, line_idx).first() {
                    return Some((col, line_idx));
                }
            }
            return self
                .matches_in_line(&regex, cur_line)
                .into_iter()
                .find(|&col| col <= cur_col)
                .map(|col| (col, cur_line));
        }
        if let Some(col) = self
            .matches_in_line(&regex, cur_line)
            .into_iter()
            .rev()
            .find(|&col| col < cur_col)
        {
            return Some((col, cur_line));
        }
        for line_idx in (top..cur_line).rev() {
            if let Some(&col) = self.matches_in_line(&regex, line_idx).last() {
                return Some((col, line_idx));
            }
        }
        for line_idx in ((cur_line + 1)..=bottom).rev() {
            if let Some(&col) = self.matches_in_line(&regex, line_idx).last() {
                return Some((col, line_idx));
            }
        }
        self.matches_in_line(&regex, cur_line)
            .into_iter()
            .rev()
            .find(|&col| col >= cur_col)
            .map(|col| (col, cur_line))
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use tokio::sync::broadcast;
    use vmux_api::protocol::CopyModeKey;

    use super::super::{CopyModeKeyApply, CopyModeState, ProcessCopyMode, ProcessSelection};
    use crate::emulator::TerminalEmulator;
    use crate::pty::PtyInputWriter;
    use crate::viewport::ProcessViewport;

    fn test_emulator(cols: u16, rows: u16, data: &[u8]) -> (TerminalEmulator, PtyInputWriter) {
        let (tx, _) = broadcast::channel(8);
        let writer = PtyInputWriter::new(Box::new(io::sink()));
        let mut emulator = TerminalEmulator::new(cols, rows, writer.clone(), tx);
        emulator.advance_term_only(data);
        (emulator, writer)
    }

    #[test]
    fn search_forward_backward_next_prev_and_invalid_regex_fallback() {
        let (mut emu, writer) = test_emulator(30, 4, b"alpha [err] one\r\nbeta [err] two\r\ngamma");
        let mut cm = ProcessCopyMode {
            state: Some(CopyModeState::enter(&emu, 30, 4)),
        };
        let mut sel = ProcessSelection::default();
        let mut vp = ProcessViewport::default();
        let apply = CopyModeKeyApply { cols: 30, rows: 4 };
        cm.state.as_mut().unwrap().cursor = (0, 0);

        apply.apply_key(
            &mut cm,
            CopyModeKey::SearchForward("[err".into()),
            &mut emu,
            &writer,
            &mut sel,
            &mut vp,
        );
        assert_eq!(cm.state.as_ref().unwrap().cursor, (6, 0));

        apply.apply_key(
            &mut cm,
            CopyModeKey::SearchNext,
            &mut emu,
            &writer,
            &mut sel,
            &mut vp,
        );
        assert_eq!(cm.state.as_ref().unwrap().cursor, (5, 1));

        apply.apply_key(
            &mut cm,
            CopyModeKey::SearchNext,
            &mut emu,
            &writer,
            &mut sel,
            &mut vp,
        );
        assert_eq!(cm.state.as_ref().unwrap().cursor, (6, 0));

        apply.apply_key(
            &mut cm,
            CopyModeKey::SearchPrev,
            &mut emu,
            &writer,
            &mut sel,
            &mut vp,
        );
        assert_eq!(cm.state.as_ref().unwrap().cursor, (5, 1));

        apply.apply_key(
            &mut cm,
            CopyModeKey::SearchBackward("alpha|gamma".into()),
            &mut emu,
            &writer,
            &mut sel,
            &mut vp,
        );
        assert_eq!(cm.state.as_ref().unwrap().cursor, (0, 0));
    }

    #[test]
    fn goto_line_and_block_selection_copy_rectangular_region() {
        let (mut emu, writer) = test_emulator(20, 4, b"0123456789\r\nabcdefghij\r\nABCDEFGHIJ");
        let mut cm = ProcessCopyMode {
            state: Some(CopyModeState::enter(&emu, 20, 4)),
        };
        let mut sel = ProcessSelection::default();
        let mut vp = ProcessViewport::default();
        let apply = CopyModeKeyApply { cols: 20, rows: 4 };

        apply.apply_key(
            &mut cm,
            CopyModeKey::GotoLine(1),
            &mut emu,
            &writer,
            &mut sel,
            &mut vp,
        );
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
            apply.apply_key(&mut cm, key, &mut emu, &writer, &mut sel, &mut vp);
        }
        assert!(sel.0.unwrap().is_block);

        let (exited, copied) = apply.apply_key(
            &mut cm,
            CopyModeKey::Copy,
            &mut emu,
            &writer,
            &mut sel,
            &mut vp,
        );
        assert!(exited);
        assert_eq!(copied.as_deref(), Some("234\ncde\nCDE"));
    }
}
