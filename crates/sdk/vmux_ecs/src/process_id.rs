#[cfg(all(host, feature = "headless-host"))]
use bevy_ecs::prelude::Entity;
pub use vmux_channel::wire::process_id::*;

#[cfg(all(host, feature = "headless-host"))]
#[derive(bevy_ecs::prelude::EntityEvent, Clone, Copy, Debug)]
pub struct ProcessPresentationRequest {
    #[event_target]
    pub owner: Entity,
    pub process_id: ProcessId,
}
