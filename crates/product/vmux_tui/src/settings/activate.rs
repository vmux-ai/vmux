use serde_json::json;

use super::navigation::SettingsNavigation;
use super::steps::SettingsValueStep;
use super::{FocusColumn, SettingsModal, SettingsMutation, SettingsRow};

pub(super) struct SettingsRowActivator<'a>(pub(super) &'a [SettingsRow]);

impl SettingsRowActivator<'_> {
    pub(super) fn handle_horizontal(
        self,
        modal: &mut SettingsModal,
        delta: isize,
    ) -> Option<SettingsMutation> {
        if modal.focus == FocusColumn::Sections {
            if delta > 0 {
                modal.focus = FocusColumn::Fields;
                SettingsNavigation::select_first_interactive(modal, self.0);
            }
            return None;
        }
        if !modal.adjusting {
            if delta < 0 {
                modal.focus = FocusColumn::Sections;
            }
            return None;
        }
        let row = self.0.get(modal.row_index)?;
        Self::step_row(row, delta)
    }

    fn step_row(row: &SettingsRow, delta: isize) -> Option<SettingsMutation> {
        let step_val = SettingsValueStep { delta };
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
            } => step_val.step_select(path, value, options),
            SettingsRow::ColorScheme { path, value, .. } => step_val.step_color_scheme(path, value),
            SettingsRow::Number {
                path,
                value,
                step,
                integer,
                min,
                max,
                ..
            } => step_val.step_number(path, value, *step, *integer, (*min, *max)),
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

    pub(super) fn activate_current(self, modal: &mut SettingsModal) -> Option<SettingsMutation> {
        if modal.focus == FocusColumn::Sections {
            modal.focus = FocusColumn::Fields;
            SettingsNavigation::select_first_interactive(modal, self.0);
            return None;
        }
        if modal.adjusting {
            modal.adjusting = false;
            return None;
        }
        let row = self.0.get(modal.row_index)?;
        match row {
            SettingsRow::Toggle { path, value, .. } => Some(SettingsMutation::Update {
                path: path.clone(),
                value: json!(!*value),
            }),
            SettingsRow::Select { .. }
            | SettingsRow::ColorScheme { .. }
            | SettingsRow::Number { .. } => {
                modal.adjusting = true;
                None
            }
            SettingsRow::Text { path, value, .. } if Self::is_path_field(path, value) => {
                Some(SettingsMutation::OpenPathPicker {
                    path: path.clone(),
                    current: value.clone(),
                })
            }
            SettingsRow::Text { path, value, .. } => {
                modal.editing = Some((path.clone(), value.clone()));
                None
            }
            SettingsRow::Heading { .. }
            | SettingsRow::ReadOnly { .. }
            | SettingsRow::Binding { .. } => None,
        }
    }
}
