use vmux_setting::state::SettingsUiState;

use super::{FocusColumn, SettingsModal, SettingsRow};

impl SettingsModal {
    pub(super) fn move_vertical(
        &mut self,
        delta: isize,
        state: &SettingsUiState,
        rows: &[SettingsRow],
    ) {
        self.adjusting = false;
        let section_count = state.sections.len();
        match self.focus {
            FocusColumn::Sections => {
                if section_count == 0 {
                    return;
                }
                let next = (self.section_index as isize + delta).rem_euclid(section_count as isize)
                    as usize;
                self.section_index = next;
                self.row_index = 0;
                self.row_scroll = 0;
            }
            FocusColumn::Fields => self.move_row(delta, state, rows),
        }
    }

    pub(super) fn select_first_interactive(&mut self, rows: &[SettingsRow]) {
        if rows
            .get(self.row_index)
            .is_some_and(SettingsRow::is_selectable)
        {
            return;
        }
        if let Some(pos) = rows.iter().position(SettingsRow::is_selectable) {
            self.row_index = pos;
        } else {
            self.row_index = 0;
        }
    }

    pub(super) fn move_row(&mut self, delta: isize, state: &SettingsUiState, rows: &[SettingsRow]) {
        self.adjusting = false;
        let step = if delta < 0 { -1isize } else { 1isize };
        let steps = delta.unsigned_abs();
        let mut idx = if rows.is_empty() {
            -1isize
        } else {
            self.row_index.min(rows.len() - 1) as isize
        };
        let mut spilled = false;
        for _ in 0..steps {
            let mut candidate = idx + step;
            while candidate >= 0
                && (candidate as usize) < rows.len()
                && !rows[candidate as usize].is_selectable()
            {
                candidate += step;
            }
            if candidate >= 0 && (candidate as usize) < rows.len() {
                idx = candidate;
            } else {
                spilled = true;
                break;
            }
        }
        if !spilled && idx >= 0 {
            self.row_index = idx as usize;
            return;
        }
        let section_count = state.sections.len();
        if section_count <= 1 {
            if idx >= 0 {
                self.row_index = idx as usize;
            }
            return;
        }
        let mut next_section = self.section_index as isize + step;
        while next_section >= 0 && (next_section as usize) < section_count {
            let candidate_rows = self.rows_for_section(state, next_section as usize);
            let target = if step > 0 {
                candidate_rows.iter().position(SettingsRow::is_selectable)
            } else {
                candidate_rows.iter().rposition(SettingsRow::is_selectable)
            };
            if let Some(pos) = target {
                self.section_index = next_section as usize;
                self.row_index = pos;
                self.row_scroll = if step > 0 { 0 } else { pos };
                return;
            }
            next_section += step;
        }
        if idx >= 0 {
            self.row_index = idx as usize;
        }
    }
}
