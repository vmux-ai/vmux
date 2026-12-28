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

impl HostEmitEvent {
    pub fn new(webview: Entity, id: impl Into<String>, payload: &impl Serialize) -> Self {
        Self {
            webview,
            id: id.into(),
            payload: serde_json::to_string(payload).unwrap_or_default(),
        }
    }
}
