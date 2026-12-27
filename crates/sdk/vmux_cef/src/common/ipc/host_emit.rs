use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Entity, EntityEvent, NonSend, On};
use bevy_reflect::{Reflect, ReflectDeserialize, ReflectSerialize};
use serde::{Deserialize, Serialize};

use crate::core::prelude::{Browsers, emit_event_raw_json};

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

pub(super) struct HostEmitPlugin;

impl Plugin for HostEmitPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<HostEmitEvent>().add_observer(host_emit);
    }
}

fn host_emit(trigger: On<HostEmitEvent>, browsers: NonSend<Browsers>) {
    emit_event_raw_json(
        &browsers,
        &trigger.webview,
        trigger.id.clone(),
        &trigger.payload,
    );
}
