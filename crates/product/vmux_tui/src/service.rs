use bevy::prelude::*;
use vmux_ecs::JobWake;
use vmux_ecs::service::{
    ServiceConnected, ServiceInbound, ServiceMessageIngressSet, ServicePersistent, ServiceRequest,
    ServiceUnavailable,
};

use bridge::ServiceDriver;

pub(crate) mod bridge;
mod embedded;

pub struct ServiceBridgePlugin {
    pub prefer_daemon: bool,
}

impl Default for ServiceBridgePlugin {
    fn default() -> Self {
        Self {
            prefer_daemon: true,
        }
    }
}

impl Plugin for ServiceBridgePlugin {
    fn build(&self, app: &mut App) {
        let driver =
            ServiceDriver::connect(self.prefer_daemon).expect("service bridge must initialize");
        app.insert_resource(ServiceBridge(driver))
            .add_message::<ServiceRequest>()
            .add_message::<ServiceInbound>()
            .add_systems(Startup, connect)
            .add_systems(Update, ingress.in_set(ServiceMessageIngressSet))
            .add_systems(Last, egress);
    }
}

#[derive(Resource)]
struct ServiceBridge(ServiceDriver);

fn connect(bridge: Res<ServiceBridge>, mut commands: Commands) {
    let mut entity = commands.spawn((Name::new("TUI service bridge"), ServiceConnected));
    if bridge.0.is_daemon() {
        entity.insert(ServicePersistent);
    }
}

fn ingress(
    bridge: Res<ServiceBridge>,
    wake: Option<Res<JobWake>>,
    connected: Query<Entity, With<ServiceConnected>>,
    mut inbound: MessageWriter<ServiceInbound>,
    mut commands: Commands,
) {
    if let Some(wake) = wake.as_ref()
        && wake.is_changed()
    {
        bridge.0.set_waker(wake.0.clone());
    }
    let (messages, disconnected) = bridge.0.drain();
    for message in messages {
        inbound.write(ServiceInbound(message));
    }
    if disconnected {
        for entity in &connected {
            commands
                .entity(entity)
                .remove::<ServiceConnected>()
                .insert(ServiceUnavailable("vmux service disconnected".into()));
        }
    }
}

fn egress(bridge: Res<ServiceBridge>, mut requests: MessageReader<ServiceRequest>) {
    for request in requests.read() {
        bridge.0.send(request.0.clone());
    }
}
