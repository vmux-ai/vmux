use bevy_ecs::prelude::*;
use bevy_reflect::{Reflect, ReflectDeserialize, ReflectSerialize};
use serde::{Deserialize, Serialize};
use vmux_api::session::{PlanEntryUpdate, SessionId};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlanSet;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[cfg_attr(feature = "store", require(crate::store::Save))]
#[type_path = "vmux_session"]
pub struct Plan;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize)]
#[cfg_attr(feature = "store", require(crate::store::Save))]
#[type_path = "vmux_session"]
pub struct PlanId(pub String);

#[derive(
    Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize,
)]
#[reflect(Component, Serialize, Deserialize)]
#[cfg_attr(feature = "store", require(crate::store::Save))]
#[type_path = "vmux_session"]
pub struct PlanRevision(pub u64);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize)]
#[cfg_attr(feature = "store", require(crate::store::Save))]
#[type_path = "vmux_session"]
pub struct PlanSource {
    pub provider: String,
    pub conversation_id: String,
    pub agent_scope: String,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[cfg_attr(feature = "store", require(crate::store::Save))]
#[type_path = "vmux_session"]
pub struct PlanItem;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize)]
#[cfg_attr(feature = "store", require(crate::store::Save))]
#[type_path = "vmux_session"]
pub struct PlanItemId(pub String);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize)]
#[cfg_attr(feature = "store", require(crate::store::Save))]
#[type_path = "vmux_session"]
pub struct PlanSourceItemId(pub String);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlanRuntimeBinding {
    pub generation: u64,
}

#[derive(Message, Event, Clone, Debug, PartialEq, Eq)]
pub struct PlanUpdateReceived {
    pub session: SessionId,
    pub generation: u64,
    pub source: PlanSource,
    pub entries: Vec<PlanEntryUpdate>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PlanCommitted {
    pub session: SessionId,
    pub revision: u64,
    pub cleared: bool,
}
