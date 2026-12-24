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

#[vmux_api::ui_state(Default, version = 1)]
pub struct SettingsFlagsUiState {
    pub query: String,
    pub total_count: u32,
    pub rows: Vec<FlagRowSnapshot>,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum FlagRowSource {
    #[default]
    Default,
    Cloud,
    Local,
    Env,
}

#[vmux_api::contract(Eq)]
#[serde(untagged)]
pub enum FlagRowValue {
    Bool(bool),
    Int(i64),
    String(String),
}

impl Default for FlagRowValue {
    fn default() -> Self {
        Self::Bool(false)
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct FlagRowSnapshot {
    pub key: String,
    pub value: FlagRowValue,
    pub default: FlagRowValue,
    pub source: FlagRowSource,
    pub owner: String,
    pub description: String,
    pub locked_by_env: bool,
    pub requires: Vec<String>,
}

#[cfg(feature = "host")]
impl From<vmux_flag::FlagSource> for FlagRowSource {
    fn from(source: vmux_flag::FlagSource) -> Self {
        match source {
            vmux_flag::FlagSource::Default => Self::Default,
            vmux_flag::FlagSource::Cloud => Self::Cloud,
            vmux_flag::FlagSource::Local => Self::Local,
            vmux_flag::FlagSource::Env => Self::Env,
        }
    }
}

#[cfg(feature = "host")]
impl From<&vmux_flag::FlagValue> for FlagRowValue {
    fn from(value: &vmux_flag::FlagValue) -> Self {
        match value {
            vmux_flag::FlagValue::Bool(flag) => Self::Bool(*flag),
            vmux_flag::FlagValue::Int(number) => Self::Int(*number),
            vmux_flag::FlagValue::String(text) => Self::String(text.clone()),
        }
    }
}

#[cfg(feature = "host")]
impl From<&FlagRowValue> for vmux_flag::FlagValue {
    fn from(value: &FlagRowValue) -> Self {
        match value {
            FlagRowValue::Bool(flag) => Self::Bool(*flag),
            FlagRowValue::Int(number) => Self::Int(*number),
            FlagRowValue::String(text) => Self::String(text.clone()),
        }
    }
}

#[cfg(feature = "host")]
impl From<(&vmux_flag::FlagDefinition, &vmux_flag::FlagState, bool)> for FlagRowSnapshot {
    fn from(
        (definition, state, locked_by_env): (
            &vmux_flag::FlagDefinition,
            &vmux_flag::FlagState,
            bool,
        ),
    ) -> Self {
        Self {
            key: definition.key.0.clone(),
            value: FlagRowValue::from(&state.value),
            default: FlagRowValue::from(&definition.default),
            source: FlagRowSource::from(state.source),
            owner: definition.owner.clone(),
            description: definition.description.clone(),
            locked_by_env,
            requires: definition.requires.clone(),
        }
    }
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
