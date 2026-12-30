use crate::input::CsiInput;

use super::{FocusColumn, SettingsModal, SettingsMutation, SettingsRow};

pub(super) struct SettingsEditAction<'a>(
    pub(super) &'a [u8],
    pub(super) &'a mut SettingsModal,
    pub(super) &'a [SettingsRow],
);

impl From<SettingsEditAction<'_>> for (usize, bool, Option<SettingsMutation>) {
    fn from(SettingsEditAction(bytes, modal, _): SettingsEditAction<'_>) -> Self {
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
                modal.editing = None;
                (consumed, false, None)
            }
            b'\r' | b'\n' => {
                let mutation = modal
                    .editing
                    .take()
                    .map(|(path, draft)| SettingsMutation::Edit { path, draft });
                (consumed, false, mutation)
            }
            0x15 => {
                if let Some((_, draft)) = &mut modal.editing {
                    draft.clear();
                }
                (consumed, false, None)
            }
            0x7f | 0x08 => {
                if let Some((_, draft)) = &mut modal.editing {
                    draft.pop();
                }
                (consumed, false, None)
            }
            0x20..=0x7e => {
                if let Some((_, draft)) = &mut modal.editing {
                    draft.push(byte as char);
                }
                (consumed, false, None)
            }
            _ => (consumed, false, None),
        }
    }
}

impl From<&mut SettingsEditAction<'_>> for () {
    fn from(action: &mut SettingsEditAction<'_>) -> Self {
        let Some(&byte) = action.0.first() else {
            return;
        };
        let modal = &mut *action.1;
        let rows = action.2;
        if byte == b'e' {
            if modal.focus != FocusColumn::Fields {
                return;
            }
            let Some(row) = rows.get(modal.row_index) else {
                return;
            };
            match row {
                SettingsRow::Number { path, .. } => {
                    modal.adjusting = false;
                    modal.editing = Some((path.clone(), String::from(row)));
                }
                SettingsRow::Text { path, value, .. } => {
                    modal.adjusting = false;
                    modal.editing = Some((path.clone(), value.clone()));
                }
                _ => {}
            }
            return;
        }
        let Some(row) = rows.get(modal.row_index) else {
            return;
        };
        let SettingsRow::Number { path, integer, .. } = row else {
            return;
        };
        modal.adjusting = false;
        let mut draft = if matches!(byte, 0x7f | 0x08) {
            let mut text = String::from(row);
            text.pop();
            text
        } else {
            String::from(byte as char)
        };
        if *integer && draft == "." {
            draft.clear();
        }
        modal.editing = Some((path.clone(), draft));
    }
}

#[cfg(test)]
mod tests {
    use vmux_setting::state::{
        SettingsRenderField, SettingsRenderFieldId, SettingsRenderFieldKind, SettingsSection,
        SettingsUiState,
    };

    use super::*;
    use crate::settings::SettingsKeyPress;

    fn press(
        bytes: &[u8],
        modal: &mut SettingsModal,
        state: &SettingsUiState,
    ) -> (usize, bool, Option<SettingsMutation>) {
        SettingsKeyPress(bytes, modal, state).into()
    }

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
        let mut modal = SettingsModal::default();
        let (consumed, close, _) = press(b"\x1b[110;5u", &mut modal, &state);
        assert_eq!((consumed, close), (8, false));
        assert_eq!(modal.section_index, 1);

        let (consumed, close, _) = press(b"\x1b[112;5u", &mut modal, &state);
        assert_eq!((consumed, close), (8, false));
        assert_eq!(modal.section_index, 0);

        press(b"/", &mut modal, &state);
        press(b"ab", &mut modal, &state);
        let (consumed, close, cleared) = press(b"\x1b[117;5u", &mut modal, &state);
        assert_eq!((consumed, close), (8, false));
        assert_eq!(modal.search_query, "");
        assert_eq!(
            cleared,
            Some(SettingsMutation::Filter {
                query: String::new(),
            })
        );
        let (consumed, close, _) = press(b"\x1b[27u", &mut modal, &state);
        assert_eq!((consumed, close), (5, false));
        assert!(!modal.searching);

        modal.editing = Some(("terminal.font".into(), "mono".into()));
        let (consumed, close, _) = press(b"\x1b[117;5u", &mut modal, &state);
        assert_eq!((consumed, close), (8, false));
        assert_eq!(
            modal.editing.as_ref().map(|(_, draft)| draft.as_str()),
            Some("")
        );
        let (consumed, close, _) = press(b"\x1b[27u", &mut modal, &state);
        assert_eq!((consumed, close), (5, false));
        assert!(modal.editing.is_none());

        let (consumed, close, _) = press(b"\x1b[27u", &mut modal, &state);
        assert_eq!((consumed, close), (5, true));
    }
}
