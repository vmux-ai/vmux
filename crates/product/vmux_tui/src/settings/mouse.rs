use vmux_setting::state::SettingsUiState;

use crate::render::HitMap;

use super::activate::SettingsRowActivator;
use super::navigation::SettingsNavigation;
use super::steps::SettingsValueStep;
use super::{FocusColumn, SettingsModal, SettingsMutation, SettingsRow};

pub struct SettingsPointerInput {
    pub col: u16,
    pub row: u16,
}

impl SettingsPointerInput {
    pub fn handle_scroll(modal: &mut SettingsModal, delta: i32, state: &SettingsUiState) {
        let rows = SettingsValueStep::current_rows(modal, state);
        SettingsValueStep::clamp_indices(modal, state.sections.len(), &rows);
        if modal.focus == FocusColumn::Sections {
            SettingsNavigation {
                delta: if delta < 0 { -1 } else { 1 },
            }
            .move_vertical(modal, state, &rows);
        } else {
            let step = if delta < 0 { -3 } else { 3 };
            SettingsNavigation { delta: step }.move_row(modal, state, &rows);
        }
    }

    pub fn handle_click(
        self,
        modal: &mut SettingsModal,
        hits: &HitMap,
        state: &SettingsUiState,
    ) -> (bool, Option<SettingsMutation>) {
        if let Some(modal_rect) = hits.settings_modal_rect
            && !modal_rect.contains(self.col, self.row)
        {
            return (true, None);
        }
        for &(y, section_idx) in &hits.settings_section_rows {
            if y == self.row && self.col < hits.settings_split_x {
                modal.section_index = section_idx;
                modal.row_index = 0;
                modal.row_scroll = 0;
                modal.editing = None;
                modal.adjusting = false;
                modal.focus = FocusColumn::Sections;
                let rows = SettingsValueStep::current_rows(modal, state);
                SettingsNavigation::select_first_interactive(modal, &rows);
                return (false, None);
            }
        }
        for &(y, row_idx) in &hits.settings_field_rows {
            if y == self.row && self.col >= hits.settings_split_x {
                let same_row = modal.focus == FocusColumn::Fields && modal.row_index == row_idx;
                modal.focus = FocusColumn::Fields;
                modal.row_index = row_idx;
                modal.editing = None;
                let rows = SettingsValueStep::current_rows(modal, state);
                return (false, Self::click_row(modal, &rows, same_row));
            }
        }
        (false, None)
    }

    fn click_row(
        modal: &mut SettingsModal,
        rows: &[SettingsRow],
        same_row: bool,
    ) -> Option<SettingsMutation> {
        let row = rows.get(modal.row_index)?;
        match row {
            SettingsRow::Select { .. }
            | SettingsRow::ColorScheme { .. }
            | SettingsRow::Number { .. } => {
                if same_row {
                    modal.adjusting = !modal.adjusting;
                } else {
                    modal.adjusting = false;
                }
                None
            }
            _ => {
                modal.adjusting = false;
                SettingsRowActivator(rows).activate_current(modal)
            }
        }
    }
}
