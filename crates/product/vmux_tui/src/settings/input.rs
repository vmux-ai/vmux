use vmux_setting::state::SettingsUiState;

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
                (3, false, None)
            }
            [0x1b, b'[' | b'O', b'B', ..] => {
                self.move_vertical(1, state, &rows);
                (3, false, None)
            }
            [0x1b, b'[' | b'O', b'C', ..] => (3, false, self.handle_horizontal(1, &rows)),
            [0x1b, b'[' | b'O', b'D', ..] => (3, false, self.handle_horizontal(-1, &rows)),
            [0x1b, b'[', rest @ ..] => {
                let params = rest
                    .iter()
                    .take_while(|&&byte| (0x20..=0x3f).contains(&byte))
                    .count();
                let len = if rest
                    .get(params)
                    .is_some_and(|byte| (0x40..=0x7e).contains(byte))
                {
                    params + 3
                } else {
                    params + 2
                };
                (len, false, None)
            }
            [0x1b, b'O', _, ..] => (3, false, None),
            [0x1b, ..] if self.adjusting => {
                self.adjusting = false;
                (1, false, None)
            }
            [0x1b, ..] | [b'q', ..] => (1, true, None),
            [b'\t', ..] => {
                self.adjusting = false;
                self.focus = match self.focus {
                    FocusColumn::Sections => FocusColumn::Fields,
                    FocusColumn::Fields => FocusColumn::Sections,
                };
                if self.focus == FocusColumn::Fields {
                    self.select_first_interactive(&rows);
                }
                (1, false, None)
            }
            [b'h', ..] => (1, false, self.handle_horizontal(-1, &rows)),
            [b'l', ..] => (1, false, self.handle_horizontal(1, &rows)),
            [b'k', ..] | [0x10, ..] => {
                self.move_vertical(-1, state, &rows);
                (1, false, None)
            }
            [b'j', ..] | [0x0e, ..] => {
                self.move_vertical(1, state, &rows);
                (1, false, None)
            }
            [b'/', ..] => {
                self.adjusting = false;
                self.searching = true;
                (1, false, None)
            }
            [b'e', ..] => (1, false, self.start_inline_edit(&rows)),
            [b'\r', ..] | [b'\n', ..] | [b' ', ..] => (1, false, self.activate_current(&rows)),
            [byte, ..]
                if self.adjusting && matches!(byte, b'0'..=b'9' | b'.' | b'-' | 0x7f | 0x08) =>
            {
                self.begin_number_typing(&rows, *byte);
                (1, false, None)
            }
            _ => (1, false, None),
        }
    }
}
