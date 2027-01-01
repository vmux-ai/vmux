use std::thread;
use std::time::Duration;

use bevy_app::{App, Last, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_time::{Real, Time, Timer, TimerMode};
use tokio::sync::oneshot::{self, error::TryRecvError};
use vmux_ecs::JobWake;
use vmux_ecs::time::{Clock, Deadline};
use vmux_transport::{
    ServiceConnected, ServiceInbound, ServiceMessageIngressSet, ServicePersistent, ServiceRequest,
    ServiceUnavailable, ShutdownSet,
};

use super::super::client::{ConnectedServiceHandle, ServiceClient, ServiceDrain, ServiceRunning};
use super::super::registry::{Backend, RequiresRegistrationFn};
use super::super::retry::ServiceConnectRetry;
use super::{
    ConnectRetryWake, DetachedServiceLaunch, Lifetime, PendingServiceRequests, ServiceConnectTask,
    ServiceDisconnected, ServiceRegistration, ServiceUpdatePhase, ServiceWakeCallback,
};
use crate::DaemonBinary;

pub(super) struct ConnectPlugin;

impl Plugin for ConnectPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                receive_messages.in_set(ServiceMessageIngressSet),
                reconnect_disconnected,
                finish_connection,
                start_connection,
            )
                .chain()
                .in_set(ServiceUpdatePhase::Connect),
        )
        .add_systems(
            Last,
            (queue_requests, send_requests).chain().before(ShutdownSet),
        );
    }
}

fn start_connection(
    mut runtimes: Populated<
        (
            Entity,
            &mut ServiceConnectRetry,
            &ServiceWakeCallback,
            Option<&DaemonBinary>,
            Has<Deadline<ConnectRetryWake>>,
        ),
        (
            Without<ServiceClient>,
            Without<ServiceConnectTask>,
            Without<ServiceRegistration>,
            Without<DetachedServiceLaunch>,
        ),
    >,
    real_time: Option<Res<Time<Real>>>,
    virtual_time: Option<Res<Time>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
    mut lifetimes: Query<&mut Lifetime>,
) {
    let mut lifetime = lifetimes.single_mut().ok();
    let delta = real_time.map_or_else(
        || virtual_time.map_or(Duration::ZERO, |time| time.delta()),
        |time| time.delta(),
    );
    for (entity, mut retry, wake, binary, has_deadline) in &mut runtimes {
        retry.timer.tick(delta);
        if !retry.timer.just_finished() {
            if !has_deadline && let Some(clock) = clock.as_deref() {
                let remaining = retry.timer.remaining();
                if !remaining.is_zero() {
                    commands
                        .entity(entity)
                        .insert(Deadline::<ConnectRetryWake>::from((clock, remaining)));
                }
            }
            continue;
        }
        if let Some(lt) = lifetime.as_deref_mut()
            && lt
                .child
                .as_mut()
                .is_some_and(|c| c.try_wait().ok().flatten().is_some())
        {
            lt.child = None;
        }
        if crate::ServicePaths::current().socket().exists() {
            let (sender, receiver) = oneshot::channel();
            let wake = wake.0.clone();
            if thread::Builder::new()
                .name("service-connect-worker".into())
                .spawn(move || {
                    let _ = sender.send(ConnectedServiceHandle::from(wake.clone()).0);
                    if let Some(wake) = &wake {
                        wake.wake_by_ref();
                    }
                })
                .is_ok()
            {
                commands
                    .entity(entity)
                    .remove::<Deadline<ConnectRetryWake>>()
                    .insert(ServiceConnectTask(receiver));
                continue;
            }
        } else if let (Some(binary), Some(lifetime)) = (binary, lifetime.as_deref_mut())
            && lifetime.child.is_none()
            && !ServiceRunning::from(()).0
        {
            let backend = Backend::from(binary);
            let reg = RequiresRegistrationFn::from(&backend)(crate::ServicePaths::build_profile());
            if !(reg && lifetime.launched) {
                lifetime.child = None;
                let mut svc = commands.entity(entity);
                if reg {
                    svc.insert(ServiceRegistration(backend));
                } else {
                    svc.insert(DetachedServiceLaunch);
                }
            }
        }
        retry.remaining_attempts = retry.remaining_attempts.saturating_sub(1);
        let unavailable =
            (retry.remaining_attempts == 0 && !retry.reported_unavailable).then(|| {
                retry.reported_unavailable = true;
                "vmux service unavailable — run `vmux service logs` for details."
            });
        retry.next_delay_ms = (retry.next_delay_ms * 2).min(1600);
        let delay = Duration::from_millis(retry.next_delay_ms);
        retry.timer = Timer::new(delay, TimerMode::Once);
        if let Some(clock) = clock.as_deref() {
            commands
                .entity(entity)
                .insert(Deadline::<ConnectRetryWake>::from((clock, delay)));
        }
        if let Some(message) = unavailable {
            tracing::error!(message);
            commands
                .entity(entity)
                .insert(ServiceUnavailable(message.to_string()));
        }
    }
}

fn finish_connection(
    mut tasks: Populated<(Entity, &mut ServiceConnectRetry, &mut ServiceConnectTask)>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    for (entity, mut retry, mut task) in &mut tasks {
        match task.0.try_recv() {
            Ok(Some(handle)) => {
                commands
                    .entity(entity)
                    .remove::<(
                        ServiceConnectTask,
                        ServiceConnectRetry,
                        Deadline<ConnectRetryWake>,
                        ServiceUnavailable,
                    )>()
                    .insert((ServiceClient(handle), ServiceConnected, ServicePersistent));
            }
            Err(TryRecvError::Empty) => {}
            Ok(None) | Err(TryRecvError::Closed) => {
                commands.entity(entity).remove::<ServiceConnectTask>();
                retry.remaining_attempts = retry.remaining_attempts.saturating_sub(1);
                let unavailable = (retry.remaining_attempts == 0 && !retry.reported_unavailable)
                    .then(|| {
                        retry.reported_unavailable = true;
                        "vmux service unavailable — run `vmux service logs` for details."
                    });
                retry.next_delay_ms = (retry.next_delay_ms * 2).min(1600);
                let delay = Duration::from_millis(retry.next_delay_ms);
                retry.timer = Timer::new(delay, TimerMode::Once);
                if let Some(clock) = clock.as_deref() {
                    commands
                        .entity(entity)
                        .insert(Deadline::<ConnectRetryWake>::from((clock, delay)));
                }
                if let Some(message) = unavailable {
                    tracing::error!(message);
                    commands
                        .entity(entity)
                        .insert(ServiceUnavailable(message.to_string()));
                }
            }
        }
    }
}

fn queue_requests(
    mut requests: PopulatedMessageReader<ServiceRequest>,
    mut runtimes: Query<&mut PendingServiceRequests>,
) {
    let Ok(mut pending) = runtimes.single_mut() else {
        requests.clear();
        return;
    };
    for request in requests.read() {
        pending.0.push_back(request.0.clone());
    }
}

fn send_requests(
    If(runtime): If<
        Single<(Entity, &ServiceClient, &mut PendingServiceRequests), Without<ServiceDisconnected>>,
    >,
    mut commands: Commands,
) {
    let (entity, client, mut pending) = runtime.into_inner();
    while let Some(message) = pending.0.front().cloned() {
        if client.0.cmd_tx.send(message).is_err() {
            commands.entity(entity).insert(ServiceDisconnected);
            return;
        }
        pending.0.pop_front();
    }
}

fn receive_messages(
    If(client): If<
        Single<(Entity, &ServiceClient, &ServiceWakeCallback), Without<ServiceDisconnected>>,
    >,
    mut inbound: MessageWriter<ServiceInbound>,
    mut commands: Commands,
) {
    let (entity, client, wake) = *client;
    let drained = ServiceDrain::from(&client.0);
    for message in drained.messages {
        inbound.write(ServiceInbound(message));
    }
    if drained.disconnected {
        commands.entity(entity).insert(ServiceDisconnected);
    }
    if drained.capped
        && let Some(wake) = &wake.0
    {
        wake.wake_by_ref();
    }
}

fn reconnect_disconnected(
    disconnected: Populated<Entity, Added<ServiceDisconnected>>,
    job_wake: Option<Res<JobWake>>,
    mut lifetimes: Query<&mut Lifetime>,
    mut commands: Commands,
) {
    let mut lifetime = lifetimes.single_mut().ok();
    for entity in &disconnected {
        if let Some(lifetime) = lifetime.as_deref_mut() {
            lifetime.launched = false;
        }
        commands
            .entity(entity)
            .remove::<ServiceClient>()
            .remove::<ServiceConnected>()
            .remove::<ServiceUnavailable>()
            .remove::<ServiceDisconnected>()
            .insert(ServiceConnectRetry::default());
        if let Some(wake) = job_wake.as_deref() {
            wake.0.wake_by_ref();
        }
    }
}
