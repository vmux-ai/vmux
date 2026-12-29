use vmux_setting::state::{SettingsRenderFieldId, SettingsRenderFieldKind, SettingsUiState};

use super::SettingsRow;

pub(super) struct SettingsFieldPush<'a> {
    pub(super) state: &'a SettingsUiState,
    pub(super) field_id: SettingsRenderFieldId,
    pub(super) rows: &'a mut Vec<SettingsRow>,
}

impl From<SettingsFieldPush<'_>> for () {
    fn from(mut push: SettingsFieldPush<'_>) -> Self {
        let Some(field) = push.state.fields.get(push.field_id.0 as usize) else {
            return;
        };
        let (path, label, hint) = (field.path.clone(), field.label.clone(), field.hint.clone());
        match &field.kind {
            SettingsRenderFieldKind::Toggle { value } => push.rows.push(SettingsRow::Toggle {
                path,
                label,
                hint,
                value: *value,
            }),
            SettingsRenderFieldKind::Select { value, options } => {
                push.rows.push(SettingsRow::Select {
                    path,
                    label,
                    hint,
                    value: value.clone(),
                    options: options.clone(),
                })
            }
            SettingsRenderFieldKind::Integer { value } => push.rows.push(SettingsRow::Number {
                path,
                label,
                hint,
                value: value.clone(),
                step: 1.0,
                integer: true,
                min: field.min,
                max: field.max,
            }),
            SettingsRenderFieldKind::Number { value, step } => {
                push.rows.push(SettingsRow::Number {
                    path,
                    label,
                    hint,
                    value: value.clone(),
                    step: *step,
                    integer: false,
                    min: field.min,
                    max: field.max,
                })
            }
            SettingsRenderFieldKind::Text { value, placeholder } => {
                let row = if path.ends_with(".color_scheme") {
                    SettingsRow::ColorScheme {
                        path,
                        label,
                        hint,
                        value: value.clone(),
                    }
                } else {
                    SettingsRow::Text {
                        path,
                        label,
                        hint,
                        value: value.clone(),
                        placeholder: placeholder.clone(),
                    }
                };
                push.rows.push(row);
            }
            SettingsRenderFieldKind::Chord { text } => push.rows.push(SettingsRow::ReadOnly {
                label,
                value: text.clone(),
                hint,
            }),
            SettingsRenderFieldKind::Bindings { rows: bindings } => {
                push.rows.push(SettingsRow::Heading { label });
                for binding in bindings {
                    push.rows.push(SettingsRow::Binding {
                        command: binding.command.clone(),
                        chord: binding.chord.clone(),
                    });
                }
            }
            SettingsRenderFieldKind::Group { fields } => {
                push.rows.push(SettingsRow::Heading { label });
                for &child in fields {
                    () = <()>::from(SettingsFieldPush {
                        state: push.state,
                        field_id: child,
                        rows: push.rows,
                    });
                }
            }
            SettingsRenderFieldKind::Array { .. } => {
                push.rows.push(SettingsRow::Heading { label });
                () = <()>::from(&mut push);
            }
            SettingsRenderFieldKind::UpdateCheck { button_label, .. } => {
                push.rows.push(SettingsRow::ReadOnly {
                    label,
                    value: button_label.clone(),
                    hint,
                });
            }
        }
    }
}
