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

#[vmux_api::ui_event(Default, Eq)]
pub struct SettingsFlagsFilterUiEvent {
    pub query: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct SetFlagOverrideUiEvent {
    pub key: String,
    pub value: FlagRowValue,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct ClearFlagOverrideUiEvent {
    pub key: String,
}

#[cfg(any(feature = "settings-flags", feature = "tool"))]
impl From<vmux_flag::Source> for FlagRowSource {
    fn from(source: vmux_flag::Source) -> Self {
        match source {
            vmux_flag::Source::Default => Self::Default,
            vmux_flag::Source::Cloud => Self::Cloud,
            vmux_flag::Source::Local => Self::Local,
            vmux_flag::Source::Env => Self::Env,
        }
    }
}

#[cfg(any(feature = "settings-flags", feature = "tool"))]
impl From<&vmux_flag::Value> for FlagRowValue {
    fn from(value: &vmux_flag::Value) -> Self {
        match value {
            vmux_flag::Value::Bool(flag) => Self::Bool(*flag),
            vmux_flag::Value::Int(number) => Self::Int(*number),
            vmux_flag::Value::String(text) => Self::String(text.clone()),
        }
    }
}

#[cfg(any(feature = "settings-flags", feature = "tool"))]
impl From<&FlagRowValue> for vmux_flag::Value {
    fn from(value: &FlagRowValue) -> Self {
        match value {
            FlagRowValue::Bool(flag) => Self::Bool(*flag),
            FlagRowValue::Int(number) => Self::Int(*number),
            FlagRowValue::String(text) => Self::String(text.clone()),
        }
    }
}

#[cfg(any(feature = "settings-flags", feature = "tool"))]
impl From<(&vmux_flag::Spec, &vmux_flag::State, bool)> for FlagRowSnapshot {
    fn from(
        (definition, state, locked_by_env): (&vmux_flag::Spec, &vmux_flag::State, bool),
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
