use std::error::Error;
use std::fmt;
use std::time::Duration;

use bevy_ecs::entity::ContainsEntity;
use bevy_ecs::prelude::*;
use bevy_reflect::{Reflect, std_traits::ReflectDefault};
use serde::{Deserialize, Serialize};
use vmux_time::BackoffPolicy;

use crate::Uuid;

#[crate::system_set]
pub enum OperationSet {
    Policy,
    Admit,
    Finish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationValidationError {
    EmptyKind,
    EmptyError,
}

impl fmt::Display for OperationValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyKind => formatter.write_str("operation kind must not be empty"),
            Self::EmptyError => formatter.write_str("operation error must not be empty"),
        }
    }
}

impl Error for OperationValidationError {}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component, Default)]
#[type_path = "vmux_ecs"]
pub struct Operation;

#[derive(Bundle)]
pub struct OperationBundle {
    operation: Operation,
    id: Uuid,
    kind: OperationKind,
    state: OperationState,
}

impl OperationBundle {
    pub fn try_new(kind: impl Into<String>) -> Result<Self, OperationValidationError> {
        Ok(Self {
            operation: Operation,
            id: Uuid(uuid::Uuid::new_v4().to_string()),
            kind: OperationKind::try_from(kind.into())?,
            state: OperationState::Pending,
        })
    }

    pub fn named(kind: &'static str) -> Self {
        assert!(!kind.trim().is_empty(), "operation kind must not be empty");
        Self {
            operation: Operation,
            id: Uuid(uuid::Uuid::new_v4().to_string()),
            kind: OperationKind(kind.to_string()),
            state: OperationState::Pending,
        }
    }

    pub fn running(mut self) -> Self {
        self.state = OperationState::Running;
        self
    }

    pub fn retained(self) -> (Self, OperationRetained) {
        (self, OperationRetained)
    }

    pub fn target(self, entity: Entity) -> (Self, OperationTarget) {
        (self, OperationTarget::new(entity))
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[type_path = "vmux_ecs"]
pub enum OperationPolicy {
    SerializePerTarget,
    SupersedePrevious,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct OperationAdmitted;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperationTimeout {
    pub duration: Duration,
}

impl From<Duration> for OperationTimeout {
    fn from(duration: Duration) -> Self {
        Self { duration }
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperationRetry {
    pub policy: BackoffPolicy,
    pub attempts: u32,
}

impl From<BackoffPolicy> for OperationRetry {
    fn from(policy: BackoffPolicy) -> Self {
        Self {
            policy,
            attempts: 0,
        }
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct OperationRetryWaiting;

#[derive(EntityEvent, Clone, Debug)]
pub struct OperationRetryRequested {
    #[event_target]
    pub entity: Entity,
    pub error: String,
}

#[derive(EntityEvent)]
pub struct OperationCompleted {
    #[event_target]
    pub entity: Entity,
    pub result: Result<(), String>,
}

impl OperationCompleted {
    pub fn ok(entity: Entity) -> Self {
        Self {
            entity,
            result: Ok(()),
        }
    }

    pub fn err(entity: Entity, message: impl Into<String>) -> Self {
        Self {
            entity,
            result: Err(message.into()),
        }
    }

    pub fn from_result<T>(entity: Entity, result: &Result<T, String>) -> Self {
        let result = match result {
            Ok(_) => Ok(()),
            Err(error) => Err(error.clone()),
        };
        Self { entity, result }
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash, Reflect, Serialize, Deserialize)]
#[reflect(Component)]
#[type_path = "vmux_ecs"]
pub struct OperationKind(String);

impl TryFrom<String> for OperationKind {
    type Error = OperationValidationError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.trim().is_empty() {
            return Err(OperationValidationError::EmptyKind);
        }
        Ok(Self(value))
    }
}

impl TryFrom<&str> for OperationKind {
    type Error = OperationValidationError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        Self::try_from(value.to_string())
    }
}

impl AsRef<str> for OperationKind {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component, Default)]
#[type_path = "vmux_ecs"]
pub enum OperationState {
    #[default]
    Pending,
    Running,
    Succeeded,
    Failed,
    Canceled,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[relationship(relationship_target = TargetedOperations)]
pub struct OperationTarget(pub Entity);

impl OperationTarget {
    pub const fn new(entity: Entity) -> Self {
        Self(entity)
    }
}

impl ContainsEntity for OperationTarget {
    fn entity(&self) -> Entity {
        self.0
    }
}

#[derive(Component, Debug)]
#[relationship_target(relationship = OperationTarget)]
pub struct TargetedOperations(Vec<Entity>);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Reflect, Deserialize, Serialize)]
#[component(immutable)]
#[reflect(Component)]
#[type_path = "vmux_ecs"]
pub struct OperationTargetRevision(pub u64);

#[derive(Component, Clone, Debug, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[type_path = "vmux_ecs"]
pub struct OperationError(pub String);

impl TryFrom<String> for OperationError {
    type Error = OperationValidationError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.trim().is_empty() {
            return Err(OperationValidationError::EmptyError);
        }
        Ok(Self(value))
    }
}

impl TryFrom<&str> for OperationError {
    type Error = OperationValidationError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        Self::try_from(value.to_string())
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct OperationRetained;

pub(super) struct TimeoutDeadline;

pub(super) struct RetryDeadline;
