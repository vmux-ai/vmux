use bevy_ecs::prelude::{Entity, EntityEvent};
use bevy_reflect::{Reflect, ReflectDeserialize, ReflectSerialize};
use serde::{Deserialize, Serialize};

#[derive(Reflect, Debug, Clone, Serialize, Deserialize, EntityEvent)]
#[reflect(Serialize, Deserialize)]
pub struct HostEmitEvent {
    #[event_target]
    pub webview: Entity,
    pub id: String,
    pub payload: String,
}
