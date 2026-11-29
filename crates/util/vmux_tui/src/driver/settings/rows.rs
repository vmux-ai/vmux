use serde_json::json;
use vmux_setting::state::{
    SettingsRenderField, SettingsRenderFieldId, SettingsRenderFieldKind, SettingsRenderItem,
    SettingsRenderItemId, SettingsSelectOption, SettingsUiState,
};

use crate::settings::{SettingsModal, SettingsMutation, SettingsRow};
use crate::theme::ThemePreset;

impl SettingsModal {
    pub(super) fn step_select(
        path: &str,
        current: &str,
        options: &[SettingsSelectOption],
        delta: isize,
    ) -> Option<SettingsMutation> {
        if options.is_empty() {
            return None;
        }
        let pos = options
            .iter()
            .position(|opt| opt.value == current)
            .unwrap_or(0) as isize;
        let next = (pos + delta).rem_euclid(options.len() as isize) as usize;
        Some(SettingsMutation::Update {
            path: path.to_owned(),
            value: json!(options[next].value),
        })
    }

    pub(super) fn step_color_scheme(
        path: &str,
        current: &str,
        delta: isize,
    ) -> Option<SettingsMutation> {
        let all = ThemePreset::ALL;
        let pos = all
            .iter()
            .position(|preset| preset.id() == current)
            .unwrap_or(0) as isize;
        let next = (pos + delta).rem_euclid(all.len() as isize) as usize;
        Some(SettingsMutation::Update {
            path: path.to_owned(),
            value: json!(all[next].id()),
        })
    }

    pub(super) fn step_number(
        path: &str,
        current: &str,
        step: f64,
        integer: bool,
        delta: isize,
    ) -> Option<SettingsMutation> {
        let parsed = current.trim().parse::<f64>().unwrap_or(0.0);
        let inc = if step > 0.0 { step } else { 1.0 };
        let next = (parsed + inc * (delta as f64)).max(0.0);
        let value = if integer {
            json!(next.round() as u64)
        } else {
            let rounded = (next * 100.0).round() / 100.0;
            json!(rounded)
        };
        Some(SettingsMutation::Update {
            path: path.to_owned(),
            value,
        })
    }

    pub(super) fn clamp_indices(&mut self, section_count: usize, rows: &[SettingsRow]) {
        if section_count == 0 {
            self.section_index = 0;
        } else if self.section_index >= section_count {
            self.section_index = section_count - 1;
        }
        if rows.is_empty() {
            self.row_index = 0;
            self.adjusting = false;
        } else if self.row_index >= rows.len() {
            self.row_index = rows.len() - 1;
            self.adjusting = false;
        }
    }

    pub(super) fn current_rows(&self, state: &SettingsUiState) -> Vec<SettingsRow> {
        let index = self
            .section_index
            .min(state.sections.len().saturating_sub(1));
        self.rows_for_section(state, index)
    }

    pub(super) fn rows_for_section(
        &self,
        state: &SettingsUiState,
        index: usize,
    ) -> Vec<SettingsRow> {
        let Some(section) = state.sections.get(index) else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        for &field_id in &section.fields {
            Self::push_field_rows(state, field_id, &mut rows);
        }
        if section.id == "shortcuts" {
            Self::push_tui_shortcuts(&mut rows);
        }
        rows
    }

    fn push_field_rows(
        state: &SettingsUiState,
        field_id: SettingsRenderFieldId,
        rows: &mut Vec<SettingsRow>,
    ) {
        let Some(field) = state.fields.get(field_id.0 as usize) else {
            return;
        };
        Self::push_field(state, field, rows);
    }

    fn push_field(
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
            }),
            SettingsRenderFieldKind::Number { value, step } => rows.push(SettingsRow::Number {
                path: field.path.clone(),
                label: field.label.clone(),
                hint: field.hint.clone(),
                value: value.clone(),
                step: *step,
                integer: false,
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

    fn push_array_items(
        state: &SettingsUiState,
        items: &[SettingsRenderItemId],
        rows: &mut Vec<SettingsRow>,
    ) {
        for &item_id in items {
            let Some(item) = state.items.get(item_id.0 as usize) else {
                continue;
            };
            match item {
                SettingsRenderItem::Value { text } => rows.push(SettingsRow::ReadOnly {
                    label: String::new(),
                    value: text.clone(),
                    hint: None,
                }),
                SettingsRenderItem::Object { title, fields } => {
                    rows.push(SettingsRow::Heading {
                        label: format!("  {title}"),
                    });
                    for &child in fields {
                        Self::push_field_rows(state, child, rows);
                    }
                }
            }
        }
    }

    fn push_tui_shortcuts(rows: &mut Vec<SettingsRow>) {
        rows.push(SettingsRow::Heading {
            label: "TUI Controls".to_owned(),
        });
        let entries = [
            ("Open Settings", "Ctrl+b → ,"),
            ("File Navigator (lf)", "Ctrl+b → e"),
            ("Switch Space", "Ctrl+b → s"),
            ("Split Right", "Ctrl+b → %"),
            ("Split Down", "Ctrl+b → \""),
            ("Zoom Pane", "Ctrl+b → z"),
            ("Toggle Sidebar", "Ctrl+b → b"),
            ("Move Tab Bar (Top/Bottom)", "Ctrl+b → u"),
            ("Toggle Pane Gap", "Ctrl+b → g"),
            ("Next Color Theme", "Ctrl+b → t"),
            ("Close Pane / Exit", "Ctrl+b → x / q"),
        ];
        for (command, chord) in entries {
            rows.push(SettingsRow::Binding {
                command: command.to_owned(),
                chord: chord.to_owned(),
            });
        }
    }
}
