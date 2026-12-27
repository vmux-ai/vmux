use std::sync::atomic::Ordering;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_transport::{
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
            ServiceDriver::new(self.prefer_daemon).expect("service bridge must initialize");
        app.insert_resource(ServiceBridge(driver))
            .add_message::<ServiceRequest>()
            .add_message::<ServiceInbound>()
            .configure_sets(
                Last,
                vmux_store::AutoSaveSet::Flush.before(vmux_transport::ShutdownSet),
            )
            .add_systems(Startup, connect)
            .add_systems(Update, ingress.in_set(ServiceMessageIngressSet))
            .add_systems(Last, egress);
    }
}

#[derive(Resource)]
struct ServiceBridge(ServiceDriver);

fn connect(bridge: Res<ServiceBridge>, mut commands: Commands) {
    let mut entity = commands.spawn((Name::new("TUI service bridge"), ServiceConnected));
    if bridge.0.is_daemon {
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
        bridge.0.msg_tx.bind_waker(wake.0.clone());
    }
    let mut disconnected = bridge.0.disconnected.load(Ordering::Acquire);
    while let Some(event) = bridge.0.msg_rx.try_recv() {
        match event {
            Some(message) => {
                inbound.write(ServiceInbound(message));
            }
            None => {
                disconnected = true;
            }
        }
    }
    if disconnected {
        bridge.0.disconnected.store(true, Ordering::Release);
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
        if let Ok(tx) = bridge.0.cmd_tx.lock()
            && tx
                .as_ref()
                .is_none_or(|sender| sender.send(request.0.clone()).is_err())
        {
            bridge.0.disconnected.store(true, Ordering::Release);
            let _ = bridge.0.msg_tx.send(None);
        }
    }
}
