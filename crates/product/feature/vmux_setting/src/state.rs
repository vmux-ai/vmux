pub const EXPLORER_DEFAULT_WIDTH: u32 = vmux_api::editor::TreeWidth::DEFAULT;
pub const EXPLORER_MIN_WIDTH: u32 = vmux_api::editor::TreeWidth::MIN;
pub const EXPLORER_MAX_WIDTH: u32 = vmux_api::editor::TreeWidth::MAX;

#[vmux_api::ui_state(Default, version = 4)]
pub struct SettingsUiState {
    pub query: String,
    pub sections: Vec<SettingsSection>,
    pub fields: Vec<SettingsRenderField>,
    pub items: Vec<SettingsRenderItem>,
}

#[vmux_api::contract]
pub struct SettingsSectionPreview {
    pub slug: String,
    pub video_url: String,
    pub poster_url: String,
    pub title: String,
    pub caption: String,
}

#[vmux_api::contract]
pub struct SettingsSection {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub preview: Option<SettingsSectionPreview>,
    pub search_text: String,
    pub fields: Vec<SettingsRenderFieldId>,
}

#[vmux_api::contract(Copy, Eq, Default)]
pub struct SettingsRenderFieldId(pub u32);

#[vmux_api::contract(Copy, Eq, Default)]
pub struct SettingsRenderItemId(pub u32);

#[vmux_api::contract]
pub struct SettingsRenderField {
    pub path: String,
    pub label: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub hint: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub is_modified: bool,
    #[serde(default)]
    pub default_display: Option<String>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub unit: Option<String>,
    pub kind: SettingsRenderFieldKind,
}

#[vmux_api::contract]
pub enum SettingsRenderFieldKind {
    Toggle {
        value: bool,
    },
    Integer {
        value: String,
    },
    Number {
        value: String,
        step: f64,
    },
    Text {
        value: String,
        #[serde(default)]
        placeholder: Option<String>,
    },
    Select {
        value: String,
        options: Vec<SettingsSelectOption>,
    },
    Chord {
        text: String,
    },
    Bindings {
        rows: Vec<SettingsBindingRow>,
    },
    Group {
        fields: Vec<SettingsRenderFieldId>,
    },
    Array {
        items: Vec<SettingsRenderItemId>,
    },
    UpdateCheck {
        button_label: String,
        disabled: bool,
    },
}

#[vmux_api::contract]
pub struct SettingsSelectOption {
    pub value: String,
    pub label: String,
}

#[vmux_api::contract]
pub struct SettingsBindingRow {
    pub command: String,
    pub chord: String,
    #[serde(default)]
    pub edit_path: Option<String>,
}

#[vmux_api::contract]
pub enum SettingsRenderItem {
    Value {
        text: String,
    },
    Object {
        title: String,
        fields: Vec<SettingsRenderFieldId>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_snapshot_round_trips() {
        let state = SettingsUiState {
            query: String::new(),
            sections: vec![SettingsSection {
                id: "general".into(),
                title: "General".into(),
                description: None,
                preview: None,
                search_text: "general auto update".into(),
                fields: vec![SettingsRenderFieldId(0)],
            }],
            fields: vec![SettingsRenderField {
                path: "auto_update".into(),
                label: "Auto update".into(),
                description: None,
                hint: None,
                error: None,
                is_modified: false,
                default_display: None,
                min: None,
                max: None,
                unit: None,
                kind: SettingsRenderFieldKind::Toggle { value: true },
            }],
            items: Vec::new(),
        };

        let bytes = rkyv::to_bytes::<rkyv::rancor::Error>(&state).unwrap();
        let decoded = rkyv::from_bytes::<SettingsUiState, rkyv::rancor::Error>(&bytes).unwrap();

        assert_eq!(decoded, state);
    }
}
