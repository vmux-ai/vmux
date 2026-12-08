use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;
use uuid::Uuid;
use vmux_api::control::ControlHello;
use vmux_ecs::{JobWake, Operation};
use vmux_feature::http::Endpoint;
use vmux_feature::{InstallationScope, ReleaseProvider};
use vmux_job::{JobOwner, JobOwnerOps, JobRequest, JobResult};

use super::{
    Binding, Channel, Connected, ControlDeliveryTarget, Current, Delivery, HelloPending, Nonce,
    Pending, ReadyChannels, RetryAt, SessionApplySet, SessionSubmitSet,
};
use crate::driver::control_delivery::{Connect, Hello};

pub(super) struct SessionPlugin;

impl bevy_app::Plugin for SessionPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (retire, prepare, connect).chain().in_set(SessionSubmitSet),
        )
        .add_systems(Update, (connected, ready).chain().in_set(SessionApplySet));
    }
}

fn retire(
    channels: Query<(Entity, &Binding), With<Channel>>,
    current: Current,
    mut commands: Commands,
) {
    for (entity, binding) in &channels {
        if !current.valid(binding) {
            commands.entity(entity).despawn();
        }
    }
}

fn prepare(
    target: Option<Res<ControlDeliveryTarget>>,
    providers: Query<(Entity, &Name, &Endpoint), With<ReleaseProvider>>,
    scopes: Query<&vmux_feature::flag::Context, With<InstallationScope>>,
    channels: Query<&Binding, With<Channel>>,
    mut commands: Commands,
) {
    let Some(target) = target else {
        return;
    };
    let Ok(context) = scopes.single() else {
        return;
    };
    if vmux_feature::flag::ContextOps(context).validate().is_err() {
        return;
    }
    let Ok(installation) = Uuid::parse_str(&context.subject.key) else {
        return;
    };
    for (provider, name, endpoint) in &providers {
        if channels.iter().any(|binding| binding.provider == provider) {
            continue;
        }
        let binding = Binding {
            provider,
            installation,
            environment: name.as_str().into(),
            endpoint: endpoint.clone(),
        };
        let entity = commands
            .spawn((
                Name::new("Control service delivery"),
                Channel,
                binding,
                Delivery::default(),
                ChildOf(provider),
            ))
            .id();
        let input = Connect {
            socket: target.socket.clone(),
            requirement: target.requirement.clone(),
            uid: target.uid,
            timeout: Duration::from_secs(3),
        };
        let operation = commands
            .spawn((
                Operation::bundle("control.connect").expect("Control connect kind"),
                ChildOf(entity),
                input.clone(),
                JobRequest(input),
            ))
            .id();
        commands.entity(entity).insert(Pending(operation));
    }
}

fn connect(
    mut channels: ReadyChannels,
    current: Current,
    target: Option<Res<ControlDeliveryTarget>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Some(target) = target else { return };
    for (entity, binding, _, connected, nonce, retry) in &mut channels {
        if !current.valid(binding) || connected.is_some() && nonce.is_some() {
            continue;
        }
        if let Some(mut retry) = retry {
            let ready = wake.as_deref().is_some_and(|wake| {
                let mut context = Context::from_waker(&wake.0);
                matches!(
                    Pin::new(&mut retry.timer).poll(&mut context),
                    Poll::Ready(_)
                )
            });
            if !ready {
                continue;
            }
        }
        let input = Connect {
            socket: target.socket.clone(),
            requirement: target.requirement.clone(),
            uid: target.uid,
            timeout: Duration::from_secs(3),
        };
        let operation = commands
            .spawn((
                Operation::bundle("control.connect").expect("Control connect kind"),
                ChildOf(entity),
                input.clone(),
                JobRequest(input),
            ))
            .id();
        commands
            .entity(entity)
            .remove::<RetryAt>()
            .insert(Pending(operation));
    }
}

fn connected(
    mut results: Query<(
        Entity,
        &ChildOf,
        &JobOwner<Connect>,
        &mut JobResult<Connect>,
    )>,
    bindings: Query<(&Binding, &Pending), With<Channel>>,
    current: Current,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, parent, accepted, mut result) in &mut results {
        let value = std::mem::replace(&mut result.0, Err("Control connect result consumed".into()));
        commands.entity(entity).despawn();
        let Ok((binding, pending)) = bindings.get(parent.parent()) else {
            continue;
        };
        if pending.0 != entity
            || !JobOwnerOps(accepted).accepts(Some(parent))
            || !current.valid(binding)
        {
            continue;
        }
        let connection = match value {
            Ok(Ok(connection)) => connection,
            _ => {
                commands
                    .entity(parent.parent())
                    .remove::<Pending>()
                    .insert(RetryAt::new(Duration::from_secs(3)));
                vmux_ecs::JobWakeOps::wake_if(wake.as_deref());
                continue;
            }
        };
        let operation_id = Uuid::new_v4();
        let input = Hello {
            connection: connection.clone(),
            request: ControlHello {
                operation_id,
                version: 1,
                installation: binding.installation,
                environment: binding.environment.clone(),
            },
            timeout: Duration::from_secs(3),
        };
        let operation = commands
            .spawn((
                Operation::bundle("control.hello").expect("Control hello kind"),
                ChildOf(parent.parent()),
                input.clone(),
                JobRequest(input),
            ))
            .id();
        commands.entity(parent.parent()).insert((
            Connected(connection),
            HelloPending {
                operation: operation_id,
            },
            Pending(operation),
        ));
    }
}

fn ready(
    mut results: Query<(Entity, &ChildOf, &JobOwner<Hello>, &mut JobResult<Hello>)>,
    bindings: Query<(&Binding, &HelloPending, &Pending), With<Channel>>,
    current: Current,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, parent, accepted, mut result) in &mut results {
        let value = std::mem::replace(&mut result.0, Err("Control hello result consumed".into()));
        commands.entity(entity).despawn();
        let Ok((binding, pending, active)) = bindings.get(parent.parent()) else {
            continue;
        };
        if active.0 != entity
            || !JobOwnerOps(accepted).accepts(Some(parent))
            || !current.valid(binding)
        {
            continue;
        }
        let nonce = match value {
            Ok(Ok(reply))
                if reply.operation_id == pending.operation
                    && reply.version == 1
                    && reply.refusal.is_none() =>
            {
                reply.nonce
            }
            _ => None,
        };
        let Some(nonce) = nonce else {
            commands
                .entity(parent.parent())
                .remove::<(Pending, Connected, HelloPending)>()
                .insert(RetryAt::new(Duration::from_secs(5)));
            vmux_ecs::JobWakeOps::wake_if(wake.as_deref());
            continue;
        };
        commands
            .entity(parent.parent())
            .remove::<(Pending, HelloPending, RetryAt)>()
            .insert(Nonce(nonce));
        vmux_ecs::JobWakeOps::wake_if(wake.as_deref());
    }
}
