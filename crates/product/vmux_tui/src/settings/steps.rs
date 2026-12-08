use serde_json::json;
use vmux_setting::state::{SettingsSelectOption, SettingsUiState};

use crate::theme::ThemePreset;

use super::{SettingsModal, SettingsMutation, SettingsRow};

impl SettingsModal {
    pub(super) fn step_select(
        path: &str,
        current: &str,
        options: &[SettingsSelectOption],
        delta: isize,
    ) -> Option<SettingsMutation> {
        if options.is_empty() {
            return None;
        }
        let pos = options
            .iter()
            .position(|opt| opt.value == current)
            .unwrap_or(0) as isize;
        let next = (pos + delta).rem_euclid(options.len() as isize) as usize;
        Some(SettingsMutation::Update {
            path: path.to_owned(),
            value: json!(options[next].value),
        })
    }

    pub(super) fn step_color_scheme(
        path: &str,
        current: &str,
        delta: isize,
    ) -> Option<SettingsMutation> {
        let all = ThemePreset::ALL;
        let pos = all
            .iter()
            .position(|preset| preset.id() == current)
            .unwrap_or(0) as isize;
        let next = (pos + delta).rem_euclid(all.len() as isize) as usize;
        Some(SettingsMutation::Update {
            path: path.to_owned(),
            value: json!(all[next].id()),
        })
    }

    pub(super) fn step_number(
        path: &str,
        current: &str,
        step: f64,
        integer: bool,
        bounds: (Option<f64>, Option<f64>),
        delta: isize,
    ) -> Option<SettingsMutation> {
        let parsed = current.trim().parse::<f64>().unwrap_or(0.0);
        let inc = if step > 0.0 { step } else { 1.0 };
        let next = (parsed + inc * (delta as f64)).max(bounds.0.unwrap_or(0.0));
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

    pub(super) fn clamp_indices(&mut self, section_count: usize, rows: &[SettingsRow]) {
        if section_count == 0 {
            self.section_index = 0;
        } else if self.section_index >= section_count {
            self.section_index = section_count - 1;
        }
        if rows.is_empty() {
            self.row_index = 0;
            self.adjusting = false;
        } else if self.row_index >= rows.len() {
            self.row_index = rows.len() - 1;
            self.adjusting = false;
        }
    }

    pub(super) fn current_rows(&self, state: &SettingsUiState) -> Vec<SettingsRow> {
        let index = self
            .section_index
            .min(state.sections.len().saturating_sub(1));
        self.rows_for_section(state, index)
    }

    pub(super) fn rows_for_section(
        &self,
        state: &SettingsUiState,
        index: usize,
    ) -> Vec<SettingsRow> {
        let Some(section) = state.sections.get(index) else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        for &field_id in &section.fields {
            Self::push_field_rows(state, field_id, &mut rows);
        }
        if section.id == "shortcuts" {
            Self::push_tui_shortcuts(&mut rows);
        }
        rows
    }
}
