use super::{FocusColumn, SettingsModal, SettingsMutation, SettingsRow};

impl SettingsModal {
    pub(super) fn handle_edit_key(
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
                self.editing = None;
                (1, false, None)
            }
            [b'\r', ..] | [b'\n', ..] => {
                let mutation = self
                    .editing
                    .take()
                    .map(|(path, draft)| SettingsMutation::Edit { path, draft });
                (1, false, mutation)
            }
            [0x15, ..] => {
                if let Some((_, draft)) = &mut self.editing {
                    draft.clear();
                }
                (1, false, None)
            }
            [0x7f, ..] | [0x08, ..] => {
                if let Some((_, draft)) = &mut self.editing {
                    draft.pop();
                }
                (1, false, None)
            }
            [byte, ..] if (0x20..=0x7e).contains(byte) => {
                if let Some((_, draft)) = &mut self.editing {
                    draft.push(*byte as char);
                }
                (1, false, None)
            }
            _ => (1, false, None),
        }
    }

    pub(super) fn start_inline_edit(&mut self, rows: &[SettingsRow]) -> Option<SettingsMutation> {
        if self.focus != FocusColumn::Fields {
            return None;
        }
        let row = rows.get(self.row_index)?;
        match row {
            SettingsRow::Number {
                path,
                value,
                integer,
                ..
            } => {
                self.adjusting = false;
                self.editing = Some((path.clone(), Self::format_number(value, *integer)));
            }
            SettingsRow::Text { path, value, .. } => {
                self.adjusting = false;
                self.editing = Some((path.clone(), value.clone()));
            }
            _ => {}
        }
        None
    }

    pub(super) fn begin_number_typing(&mut self, rows: &[SettingsRow], byte: u8) {
        let Some(SettingsRow::Number {
            path,
            value,
            integer,
            ..
        }) = rows.get(self.row_index)
        else {
            return;
        };
        self.adjusting = false;
        let mut draft = if matches!(byte, 0x7f | 0x08) {
            let mut text = Self::format_number(value, *integer);
            text.pop();
            text
        } else {
            String::from(byte as char)
        };
        if *integer && draft == "." {
            draft.clear();
        }
        self.editing = Some((path.clone(), draft));
    }
}
