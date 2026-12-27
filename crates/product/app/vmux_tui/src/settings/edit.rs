use crate::input::CsiInput;

use super::format::SettingsFormat;
use super::{FocusColumn, SettingsModal, SettingsMutation, SettingsRow};

pub(super) struct SettingsEditAction(pub(super) u8);

impl SettingsEditAction {
    pub(super) fn handle_edit_key(
        bytes: &[u8],
        modal: &mut SettingsModal,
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

    pub(super) fn start_inline_edit(
        modal: &mut SettingsModal,
        rows: &[SettingsRow],
    ) -> Option<SettingsMutation> {
        if modal.focus != FocusColumn::Fields {
            return None;
        }
        let row = rows.get(modal.row_index)?;
        match row {
            SettingsRow::Number {
                path,
                value,
                integer,
                ..
            } => {
                modal.adjusting = false;
                modal.editing =
                    Some((path.clone(), SettingsFormat::format_number(value, *integer)));
            }
            SettingsRow::Text { path, value, .. } => {
                modal.adjusting = false;
                modal.editing = Some((path.clone(), value.clone()));
            }
            _ => {}
        }
        None
    }

    pub(super) fn begin_number_typing(self, modal: &mut SettingsModal, rows: &[SettingsRow]) {
        let byte = self.0;
        let Some(SettingsRow::Number {
            path,
            value,
            integer,
            ..
        }) = rows.get(modal.row_index)
        else {
            return;
        };
        modal.adjusting = false;
        let mut draft = if matches!(byte, 0x7f | 0x08) {
            let mut text = SettingsFormat::format_number(value, *integer);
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
        let (consumed, close, _) =
            crate::settings::SettingsKeyPress(b"\x1b[110;5u").apply(&mut modal, &state);
        assert_eq!((consumed, close), (8, false));
        assert_eq!(modal.section_index, 1);

        let (consumed, close, _) =
            crate::settings::SettingsKeyPress(b"\x1b[112;5u").apply(&mut modal, &state);
        assert_eq!((consumed, close), (8, false));
        assert_eq!(modal.section_index, 0);

        crate::settings::SettingsKeyPress(b"/").apply(&mut modal, &state);
        crate::settings::SettingsKeyPress(b"ab").apply(&mut modal, &state);
        let (consumed, close, cleared) =
            crate::settings::SettingsKeyPress(b"\x1b[117;5u").apply(&mut modal, &state);
        assert_eq!((consumed, close), (8, false));
        assert_eq!(modal.search_query, "");
        assert_eq!(
            cleared,
            Some(SettingsMutation::Filter {
                query: String::new(),
            })
        );
        let (consumed, close, _) =
            crate::settings::SettingsKeyPress(b"\x1b[27u").apply(&mut modal, &state);
        assert_eq!((consumed, close), (5, false));
        assert!(!modal.searching);

        modal.editing = Some(("terminal.font".into(), "mono".into()));
        let (consumed, close, _) =
            crate::settings::SettingsKeyPress(b"\x1b[117;5u").apply(&mut modal, &state);
        assert_eq!((consumed, close), (8, false));
        assert_eq!(
            modal.editing.as_ref().map(|(_, draft)| draft.as_str()),
            Some("")
        );
        let (consumed, close, _) =
            crate::settings::SettingsKeyPress(b"\x1b[27u").apply(&mut modal, &state);
        assert_eq!((consumed, close), (5, false));
        assert!(modal.editing.is_none());

        let (consumed, close, _) =
            crate::settings::SettingsKeyPress(b"\x1b[27u").apply(&mut modal, &state);
        assert_eq!((consumed, close), (5, true));
    }
}
