use vmux_setting::state::SettingsUiState;

use super::rows::SettingsRowList;
use super::{FocusColumn, SettingsModal, SettingsRow};

pub(super) struct SettingsNavigation<'a>(
    pub(super) &'a mut SettingsModal,
    pub(super) Option<&'a SettingsUiState>,
    pub(super) &'a [SettingsRow],
    pub(super) isize,
);

impl From<SettingsNavigation<'_>> for () {
    fn from(SettingsNavigation(modal, state, rows, delta): SettingsNavigation<'_>) -> Self {
        let Some(state) = state else {
            if rows.get(modal.row_index).is_some_and(bool::from) {
                return;
            }
            modal.row_index = rows.iter().position(bool::from).unwrap_or(0);
            return;
        };
        let section_count = state.sections.len();
        if delta == 0 {
            if section_count == 0 {
                modal.section_index = 0;
            } else if modal.section_index >= section_count {
                modal.section_index = section_count - 1;
            }
            if rows.is_empty() {
                modal.row_index = 0;
                modal.adjusting = false;
            } else if modal.row_index >= rows.len() {
                modal.row_index = rows.len() - 1;
                modal.adjusting = false;
            }
            return;
        }
        modal.adjusting = false;
        if modal.focus == FocusColumn::Sections {
            if section_count == 0 {
                return;
            }
            let next =
                (modal.section_index as isize + delta).rem_euclid(section_count as isize) as usize;
            modal.section_index = next;
            modal.row_index = 0;
            modal.row_scroll = 0;
            return;
        }
        let step = if delta < 0 { -1isize } else { 1isize };
        let steps_count = delta.unsigned_abs();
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
                && !bool::from(&rows[candidate as usize])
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
        if section_count <= 1 {
            if idx >= 0 {
                modal.row_index = idx as usize;
            }
            return;
        }
        let mut next_section = modal.section_index as isize + step;
        while next_section >= 0 && (next_section as usize) < section_count {
            let candidate_rows = Vec::<SettingsRow>::from(SettingsRowList {
                state,
                section_index: next_section as usize,
            });
            let target = if step > 0 {
                candidate_rows.iter().position(bool::from)
            } else {
                candidate_rows.iter().rposition(bool::from)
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
