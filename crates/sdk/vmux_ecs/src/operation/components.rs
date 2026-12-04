use std::time::Duration;

use bevy_ecs::prelude::*;
use bevy_reflect::{Reflect, std_traits::ReflectDefault};
use serde::{Deserialize, Serialize};
use vmux_time::BackoffPolicy;

use crate::Uuid;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OperationSet {
    Policy,
    Admit,
    Finish,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component, Default)]
#[type_path = "vmux_ecs"]
pub struct Operation;

impl Operation {
    pub fn bundle(kind: impl Into<String>) -> Result<OperationBundle, String> {
        Ok(OperationBundle {
            operation: Self,
            id: Uuid(uuid::Uuid::new_v4().to_string()),
            kind: OperationKind::new(kind)?,
            state: OperationState::Pending,
        })
    }
}

#[derive(Bundle)]
pub struct OperationBundle {
    operation: Operation,
    id: Uuid,
    kind: OperationKind,
    state: OperationState,
}

impl OperationBundle {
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
pub struct OperationAdmitted;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperationTimeout {
    pub(super) duration: Duration,
}

impl OperationTimeout {
    pub const fn new(duration: Duration) -> Self {
        Self { duration }
    }

    pub const fn from_secs(secs: u64) -> Self {
        Self::new(Duration::from_secs(secs))
    }

    pub const fn from_millis(millis: u64) -> Self {
        Self::new(Duration::from_millis(millis))
    }

    pub const fn duration(&self) -> Duration {
        self.duration
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperationRetry {
    pub(super) policy: BackoffPolicy,
    pub(super) attempts: u32,
}

impl OperationRetry {
    pub const fn new(policy: BackoffPolicy) -> Self {
        Self {
            policy,
            attempts: 0,
        }
    }

    pub const fn exponential(initial: Duration, max: Duration) -> Self {
        Self::new(BackoffPolicy::exponential(initial, max))
    }

    pub const fn with_max_attempts(mut self, max_attempts: u32) -> Self {
        self.policy = self.policy.with_max_attempts(max_attempts);
        self
    }

    pub const fn policy(&self) -> BackoffPolicy {
        self.policy
    }

    pub const fn attempts(&self) -> u32 {
        self.attempts
    }

    pub fn exhausted(&self) -> bool {
        self.policy
            .max_attempts
            .is_some_and(|limit| self.attempts >= limit)
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OperationRetryWaiting;

#[derive(EntityEvent, Clone, Debug)]
pub struct OperationRetryRequested {
    #[event_target]
    pub entity: Entity,
    pub error: String,
}

impl OperationRetryRequested {
    pub fn new(entity: Entity, error: impl Into<String>) -> Self {
        Self {
            entity,
            error: error.into(),
        }
    }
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

impl OperationKind {
    pub fn new(value: impl Into<String>) -> Result<Self, String> {
        let value = value.into();
        if value.trim().is_empty() {
            return Err("operation kind must not be empty".to_string());
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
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

impl OperationState {
    pub(super) fn is_live(&self) -> bool {
        matches!(self, Self::Pending | Self::Running)
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[relationship(relationship_target = TargetedOperations)]
pub struct OperationTarget(Entity);

impl OperationTarget {
    pub const fn new(entity: Entity) -> Self {
        Self(entity)
    }

    pub const fn entity(&self) -> Entity {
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

impl OperationTargetRevision {
    pub fn accepts(&self, current: Option<u64>) -> bool {
        current == Some(self.0)
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[type_path = "vmux_ecs"]
pub struct OperationError(String);

impl OperationError {
    pub fn new(value: impl Into<String>) -> Result<Self, String> {
        let value = value.into();
        if value.trim().is_empty() {
            return Err("operation error must not be empty".to_string());
        }
        Ok(Self(value))
    }

    pub fn message(&self) -> &str {
        &self.0
    }

    pub(super) fn from_message(error: &str, fallback: &str) -> Self {
        let message = if error.trim().is_empty() {
            fallback
        } else {
            error
        };
        Self(message.to_string())
    }
}

#[derive(Component)]
pub struct OperationRetained;

pub(super) struct TimeoutDeadline;

pub(super) struct RetryDeadline;
