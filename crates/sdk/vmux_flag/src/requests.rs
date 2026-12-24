use bevy_ecs::prelude::*;

use crate::model::{FlagDefinition, FlagError, FlagKey, FlagSource, FlagValue};
use crate::rules::FlagCloudSnapshot;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RegisterFlagRequest {
    pub definition: FlagDefinition,
}

impl From<FlagDefinition> for RegisterFlagRequest {
    fn from(definition: FlagDefinition) -> Self {
        Self { definition }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SetLocalFlagOverrideRequest {
    pub key: FlagKey,
    pub value: FlagValue,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ClearLocalFlagOverrideRequest {
    pub key: FlagKey,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ApplyFlagSnapshotRequest {
    pub snapshot: FlagCloudSnapshot,
}

impl From<FlagCloudSnapshot> for ApplyFlagSnapshotRequest {
    fn from(snapshot: FlagCloudSnapshot) -> Self {
        Self { snapshot }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RecordFlagExposureRequest {
    pub key: FlagKey,
}

#[derive(Message, Event, Clone, Debug, PartialEq, Eq)]
pub struct FlagChanged {
    pub key: FlagKey,
    pub previous: FlagValue,
    pub current: FlagValue,
    pub source: FlagSource,
}

#[derive(Message, Event, Clone, Debug, PartialEq, Eq)]
pub struct FlagExposure {
    pub key: FlagKey,
    pub variant: Option<String>,
    pub source: FlagSource,
}

#[derive(Message, Event, Clone, Debug, PartialEq, Eq)]
pub struct FlagOverrideFailed {
    pub error: FlagError,
}
