use bevy_ecs::prelude::*;

use crate::model::{FlagError, Key, Source, Spec, Value};
use crate::rules::CloudSnapshot;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RegisterFlagRequest {
    pub definition: Spec,
}

impl From<Spec> for RegisterFlagRequest {
    fn from(definition: Spec) -> Self {
        Self { definition }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SetLocalFlagOverrideRequest {
    pub key: Key,
    pub value: Value,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ClearLocalFlagOverrideRequest {
    pub key: Key,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ApplyFlagSnapshotRequest {
    pub snapshot: CloudSnapshot,
}

impl From<CloudSnapshot> for ApplyFlagSnapshotRequest {
    fn from(snapshot: CloudSnapshot) -> Self {
        Self { snapshot }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RecordFlagExposureRequest {
    pub key: Key,
}

#[derive(Message, Event, Clone, Debug, PartialEq, Eq)]
pub struct ValueChanged {
    pub key: Key,
    pub previous: Value,
    pub current: Value,
    pub source: Source,
}

#[derive(Message, Event, Clone, Debug, PartialEq, Eq)]
pub struct Exposure {
    pub key: Key,
    pub variant: Option<String>,
    pub source: Source,
}

#[derive(Message, Event, Clone, Debug, PartialEq, Eq)]
pub struct OverrideFailed {
    pub error: FlagError,
}
