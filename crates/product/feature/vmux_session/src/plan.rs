use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use bevy_reflect::{Reflect, ReflectDeserialize, ReflectSerialize};
use moonshine_save::prelude::Save;
use serde::{Deserialize, Serialize};
use vmux_api::session::{
    PlanEntryUpdate, PlanItemPriority, PlanItemStatus, PlanSummary, SessionId,
};
use vmux_ecs::store::StoreAppExt;
use vmux_ecs::{CreatedAt, Order, UpdatedAt};

use crate::{Document, DocumentKind};

pub use projection::{PlanChanges, PlanProjection};

mod apply;
mod projection;
#[cfg(test)]
mod tests;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PlanSet;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct Plan;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct PlanId(pub String);

#[derive(
    Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize,
)]
#[reflect(Component, Serialize, Deserialize)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct PlanRevision(pub u64);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct PlanSource {
    pub provider: String,
    pub conversation_id: String,
    pub agent_scope: String,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct PlanItem;

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize)]
#[require(Save)]
#[type_path = "vmux_session"]
pub struct PlanItemId(pub String);

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(Component, Serialize, Deserialize)]
#[require(Save)]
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

pub struct PlanPlugin;

impl Plugin for PlanPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PlanUpdateReceived>()
            .add_message::<PlanCommitted>()
            .register_stored::<Plan>()
            .register_stored::<PlanId>()
            .register_stored::<PlanRevision>()
            .register_stored::<PlanSource>()
            .register_stored::<PlanItem>()
            .register_stored::<PlanItemId>()
            .register_stored::<PlanItemStatus>()
            .register_stored::<PlanItemPriority>()
            .register_stored::<PlanSourceItemId>()
            .register_stored::<Document>()
            .register_stored::<DocumentKind>()
            .register_stored::<CreatedAt>()
            .register_stored::<UpdatedAt>()
            .register_stored::<Order>()
            .add_systems(
                Update,
                (apply::reset_runtime_bindings, ApplyDeferred, apply::apply).chain(),
            )
            .add_systems(
                PostUpdate,
                projection::derive
                    .in_set(PlanSet)
                    .after(crate::model::CanonicalizeSet),
            );
    }
}
