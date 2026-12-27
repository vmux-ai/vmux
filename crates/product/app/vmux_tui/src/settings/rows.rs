use vmux_setting::state::{
    SettingsRenderFieldId, SettingsRenderItem, SettingsRenderItemId, SettingsUiState,
};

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

impl SettingsRowList<'_> {
    pub(super) fn push_field_rows(
        state: &SettingsUiState,
        field_id: SettingsRenderFieldId,
        rows: &mut Vec<SettingsRow>,
    ) {
        SettingsFieldPush { state, field_id }.push(rows);
    }

    pub(super) fn push_array_items(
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

    pub(super) fn push_tui_shortcuts(rows: &mut Vec<SettingsRow>) {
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

    pub(super) fn collect(self) -> Vec<SettingsRow> {
        let Some(section) = self.state.sections.get(self.section_index) else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        for &field_id in &section.fields {
            Self::push_field_rows(self.state, field_id, &mut rows);
        }
        if section.id == "shortcuts" {
            Self::push_tui_shortcuts(&mut rows);
        }
        rows
    }
}
