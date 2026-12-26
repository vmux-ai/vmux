use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use std::time::Duration;
use uuid::Uuid;
use vmux_api::control::ControlHello;
use vmux_ecs::{JobWake, OperationBundle, TaskPoll};
use vmux_flag::http::Endpoint;
use vmux_flag::{InstallationScope, ReleaseProvider};
use vmux_job::BlockingTaskFailed;

use super::jobs::{Connect, ConnectOutcome, Hello, HelloOutcome};
use super::{
    Binding, Channel, Connected, ControlDeliveryTarget, Current, Delivery, HelloPending, Nonce,
    OwnerChannel, Pending, RetryAt, SessionApplySet, SessionSubmitSet,
};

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
    targets: Query<&ControlDeliveryTarget>,
    providers: Query<(Entity, &Name, &Endpoint), With<ReleaseProvider>>,
    scopes: Query<&vmux_flag::flag::Context, With<InstallationScope>>,
    channels: Query<&Binding, With<Channel>>,
    mut commands: Commands,
) {
    let Some(target) = targets.iter().next() else {
        return;
    };
    let Ok(context) = scopes.single() else {
        return;
    };
    if vmux_flag::flag::ValidContext::try_from(context).is_err() {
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
                OperationBundle::try_new("control.connect").expect("Control connect kind"),
                ChildOf(entity),
                OwnerChannel(entity),
                input,
            ))
            .id();
        commands.entity(entity).insert(Pending(operation));
    }
}

fn connect(
    mut channels: Query<
        (
            Entity,
            &Binding,
            &mut Delivery,
            Option<&Connected>,
            Option<&Nonce>,
            Option<&mut RetryAt>,
        ),
        (With<Channel>, Without<Pending>),
    >,
    current: Current,
    targets: Query<&ControlDeliveryTarget>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Some(target) = targets.iter().next() else {
        return;
    };
    for (entity, binding, _, connected, nonce, retry) in &mut channels {
        if !current.valid(binding) || connected.is_some() && nonce.is_some() {
            continue;
        }
        if let Some(mut retry) = retry
            && TaskPoll(wake.as_deref()).poll(&mut retry.timer).is_none()
        {
            continue;
        }
        let input = Connect {
            socket: target.socket.clone(),
            requirement: target.requirement.clone(),
            uid: target.uid,
            timeout: Duration::from_secs(3),
        };
        let operation = commands
            .spawn((
                OperationBundle::try_new("control.connect").expect("Control connect kind"),
                ChildOf(entity),
                OwnerChannel(entity),
                input,
            ))
            .id();
        commands
            .entity(entity)
            .remove::<RetryAt>()
            .insert(Pending(operation));
    }
}

fn connected(
    mut results: Query<
        (
            Entity,
            &ChildOf,
            &OwnerChannel,
            Option<&mut ConnectOutcome>,
            Option<&BlockingTaskFailed<ConnectOutcome>>,
        ),
        Or<(
            With<ConnectOutcome>,
            With<BlockingTaskFailed<ConnectOutcome>>,
        )>,
    >,
    bindings: Query<(&Binding, &Pending), With<Channel>>,
    current: Current,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, parent, owner, outcome, failed) in &mut results {
        let value = match (outcome, failed) {
            (Some(mut outcome), _) => std::mem::replace(
                &mut outcome.0,
                Err("Control connect result consumed".into()),
            ),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        commands.entity(entity).despawn();
        let Ok((binding, pending)) = bindings.get(parent.parent()) else {
            continue;
        };
        if pending.0 != entity || owner.0 != parent.parent() || !current.valid(binding) {
            continue;
        }
        let connection = match value {
            Ok(connection) => connection,
            Err(_) => {
                commands
                    .entity(parent.parent())
                    .remove::<Pending>()
                    .insert(RetryAt::new(Duration::from_secs(3)));
                if let Some(wake) = wake.as_deref() {
                    wake.0.wake_by_ref();
                }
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
                OperationBundle::try_new("control.hello").expect("Control hello kind"),
                ChildOf(parent.parent()),
                OwnerChannel(parent.parent()),
                input,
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
    mut results: Query<
        (
            Entity,
            &ChildOf,
            &OwnerChannel,
            Option<&mut HelloOutcome>,
            Option<&BlockingTaskFailed<HelloOutcome>>,
        ),
        Or<(With<HelloOutcome>, With<BlockingTaskFailed<HelloOutcome>>)>,
    >,
    bindings: Query<(&Binding, &HelloPending, &Pending), With<Channel>>,
    current: Current,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, parent, owner, outcome, failed) in &mut results {
        let value = match (outcome, failed) {
            (Some(mut outcome), _) => {
                std::mem::replace(&mut outcome.0, Err("Control hello result consumed".into()))
            }
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        commands.entity(entity).despawn();
        let Ok((binding, pending, active)) = bindings.get(parent.parent()) else {
            continue;
        };
        if active.0 != entity || owner.0 != parent.parent() || !current.valid(binding) {
            continue;
        }
        let nonce = match value {
            Ok(reply)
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
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
            continue;
        };
        commands
            .entity(parent.parent())
            .remove::<(Pending, HelloPending, RetryAt)>()
            .insert(Nonce(nonce));
        if let Some(wake) = wake.as_deref() {
            wake.0.wake_by_ref();
        }
    }
}
