use super::{SettingsModal, SettingsMutation};

impl SettingsModal {
    pub(super) fn handle_search_key(
        &mut self,
        bytes: &[u8],
    ) -> (usize, bool, Option<SettingsMutation>) {
        match bytes {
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
            [0x1b, ..] => {
                self.searching = false;
                if self.search_query.is_empty() {
                    return (1, false, None);
                }
                self.search_query.clear();
                self.section_index = 0;
                self.row_index = 0;
                self.row_scroll = 0;
                (
                    1,
                    false,
                    Some(SettingsMutation::Filter {
                        query: String::new(),
                    }),
                )
            }
            [b'\r', ..] | [b'\n', ..] => {
                self.searching = false;
                (1, false, None)
            }
            [0x15, ..] => {
                self.search_query.clear();
                self.section_index = 0;
                self.row_index = 0;
                self.row_scroll = 0;
                (
                    1,
                    false,
                    Some(SettingsMutation::Filter {
                        query: String::new(),
                    }),
                )
            }
            [0x7f, ..] | [0x08, ..] => {
                self.search_query.pop();
                self.section_index = 0;
                self.row_index = 0;
                self.row_scroll = 0;
                (
                    1,
                    false,
                    Some(SettingsMutation::Filter {
                        query: self.search_query.clone(),
                    }),
                )
            }
            [byte, ..] if (0x20..=0x7e).contains(byte) => {
                self.search_query.push(*byte as char);
                self.section_index = 0;
                self.row_index = 0;
                self.row_scroll = 0;
                (
                    1,
                    false,
                    Some(SettingsMutation::Filter {
                        query: self.search_query.clone(),
                    }),
                )
            }
            _ => (1, false, None),
        }
    }
}
