use std::sync::Arc;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::service::{Protocols, Register};
use vmux_transport::service::{ServiceProtocolDriver, ServiceProtocolHandle};

pub use connection::ProcessService;

use crate::ProcessRuntimeHandle;

mod connection;
mod dispatch;
mod streams;

pub struct ProcessServicePlugin;

impl Plugin for ProcessServicePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, register.in_set(Register));
    }
}

#[derive(Component)]
struct Registered;

fn register(
    mut servers: Query<(Entity, &ProcessRuntimeHandle, &mut Protocols), Without<Registered>>,
    mut commands: Commands,
) {
    for (entity, processes, mut protocols) in &mut servers {
        protocols.0.push(ServiceProtocolHandle(
            Arc::new(ProcessService::new(processes.0.clone())) as Arc<dyn ServiceProtocolDriver>,
        ));
        commands.entity(entity).insert(Registered);
    }
}
