use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use std::mem;
use std::time::Duration;
use uuid::Uuid;
use vmux_api::control::ControlHello;
use vmux_ecs::time::{Clock, Deadline};
use vmux_ecs::{JobWake, OperationBundle};
use vmux_flag::flag::{Context, ValidContext};
use vmux_flag::http::Endpoint;
use vmux_flag::{InstallationScope, ReleaseProvider};
use vmux_job::BlockingTaskFailed;

use super::jobs::{Connect, ConnectOutcome, Hello, HelloOutcome};
use super::{
    Binding, Channel, Connected, ControlDeliveryTarget, ControlRetryWake, Delivery, HelloPending,
    Nonce, OwnerChannel, Pending, SessionApplySet, SessionSubmitSet,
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
    channels: Populated<(Entity, &Binding), With<Channel>>,
    providers: Query<(&Name, &Endpoint), With<ReleaseProvider>>,
    scopes: Query<&Context, With<InstallationScope>>,
    mut commands: Commands,
) {
    let scope_id = scopes
        .single()
        .ok()
        .filter(|ctx| ValidContext::try_from(*ctx).is_ok())
        .and_then(|ctx| Uuid::parse_str(&ctx.subject.key).ok());
    for (entity, binding) in &channels {
        let valid = scope_id == Some(binding.installation)
            && providers.get(binding.provider).is_ok_and(|(name, ep)| {
                name.as_str() == binding.environment && *ep == binding.endpoint
            });
        if !valid {
            commands.entity(entity).despawn();
        }
    }
}

fn prepare(
    targets: Populated<&ControlDeliveryTarget>,
    providers: Populated<(Entity, &Name, &Endpoint), With<ReleaseProvider>>,
    If(context): If<Single<&Context, With<InstallationScope>>>,
    channels: Query<&Binding, With<Channel>>,
    mut commands: Commands,
) {
    let Some(target) = targets.iter().next() else {
        return;
    };
    if ValidContext::try_from(*context).is_err() {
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
    mut channels: Populated<
        (
            Entity,
            &Binding,
            &mut Delivery,
            Option<&Connected>,
            Option<&Nonce>,
        ),
        (
            With<Channel>,
            Without<Pending>,
            Without<Deadline<ControlRetryWake>>,
        ),
    >,
    providers: Query<(&Name, &Endpoint), With<ReleaseProvider>>,
    scopes: Query<&Context, With<InstallationScope>>,
    targets: Populated<&ControlDeliveryTarget>,
    mut commands: Commands,
) {
    let Some(target) = targets.iter().next() else {
        return;
    };
    let scope_id = scopes
        .single()
        .ok()
        .filter(|ctx| ValidContext::try_from(*ctx).is_ok())
        .and_then(|ctx| Uuid::parse_str(&ctx.subject.key).ok());
    for (entity, binding, _, connected, nonce) in &mut channels {
        let valid = scope_id == Some(binding.installation)
            && providers.get(binding.provider).is_ok_and(|(name, ep)| {
                name.as_str() == binding.environment && *ep == binding.endpoint
            });
        if !valid || connected.is_some() && nonce.is_some() {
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
        commands.entity(entity).insert(Pending(operation));
    }
}

fn connected(
    mut results: Populated<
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
    providers: Query<(&Name, &Endpoint), With<ReleaseProvider>>,
    scopes: Query<&Context, With<InstallationScope>>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let scope_id = scopes
        .single()
        .ok()
        .filter(|ctx| ValidContext::try_from(*ctx).is_ok())
        .and_then(|ctx| Uuid::parse_str(&ctx.subject.key).ok());
    for (entity, parent, owner, outcome, failed) in &mut results {
        let value = match (outcome, failed) {
            (Some(mut outcome), _) => mem::replace(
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
        let valid = scope_id == Some(binding.installation)
            && providers.get(binding.provider).is_ok_and(|(name, ep)| {
                name.as_str() == binding.environment && *ep == binding.endpoint
            });
        if pending.0 != entity || owner.0 != parent.parent() || !valid {
            continue;
        }
        let connection = match value {
            Ok(connection) => connection,
            Err(_) => {
                commands
                    .entity(parent.parent())
                    .remove::<Pending>()
                    .insert(Deadline::<ControlRetryWake>::after(
                        &clock,
                        Duration::from_secs(3),
                    ));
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
    mut results: Populated<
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
    providers: Query<(&Name, &Endpoint), With<ReleaseProvider>>,
    scopes: Query<&Context, With<InstallationScope>>,
    clock: Res<Clock>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let scope_id = scopes
        .single()
        .ok()
        .filter(|ctx| ValidContext::try_from(*ctx).is_ok())
        .and_then(|ctx| Uuid::parse_str(&ctx.subject.key).ok());
    for (entity, parent, owner, outcome, failed) in &mut results {
        let value = match (outcome, failed) {
            (Some(mut outcome), _) => {
                mem::replace(&mut outcome.0, Err("Control hello result consumed".into()))
            }
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        commands.entity(entity).despawn();
        let Ok((binding, pending, active)) = bindings.get(parent.parent()) else {
            continue;
        };
        let valid = scope_id == Some(binding.installation)
            && providers.get(binding.provider).is_ok_and(|(name, ep)| {
                name.as_str() == binding.environment && *ep == binding.endpoint
            });
        if active.0 != entity || owner.0 != parent.parent() || !valid {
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
                .insert(Deadline::<ControlRetryWake>::after(
                    &clock,
                    Duration::from_secs(5),
                ));
            continue;
        };
        commands
            .entity(parent.parent())
            .remove::<(Pending, HelloPending, Deadline<ControlRetryWake>)>()
            .insert(Nonce(nonce));
        if let Some(wake) = wake.as_deref() {
            wake.0.wake_by_ref();
        }
    }
}
