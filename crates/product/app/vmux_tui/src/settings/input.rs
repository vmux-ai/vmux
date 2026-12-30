use vmux_setting::state::SettingsUiState;

use crate::input::CsiInput;

use super::activate::SettingsRowActivator;
use super::edit::SettingsEditAction;
use super::navigation::SettingsNavigation;
use super::rows::SettingsRowList;
use super::search::SettingsSearchKey;
use super::{FocusColumn, SettingsModal, SettingsMutation, SettingsRow};

pub struct SettingsKeyPress<'a>(
    pub &'a [u8],
    pub &'a mut SettingsModal,
    pub &'a SettingsUiState,
);

impl From<SettingsKeyPress<'_>> for (usize, bool, Option<SettingsMutation>) {
    fn from(SettingsKeyPress(bytes, modal, state): SettingsKeyPress<'_>) -> Self {
        if modal.searching {
            return Self::from(SettingsSearchKey { bytes, modal });
        }
        if modal.editing.is_some() {
            return Self::from(SettingsEditAction(bytes, modal, &[]));
        }
        let rows = Vec::<SettingsRow>::from(SettingsRowList {
            state,
            section_index: modal.section_index,
        });
        () = <()>::from(SettingsNavigation(modal, Some(state), &rows, 0));
        match bytes {
            [0x1b, b'[' | b'O', dir @ (b'A' | b'B'), ..] => {
                let delta = if *dir == b'A' { -1 } else { 1 };
                () = <()>::from(SettingsNavigation(modal, Some(state), &rows, delta));
                return (3, false, None);
            }
            [0x1b, b'[' | b'O', dir @ (b'C' | b'D'), ..] => {
                let delta = if *dir == b'C' { 1 } else { -1 };
                let action = SettingsRowActivator(&rows);
                return (
                    3,
                    false,
                    SettingsMutation::try_from((action, modal, delta)).ok(),
                );
            }
            _ => {}
        }
        let (byte, consumed) = if let Some(decoded) = Option::<(u8, usize)>::from(CsiInput(bytes)) {
            decoded
        } else if let Some(len) = Option::<usize>::from(CsiInput(bytes)) {
            return (len, false, None);
        } else if matches!(bytes, [0x1b, b'O', _, ..]) {
            return (3, false, None);
        } else if let Some(&first) = bytes.first() {
            (first, 1)
        } else {
            return (0, false, None);
        };
        match byte {
            0x1b if modal.adjusting => {
                modal.adjusting = false;
                (consumed, false, None)
            }
            0x1b | b'q' => (consumed, true, None),
            b'\t' => {
                modal.adjusting = false;
                modal.focus = match modal.focus {
                    FocusColumn::Sections => FocusColumn::Fields,
                    FocusColumn::Fields => FocusColumn::Sections,
                };
                if modal.focus == FocusColumn::Fields {
                    () = <()>::from(SettingsNavigation(modal, None, &rows, 0));
                }
                (consumed, false, None)
            }
            b'h' | b'l' => {
                let delta = if byte == b'h' { -1 } else { 1 };
                let mutation =
                    SettingsMutation::try_from((SettingsRowActivator(&rows), modal, delta)).ok();
                (consumed, false, mutation)
            }
            b'k' | 0x10 | b'j' | 0x0e => {
                let delta = if matches!(byte, b'k' | 0x10) { -1 } else { 1 };
                () = <()>::from(SettingsNavigation(modal, Some(state), &rows, delta));
                (consumed, false, None)
            }
            b'/' => {
                modal.adjusting = false;
                modal.searching = true;
                (consumed, false, None)
            }
            b'e' => {
                () = <()>::from(&mut SettingsEditAction(b"e", modal, &rows));
                (consumed, false, None)
            }
            b'\r' | b'\n' | b' ' => (
                consumed,
                false,
                SettingsMutation::try_from((SettingsRowActivator(&rows), modal)).ok(),
            ),
            byte if modal.adjusting && matches!(byte, b'0'..=b'9' | b'.' | b'-' | 0x7f | 0x08) => {
                let single = [byte];
                () = <()>::from(&mut SettingsEditAction(&single, modal, &rows));
                (consumed, false, None)
            }
            _ => (consumed, false, None),
        }
    }
}
