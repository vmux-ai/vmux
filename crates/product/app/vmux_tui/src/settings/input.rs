use vmux_setting::state::SettingsUiState;

use crate::input::CsiInput;

use super::activate::SettingsRowActivator;
use super::edit::SettingsEditAction;
use super::navigation::SettingsNavigation;
use super::search::SettingsSearchKey;
use super::steps::SettingsValueStep;
use super::{FocusColumn, SettingsModal, SettingsMutation};

pub struct SettingsKeyPress<'a>(pub &'a [u8]);

impl SettingsKeyPress<'_> {
    pub fn apply(
        self,
        modal: &mut SettingsModal,
        state: &SettingsUiState,
    ) -> (usize, bool, Option<SettingsMutation>) {
        let bytes = self.0;
        if modal.searching {
            return SettingsSearchKey(bytes).apply(modal);
        }
        if modal.editing.is_some() {
            return SettingsEditAction::handle_edit_key(bytes, modal);
        }
        let rows = SettingsValueStep::current_rows(modal, state);
        SettingsValueStep::clamp_indices(modal, state.sections.len(), &rows);
        let activator = SettingsRowActivator(&rows);
        match bytes {
            [0x1b, b'[' | b'O', dir @ (b'A' | b'B'), ..] => {
                let delta = if *dir == b'A' { -1 } else { 1 };
                SettingsNavigation { delta }.move_vertical(modal, state, &rows);
                return (3, false, None);
            }
            [0x1b, b'[' | b'O', dir @ (b'C' | b'D'), ..] => {
                let delta = if *dir == b'C' { 1 } else { -1 };
                return (3, false, activator.handle_horizontal(modal, delta));
            }
            _ => {}
        }
        let (byte, consumed) = if let Some(decoded) = CsiInput(bytes).modal_byte() {
            decoded
        } else if let Some(len) = CsiInput(bytes).csi_len() {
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
                    SettingsNavigation::select_first_interactive(modal, &rows);
                }
                (consumed, false, None)
            }
            b'h' => (consumed, false, activator.handle_horizontal(modal, -1)),
            b'l' => (consumed, false, activator.handle_horizontal(modal, 1)),
            b'k' | 0x10 => {
                SettingsNavigation { delta: -1 }.move_vertical(modal, state, &rows);
                (consumed, false, None)
            }
            b'j' | 0x0e => {
                SettingsNavigation { delta: 1 }.move_vertical(modal, state, &rows);
                (consumed, false, None)
            }
            b'/' => {
                modal.adjusting = false;
                modal.searching = true;
                (consumed, false, None)
            }
            b'e' => (
                consumed,
                false,
                SettingsEditAction::start_inline_edit(modal, &rows),
            ),
            b'\r' | b'\n' | b' ' => (consumed, false, activator.activate_current(modal)),
            byte if modal.adjusting && matches!(byte, b'0'..=b'9' | b'.' | b'-' | 0x7f | 0x08) => {
                SettingsEditAction(byte).begin_number_typing(modal, &rows);
                (consumed, false, None)
            }
            _ => (consumed, false, None),
        }
    }
}
