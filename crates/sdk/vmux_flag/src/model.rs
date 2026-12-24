use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;

#[cfg(feature = "ecs")]
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

pub const ENV_VAR: &str = "VMUX_FLAG";

pub const CONTEXT_OS: &str = "os";
pub const CONTEXT_ARCH: &str = "arch";
pub const CONTEXT_APP_VERSION: &str = "app_version";
pub const CONTEXT_BUILD_PROFILE: &str = "build_profile";
pub const CONTEXT_CHANNEL: &str = "channel";
pub const CONTEXT_PLAN: &str = "plan";
pub const CONTEXT_ACCOUNT_ID: &str = "account_id";
pub const CONTEXT_INSTALLATION_ID: &str = "installation_id";

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct FlagKey(pub String);

impl From<&str> for FlagKey {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl From<String> for FlagKey {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl AsRef<str> for FlagKey {
    fn as_ref(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for FlagKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FlagType {
    Boolean,
    String,
    Integer,
    Float,
    Json,
}

impl From<&FlagValue> for FlagType {
    fn from(value: &FlagValue) -> Self {
        match value {
            FlagValue::Bool(_) => Self::Boolean,
            FlagValue::Int(_) => Self::Integer,
            FlagValue::String(_) => Self::String,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FlagClass {
    #[default]
    Release,
    Experiment,
    Operational,
    Config,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FlagLifecycle {
    #[default]
    #[serde(alias = "Persistent")]
    Permanent,
    Temporary,
    Retired,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FlagOfflinePolicy {
    #[default]
    Default,
    RetainOff,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FlagKind {
    KillSwitch,
    #[default]
    Release,
    Experiment,
    Dev,
}

impl From<FlagClass> for FlagKind {
    fn from(class: FlagClass) -> Self {
        match class {
            FlagClass::Operational => Self::KillSwitch,
            FlagClass::Release => Self::Release,
            FlagClass::Experiment => Self::Experiment,
            FlagClass::Config => Self::Dev,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FlagSource {
    #[default]
    Default,
    Cloud,
    Local,
    Env,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FlagValue {
    Bool(bool),
    Int(i64),
    String(String),
}

impl Default for FlagValue {
    fn default() -> Self {
        Self::Bool(false)
    }
}

impl From<bool> for FlagValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<i64> for FlagValue {
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}

impl From<String> for FlagValue {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl From<&str> for FlagValue {
    fn from(value: &str) -> Self {
        Self::String(value.to_string())
    }
}

impl From<&FlagValue> for bool {
    fn from(value: &FlagValue) -> Self {
        match value {
            FlagValue::Bool(flag) => *flag,
            FlagValue::Int(number) => *number != 0,
            FlagValue::String(text) => !text.is_empty(),
        }
    }
}

impl fmt::Display for FlagValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bool(flag) => write!(f, "{flag}"),
            Self::Int(number) => write!(f, "{number}"),
            Self::String(text) => f.write_str(text),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ecs", derive(Component))]
pub struct FlagDefinition {
    pub key: FlagKey,
    pub kind: FlagKind,
    pub default: FlagValue,
    pub owner: String,
    pub description: String,
    pub requires: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ecs", derive(Component))]
pub struct FlagState {
    pub value: FlagValue,
    pub source: FlagSource,
    pub enabled: bool,
    pub variant: Option<String>,
}

#[cfg(feature = "ecs")]
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FlagEvaluated;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlagParseError {
    pub message: String,
}

impl fmt::Display for FlagParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl Error for FlagParseError {}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ecs", derive(Resource))]
pub struct FlagEnvOverrides(pub BTreeMap<String, FlagValue>);

impl TryFrom<&str> for FlagEnvOverrides {
    type Error = FlagParseError;

    fn try_from(input: &str) -> Result<Self, Self::Error> {
        let mut overrides = BTreeMap::new();
        for raw_entry in input.split(',') {
            let entry = raw_entry.trim();
            if entry.is_empty() {
                continue;
            }
            let Some((raw_key, raw_value)) = entry.split_once('=') else {
                return Err(FlagParseError {
                    message: format!("expected key=value entry, got `{entry}`"),
                });
            };
            let key = raw_key.trim();
            if key.is_empty() || key.chars().any(char::is_whitespace) {
                return Err(FlagParseError {
                    message: format!("invalid flag key in `{entry}`"),
                });
            }
            let value_text = raw_value.trim();
            let value = if let Some(quoted) = value_text
                .strip_prefix('"')
                .and_then(|rest| rest.strip_suffix('"'))
            {
                FlagValue::String(quoted.to_string())
            } else {
                match value_text.to_ascii_lowercase().as_str() {
                    "1" | "true" | "on" | "yes" => FlagValue::Bool(true),
                    "0" | "false" | "off" | "no" => FlagValue::Bool(false),
                    _ => match value_text.parse::<i64>() {
                        Ok(number) => FlagValue::Int(number),
                        Err(_) => FlagValue::String(value_text.to_string()),
                    },
                }
            };
            overrides.insert(key.to_string(), value);
        }
        Ok(Self(overrides))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ecs", derive(Resource))]
pub struct FlagLocalOverrides(pub BTreeMap<String, FlagValue>);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ecs", derive(Resource))]
pub struct FlagContext {
    pub attributes: BTreeMap<String, String>,
}

impl Default for FlagContext {
    fn default() -> Self {
        let mut attributes = BTreeMap::new();
        attributes.insert(CONTEXT_OS.to_string(), std::env::consts::OS.to_string());
        attributes.insert(CONTEXT_ARCH.to_string(), std::env::consts::ARCH.to_string());
        Self { attributes }
    }
}

#[cfg(feature = "ecs")]
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct FlagIndex(pub BTreeMap<String, Entity>);
