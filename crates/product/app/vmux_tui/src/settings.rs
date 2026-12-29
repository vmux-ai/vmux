use bevy_ecs::prelude::Component;
use vmux_setting::state::SettingsSelectOption;

pub use input::SettingsKeyPress;
pub use mouse::SettingsPointerInput;
pub use render::SettingsCanvas;

mod activate;
mod badge;
mod body;
mod edit;
mod fields;
mod footer;
mod format;
mod input;
mod mouse;
mod navigation;
mod render;
mod rows;
mod search;
mod steps;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingsMutation {
    Update {
        path: String,
        value: serde_json::Value,
    },
    Edit {
        path: String,
        draft: String,
    },
    Filter {
        query: String,
    },
    OpenPathPicker {
        path: String,
        current: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FocusColumn {
    Sections,
    Fields,
}

#[derive(Clone, Debug)]
pub(crate) enum SettingsRow {
    Heading {
        label: String,
    },
    Toggle {
        path: String,
        label: String,
        hint: Option<String>,
        value: bool,
    },
    Select {
        path: String,
        label: String,
        hint: Option<String>,
        value: String,
        options: Vec<SettingsSelectOption>,
    },
    ColorScheme {
        path: String,
        label: String,
        hint: Option<String>,
        value: String,
    },
    Number {
        path: String,
        label: String,
        hint: Option<String>,
        value: String,
        step: f64,
        integer: bool,
        min: Option<f64>,
        max: Option<f64>,
    },
    Text {
        path: String,
        label: String,
        hint: Option<String>,
        value: String,
        placeholder: Option<String>,
    },
    ReadOnly {
        label: String,
        value: String,
        hint: Option<String>,
    },
    Binding {
        command: String,
        chord: String,
    },
}

impl From<&SettingsRow> for bool {
    fn from(row: &SettingsRow) -> Self {
        !matches!(row, SettingsRow::Heading { .. })
    }
}

#[derive(Component, Clone, Debug)]
pub struct SettingsModal {
    pub(crate) section_index: usize,
    pub(crate) row_index: usize,
    pub(crate) row_scroll: usize,
    pub(crate) focus: FocusColumn,
    pub(crate) adjusting: bool,
    pub(crate) searching: bool,
    pub(crate) search_query: String,
    pub(crate) editing: Option<(String, String)>,
}

impl Default for SettingsModal {
    fn default() -> Self {
        Self {
            section_index: 0,
            row_index: 0,
            row_scroll: 0,
            focus: FocusColumn::Sections,
            adjusting: false,
            searching: false,
            search_query: String::new(),
            editing: None,
        }
    }
}

#[cfg(test)]
mod tests;
