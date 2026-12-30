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
        let driver = ServiceDriver::try_from(self.prefer_daemon);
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
struct ServiceBridge(Result<ServiceDriver, String>);

fn connect(bridge: Res<ServiceBridge>, mut commands: Commands) {
    match &bridge.0 {
        Ok(driver) => {
            let mut entity = commands.spawn((Name::new("TUI service bridge"), ServiceConnected));
            if driver.is_daemon {
                entity.insert(ServicePersistent);
            }
        }
        Err(error) => {
            commands.spawn((
                Name::new("TUI service bridge"),
                ServiceUnavailable(error.clone()),
            ));
        }
    }
}

fn ingress(
    bridge: Res<ServiceBridge>,
    wake: Option<Res<JobWake>>,
    connected: Query<Entity, With<ServiceConnected>>,
    mut inbound: MessageWriter<ServiceInbound>,
    mut commands: Commands,
) {
    let Ok(driver) = &bridge.0 else {
        return;
    };
    if let Some(wake) = wake.as_ref()
        && wake.is_changed()
    {
        driver.msg_tx.bind_waker(wake.0.clone());
    }
    let mut disconnected = driver.disconnected.load(Ordering::Acquire);
    while let Some(event) = driver.msg_rx.try_recv() {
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
        driver.disconnected.store(true, Ordering::Release);
        for entity in &connected {
            commands
                .entity(entity)
                .remove::<ServiceConnected>()
                .insert(ServiceUnavailable("vmux service disconnected".into()));
        }
    }
}

fn egress(bridge: Res<ServiceBridge>, mut requests: MessageReader<ServiceRequest>) {
    let Ok(driver) = &bridge.0 else {
        return;
    };
    for request in requests.read() {
        if let Ok(tx) = driver.cmd_tx.lock()
            && tx
                .as_ref()
                .is_none_or(|sender| sender.send(request.0.clone()).is_err())
        {
            driver.disconnected.store(true, Ordering::Release);
            let _ = driver.msg_tx.send(None);
        }
    }
}
