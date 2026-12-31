use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;
use vmux_transport::ServiceUnavailable;

use super::super::client::ServiceRunning;
use super::super::registry::{Backend, RequiresRegistrationFn};
use super::super::retry::ServiceConnectRetry;
use super::{
    DetachedServiceLaunch, Lifetime, PendingServiceRequests, ServiceLaunchCompleted,
    ServiceRegistration, ServiceUpdatePhase, ServiceWakeCallback,
};
use crate::DaemonBinary;
use crate::platform::{DetachedServiceChild, DetachedSpawnPrepared, ServiceRegistered};

pub(super) struct LaunchPlugin;

impl Plugin for LaunchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Startup,
            (start, ApplyDeferred, register, spawn_detached).chain(),
        )
        .add_systems(
            Update,
            (ApplyDeferred, register, spawn_detached)
                .chain()
                .in_set(ServiceUpdatePhase::Launch),
        );
    }
}

fn start(mut commands: Commands, wake: Option<Res<JobWake>>) {
    let wake = wake.map(|wake| wake.0.clone());
    let mut service = commands.spawn((
        Name::new("vmux service"),
        ServiceConnectRetry::default(),
        ServiceWakeCallback(wake),
        PendingServiceRequests::default(),
    ));
    if ServiceRunning::from(()).0 {
        tracing::info!("service already running");
        if let Ok(binary) = DaemonBinary::try_from(()) {
            service.insert(binary);
        }
        return;
    }
    let binary = match DaemonBinary::try_from(()) {
        Ok(binary) => binary,
        Err(error) => {
            tracing::error!(%error, "could not locate vmux_service binary");
            service.insert(ServiceUnavailable(error.to_string()));
            return;
        }
    };
    let backend = Backend::from(&binary);
    if RequiresRegistrationFn::from(&backend)(crate::ServicePaths::build_profile()) {
        service.insert((binary, ServiceRegistration(backend)));
    } else {
        service.insert((binary, DetachedServiceLaunch));
    }
}

fn register(
    registrations: Populated<(Entity, &DaemonBinary, &ServiceRegistration)>,
    mut commands: Commands,
    If(mut lifetime): If<Single<&mut Lifetime>>,
) {
    for (entity, binary, registration) in &registrations {
        let result = ServiceRegistered::try_from((&registration.0, binary)).map(|_| ());
        let mut service = commands.entity(entity);
        service.remove::<ServiceRegistration>();
        match result {
            Ok(()) => {
                lifetime.launched = true;
                service.insert(ServiceLaunchCompleted);
            }
            Err(error) => {
                tracing::error!(?error, "service registration failed");
                service.insert(ServiceUnavailable(format!(
                    "service registration failed: {error:?}"
                )));
            }
        }
    }
}

fn spawn_detached(
    launches: Populated<(Entity, &DaemonBinary), With<DetachedServiceLaunch>>,
    mut commands: Commands,
    If(mut lifetime): If<Single<&mut Lifetime>>,
) {
    for (entity, binary) in &launches {
        let _ = DetachedSpawnPrepared::from(binary);
        let result = DetachedServiceChild::try_from(binary.0.as_path()).map(|child| child.0);
        let mut service = commands.entity(entity);
        service.remove::<DetachedServiceLaunch>();
        match result {
            Ok(child) => {
                lifetime.child = Some(child);
                lifetime.launched = true;
                service.insert(ServiceLaunchCompleted);
            }
            Err(error) => {
                tracing::error!(%error, "failed to spawn vmux_service");
                service.insert(ServiceUnavailable(format!(
                    "failed to spawn vmux_service: {error}"
                )));
            }
        }
    }
}
