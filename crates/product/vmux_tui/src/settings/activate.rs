use serde_json::json;

use super::{FocusColumn, SettingsModal, SettingsMutation, SettingsRow};

impl SettingsModal {
    pub(super) fn handle_horizontal(
        &mut self,
        delta: isize,
        rows: &[SettingsRow],
    ) -> Option<SettingsMutation> {
        if self.focus == FocusColumn::Sections {
            if delta > 0 {
                self.focus = FocusColumn::Fields;
                self.select_first_interactive(rows);
            }
            return None;
        }
        if !self.adjusting {
            if delta < 0 {
                self.focus = FocusColumn::Sections;
            }
            return None;
        }
        let row = rows.get(self.row_index)?;
        Self::step_row(row, delta)
    }

    fn step_row(row: &SettingsRow, delta: isize) -> Option<SettingsMutation> {
        match row {
            SettingsRow::Toggle { path, value, .. } => Some(SettingsMutation::Update {
                path: path.clone(),
                value: json!(!*value),
            }),
            SettingsRow::Select {
                path,
                value,
                options,
                ..
            } => Self::step_select(path, value, options, delta),
            SettingsRow::ColorScheme { path, value, .. } => {
                Self::step_color_scheme(path, value, delta)
            }
            SettingsRow::Number {
                path,
                value,
                step,
                integer,
                min,
                max,
                ..
            } => Self::step_number(path, value, *step, *integer, (*min, *max), delta),
            _ => None,
        }
    }

    pub(super) fn is_path_field(path: &str, value: &str) -> bool {
        let last = path.rsplit('.').next().unwrap_or(path);
        matches!(
            last,
            "path" | "directory" | "dir" | "startup_dir" | "cwd" | "root" | "folder"
        ) || value.starts_with('/')
            || value.starts_with("~/")
    }

    pub(super) fn activate_current(&mut self, rows: &[SettingsRow]) -> Option<SettingsMutation> {
        if self.focus == FocusColumn::Sections {
            self.focus = FocusColumn::Fields;
            self.select_first_interactive(rows);
            return None;
        }
        if self.adjusting {
            self.adjusting = false;
            return None;
        }
        let row = rows.get(self.row_index)?;
        match row {
            SettingsRow::Toggle { path, value, .. } => Some(SettingsMutation::Update {
                path: path.clone(),
                value: json!(!*value),
            }),
            SettingsRow::Select { .. }
            | SettingsRow::ColorScheme { .. }
            | SettingsRow::Number { .. } => {
                self.adjusting = true;
                None
            }
            SettingsRow::Text { path, value, .. } if Self::is_path_field(path, value) => {
                Some(SettingsMutation::OpenPathPicker {
                    path: path.clone(),
                    current: value.clone(),
                })
            }
            SettingsRow::Text { path, value, .. } => {
                self.editing = Some((path.clone(), value.clone()));
                None
            }
            SettingsRow::Heading { .. }
            | SettingsRow::ReadOnly { .. }
            | SettingsRow::Binding { .. } => None,
        }
    }
}
