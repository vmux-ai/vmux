use serde_json::json;

use super::navigation::SettingsNavigation;
use super::steps::SettingsValueStep;
use super::{FocusColumn, SettingsModal, SettingsMutation, SettingsRow};

pub(super) struct SettingsRowActivator<'a>(pub(super) &'a [SettingsRow]);

impl TryFrom<&SettingsRow> for () {
    type Error = ();

    fn try_from(row: &SettingsRow) -> Result<Self, Self::Error> {
        let SettingsRow::Text { path, value, .. } = row else {
            return Err(());
        };
        let last = path.rsplit('.').next().unwrap_or(path);
        if matches!(
            last,
            "path" | "directory" | "dir" | "startup_dir" | "cwd" | "root" | "folder"
        ) || value.starts_with('/')
            || value.starts_with("~/")
        {
            Ok(())
        } else {
            Err(())
        }
    }
}

impl TryFrom<(SettingsRowActivator<'_>, &mut SettingsModal, isize)> for SettingsMutation {
    type Error = ();

    fn try_from(
        (SettingsRowActivator(rows), modal, delta): (
            SettingsRowActivator<'_>,
            &mut SettingsModal,
            isize,
        ),
    ) -> Result<Self, Self::Error> {
        if modal.focus == FocusColumn::Sections {
            if delta > 0 {
                modal.focus = FocusColumn::Fields;
                () = <()>::from(SettingsNavigation(modal, None, rows, 0));
            }
            return Err(());
        }
        if !modal.adjusting {
            if delta < 0 {
                modal.focus = FocusColumn::Sections;
            }
            return Err(());
        }
        let row = rows.get(modal.row_index).ok_or(())?;
        SettingsMutation::try_from((SettingsValueStep { delta }, row))
    }
}

impl TryFrom<(SettingsRowActivator<'_>, &mut SettingsModal)> for SettingsMutation {
    type Error = ();

    fn try_from(
        (SettingsRowActivator(rows), modal): (SettingsRowActivator<'_>, &mut SettingsModal),
    ) -> Result<Self, Self::Error> {
        if modal.focus == FocusColumn::Sections {
            modal.focus = FocusColumn::Fields;
            () = <()>::from(SettingsNavigation(modal, None, rows, 0));
            return Err(());
        }
        if modal.adjusting {
            modal.adjusting = false;
            return Err(());
        }
        let row = rows.get(modal.row_index).ok_or(())?;
        match row {
            SettingsRow::Toggle { path, value, .. } => Ok(Self::Update {
                path: path.clone(),
                value: json!(!*value),
            }),
            SettingsRow::Select { .. }
            | SettingsRow::ColorScheme { .. }
            | SettingsRow::Number { .. } => {
                modal.adjusting = true;
                Err(())
            }
            SettingsRow::Text { path, value, .. } if <()>::try_from(row).is_ok() => {
                Ok(Self::OpenPathPicker {
                    path: path.clone(),
                    current: value.clone(),
                })
            }
            SettingsRow::Text { path, value, .. } => {
                modal.editing = Some((path.clone(), value.clone()));
                Err(())
            }
            SettingsRow::Heading { .. }
            | SettingsRow::ReadOnly { .. }
            | SettingsRow::Binding { .. } => Err(()),
        }
    }
}
