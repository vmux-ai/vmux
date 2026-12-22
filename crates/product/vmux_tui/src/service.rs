use std::sync::atomic::Ordering;

use bevy::prelude::*;
use tokio::sync::mpsc as tokio_mpsc;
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
            ServiceDriver::new(self.prefer_daemon).expect("service bridge must initialize");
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
        bridge.0.waker.set(wake.0.clone());
    }
    let mut disconnected = bridge.0.disconnected.load(Ordering::Acquire);
    if let Ok(mut rx) = bridge.0.msg_rx.lock() {
        loop {
            match rx.try_recv() {
                Ok(message) => {
                    inbound.write(ServiceInbound(message));
                }
                Err(tokio_mpsc::error::TryRecvError::Empty) => break,
                Err(tokio_mpsc::error::TryRecvError::Disconnected) => {
                    disconnected = true;
                    break;
                }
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
            bridge.0.waker.wake();
        }
    }
}
