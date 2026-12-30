pub use vmux_api::flag::{
    Declaration, FlagClass as Class, FlagError, FlagLifecycle as Lifecycle,
    FlagOfflinePolicy as OfflinePolicy, FlagType as ValueType, Value,
};

use crate::model::Value as LocalValue;
pub use assignment::Assignment;
#[cfg(feature = "cache")]
pub(crate) use assignment::ValidatedAssignment;
pub use context::{Attribute, Context, ContextFailure, Subject, SubjectKind, ValidContext};
pub use decision::{
    CastError, Decision, Details, Reason, Retention, RetentionStatus, Snapshot, Source,
    ValidSnapshot,
};
pub use targeting::{
    Condition, Configuration, LegacyBoolean, Operator, Rollout, Rule, ValidConfiguration,
};

mod assignment;
mod context;
mod decision;
mod targeting;

impl From<LocalValue> for Value {
    fn from(value: LocalValue) -> Self {
        match value {
            LocalValue::Bool(flag) => Self::Boolean(flag),
            LocalValue::Int(number) => Self::Integer(number),
            LocalValue::String(text) => Self::String(text),
        }
    }
}

impl TryFrom<&Value> for LocalValue {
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
