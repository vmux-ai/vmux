use crate::input::CsiInput;

use super::{FocusColumn, SettingsKeys, SettingsMutation, SettingsRenderer, SettingsRow};

impl SettingsKeys<'_> {
    pub(super) fn handle_edit_key(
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
                self.0.editing = None;
                (consumed, false, None)
            }
            b'\r' | b'\n' => {
                let mutation = self
                    .0
                    .editing
                    .take()
                    .map(|(path, draft)| SettingsMutation::Edit { path, draft });
                (consumed, false, mutation)
            }
            0x15 => {
                if let Some((_, draft)) = &mut self.0.editing {
                    draft.clear();
                }
                (consumed, false, None)
            }
            0x7f | 0x08 => {
                if let Some((_, draft)) = &mut self.0.editing {
                    draft.pop();
                }
                (consumed, false, None)
            }
            0x20..=0x7e => {
                if let Some((_, draft)) = &mut self.0.editing {
                    draft.push(byte as char);
                }
                (consumed, false, None)
            }
            _ => (consumed, false, None),
        }
    }

    pub(super) fn start_inline_edit(&mut self, rows: &[SettingsRow]) -> Option<SettingsMutation> {
        if self.0.focus != FocusColumn::Fields {
            return None;
        }
        let row = rows.get(self.0.row_index)?;
        match row {
            SettingsRow::Number {
                path,
                value,
                integer,
                ..
            } => {
                self.0.adjusting = false;
                self.0.editing = Some((
                    path.clone(),
                    SettingsRenderer::format_number(value, *integer),
                ));
            }
            SettingsRow::Text { path, value, .. } => {
                self.0.adjusting = false;
                self.0.editing = Some((path.clone(), value.clone()));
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
        }) = rows.get(self.0.row_index)
        else {
            return;
        };
        self.0.adjusting = false;
        let mut draft = if matches!(byte, 0x7f | 0x08) {
            let mut text = SettingsRenderer::format_number(value, *integer);
            text.pop();
            text
        } else {
            String::from(byte as char)
        };
        if *integer && draft == "." {
            draft.clear();
        }
        self.0.editing = Some((path.clone(), draft));
    }
}

#[cfg(test)]
mod tests {
    use vmux_setting::state::{
        SettingsRenderField, SettingsRenderFieldId, SettingsRenderFieldKind, SettingsSection,
        SettingsUiState,
    };

    use super::*;

    #[test]
    fn settings_modal_decodes_kitty_csi_u_in_browse_search_and_edit() {
        let state = SettingsUiState {
            query: String::new(),
            sections: vec![
                SettingsSection {
                    id: "first".into(),
                    title: "First".into(),
                    description: None,
                    preview: None,
                    search_text: "first".into(),
                    fields: vec![SettingsRenderFieldId(0)],
                },
                SettingsSection {
                    id: "second".into(),
                    title: "Second".into(),
                    description: None,
                    preview: None,
                    search_text: "second".into(),
                    fields: vec![],
                },
            ],
            fields: vec![SettingsRenderField {
                path: "terminal.font".into(),
                label: "Font".into(),
                description: None,
                hint: None,
                error: None,
                is_modified: false,
                default_display: None,
                min: None,
                max: None,
                unit: None,
                kind: SettingsRenderFieldKind::Text {
                    value: "mono".into(),
                    placeholder: None,
                },
            }],
            items: Vec::new(),
        };
        let mut modal = crate::settings::SettingsModal::open();
        let (consumed, close, _) = crate::settings::SettingsKeys(&mut modal)
            .close_requested_on_key(b"\x1b[110;5u", &state);
        assert_eq!((consumed, close), (8, false));
        assert_eq!(modal.section_index, 1);

        let (consumed, close, _) = crate::settings::SettingsKeys(&mut modal)
            .close_requested_on_key(b"\x1b[112;5u", &state);
        assert_eq!((consumed, close), (8, false));
        assert_eq!(modal.section_index, 0);

        crate::settings::SettingsKeys(&mut modal).close_requested_on_key(b"/", &state);
        crate::settings::SettingsKeys(&mut modal).close_requested_on_key(b"ab", &state);
        let (consumed, close, cleared) = crate::settings::SettingsKeys(&mut modal)
            .close_requested_on_key(b"\x1b[117;5u", &state);
        assert_eq!((consumed, close), (8, false));
        assert_eq!(modal.search_query, "");
        assert_eq!(
            cleared,
            Some(SettingsMutation::Filter {
                query: String::new(),
            })
        );
        let (consumed, close, _) =
            crate::settings::SettingsKeys(&mut modal).close_requested_on_key(b"\x1b[27u", &state);
        assert_eq!((consumed, close), (5, false));
        assert!(!modal.searching);

        modal.editing = Some(("terminal.font".into(), "mono".into()));
        let (consumed, close, _) = crate::settings::SettingsKeys(&mut modal)
            .close_requested_on_key(b"\x1b[117;5u", &state);
        assert_eq!((consumed, close), (8, false));
        assert_eq!(
            modal.editing.as_ref().map(|(_, draft)| draft.as_str()),
            Some("")
        );
        let (consumed, close, _) =
            crate::settings::SettingsKeys(&mut modal).close_requested_on_key(b"\x1b[27u", &state);
        assert_eq!((consumed, close), (5, false));
        assert!(modal.editing.is_none());

        let (consumed, close, _) =
            crate::settings::SettingsKeys(&mut modal).close_requested_on_key(b"\x1b[27u", &state);
        assert_eq!((consumed, close), (5, true));
    }
}
