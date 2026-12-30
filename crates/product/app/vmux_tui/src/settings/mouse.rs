use vmux_setting::state::SettingsUiState;

use crate::render::HitMap;

use super::activate::SettingsRowActivator;
use super::navigation::SettingsNavigation;
use super::rows::SettingsRowList;
use super::{FocusColumn, SettingsModal, SettingsMutation, SettingsRow};

pub struct SettingsPointerInput<'a>(
    pub u16,
    pub u16,
    pub i32,
    pub &'a mut SettingsModal,
    pub &'a HitMap,
    pub &'a SettingsUiState,
);

impl From<&mut SettingsPointerInput<'_>> for () {
    fn from(input: &mut SettingsPointerInput<'_>) -> Self {
        let modal = &mut *input.3;
        let state = input.5;
        let rows = Vec::<SettingsRow>::from(SettingsRowList {
            state,
            section_index: modal.section_index,
        });
        () = <()>::from(SettingsNavigation(modal, Some(state), &rows, 0));
        let step = if modal.focus == FocusColumn::Sections {
            if input.2 < 0 { -1 } else { 1 }
        } else if input.2 < 0 {
            -3
        } else {
            3
        };
        () = <()>::from(SettingsNavigation(modal, Some(state), &rows, step));
    }
}

impl From<SettingsPointerInput<'_>> for (bool, Option<SettingsMutation>) {
    fn from(
        SettingsPointerInput(col, row, _, modal, hits, state): SettingsPointerInput<'_>,
    ) -> Self {
        if let Some(modal_rect) = hits.settings_modal_rect
            && !(col >= modal_rect.x
                && col < modal_rect.x.saturating_add(modal_rect.w)
                && row >= modal_rect.y
                && row < modal_rect.y.saturating_add(modal_rect.h))
        {
            return (true, None);
        }
        for &(y, section_idx) in &hits.settings_section_rows {
            if y == row && col < hits.settings_split_x {
                modal.section_index = section_idx;
                modal.row_index = 0;
                modal.row_scroll = 0;
                modal.editing = None;
                modal.adjusting = false;
                modal.focus = FocusColumn::Sections;
                let rows = Vec::<SettingsRow>::from(SettingsRowList {
                    state,
                    section_index: modal.section_index,
                });
                () = <()>::from(SettingsNavigation(modal, None, &rows, 0));
                return (false, None);
            }
        }
        for &(y, row_idx) in &hits.settings_field_rows {
            if y == row && col >= hits.settings_split_x {
                let same_row = modal.focus == FocusColumn::Fields && modal.row_index == row_idx;
                modal.focus = FocusColumn::Fields;
                modal.row_index = row_idx;
                modal.editing = None;
                let rows = Vec::<SettingsRow>::from(SettingsRowList {
                    state,
                    section_index: modal.section_index,
                });
                let mutation = match rows.get(modal.row_index) {
                    Some(
                        SettingsRow::Select { .. }
                        | SettingsRow::ColorScheme { .. }
                        | SettingsRow::Number { .. },
                    ) => {
                        modal.adjusting = same_row && !modal.adjusting;
                        None
                    }
                    Some(_) => {
                        modal.adjusting = false;
                        SettingsMutation::try_from((SettingsRowActivator(&rows), modal)).ok()
                    }
                    None => None,
                };
                return (false, mutation);
            }
        }
        (false, None)
    }
}
