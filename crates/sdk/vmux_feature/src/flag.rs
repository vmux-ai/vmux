use std::fmt;

use serde::{Deserialize, Serialize};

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

    pub fn validate(&self) -> Result<(), String> {
        if let Self::Float(value) = self
            && !value.is_finite()
        {
            return Err("flag float must be finite".into());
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
            (ValueType::Integer, serde_json::Value::Number(value)) if value.is_i64() => {
                Self::Integer(value.as_i64().unwrap())
            }
            (ValueType::Float, serde_json::Value::Number(value)) if value.as_f64().is_some() => {
                Self::Float(value.as_f64().unwrap())
            }
            (ValueType::Json, value) => Self::Json(value),
            _ => return Err("flag value does not match its declared type".into()),
        };
        result.validate()?;
        Ok(result)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ValueType {
    Boolean,
    String,
    Integer,
    Float,
    Json,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Class {
    Release,
    Experiment,
    Operational,
    Config,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OfflinePolicy {
    #[default]
    Default,
    RetainOff,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lifecycle {
    #[default]
    Persistent,
    Temporary,
    Retired,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Declaration {
    pub key: String,
    #[serde(rename = "type")]
    pub value_type: ValueType,
    pub class: Class,
    pub default: Value,
    #[serde(default)]
    pub owner: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub expiry: Option<String>,
    #[serde(default)]
    pub lifecycle: Lifecycle,
    #[serde(default)]
    pub offline: OfflinePolicy,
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

    pub fn validate(&self) -> Result<(), String> {
        if !Self::is_valid_key(&self.key) {
            return Err("invalid flag key".into());
        }
        for (index, prerequisite) in self.requires.iter().enumerate() {
            if !Self::is_valid_key(prerequisite) {
                return Err(format!(
                    "flag {} has invalid prerequisite key {}",
                    self.key, prerequisite
                ));
            }
            if prerequisite == &self.key {
                return Err(format!("flag {} cannot require itself", self.key));
            }
            if self.requires[..index]
                .iter()
                .any(|prev| prev == prerequisite)
            {
                return Err(format!(
                    "flag {} lists duplicate prerequisite {}",
                    self.key, prerequisite
                ));
            }
        }
        self.default.validate()?;
        if self.default.value_type() != self.value_type {
            return Err(format!(
                "flag {} default does not match its declared type",
                self.key
            ));
        }
        if matches!(self.lifecycle, Lifecycle::Temporary | Lifecycle::Retired)
            && (self.owner.trim().is_empty() || self.expiry.is_none())
        {
            return Err(format!(
                "temporary flag {} requires owner and UTC expiry",
                self.key
            ));
        }
        if let Some(expiry) = &self.expiry {
            let date = chrono::DateTime::parse_from_rfc3339(expiry)
                .map_err(|_| format!("invalid UTC expiry for flag {}", self.key))?;
            if date.offset().local_minus_utc() != 0 {
                return Err(format!("flag {} expiry must use UTC", self.key));
            }
        }
        if self.offline == OfflinePolicy::RetainOff && self.value_type != ValueType::Boolean {
            return Err(format!("flag {} RetainOff requires a boolean", self.key));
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
    ) -> Result<Decision<Value>, String> {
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
