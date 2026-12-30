#[cfg(feature = "ecs")]
use bevy_ecs::prelude::Component;
use serde::{Deserialize, Serialize};

use super::targeting::Match;
use super::{
    Configuration, Context, Declaration, FlagError, OfflinePolicy, ValidConfiguration,
    ValidContext, Value, ValueType,
};

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ecs", derive(Component))]
pub struct Decision<T> {
    pub value: T,
    pub details: Details,
}

impl From<(&Declaration, &Context, Option<&Snapshot>)> for Decision<Value> {
    fn from((declaration, context, snapshot): (&Declaration, &Context, Option<&Snapshot>)) -> Self {
        Self {
            value: declaration.default.clone(),
            details: Details {
                variant: None,
                reason: Reason::Default,
                source: Source::Default,
                snapshot: snapshot.cloned(),
                context_generation: context.generation,
                declaration_expiry: declaration.expiry.clone(),
                retained_revision: None,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Details {
    pub variant: Option<String>,
    pub reason: Reason,
    pub source: Source,
    pub snapshot: Option<Snapshot>,
    pub context_generation: u64,
    pub declaration_expiry: Option<String>,
    pub retained_revision: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub environment: String,
    pub revision: u64,
    pub issued_at: u64,
    pub valid_until: u64,
    pub source: Source,
}

pub struct ValidSnapshot;

impl TryFrom<(&Snapshot, u64)> for ValidSnapshot {
    type Error = ();

    fn try_from((snapshot, now): (&Snapshot, u64)) -> Result<Self, Self::Error> {
        if now > 0
            && !snapshot.environment.is_empty()
            && snapshot.environment.len() <= 64
            && snapshot.revision > 0
            && snapshot.issued_at <= now
            && snapshot.valid_until > now
            && snapshot.valid_until > snapshot.issued_at
            && snapshot.valid_until - snapshot.issued_at <= 3600
            && matches!(snapshot.source, Source::Cloud | Source::Cache)
        {
            Ok(Self)
        } else {
            Err(())
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Default,
    Static,
    RuleMatch,
    Percentage,
    StickyAssignment,
    Retired,
    DevelopmentOverride,
    RetainedOff,
    RestoringRetention,
    RetentionError,
    MissingContext,
    ProviderUnavailable,
    TypeError,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    #[default]
    Default,
    Cloud,
    Cache,
    Development,
    Retained,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ecs", derive(Component))]
pub struct Retention {
    pub status: RetentionStatus,
    pub revision: Option<u64>,
}

impl Default for Retention {
    fn default() -> Self {
        Self::ABSENT
    }
}

impl Retention {
    pub const ABSENT: Self = Self {
        status: RetentionStatus::Absent,
        revision: None,
    };
    pub const RESTORING: Self = Self {
        status: RetentionStatus::Restoring,
        revision: None,
    };
    pub const FAILED: Self = Self {
        status: RetentionStatus::Failed,
        revision: None,
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetentionStatus {
    Absent,
    Restoring,
    Off,
    Failed,
}

impl
    TryFrom<(
        &Declaration,
        &Context,
        Option<&Configuration>,
        Option<&Snapshot>,
        Option<&Value>,
        Retention,
        u64,
    )> for Decision<Value>
{
    type Error = FlagError;

    fn try_from(
        (declaration, context, configuration, snapshot, development_override, retention, now): (
            &Declaration,
            &Context,
            Option<&Configuration>,
            Option<&Snapshot>,
            Option<&Value>,
            Retention,
            u64,
        ),
    ) -> Result<Self, Self::Error> {
        <()>::try_from(declaration)?;
        let mut decision = Self::from((declaration, context, snapshot));
        if declaration.offline == OfflinePolicy::RetainOff && retention != Retention::ABSENT {
            decision.value = Value::Boolean(false);
            decision.details.source = Source::Retained;
            decision.details.reason = match retention.status {
                RetentionStatus::Restoring => Reason::RestoringRetention,
                RetentionStatus::Off => {
                    decision.details.retained_revision = retention.revision;
                    Reason::RetainedOff
                }
                RetentionStatus::Failed => Reason::RetentionError,
                RetentionStatus::Absent => unreachable!(),
            };
            return Ok(decision);
        }
        if declaration.lifecycle == super::Lifecycle::Retired {
            decision.details.reason = Reason::Retired;
            return Ok(decision);
        }
        if let Some(value) = development_override {
            if ValueType::from(value) != declaration.value_type || <()>::try_from(value).is_err() {
                decision.details.reason = Reason::TypeError;
                return Ok(decision);
            }
            decision.value = value.clone();
            decision.details.source = Source::Development;
            decision.details.reason = Reason::DevelopmentOverride;
            return Ok(decision);
        }
        if ValidContext::try_from(context).is_err() {
            decision.details.reason = Reason::MissingContext;
            return Ok(decision);
        }
        let (Some(configuration), Some(snapshot)) = (configuration, snapshot) else {
            match (configuration, snapshot) {
                (None, None) => {}
                (None, Some(snapshot)) if ValidSnapshot::try_from((snapshot, now)).is_ok() => {}
                _ => decision.details.reason = Reason::ProviderUnavailable,
            }
            return Ok(decision);
        };
        if ValidSnapshot::try_from((snapshot, now)).is_err() {
            decision.details.reason = Reason::ProviderUnavailable;
            return Ok(decision);
        }
        if ValueType::from(&configuration.value) != declaration.value_type
            || ValidConfiguration::try_from(configuration).is_err()
        {
            decision.details.reason = Reason::TypeError;
            return Ok(decision);
        }
        decision.details.source = snapshot.source;
        let mut missing_context = false;
        for rule in &configuration.rules {
            match Match::from((rule, context, declaration.key.as_str())) {
                Match::Yes => {
                    decision.value = rule.value.clone();
                    decision.details.variant = rule.variant.clone();
                    decision.details.reason = if rule.rollout.is_some() {
                        Reason::Percentage
                    } else {
                        Reason::RuleMatch
                    };
                    return Ok(decision);
                }
                Match::No => {}
                Match::MissingContext => missing_context = true,
            }
        }
        decision.value = configuration.value.clone();
        decision.details.variant = configuration.variant.clone();
        decision.details.reason = if missing_context {
            Reason::MissingContext
        } else {
            Reason::Static
        };
        Ok(decision)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CastError {
    non_finite: bool,
    expected: Option<ValueType>,
    actual: Option<ValueType>,
}

impl From<(ValueType, ValueType)> for CastError {
    fn from((expected, actual): (ValueType, ValueType)) -> Self {
        Self {
            non_finite: false,
            expected: Some(expected),
            actual: Some(actual),
        }
    }
}

#[cfg(test)]
impl CastError {
    fn non_finite() -> Self {
        Self {
            non_finite: true,
            expected: Some(ValueType::Float),
            actual: Some(ValueType::Float),
        }
    }
}

impl TryFrom<Decision<Value>> for Decision<bool> {
    type Error = CastError;

    fn try_from(decision: Decision<Value>) -> Result<Self, Self::Error> {
        match decision.value {
            Value::Boolean(value) => Ok(Self {
                value,
                details: decision.details,
            }),
            value => Err(CastError::from((
                ValueType::Boolean,
                ValueType::from(&value),
            ))),
        }
    }
}

impl TryFrom<Decision<Value>> for Decision<String> {
    type Error = CastError;

    fn try_from(decision: Decision<Value>) -> Result<Self, Self::Error> {
        match decision.value {
            Value::String(value) => Ok(Self {
                value,
                details: decision.details,
            }),
            value => Err(CastError::from((
                ValueType::String,
                ValueType::from(&value),
            ))),
        }
    }
}

impl TryFrom<Decision<Value>> for Decision<i64> {
    type Error = CastError;

    fn try_from(decision: Decision<Value>) -> Result<Self, Self::Error> {
        match decision.value {
            Value::Integer(value) => Ok(Self {
                value,
                details: decision.details,
            }),
            value => Err(CastError::from((
                ValueType::Integer,
                ValueType::from(&value),
            ))),
        }
    }
}

impl TryFrom<Decision<Value>> for Decision<f64> {
    type Error = CastError;

    fn try_from(decision: Decision<Value>) -> Result<Self, Self::Error> {
        match decision.value {
            Value::Float(value) if value.is_finite() => Ok(Self {
                value,
                details: decision.details,
            }),
            Value::Float(_) => Err(CastError {
                non_finite: true,
                expected: Some(ValueType::Float),
                actual: Some(ValueType::Float),
            }),
            value => Err(CastError::from((ValueType::Float, ValueType::from(&value)))),
        }
    }
}

impl TryFrom<Decision<Value>> for Decision<serde_json::Value> {
    type Error = CastError;

    fn try_from(decision: Decision<Value>) -> Result<Self, Self::Error> {
        match decision.value {
            Value::Json(value) => Ok(Self {
                value,
                details: decision.details,
            }),
            value => Err(CastError::from((ValueType::Json, ValueType::from(&value)))),
        }
    }
}

#[cfg(test)]
mod tests;
