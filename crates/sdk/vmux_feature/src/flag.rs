use std::fmt;

use serde::{Deserialize, Serialize};
pub use vmux_flag::{
    FlagClass as Class, FlagLifecycle as Lifecycle, FlagOfflinePolicy as OfflinePolicy,
    FlagType as ValueType, FlagValue,
};

pub use assignment::Assignment;
#[cfg(feature = "cache")]
pub(crate) use assignment::ValidatedAssignment;
pub use context::{Attribute, Context, ContextFailure, Subject, SubjectKind, ValidContext};
pub use decision::{CastError, Decision, Details, Reason, Retention, Snapshot, Source};
pub use targeting::{Condition, Configuration, Operator, Rollout, Rule};
pub(crate) use targeting::{LegacyBoolean, ValidConfiguration};

mod assignment;
mod context;
mod decision;
mod targeting;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlagError {
    NonFiniteFloat,
    InvalidKey,
    InvalidPrerequisiteKey { flag: String, prerequisite: String },
    SelfPrerequisite { flag: String },
    DuplicatePrerequisite { flag: String, prerequisite: String },
    DefaultTypeMismatch { flag: String },
    MissingLifecycleMetadata { flag: String },
    InvalidExpiry { flag: String },
    NonUtcExpiry { flag: String },
    RetainOffRequiresBoolean { flag: String },
    InvalidRollout,
    UnsupportedRuntimeValue,
}

impl fmt::Display for FlagError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFiniteFloat => formatter.write_str("flag float must be finite"),
            Self::InvalidKey => formatter.write_str("invalid flag key"),
            Self::InvalidPrerequisiteKey { flag, prerequisite } => {
                write!(
                    formatter,
                    "flag {flag} has invalid prerequisite key {prerequisite}"
                )
            }
            Self::SelfPrerequisite { flag } => {
                write!(formatter, "flag {flag} cannot require itself")
            }
            Self::DuplicatePrerequisite { flag, prerequisite } => {
                write!(
                    formatter,
                    "flag {flag} lists duplicate prerequisite {prerequisite}"
                )
            }
            Self::DefaultTypeMismatch { flag } => {
                write!(
                    formatter,
                    "flag {flag} default does not match its declared type"
                )
            }
            Self::MissingLifecycleMetadata { flag } => {
                write!(
                    formatter,
                    "temporary flag {flag} requires owner and UTC expiry"
                )
            }
            Self::InvalidExpiry { flag } => {
                write!(formatter, "invalid UTC expiry for flag {flag}")
            }
            Self::NonUtcExpiry { flag } => write!(formatter, "flag {flag} expiry must use UTC"),
            Self::RetainOffRequiresBoolean { flag } => {
                write!(formatter, "flag {flag} RetainOff requires a boolean")
            }
            Self::InvalidRollout => formatter.write_str("invalid percentage rollout"),
            Self::UnsupportedRuntimeValue => {
                formatter.write_str("flag value cannot be represented as a runtime FlagValue")
            }
        }
    }
}

impl std::error::Error for FlagError {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Value {
    Boolean(bool),
    String(String),
    Integer(i64),
    Float(f64),
    Json(serde_json::Value),
}

impl Value {
    pub fn as_boolean(&self) -> Option<bool> {
        match self {
            Self::Boolean(value) => Some(*value),
            _ => None,
        }
    }

    pub fn value_type(&self) -> ValueType {
        match self {
            Self::Boolean(_) => ValueType::Boolean,
            Self::String(_) => ValueType::String,
            Self::Integer(_) => ValueType::Integer,
            Self::Float(_) => ValueType::Float,
            Self::Json(_) => ValueType::Json,
        }
    }

    pub fn validate(&self) -> Result<(), FlagError> {
        if let Self::Float(value) = self
            && !value.is_finite()
        {
            return Err(FlagError::NonFiniteFloat);
        }
        Ok(())
    }
}

impl fmt::Display for Value {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let value = match self {
            Self::Boolean(value) => serde_json::Value::Bool(*value),
            Self::String(value) => serde_json::Value::String(value.clone()),
            Self::Integer(value) => serde_json::Value::Number((*value).into()),
            Self::Float(value) => serde_json::json!(value),
            Self::Json(value) => value.clone(),
        };
        formatter.write_str(&value.to_string())
    }
}

impl TryFrom<(ValueType, &str)> for Value {
    type Error = String;

    fn try_from((value_type, text): (ValueType, &str)) -> Result<Self, Self::Error> {
        if text.len() > 16384 {
            return Err("flag value exceeds 16 KiB".into());
        }
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|error| error.to_string())?;
        let result = match (value_type, value) {
            (ValueType::Boolean, serde_json::Value::Bool(value)) => Self::Boolean(value),
            (ValueType::String, serde_json::Value::String(value)) => Self::String(value),
            (ValueType::Integer, serde_json::Value::Number(value)) => match value.as_i64() {
                Some(integer) => Self::Integer(integer),
                None => return Err("flag value does not match its declared type".into()),
            },
            (ValueType::Float, serde_json::Value::Number(value)) => match value.as_f64() {
                Some(float) => Self::Float(float),
                None => return Err("flag value does not match its declared type".into()),
            },
            (ValueType::Json, value) => Self::Json(value),
            _ => return Err("flag value does not match its declared type".into()),
        };
        result.validate().map_err(|error| error.to_string())?;
        Ok(result)
    }
}

impl From<FlagValue> for Value {
    fn from(value: FlagValue) -> Self {
        match value {
            FlagValue::Bool(flag) => Self::Boolean(flag),
            FlagValue::Int(number) => Self::Integer(number),
            FlagValue::String(text) => Self::String(text),
        }
    }
}

impl TryFrom<&Value> for FlagValue {
    type Error = FlagError;

    fn try_from(value: &Value) -> Result<Self, Self::Error> {
        match value {
            Value::Boolean(flag) => Ok(Self::Bool(*flag)),
            Value::Integer(number) => Ok(Self::Int(*number)),
            Value::String(text) => Ok(Self::String(text.clone())),
            Value::Float(_) | Value::Json(_) => Err(FlagError::UnsupportedRuntimeValue),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum ManifestFlagDefault {
    Literal(FlagValue),
    Tagged(Value),
    Float(f64),
    Json(serde_json::Value),
}

impl From<ManifestFlagDefault> for Value {
    fn from(value: ManifestFlagDefault) -> Self {
        match value {
            ManifestFlagDefault::Literal(literal) => Self::from(literal),
            ManifestFlagDefault::Tagged(tagged) => tagged,
            ManifestFlagDefault::Float(number) => Self::Float(number),
            ManifestFlagDefault::Json(json) => Self::Json(json),
        }
    }
}

impl From<Value> for ManifestFlagDefault {
    fn from(value: Value) -> Self {
        match value {
            Value::Boolean(flag) => Self::Literal(FlagValue::Bool(flag)),
            Value::Integer(number) => Self::Literal(FlagValue::Int(number)),
            Value::String(text) => Self::Literal(FlagValue::String(text)),
            Value::Float(number) => Self::Float(number),
            Value::Json(json) => Self::Tagged(Value::Json(json)),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeclarationWire {
    key: String,
    #[serde(rename = "type", default)]
    value_type: Option<ValueType>,
    #[serde(default)]
    class: Class,
    default: ManifestFlagDefault,
    #[serde(default)]
    owner: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    requires: Vec<String>,
    #[serde(default)]
    expiry: Option<String>,
    #[serde(default)]
    lifecycle: Option<Lifecycle>,
    #[serde(default)]
    offline: OfflinePolicy,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "DeclarationWire", into = "DeclarationWire")]
pub struct Declaration {
    pub key: String,
    pub value_type: ValueType,
    pub class: Class,
    pub default: Value,
    pub owner: String,
    pub description: String,
    pub requires: Vec<String>,
    pub expiry: Option<String>,
    pub lifecycle: Lifecycle,
    pub offline: OfflinePolicy,
}

impl From<Declaration> for DeclarationWire {
    fn from(declaration: Declaration) -> Self {
        Self {
            key: declaration.key,
            value_type: Some(declaration.value_type),
            class: declaration.class,
            default: ManifestFlagDefault::from(declaration.default),
            owner: declaration.owner,
            description: declaration.description,
            requires: declaration.requires,
            expiry: declaration.expiry,
            lifecycle: Some(declaration.lifecycle),
            offline: declaration.offline,
        }
    }
}

impl From<DeclarationWire> for Declaration {
    fn from(wire: DeclarationWire) -> Self {
        let default = Value::from(wire.default);
        let value_type = wire.value_type.unwrap_or_else(|| default.value_type());
        let lifecycle = wire.lifecycle.unwrap_or_else(|| {
            if wire.expiry.is_some() {
                Lifecycle::Temporary
            } else {
                Lifecycle::Permanent
            }
        });
        Self {
            key: wire.key,
            value_type,
            class: wire.class,
            default,
            owner: wire.owner,
            description: wire.description,
            requires: wire.requires,
            expiry: wire.expiry,
            lifecycle,
            offline: wire.offline,
        }
    }
}

impl Declaration {
    pub fn is_valid_key(key: &str) -> bool {
        !key.is_empty()
            && key.len() <= 128
            && key.bytes().all(|byte| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || matches!(byte, b'.' | b'_' | b'-')
            })
    }

    pub fn validate(&self) -> Result<(), FlagError> {
        if !Self::is_valid_key(&self.key) {
            return Err(FlagError::InvalidKey);
        }
        for (index, prerequisite) in self.requires.iter().enumerate() {
            if !Self::is_valid_key(prerequisite) {
                return Err(FlagError::InvalidPrerequisiteKey {
                    flag: self.key.clone(),
                    prerequisite: prerequisite.clone(),
                });
            }
            if prerequisite == &self.key {
                return Err(FlagError::SelfPrerequisite {
                    flag: self.key.clone(),
                });
            }
            if self.requires[..index]
                .iter()
                .any(|prev| prev == prerequisite)
            {
                return Err(FlagError::DuplicatePrerequisite {
                    flag: self.key.clone(),
                    prerequisite: prerequisite.clone(),
                });
            }
        }
        self.default.validate()?;
        if self.default.value_type() != self.value_type {
            return Err(FlagError::DefaultTypeMismatch {
                flag: self.key.clone(),
            });
        }
        if matches!(self.lifecycle, Lifecycle::Temporary | Lifecycle::Retired)
            && (self.owner.trim().is_empty() || self.expiry.is_none())
        {
            return Err(FlagError::MissingLifecycleMetadata {
                flag: self.key.clone(),
            });
        }
        if let Some(expiry) = &self.expiry {
            let date = chrono::DateTime::parse_from_rfc3339(expiry).map_err(|_| {
                FlagError::InvalidExpiry {
                    flag: self.key.clone(),
                }
            })?;
            if date.offset().local_minus_utc() != 0 {
                return Err(FlagError::NonUtcExpiry {
                    flag: self.key.clone(),
                });
            }
        }
        if self.offline == OfflinePolicy::RetainOff && self.value_type != ValueType::Boolean {
            return Err(FlagError::RetainOffRequiresBoolean {
                flag: self.key.clone(),
            });
        }
        Ok(())
    }

    pub fn decide(
        &self,
        context: &Context,
        configuration: Option<&Configuration>,
        snapshot: Option<&Snapshot>,
        development_override: Option<&Value>,
        retention: Retention,
        now: u64,
    ) -> Result<Decision<Value>, FlagError> {
        Decision::try_from((
            self,
            context,
            configuration,
            snapshot,
            development_override,
            retention,
            now,
        ))
    }
}
