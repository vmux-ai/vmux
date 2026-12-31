use std::error::Error;
use std::fmt;

#[cfg(feature = "bevy")]
use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FlagType {
    Boolean,
    String,
    Integer,
    Float,
    Json,
}

impl fmt::Display for FlagType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Boolean => formatter.write_str("boolean"),
            Self::String => formatter.write_str("string"),
            Self::Integer => formatter.write_str("integer"),
            Self::Float => formatter.write_str("float"),
            Self::Json => formatter.write_str("json"),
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

impl Error for FlagError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlagValueParseError {
    TooLarge,
    InvalidJson(String),
    TypeMismatch,
    InvalidValue(FlagError),
}

impl fmt::Display for FlagValueParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => formatter.write_str("flag value exceeds 16 KiB"),
            Self::InvalidJson(detail) => formatter.write_str(detail),
            Self::TypeMismatch => {
                formatter.write_str("flag value does not match its declared type")
            }
            Self::InvalidValue(error) => write!(formatter, "{error}"),
        }
    }
}

impl Error for FlagValueParseError {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Value {
    Boolean(bool),
    String(String),
    Integer(i64),
    Float(f64),
    Json(serde_json::Value),
}

impl From<&Value> for Option<bool> {
    fn from(value: &Value) -> Self {
        match value {
            Value::Boolean(flag) => Some(*flag),
            _ => None,
        }
    }
}

impl From<&Value> for FlagType {
    fn from(value: &Value) -> Self {
        match value {
            Value::Boolean(_) => Self::Boolean,
            Value::String(_) => Self::String,
            Value::Integer(_) => Self::Integer,
            Value::Float(_) => Self::Float,
            Value::Json(_) => Self::Json,
        }
    }
}

impl TryFrom<&Value> for () {
    type Error = FlagError;

    fn try_from(value: &Value) -> Result<Self, Self::Error> {
        if let Value::Float(number) = value
            && !number.is_finite()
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

impl TryFrom<(FlagType, &str)> for Value {
    type Error = FlagValueParseError;

    fn try_from((value_type, text): (FlagType, &str)) -> Result<Self, Self::Error> {
        if text.len() > 16384 {
            return Err(FlagValueParseError::TooLarge);
        }
        let value: serde_json::Value = serde_json::from_str(text)
            .map_err(|error| FlagValueParseError::InvalidJson(error.to_string()))?;
        let result = match (value_type, value) {
            (FlagType::Boolean, serde_json::Value::Bool(value)) => Self::Boolean(value),
            (FlagType::String, serde_json::Value::String(value)) => Self::String(value),
            (FlagType::Integer, serde_json::Value::Number(value)) => match value.as_i64() {
                Some(integer) => Self::Integer(integer),
                None => return Err(FlagValueParseError::TypeMismatch),
            },
            (FlagType::Float, serde_json::Value::Number(value)) => match value.as_f64() {
                Some(float) => Self::Float(float),
                None => return Err(FlagValueParseError::TypeMismatch),
            },
            (FlagType::Json, value) => Self::Json(value),
            _ => return Err(FlagValueParseError::TypeMismatch),
        };
        <()>::try_from(&result).map_err(FlagValueParseError::InvalidValue)?;
        Ok(result)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum ManifestFlagDefault {
    Bool(bool),
    Int(i64),
    String(String),
    Tagged(Value),
    Float(f64),
    Json(serde_json::Value),
}

impl From<ManifestFlagDefault> for Value {
    fn from(value: ManifestFlagDefault) -> Self {
        match value {
            ManifestFlagDefault::Bool(flag) => Self::Boolean(flag),
            ManifestFlagDefault::Int(number) => Self::Integer(number),
            ManifestFlagDefault::String(text) => Self::String(text),
            ManifestFlagDefault::Tagged(tagged) => tagged,
            ManifestFlagDefault::Float(number) => Self::Float(number),
            ManifestFlagDefault::Json(json) => Self::Json(json),
        }
    }
}

impl From<Value> for ManifestFlagDefault {
    fn from(value: Value) -> Self {
        match value {
            Value::Boolean(flag) => Self::Bool(flag),
            Value::Integer(number) => Self::Int(number),
            Value::String(text) => Self::String(text),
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
    value_type: Option<FlagType>,
    #[serde(default)]
    class: FlagClass,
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
    lifecycle: Option<FlagLifecycle>,
    #[serde(default)]
    offline: FlagOfflinePolicy,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "DeclarationWire", into = "DeclarationWire")]
pub struct Declaration {
    pub key: String,
    pub value_type: FlagType,
    pub class: FlagClass,
    pub default: Value,
    pub owner: String,
    pub description: String,
    pub requires: Vec<String>,
    pub expiry: Option<String>,
    pub lifecycle: FlagLifecycle,
    pub offline: FlagOfflinePolicy,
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
        let value_type = wire.value_type.unwrap_or_else(|| FlagType::from(&default));
        let lifecycle = wire.lifecycle.unwrap_or_else(|| {
            if wire.expiry.is_some() {
                FlagLifecycle::Temporary
            } else {
                FlagLifecycle::Permanent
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ValidFlagKey;

impl TryFrom<&str> for ValidFlagKey {
    type Error = FlagError;

    fn try_from(key: &str) -> Result<Self, Self::Error> {
        let valid = !key.is_empty()
            && key.len() <= 128
            && key.bytes().all(|byte| {
                byte.is_ascii_lowercase()
                    || byte.is_ascii_digit()
                    || matches!(byte, b'.' | b'_' | b'-')
            });
        valid.then_some(Self).ok_or(FlagError::InvalidKey)
    }
}

impl TryFrom<&Declaration> for () {
    type Error = FlagError;

    fn try_from(declaration: &Declaration) -> Result<Self, Self::Error> {
        ValidFlagKey::try_from(declaration.key.as_str())?;
        for (index, prerequisite) in declaration.requires.iter().enumerate() {
            if ValidFlagKey::try_from(prerequisite.as_str()).is_err() {
                return Err(FlagError::InvalidPrerequisiteKey {
                    flag: declaration.key.clone(),
                    prerequisite: prerequisite.clone(),
                });
            }
            if prerequisite == &declaration.key {
                return Err(FlagError::SelfPrerequisite {
                    flag: declaration.key.clone(),
                });
            }
            if declaration.requires[..index]
                .iter()
                .any(|prev| prev == prerequisite)
            {
                return Err(FlagError::DuplicatePrerequisite {
                    flag: declaration.key.clone(),
                    prerequisite: prerequisite.clone(),
                });
            }
        }
        <()>::try_from(&declaration.default)?;
        if FlagType::from(&declaration.default) != declaration.value_type {
            return Err(FlagError::DefaultTypeMismatch {
                flag: declaration.key.clone(),
            });
        }
        if matches!(
            declaration.lifecycle,
            FlagLifecycle::Temporary | FlagLifecycle::Retired
        ) && (declaration.owner.trim().is_empty() || declaration.expiry.is_none())
        {
            return Err(FlagError::MissingLifecycleMetadata {
                flag: declaration.key.clone(),
            });
        }
        if let Some(expiry) = &declaration.expiry {
            ValidExpiry::try_from((declaration.key.as_str(), expiry.as_str()))?;
        }
        if declaration.offline == FlagOfflinePolicy::RetainOff
            && declaration.value_type != FlagType::Boolean
        {
            return Err(FlagError::RetainOffRequiresBoolean {
                flag: declaration.key.clone(),
            });
        }
        Ok(())
    }
}

#[cfg(feature = "bevy")]
#[derive(Component, Clone, Debug, Default, PartialEq)]
#[component(immutable)]
pub struct FlagDeclarations(pub Vec<Declaration>);

struct ValidExpiry;

impl TryFrom<(&str, &str)> for ValidExpiry {
    type Error = FlagError;

    fn try_from((flag, value): (&str, &str)) -> Result<Self, Self::Error> {
        let invalid = || FlagError::InvalidExpiry {
            flag: flag.to_string(),
        };
        let digits = |slice: &[u8]| -> Result<u32, FlagError> {
            if slice.is_empty() || !slice.iter().all(u8::is_ascii_digit) {
                return Err(invalid());
            }
            let mut acc = 0u32;
            for &byte in slice {
                acc = acc * 10 + u32::from(byte - b'0');
            }
            Ok(acc)
        };
        let bytes = value.as_bytes();
        if bytes.len() < 20
            || bytes[4] != b'-'
            || bytes[7] != b'-'
            || !matches!(bytes[10], b'T' | b't' | b' ')
            || bytes[13] != b':'
            || bytes[16] != b':'
        {
            return Err(invalid());
        }
        let year = digits(&bytes[0..4])?;
        let month = digits(&bytes[5..7])?;
        let day = digits(&bytes[8..10])?;
        let hour = digits(&bytes[11..13])?;
        let minute = digits(&bytes[14..16])?;
        let second = digits(&bytes[17..19])?;
        if !(1..=12).contains(&month) || hour > 23 || minute > 59 || second > 60 {
            return Err(invalid());
        }
        let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
        let max_day = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return Err(invalid()),
        };
        if day < 1 || day > max_day {
            return Err(invalid());
        }
        let mut rest = &bytes[19..];
        if rest.first() == Some(&b'.') {
            rest = &rest[1..];
            let frac_len = rest.iter().take_while(|b| b.is_ascii_digit()).count();
            if frac_len == 0 {
                return Err(invalid());
            }
            rest = &rest[frac_len..];
        }
        match rest {
            [b'Z'] | [b'z'] => Ok(Self),
            [b'+' | b'-', h1, h2, b':', m1, m2] => {
                let off_hour = digits(&[*h1, *h2])?;
                let off_min = digits(&[*m1, *m2])?;
                if off_hour > 23 || off_min > 59 {
                    return Err(invalid());
                }
                if off_hour == 0 && off_min == 0 {
                    Ok(Self)
                } else {
                    Err(FlagError::NonUtcExpiry {
                        flag: flag.to_string(),
                    })
                }
            }
            _ => Err(invalid()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_rfc3339_validation_accepts_utc_and_rejects_non_utc_or_invalid_dates() {
        assert!(ValidExpiry::try_from(("a", "2027-01-01T00:00:00Z")).is_ok());
        assert!(ValidExpiry::try_from(("a", "2028-02-29T23:59:59.123456Z")).is_ok());
        assert!(ValidExpiry::try_from(("a", "2027-06-01T00:00:00+00:00")).is_ok());
        assert_eq!(
            ValidExpiry::try_from(("a", "2027-01-01T00:00:00+01:00")).err(),
            Some(FlagError::NonUtcExpiry { flag: "a".into() })
        );
        assert_eq!(
            ValidExpiry::try_from(("a", "2027-02-29T00:00:00Z")).err(),
            Some(FlagError::InvalidExpiry { flag: "a".into() })
        );
        assert_eq!(
            ValidExpiry::try_from(("a", "not-a-date")).err(),
            Some(FlagError::InvalidExpiry { flag: "a".into() })
        );
    }
}
