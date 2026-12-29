use vmux_setting::state::{SettingsRenderFieldKind, SettingsRenderItem, SettingsUiState};

use super::SettingsRow;
use super::fields::SettingsFieldPush;

const TUI_SHORTCUT_ENTRIES: &[(&str, &str)] = &[
    ("Command Prompt (:new, :project, ...)", "Ctrl+b → :"),
    ("Copy / View Mode (v select, y copy)", "Ctrl+b → ["),
    ("Switch / Manage Spaces (n/r/x)", "Ctrl+b → s"),
    ("Open Settings", "Ctrl+b → ,"),
    ("File Navigator (lf)", "Ctrl+b → e"),
    ("Split Right", "Ctrl+b → %"),
    ("Split Down", "Ctrl+b → \""),
    ("Break Pane to Tab", "Ctrl+b → !"),
    ("Next Preset Layout", "Ctrl+b → Space"),
    ("Display Pane Numbers", "Ctrl+b → q"),
    ("Choose Tree (Space/Tab/Pane)", "Ctrl+b → w"),
    ("Find Window / Pane", "Ctrl+b → f"),
    ("Zoom Pane", "Ctrl+b → z"),
    ("Toggle Sidebar", "Ctrl+b → b"),
    ("Move Tab Bar (Top/Bottom)", "Ctrl+b → u"),
    ("Toggle Pane Gap", "Ctrl+b → g"),
    ("Next Color Theme", "Ctrl+b → t"),
    ("Close Pane / Detach", "Ctrl+b → x / d"),
];

pub(super) struct SettingsRowList<'a> {
    pub(super) state: &'a SettingsUiState,
    pub(super) section_index: usize,
}

impl From<&mut SettingsFieldPush<'_>> for () {
    fn from(push: &mut SettingsFieldPush<'_>) -> Self {
        let Some(field) = push.state.fields.get(push.field_id.0 as usize) else {
            return;
        };
        let SettingsRenderFieldKind::Array { items } = &field.kind else {
            return;
        };
        for &item_id in items {
            let Some(item) = push.state.items.get(item_id.0 as usize) else {
                continue;
            };
            match item {
                SettingsRenderItem::Value { text } => push.rows.push(SettingsRow::ReadOnly {
                    label: String::new(),
                    value: text.clone(),
                    hint: None,
                }),
                SettingsRenderItem::Object { title, fields } => {
                    push.rows.push(SettingsRow::Heading {
                        label: format!("  {title}"),
                    });
                    for &child in fields {
                        () = <()>::from(SettingsFieldPush {
                            state: push.state,
                            field_id: child,
                            rows: push.rows,
                        });
                    }
                }
            }
        }
    }
}

impl From<SettingsRowList<'_>> for Vec<SettingsRow> {
    fn from(list: SettingsRowList<'_>) -> Self {
        let index = list
            .section_index
            .min(list.state.sections.len().saturating_sub(1));
        let Some(section) = list.state.sections.get(index) else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        for &field_id in &section.fields {
            () = <()>::from(SettingsFieldPush {
                state: list.state,
                field_id,
                rows: &mut rows,
            });
        }
        if section.id == "shortcuts" {
            rows.push(SettingsRow::Heading {
                label: "TUI Controls".to_owned(),
            });
            for &(command, chord) in TUI_SHORTCUT_ENTRIES {
                rows.push(SettingsRow::Binding {
                    command: command.to_owned(),
                    chord: chord.to_owned(),
                });
            }
        }
        rows
    }
}
