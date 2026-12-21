use bevy::ecs::system::SystemParam;
use bevy::prelude::{Entity, Query};
use vmux_setting::state::SettingsUiState;

use crate::render::HitMap;

use super::{FocusColumn, SettingsKeys, SettingsModal, SettingsMutation, SettingsRow};

#[derive(SystemParam)]
pub struct SettingsPointerInput<'w, 's> {
    pub(crate) modals: Query<'w, 's, (Entity, &'static mut SettingsModal)>,
}

impl SettingsPointerInput<'_, '_> {
    pub fn handle_scroll(&mut self, delta: i32, state: &SettingsUiState) -> bool {
        let Ok((_, mut modal)) = self.modals.single_mut() else {
            return false;
        };
        let mut keys = SettingsKeys(&mut modal);
        let rows = SettingsKeys::current_rows(keys.0, state);
        keys.clamp_indices(state.sections.len(), &rows);
        if keys.0.focus == FocusColumn::Sections {
            keys.move_vertical(if delta < 0 { -1 } else { 1 }, state, &rows);
        } else {
            let step = if delta < 0 { -3 } else { 3 };
            keys.move_row(step, state, &rows);
        }
        true
    }

    pub fn handle_click(
        &mut self,
        col: u16,
        row: u16,
        hits: &HitMap,
        state: &SettingsUiState,
    ) -> Option<(Entity, bool, Option<SettingsMutation>)> {
        let Ok((entity, mut modal)) = self.modals.single_mut() else {
            return None;
        };
        if let Some(modal_rect) = hits.settings_modal_rect
            && !modal_rect.contains(col, row)
        {
            return Some((entity, true, None));
        }
        for &(y, section_idx) in &hits.settings_section_rows {
            if y == row && col < hits.settings_split_x {
                modal.section_index = section_idx;
                modal.row_index = 0;
                modal.row_scroll = 0;
                modal.editing = None;
                modal.adjusting = false;
                modal.focus = FocusColumn::Sections;
                let rows = SettingsKeys::current_rows(&modal, state);
                SettingsKeys(&mut modal).select_first_interactive(&rows);
                return Some((entity, false, None));
            }
        }
        for &(y, row_idx) in &hits.settings_field_rows {
            if y == row && col >= hits.settings_split_x {
                let same_row = modal.focus == FocusColumn::Fields && modal.row_index == row_idx;
                modal.focus = FocusColumn::Fields;
                modal.row_index = row_idx;
                modal.editing = None;
                let rows = SettingsKeys::current_rows(&modal, state);
                return Some((entity, false, Self::click_row(&mut modal, &rows, same_row)));
            }
        }
        Some((entity, false, None))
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
                SettingsKeys(modal).activate_current(rows)
            }
        }
    }
}
