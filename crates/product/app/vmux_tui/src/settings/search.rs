use crate::input::CsiInput;

use super::{SettingsModal, SettingsMutation};

pub(super) struct SettingsSearchKey<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) modal: &'a mut SettingsModal,
}

impl From<SettingsSearchKey<'_>> for (usize, bool, Option<SettingsMutation>) {
    fn from(input: SettingsSearchKey<'_>) -> Self {
        let bytes = input.bytes;
        let modal = input.modal;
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
            0x1b => {
                modal.searching = false;
                if modal.search_query.is_empty() {
                    return (consumed, false, None);
                }
                modal.search_query.clear();
                modal.section_index = 0;
                modal.row_index = 0;
                modal.row_scroll = 0;
                (
                    consumed,
                    false,
                    Some(SettingsMutation::Filter {
                        query: String::new(),
                    }),
                )
            }
            b'\r' | b'\n' => {
                modal.searching = false;
                (consumed, false, None)
            }
            0x15 => {
                modal.search_query.clear();
                modal.section_index = 0;
                modal.row_index = 0;
                modal.row_scroll = 0;
                (
                    consumed,
                    false,
                    Some(SettingsMutation::Filter {
                        query: String::new(),
                    }),
                )
            }
            0x7f | 0x08 => {
                modal.search_query.pop();
                modal.section_index = 0;
                modal.row_index = 0;
                modal.row_scroll = 0;
                (
                    consumed,
                    false,
                    Some(SettingsMutation::Filter {
                        query: modal.search_query.clone(),
                    }),
                )
            }
            0x20..=0x7e => {
                modal.search_query.push(byte as char);
                modal.section_index = 0;
                modal.row_index = 0;
                modal.row_scroll = 0;
                (
                    consumed,
                    false,
                    Some(SettingsMutation::Filter {
                        query: modal.search_query.clone(),
                    }),
                )
            }
            _ => (consumed, false, None),
        }
    }
}
