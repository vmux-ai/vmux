use vmux_setting::state::SettingsUiState;

use crate::render::HitMap;

use super::{FocusColumn, SettingsModal, SettingsMutation, SettingsRow};

impl SettingsModal {
    pub fn handle_scroll(&mut self, delta: i32, state: &SettingsUiState) {
        let rows = self.current_rows(state);
        self.clamp_indices(state.sections.len(), &rows);
        if self.focus == FocusColumn::Sections {
            self.move_vertical(if delta < 0 { -1 } else { 1 }, state, &rows);
        } else {
            let step = if delta < 0 { -3 } else { 3 };
            self.move_row(step, state, &rows);
        }
    }

    pub fn handle_click(
        &mut self,
        col: u16,
        row: u16,
        hits: &HitMap,
        state: &SettingsUiState,
    ) -> (bool, Option<SettingsMutation>) {
        if let Some(modal) = hits.settings_modal_rect
            && !modal.contains(col, row)
        {
            return (true, None);
        }
        for &(y, section_idx) in &hits.settings_section_rows {
            if y == row && col < hits.settings_split_x {
                self.section_index = section_idx;
                self.row_index = 0;
                self.row_scroll = 0;
                self.editing = None;
                self.adjusting = false;
                self.focus = FocusColumn::Sections;
                let rows = self.current_rows(state);
                self.select_first_interactive(&rows);
                return (false, None);
            }
        }
        for &(y, row_idx) in &hits.settings_field_rows {
            if y == row && col >= hits.settings_split_x {
                let same_row = self.focus == FocusColumn::Fields && self.row_index == row_idx;
                self.focus = FocusColumn::Fields;
                self.row_index = row_idx;
                self.editing = None;
                let rows = self.current_rows(state);
                return (false, self.click_row(&rows, same_row));
            }
        }
        (false, None)
    }

    fn click_row(&mut self, rows: &[SettingsRow], same_row: bool) -> Option<SettingsMutation> {
        let row = rows.get(self.row_index)?;
        match row {
            SettingsRow::Select { .. }
            | SettingsRow::ColorScheme { .. }
            | SettingsRow::Number { .. } => {
                if same_row {
                    self.adjusting = !self.adjusting;
                } else {
                    self.adjusting = false;
                }
                None
            }
            _ => {
                self.adjusting = false;
                self.activate_current(rows)
            }
        }
    }
}
