use vmux_setting::state::SettingsUiState;

use crate::input::CsiInput;

use super::{FocusColumn, SettingsModal, SettingsMutation};

impl SettingsModal {
    pub fn open() -> Self {
        Self {
            section_index: 0,
            row_index: 0,
            row_scroll: 0,
            focus: FocusColumn::Sections,
            adjusting: false,
            searching: false,
            search_query: String::new(),
            editing: None,
        }
    }

    pub fn close_requested_on_key(
        &mut self,
        bytes: &[u8],
        state: &SettingsUiState,
    ) -> (usize, bool, Option<SettingsMutation>) {
        if self.searching {
            return self.handle_search_key(bytes);
        }
        if self.editing.is_some() {
            return self.handle_edit_key(bytes);
        }
        let rows = self.current_rows(state);
        self.clamp_indices(state.sections.len(), &rows);
        match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => {
                self.move_vertical(-1, state, &rows);
                return (3, false, None);
            }
            [0x1b, b'[' | b'O', b'B', ..] => {
                self.move_vertical(1, state, &rows);
                return (3, false, None);
            }
            [0x1b, b'[' | b'O', b'C', ..] => return (3, false, self.handle_horizontal(1, &rows)),
            [0x1b, b'[' | b'O', b'D', ..] => return (3, false, self.handle_horizontal(-1, &rows)),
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
            0x1b if self.adjusting => {
                self.adjusting = false;
                (consumed, false, None)
            }
            0x1b | b'q' => (consumed, true, None),
            b'\t' => {
                self.adjusting = false;
                self.focus = match self.focus {
                    FocusColumn::Sections => FocusColumn::Fields,
                    FocusColumn::Fields => FocusColumn::Sections,
                };
                if self.focus == FocusColumn::Fields {
                    self.select_first_interactive(&rows);
                }
                (consumed, false, None)
            }
            b'h' => (consumed, false, self.handle_horizontal(-1, &rows)),
            b'l' => (consumed, false, self.handle_horizontal(1, &rows)),
            b'k' | 0x10 => {
                self.move_vertical(-1, state, &rows);
                (consumed, false, None)
            }
            b'j' | 0x0e => {
                self.move_vertical(1, state, &rows);
                (consumed, false, None)
            }
            b'/' => {
                self.adjusting = false;
                self.searching = true;
                (consumed, false, None)
            }
            b'e' => (consumed, false, self.start_inline_edit(&rows)),
            b'\r' | b'\n' | b' ' => (consumed, false, self.activate_current(&rows)),
            byte if self.adjusting && matches!(byte, b'0'..=b'9' | b'.' | b'-' | 0x7f | 0x08) => {
                self.begin_number_typing(&rows, byte);
                (consumed, false, None)
            }
            _ => (consumed, false, None),
        }
    }
}
