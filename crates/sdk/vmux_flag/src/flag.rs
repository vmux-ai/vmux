pub use vmux_api::flag::{
    Declaration, FlagClass as Class, FlagError, FlagLifecycle as Lifecycle,
    FlagOfflinePolicy as OfflinePolicy, FlagType as ValueType, Value,
};

pub use crate::model::FlagValue;
pub use assignment::Assignment;
#[cfg(feature = "cache")]
pub(crate) use assignment::ValidatedAssignment;
pub use context::{Attribute, Context, ContextFailure, Subject, SubjectKind, ValidContext};
pub use decision::{CastError, Decision, Details, Reason, Retention, Snapshot, Source};
pub use targeting::{
    Condition, Configuration, LegacyBoolean, Operator, Rollout, Rule, ValidConfiguration,
};

mod assignment;
mod context;
mod decision;
mod targeting;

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
