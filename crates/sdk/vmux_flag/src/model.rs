use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
#[cfg(feature = "sync")]
use std::path::Path;

#[cfg(feature = "ecs")]
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_api::flag::{Declaration, Value};
pub use vmux_api::flag::{FlagClass, FlagLifecycle, FlagOfflinePolicy, FlagType};
#[cfg(feature = "sync")]
use vmux_path::BoundedFile;

pub const ENV_VAR: &str = "VMUX_FLAG";
#[cfg(feature = "sync")]
pub(crate) const MAX_OVERRIDE_FILE_BYTES: u64 = 1024 * 1024;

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

impl FlagKey {
    pub fn is_valid(&self) -> bool {
        let key = self.0.as_str();
        !key.is_empty()
            && key.len() <= 128
            && key.bytes().all(|byte| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || matches!(byte, b'.' | b'_' | b'-')
            })
    }
}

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

impl TryFrom<(&str, Option<FlagType>, &str)> for FlagValue {
    type Error = FlagError;

    fn try_from(
        (key, expected, raw_input): (&str, Option<FlagType>, &str),
    ) -> Result<Self, FlagError> {
        let raw = raw_input.trim();
        if let Some(expected_type) = expected {
            return match expected_type {
                FlagType::Boolean => match raw.to_ascii_lowercase().as_str() {
                    "true" | "on" | "yes" | "1" => Ok(FlagValue::Bool(true)),
                    "false" | "off" | "no" | "0" => Ok(FlagValue::Bool(false)),
                    _ => {
                        let actual = if raw.parse::<i64>().is_ok() {
                            FlagType::Integer
                        } else {
                            FlagType::String
                        };
                        Err(FlagError::TypeMismatch {
                            key: key.to_string(),
                            expected: expected_type,
                            actual,
                        })
                    }
                },
                FlagType::Integer => match raw.parse::<i64>() {
                    Ok(number) => Ok(FlagValue::Int(number)),
                    Err(_) => {
                        let lower = raw.to_ascii_lowercase();
                        let actual = if matches!(
                            lower.as_str(),
                            "true" | "false" | "on" | "off" | "yes" | "no"
                        ) {
                            FlagType::Boolean
                        } else {
                            FlagType::String
                        };
                        Err(FlagError::TypeMismatch {
                            key: key.to_string(),
                            expected: expected_type,
                            actual,
                        })
                    }
                },
                FlagType::String => {
                    if let Some(quoted) = raw
                        .strip_prefix('"')
                        .and_then(|rest| rest.strip_suffix('"'))
                    {
                        Ok(FlagValue::String(quoted.to_string()))
                    } else if matches!(raw.to_ascii_lowercase().as_str(), "true" | "false") {
                        Err(FlagError::TypeMismatch {
                            key: key.to_string(),
                            expected: expected_type,
                            actual: FlagType::Boolean,
                        })
                    } else if raw.parse::<i64>().is_ok() {
                        Err(FlagError::TypeMismatch {
                            key: key.to_string(),
                            expected: expected_type,
                            actual: FlagType::Integer,
                        })
                    } else {
                        Ok(FlagValue::String(raw.to_string()))
                    }
                }
                FlagType::Float | FlagType::Json => Err(FlagError::InvalidValue {
                    key: key.to_string(),
                    expected: expected_type,
                    raw: raw.to_string(),
                }),
            };
        }
        if let Some(quoted) = raw
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'))
        {
            return Ok(FlagValue::String(quoted.to_string()));
        }
        match raw.to_ascii_lowercase().as_str() {
            "true" | "on" | "yes" => Ok(FlagValue::Bool(true)),
            "false" | "off" | "no" => Ok(FlagValue::Bool(false)),
            _ => match raw.parse::<i64>() {
                Ok(number) => Ok(FlagValue::Int(number)),
                Err(_) => Ok(FlagValue::String(raw.to_string())),
            },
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlagError {
    InvalidKey(String),
    UnknownFlag(String),
    TypeMismatch {
        key: String,
        expected: FlagType,
        actual: FlagType,
    },
    InvalidValue {
        key: String,
        expected: FlagType,
        raw: String,
    },
    ReadFailed {
        path: String,
        reason: String,
    },
    ParseFailed {
        path: String,
        reason: String,
    },
    PersistFailed {
        path: String,
        reason: String,
    },
}

impl fmt::Display for FlagError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidKey(key) => write!(f, "invalid feature flag key `{key}`"),
            Self::UnknownFlag(key) => write!(f, "unknown feature flag `{key}`"),
            Self::TypeMismatch {
                key,
                expected,
                actual,
            } => write!(
                f,
                "type mismatch for feature flag `{key}`: expected {expected}, got {actual}"
            ),
            Self::InvalidValue { key, expected, raw } => {
                write!(
                    f,
                    "invalid {expected} value `{raw}` for feature flag `{key}`"
                )
            }
            Self::ReadFailed { path, reason } => {
                write!(f, "cannot read flag overrides `{path}`: {reason}")
            }
            Self::ParseFailed { path, reason } => {
                write!(f, "invalid flag overrides `{path}`: {reason}")
            }
            Self::PersistFailed { path, reason } => {
                write!(f, "cannot write flag overrides `{path}`: {reason}")
            }
        }
    }
}

impl Error for FlagError {}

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
#[cfg_attr(feature = "ecs", derive(Component))]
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
#[cfg_attr(feature = "ecs", derive(Component))]
pub struct FlagLocalOverrides(pub BTreeMap<String, FlagValue>);

#[cfg(feature = "sync")]
impl TryFrom<&str> for FlagLocalOverrides {
    type Error = FlagError;

    fn try_from(content: &str) -> Result<Self, Self::Error> {
        let parsed: Self =
            serde_json::from_str(content).map_err(|error| FlagError::ParseFailed {
                path: String::new(),
                reason: error.to_string(),
            })?;
        for key in parsed.0.keys() {
            if !FlagKey(key.clone()).is_valid() {
                return Err(FlagError::InvalidKey(key.clone()));
            }
        }
        Ok(parsed)
    }
}

#[cfg(feature = "sync")]
impl TryFrom<&Path> for FlagLocalOverrides {
    type Error = FlagError;

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        let Some(content) =
            BoundedFile::read_optional_regular_to_string(path, MAX_OVERRIDE_FILE_BYTES).map_err(
                |error| FlagError::ReadFailed {
                    path: path.display().to_string(),
                    reason: error.to_string(),
                },
            )?
        else {
            return Ok(Self::default());
        };
        Self::try_from(content.as_str()).map_err(|error| match error {
            FlagError::ParseFailed { reason, .. } => FlagError::ParseFailed {
                path: path.display().to_string(),
                reason,
            },
            other => other,
        })
    }
}

#[cfg(feature = "sync")]
impl TryFrom<&FlagLocalOverrides> for String {
    type Error = FlagError;

    fn try_from(overrides: &FlagLocalOverrides) -> Result<Self, Self::Error> {
        for key in overrides.0.keys() {
            if !FlagKey(key.clone()).is_valid() {
                return Err(FlagError::InvalidKey(key.clone()));
            }
        }
        let mut encoded =
            serde_json::to_string_pretty(overrides).map_err(|error| FlagError::PersistFailed {
                path: String::new(),
                reason: error.to_string(),
            })?;
        encoded.push('\n');
        Ok(encoded)
    }
}

#[cfg(feature = "ecs")]
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LocalOverrideDirty(pub(crate) bool);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ecs", derive(Component))]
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestFlagDefinition(pub FlagDefinition);

impl From<&Declaration> for ManifestFlagDefinition {
    fn from(declaration: &Declaration) -> Self {
        let kind = FlagKind::from(declaration.class);
        let default = match FlagValue::try_from(&declaration.default) {
            Ok(value) => value,
            Err(_) => match &declaration.default {
                Value::Float(value) => FlagValue::String(value.to_string()),
                Value::Json(value) => FlagValue::String(value.to_string()),
                _ => FlagValue::default(),
            },
        };
        Self(FlagDefinition {
            key: FlagKey::from(declaration.key.as_str()),
            kind,
            default,
            owner: declaration.owner.clone(),
            description: declaration.description.clone(),
            requires: declaration.requires.clone(),
        })
    }
}

#[cfg(feature = "ecs")]
impl From<ManifestFlagDefinition> for crate::RegisterFlagRequest {
    fn from(value: ManifestFlagDefinition) -> Self {
        Self::from(value.0)
    }
}
