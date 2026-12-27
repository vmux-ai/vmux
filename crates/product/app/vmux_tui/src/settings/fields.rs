use vmux_setting::state::{SettingsRenderFieldId, SettingsRenderFieldKind, SettingsUiState};

use super::SettingsRow;
use super::rows::SettingsRowList;

pub(super) struct SettingsFieldPush<'a> {
    pub(super) state: &'a SettingsUiState,
    pub(super) field_id: SettingsRenderFieldId,
}

impl SettingsFieldPush<'_> {
    pub(super) fn push(self, rows: &mut Vec<SettingsRow>) {
        let Some(field) = self.state.fields.get(self.field_id.0 as usize) else {
            return;
        };
        let (path, label, hint) = (field.path.clone(), field.label.clone(), field.hint.clone());
        match &field.kind {
            SettingsRenderFieldKind::Toggle { value } => rows.push(SettingsRow::Toggle {
                path,
                label,
                hint,
                value: *value,
            }),
            SettingsRenderFieldKind::Select { value, options } => rows.push(SettingsRow::Select {
                path,
                label,
                hint,
                value: value.clone(),
                options: options.clone(),
            }),
            SettingsRenderFieldKind::Integer { value } => rows.push(SettingsRow::Number {
                path,
                label,
                hint,
                value: value.clone(),
                step: 1.0,
                integer: true,
                min: field.min,
                max: field.max,
            }),
            SettingsRenderFieldKind::Number { value, step } => rows.push(SettingsRow::Number {
                path,
                label,
                hint,
                value: value.clone(),
                step: *step,
                integer: false,
                min: field.min,
                max: field.max,
            }),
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
                rows.push(row);
            }
            SettingsRenderFieldKind::Chord { text } => rows.push(SettingsRow::ReadOnly {
                label,
                value: text.clone(),
                hint,
            }),
            SettingsRenderFieldKind::Bindings { rows: bindings } => {
                rows.push(SettingsRow::Heading { label });
                for binding in bindings {
                    rows.push(SettingsRow::Binding {
                        command: binding.command.clone(),
                        chord: binding.chord.clone(),
                    });
                }
            }
            SettingsRenderFieldKind::Group { fields } => {
                rows.push(SettingsRow::Heading { label });
                for &child in fields {
                    SettingsFieldPush {
                        state: self.state,
                        field_id: child,
                    }
                    .push(rows);
                }
            }
            SettingsRenderFieldKind::Array { items } => {
                rows.push(SettingsRow::Heading { label });
                SettingsRowList::push_array_items(self.state, items, rows);
            }
            SettingsRenderFieldKind::UpdateCheck { button_label, .. } => {
                rows.push(SettingsRow::ReadOnly {
                    label,
                    value: button_label.clone(),
                    hint,
                });
            }
        }
    }
}
