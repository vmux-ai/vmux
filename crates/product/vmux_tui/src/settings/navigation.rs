use vmux_setting::state::SettingsUiState;

use super::rows::SettingsRowList;
use super::{FocusColumn, SettingsModal, SettingsRow};

pub(super) struct SettingsNavigation {
    pub(super) delta: isize,
}

impl SettingsNavigation {
    pub(super) fn move_vertical(
        self,
        modal: &mut SettingsModal,
        state: &SettingsUiState,
        rows: &[SettingsRow],
    ) {
        modal.adjusting = false;
        let section_count = state.sections.len();
        match modal.focus {
            FocusColumn::Sections => {
                if section_count == 0 {
                    return;
                }
                let next = (modal.section_index as isize + self.delta)
                    .rem_euclid(section_count as isize) as usize;
                modal.section_index = next;
                modal.row_index = 0;
                modal.row_scroll = 0;
            }
            FocusColumn::Fields => self.move_row(modal, state, rows),
        }
    }

    pub(super) fn select_first_interactive(modal: &mut SettingsModal, rows: &[SettingsRow]) {
        if rows
            .get(modal.row_index)
            .is_some_and(SettingsRow::is_selectable)
        {
            return;
        }
        if let Some(pos) = rows.iter().position(SettingsRow::is_selectable) {
            modal.row_index = pos;
        } else {
            modal.row_index = 0;
        }
    }

    pub(super) fn move_row(
        self,
        modal: &mut SettingsModal,
        state: &SettingsUiState,
        rows: &[SettingsRow],
    ) {
        modal.adjusting = false;
        let step = if self.delta < 0 { -1isize } else { 1isize };
        let steps_count = self.delta.unsigned_abs();
        let mut idx = if rows.is_empty() {
            -1isize
        } else {
            modal.row_index.min(rows.len() - 1) as isize
        };
        let mut spilled = false;
        for _ in 0..steps_count {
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
            modal.row_index = idx as usize;
            return;
        }
        let section_count = state.sections.len();
        if section_count <= 1 {
            if idx >= 0 {
                modal.row_index = idx as usize;
            }
            return;
        }
        let mut next_section = modal.section_index as isize + step;
        while next_section >= 0 && (next_section as usize) < section_count {
            let candidate_rows = SettingsRowList {
                state,
                section_index: next_section as usize,
            }
            .collect();
            let target = if step > 0 {
                candidate_rows.iter().position(SettingsRow::is_selectable)
            } else {
                candidate_rows.iter().rposition(SettingsRow::is_selectable)
            };
            if let Some(pos) = target {
                modal.section_index = next_section as usize;
                modal.row_index = pos;
                modal.row_scroll = if step > 0 { 0 } else { pos };
                return;
            }
            next_section += step;
        }
        if idx >= 0 {
            modal.row_index = idx as usize;
        }
    }
}
