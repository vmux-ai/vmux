use vmux_api::command_bar::{CommandBarPick, CommandBarPickRow, CommandBarPicker};
use vmux_contract::event::FileEncoding;
use vmux_i18n::{Locale, TranslationValue};
use vmux_manifest::command::CommandBarOpenRequest;

use crate::picker::{EditorPicker, EditorPickerId};

pub(crate) struct EditorPicks<'a> {
    pub(crate) picker: CommandBarPicker,
    pub(crate) locale: &'a Locale,
}

impl From<EditorPicks<'_>> for CommandBarOpenRequest {
    fn from(picks: EditorPicks<'_>) -> Self {
        let picker = picks.picker;
        let locale = picks.locale;
        let rows = if picker.as_str() == EditorPicker::GOTO_LINE {
            Vec::new()
        } else if picker.as_str() == EditorPicker::INDENT {
            let mut rows = Vec::with_capacity(6);
            for spaces in [true, false] {
                for width in [2u16, 4, 8] {
                    let id = if spaces {
                        "editor-status-spaces"
                    } else {
                        "editor-status-tabs"
                    };
                    let kind = if spaces { "spaces" } else { "tabs" };
                    rows.push(CommandBarPickRow {
                        label: locale.translate_with(
                            id,
                            &[("width", TranslationValue::Number(i64::from(width)))],
                        ),
                        pick: CommandBarPick::Typed {
                            picker: CommandBarPicker::new(EditorPicker::INDENT),
                            value: format!("{kind}:{width}"),
                        },
                    });
                }
            }
            rows
        } else if picker.as_str() == EditorPicker::LINE_ENDING {
            [("LF", "lf"), ("CRLF", "crlf")]
                .into_iter()
                .map(|(label, value)| CommandBarPickRow {
                    label: label.into(),
                    pick: CommandBarPick::Typed {
                        picker: picker.clone(),
                        value: value.into(),
                    },
                })
                .collect()
        } else if picker.as_str() == EditorPicker::ENCODING {
            vec![
                CommandBarPickRow {
                    label: locale.translate("editor-status-encoding-reopen"),
                    pick: CommandBarPick::Picker(CommandBarPicker::new(
                        EditorPicker::ENCODING_REOPEN,
                    )),
                },
                CommandBarPickRow {
                    label: locale.translate("editor-status-encoding-save"),
                    pick: CommandBarPick::Picker(CommandBarPicker::new(
                        EditorPicker::ENCODING_SAVE,
                    )),
                },
            ]
        } else if picker.as_str() == EditorPicker::ENCODING_REOPEN
            || picker.as_str() == EditorPicker::ENCODING_SAVE
        {
            FileEncoding::ALL
                .iter()
                .map(|encoding| CommandBarPickRow {
                    label: encoding.to_string(),
                    pick: CommandBarPick::Typed {
                        picker: picker.clone(),
                        value: encoding.to_string(),
                    },
                })
                .collect()
        } else {
            Vec::new()
        };
        let label = match picker.0.as_str() {
            EditorPicker::GOTO_LINE => locale.translate("editor-status-goto-title"),
            EditorPicker::INDENT => locale.translate("editor-status-indent-title"),
            EditorPicker::LINE_ENDING => locale.translate("editor-status-eol-title"),
            EditorPicker::ENCODING => locale.translate("editor-status-encoding-title"),
            EditorPicker::ENCODING_REOPEN => locale.translate("editor-status-encoding-reopen"),
            EditorPicker::ENCODING_SAVE => locale.translate("editor-status-encoding-save"),
            _ => String::new(),
        };
        let placeholder = if picker.as_str() == EditorPicker::GOTO_LINE {
            locale.translate("editor-status-goto-placeholder")
        } else if bool::from(EditorPickerId(&picker.0)) {
            locale.translate("editor-status-pick-placeholder")
        } else {
            String::new()
        };
        let is_goto = picker.as_str() == EditorPicker::GOTO_LINE;
        CommandBarOpenRequest {
            picker: Some(picker),
            picks: rows,
            picker_label: label,
            picker_placeholder: placeholder,
            picker_typed: is_goto,
            keep_open: true,
            ..Default::default()
        }
    }
}
