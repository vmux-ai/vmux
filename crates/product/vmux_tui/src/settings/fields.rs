use vmux_setting::state::{SettingsRenderField, SettingsRenderFieldKind, SettingsUiState};

use super::{SettingsRenderer, SettingsRow};

impl SettingsRenderer<'_> {
    pub(super) fn push_field(
        state: &SettingsUiState,
        field: &SettingsRenderField,
        rows: &mut Vec<SettingsRow>,
    ) {
        match &field.kind {
            SettingsRenderFieldKind::Toggle { value } => rows.push(SettingsRow::Toggle {
                path: field.path.clone(),
                label: field.label.clone(),
                hint: field.hint.clone(),
                value: *value,
            }),
            SettingsRenderFieldKind::Select { value, options } => rows.push(SettingsRow::Select {
                path: field.path.clone(),
                label: field.label.clone(),
                hint: field.hint.clone(),
                value: value.clone(),
                options: options.clone(),
            }),
            SettingsRenderFieldKind::Integer { value } => rows.push(SettingsRow::Number {
                path: field.path.clone(),
                label: field.label.clone(),
                hint: field.hint.clone(),
                value: value.clone(),
                step: 1.0,
                integer: true,
                min: field.min,
                max: field.max,
            }),
            SettingsRenderFieldKind::Number { value, step } => rows.push(SettingsRow::Number {
                path: field.path.clone(),
                label: field.label.clone(),
                hint: field.hint.clone(),
                value: value.clone(),
                step: *step,
                integer: false,
                min: field.min,
                max: field.max,
            }),
            SettingsRenderFieldKind::Text { value, placeholder } => {
                if field.path.ends_with(".color_scheme") {
                    rows.push(SettingsRow::ColorScheme {
                        path: field.path.clone(),
                        label: field.label.clone(),
                        hint: field.hint.clone(),
                        value: value.clone(),
                    });
                } else {
                    rows.push(SettingsRow::Text {
                        path: field.path.clone(),
                        label: field.label.clone(),
                        hint: field.hint.clone(),
                        value: value.clone(),
                        placeholder: placeholder.clone(),
                    });
                }
            }
            SettingsRenderFieldKind::Chord { text } => rows.push(SettingsRow::ReadOnly {
                label: field.label.clone(),
                value: text.clone(),
                hint: field.hint.clone(),
            }),
            SettingsRenderFieldKind::Bindings { rows: bindings } => {
                rows.push(SettingsRow::Heading {
                    label: field.label.clone(),
                });
                for binding in bindings {
                    rows.push(SettingsRow::Binding {
                        command: binding.command.clone(),
                        chord: binding.chord.clone(),
                    });
                }
            }
            SettingsRenderFieldKind::Group { fields } => {
                rows.push(SettingsRow::Heading {
                    label: field.label.clone(),
                });
                for &child in fields {
                    Self::push_field_rows(state, child, rows);
                }
            }
            SettingsRenderFieldKind::Array { items } => {
                rows.push(SettingsRow::Heading {
                    label: field.label.clone(),
                });
                Self::push_array_items(state, items, rows);
            }
            SettingsRenderFieldKind::UpdateCheck { button_label, .. } => {
                rows.push(SettingsRow::ReadOnly {
                    label: field.label.clone(),
                    value: button_label.clone(),
                    hint: field.hint.clone(),
                });
            }
        }
    }
}
