use serde_json::json;
use vmux_setting::state::{SettingsSelectOption, SettingsUiState};

use crate::theme::ThemePreset;

use super::rows::SettingsRowList;
use super::{SettingsModal, SettingsMutation, SettingsRow};

pub(super) struct SettingsValueStep {
    pub(super) delta: isize,
}

impl SettingsValueStep {
    pub(super) fn step_select(
        self,
        path: &str,
        current: &str,
        options: &[SettingsSelectOption],
    ) -> Option<SettingsMutation> {
        if options.is_empty() {
            return None;
        }
        let pos = options
            .iter()
            .position(|opt| opt.value == current)
            .unwrap_or(0) as isize;
        let next = (pos + self.delta).rem_euclid(options.len() as isize) as usize;
        Some(SettingsMutation::Update {
            path: path.to_owned(),
            value: json!(options[next].value),
        })
    }

    pub(super) fn step_color_scheme(self, path: &str, current: &str) -> Option<SettingsMutation> {
        let all = ThemePreset::ALL;
        let pos = all
            .iter()
            .position(|preset| preset.id() == current)
            .unwrap_or(0) as isize;
        let next = (pos + self.delta).rem_euclid(all.len() as isize) as usize;
        Some(SettingsMutation::Update {
            path: path.to_owned(),
            value: json!(all[next].id()),
        })
    }

    pub(super) fn step_number(
        self,
        path: &str,
        current: &str,
        step: f64,
        integer: bool,
        bounds: (Option<f64>, Option<f64>),
    ) -> Option<SettingsMutation> {
        let parsed = current.trim().parse::<f64>().unwrap_or(0.0);
        let inc = if step > 0.0 { step } else { 1.0 };
        let next = (parsed + inc * (self.delta as f64)).max(bounds.0.unwrap_or(0.0));
        let next = bounds.1.map_or(next, |high| next.min(high));
        let value = if integer {
            json!(next.round() as i64)
        } else {
            json!((next * 100.0).round() / 100.0)
        };
        Some(SettingsMutation::Update {
            path: path.to_owned(),
            value,
        })
    }

    pub(super) fn clamp_indices(
        modal: &mut SettingsModal,
        section_count: usize,
        rows: &[SettingsRow],
    ) {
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
    }

    pub(super) fn current_rows(modal: &SettingsModal, state: &SettingsUiState) -> Vec<SettingsRow> {
        let index = modal
            .section_index
            .min(state.sections.len().saturating_sub(1));
        SettingsRowList {
            state,
            section_index: index,
        }
        .collect()
    }
}
