use crate::input::CsiInput;

use super::{SettingsKeys, SettingsMutation};

impl SettingsKeys<'_> {
    pub(super) fn handle_search_key(
        &mut self,
        bytes: &[u8],
    ) -> (usize, bool, Option<SettingsMutation>) {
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
            0x1b => {
                self.0.searching = false;
                if self.0.search_query.is_empty() {
                    return (consumed, false, None);
                }
                self.0.search_query.clear();
                self.0.section_index = 0;
                self.0.row_index = 0;
                self.0.row_scroll = 0;
                (
                    consumed,
                    false,
                    Some(SettingsMutation::Filter {
                        query: String::new(),
                    }),
                )
            }
            b'\r' | b'\n' => {
                self.0.searching = false;
                (consumed, false, None)
            }
            0x15 => {
                self.0.search_query.clear();
                self.0.section_index = 0;
                self.0.row_index = 0;
                self.0.row_scroll = 0;
                (
                    consumed,
                    false,
                    Some(SettingsMutation::Filter {
                        query: String::new(),
                    }),
                )
            }
            0x7f | 0x08 => {
                self.0.search_query.pop();
                self.0.section_index = 0;
                self.0.row_index = 0;
                self.0.row_scroll = 0;
                (
                    consumed,
                    false,
                    Some(SettingsMutation::Filter {
                        query: self.0.search_query.clone(),
                    }),
                )
            }
            0x20..=0x7e => {
                self.0.search_query.push(byte as char);
                self.0.section_index = 0;
                self.0.row_index = 0;
                self.0.row_scroll = 0;
                (
                    consumed,
                    false,
                    Some(SettingsMutation::Filter {
                        query: self.0.search_query.clone(),
                    }),
                )
            }
            _ => (consumed, false, None),
        }
    }
}
