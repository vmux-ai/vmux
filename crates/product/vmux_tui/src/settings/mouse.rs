use bevy::ecs::system::SystemParam;
use bevy::prelude::{Entity, Query, With};
use vmux_ecs::UiState;
use vmux_setting::Settings;
use vmux_setting::state::SettingsUiState;

use crate::render::HitMap;

use super::activate::SettingsRowActivator;
use super::navigation::SettingsNavigation;
use super::steps::SettingsValueStep;
use super::{FocusColumn, SettingsModal, SettingsMutation, SettingsRow};

#[derive(SystemParam)]
pub struct SettingsPointerInput<'w, 's> {
    pub(crate) modals: Query<'w, 's, (Entity, &'static mut SettingsModal)>,
    pub(crate) settings_entities:
        Query<'w, 's, (Entity, &'static UiState<SettingsUiState>), With<Settings>>,
}

impl SettingsPointerInput<'_, '_> {
    pub fn handle_scroll(&mut self, delta: i32, state: &SettingsUiState) -> bool {
        let Ok((_, mut modal)) = self.modals.single_mut() else {
            return false;
        };
        let rows = SettingsValueStep::current_rows(&modal, state);
        SettingsValueStep::clamp_indices(&mut modal, state.sections.len(), &rows);
        if modal.focus == FocusColumn::Sections {
            SettingsNavigation {
                delta: if delta < 0 { -1 } else { 1 },
            }
            .move_vertical(&mut modal, state, &rows);
        } else {
            let step = if delta < 0 { -3 } else { 3 };
            SettingsNavigation { delta: step }.move_row(&mut modal, state, &rows);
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
                let rows = SettingsValueStep::current_rows(&modal, state);
                SettingsNavigation::select_first_interactive(&mut modal, &rows);
                return Some((entity, false, None));
            }
        }
        for &(y, row_idx) in &hits.settings_field_rows {
            if y == row && col >= hits.settings_split_x {
                let same_row = modal.focus == FocusColumn::Fields && modal.row_index == row_idx;
                modal.focus = FocusColumn::Fields;
                modal.row_index = row_idx;
                modal.editing = None;
                let rows = SettingsValueStep::current_rows(&modal, state);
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
                SettingsRowActivator(rows).activate_current(modal)
            }
        }
    }
}
