use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use std::mem;
use std::time::Duration;
use uuid::Uuid;
use vmux_api::control::{CredentialOffer, CredentialOutcome, CredentialWithdraw};
use vmux_ecs::time::{Clock, Deadline};
use vmux_ecs::{OperationBundle, Revision};
use vmux_flag::flag::{Context, ValidContext};
use vmux_flag::http::{Credential, CredentialSource, Endpoint};
use vmux_flag::{InstallationScope, ReleaseProvider};
use vmux_job::BlockingTaskFailed;

use super::jobs::{Offer, OfferOutcome, Withdraw, WithdrawOutcome};
use super::{
    Binding, Captured, Channel, Connected, ControlRetryWake, Delivery, LeaseApplySet,
    LeaseSubmitSet, Nonce, OwnerChannel, Pending,
};

pub(super) struct LeasePlugin;

impl bevy_app::Plugin for LeasePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (offer, withdraw).chain().in_set(LeaseSubmitSet))
            .add_systems(Update, (offered, withdrawn).chain().in_set(LeaseApplySet));
    }
}

fn offered(
    mut results: Populated<
        (
            Entity,
            &ChildOf,
            &OwnerChannel,
            &Captured,
            Option<&mut OfferOutcome>,
            Option<&BlockingTaskFailed<OfferOutcome>>,
        ),
        Or<(With<OfferOutcome>, With<BlockingTaskFailed<OfferOutcome>>)>,
    >,
    mut channels: Query<(&Binding, &mut Delivery, &Pending, &Nonce), With<Channel>>,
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
    for (entity, parent, owner, captured, outcome, failed) in &mut results {
        let value = match (outcome, failed) {
            (Some(mut outcome), _) => {
                mem::replace(&mut outcome.0, Err("Control offer result consumed".into()))
            }
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        commands.entity(entity).despawn();
        let Ok((binding, mut delivery, pending, nonce)) = channels.get_mut(parent.parent()) else {
            continue;
        };
        let valid = scope_id == Some(binding.installation)
            && providers.get(binding.provider).is_ok_and(|(name, ep)| {
                name.as_str() == binding.environment && *ep == binding.endpoint
            });
        if pending.0 != entity
            || nonce.0 != captured.nonce
            || delivery.generation != captured.generation
            || delivery.operation != Some(captured.operation)
            || owner.0 != parent.parent()
            || !valid
        {
            continue;
        }
        commands.entity(parent.parent()).remove::<Pending>();
        match value {
            Ok(reply)
                if reply.operation_id == captured.operation
                    && reply.nonce == captured.nonce
                    && reply.source_generation == captured.generation
                    && reply.source_revision == captured.revision
                    && reply.outcome == CredentialOutcome::Applied =>
            {
                delivery.applied = true;
                delivery.revision = captured.revision;
                delivery.operation = None;
            }
            _ => {
                commands
                    .entity(parent.parent())
                    .remove::<(Nonce, Connected)>()
                    .insert(Deadline::<ControlRetryWake>::after(
                        &clock,
                        Duration::from_secs(3),
                    ));
            }
        }
    }
}

fn withdrawn(
    mut results: Populated<
        (
            Entity,
            &ChildOf,
            &OwnerChannel,
            &Captured,
            Option<&mut WithdrawOutcome>,
            Option<&BlockingTaskFailed<WithdrawOutcome>>,
        ),
        Or<(
            With<WithdrawOutcome>,
            With<BlockingTaskFailed<WithdrawOutcome>>,
        )>,
    >,
    mut channels: Query<(&Binding, &mut Delivery, &Pending, &Nonce), With<Channel>>,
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
    for (entity, parent, owner, captured, outcome, failed) in &mut results {
        let value = match (outcome, failed) {
            (Some(mut outcome), _) => mem::replace(
                &mut outcome.0,
                Err("Control withdraw result consumed".into()),
            ),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        commands.entity(entity).despawn();
        let Ok((binding, mut delivery, pending, nonce)) = channels.get_mut(parent.parent()) else {
            continue;
        };
        let valid = scope_id == Some(binding.installation)
            && providers.get(binding.provider).is_ok_and(|(name, ep)| {
                name.as_str() == binding.environment && *ep == binding.endpoint
            });
        if pending.0 != entity
            || nonce.0 != captured.nonce
            || delivery.generation != captured.generation
            || delivery.operation != Some(captured.operation)
            || owner.0 != parent.parent()
            || !valid
        {
            continue;
        }
        commands.entity(parent.parent()).remove::<Pending>();
        match value {
            Ok(reply)
                if reply.operation_id == captured.operation
                    && reply.nonce == captured.nonce
                    && reply.source_generation == captured.generation
                    && reply.source_revision == captured.revision
                    && reply.outcome == CredentialOutcome::Applied =>
            {
                delivery.applied = false;
                delivery.generation = delivery.generation.saturating_add(1);
                delivery.revision = captured.revision;
                delivery.operation = None;
                delivery.operation_revision = 0;
                delivery.operation_withdrawing = false;
            }
            _ => {
                commands
                    .entity(parent.parent())
                    .remove::<(Nonce, Connected)>()
                    .insert(Deadline::<ControlRetryWake>::after(
                        &clock,
                        Duration::from_secs(3),
                    ));
            }
        }
    }
}

fn offer(
    mut channels: Populated<
        (
            Entity,
            &Binding,
            &mut Delivery,
            Option<&Connected>,
            Option<&Nonce>,
        ),
        (With<Channel>, Without<Pending>),
    >,
    providers: Query<(&Name, &Endpoint, Option<&CredentialSource>), With<ReleaseProvider>>,
    scopes: Query<&Context, With<InstallationScope>>,
    credentials: Query<(&Credential, &Revision)>,
    mut commands: Commands,
) {
    let scope_id = scopes
        .single()
        .ok()
        .filter(|ctx| ValidContext::try_from(*ctx).is_ok())
        .and_then(|ctx| Uuid::parse_str(&ctx.subject.key).ok());
    for (entity, binding, mut delivery, connected, nonce) in &mut channels {
        let Ok((name, ep, source)) = providers.get(binding.provider) else {
            continue;
        };
        if scope_id != Some(binding.installation)
            || name.as_str() != binding.environment
            || *ep != binding.endpoint
        {
            continue;
        }
        let (Some(connection), Some(nonce), Some(source)) = (connected, nonce, source) else {
            continue;
        };
        let Ok((credential, revision)) = credentials.get(source.0) else {
            continue;
        };
        if credential.as_ref().environment != binding.environment || revision.0 == 0 {
            continue;
        }
        let revision = revision.0;
        if delivery.source != Some(source.0) {
            delivery.generation = delivery.generation.saturating_add(1);
            delivery.source = Some(source.0);
            delivery.revision = 0;
            delivery.operation = None;
            delivery.operation_revision = 0;
            delivery.operation_withdrawing = false;
        }
        if delivery.applied && delivery.revision == revision {
            continue;
        }
        if delivery.operation_revision != revision || delivery.operation_withdrawing {
            delivery.operation = None;
            delivery.operation_revision = revision;
            delivery.operation_withdrawing = false;
        }
        let operation_id = delivery.operation.unwrap_or_else(Uuid::new_v4);
        delivery.operation = Some(operation_id);
        let operation = commands
            .spawn((
                OperationBundle::try_new("control.credential.offer").expect("Control offer kind"),
                ChildOf(entity),
                OwnerChannel(entity),
                Captured {
                    operation: operation_id,
                    nonce: nonce.0,
                    generation: delivery.generation,
                    revision,
                },
                Offer {
                    connection: connection.0.clone(),
                    request: CredentialOffer {
                        operation_id,
                        version: 1,
                        nonce: nonce.0,
                        installation: binding.installation,
                        source_generation: delivery.generation,
                        source_revision: revision,
                        lease: credential.as_ref().clone(),
                    },
                    timeout: Duration::from_secs(3),
                },
            ))
            .id();
        commands.entity(entity).insert(Pending(operation));
    }
}

fn withdraw(
    mut channels: Populated<
        (
            Entity,
            &Binding,
            &mut Delivery,
            Option<&Connected>,
            Option<&Nonce>,
        ),
        (With<Channel>, Without<Pending>),
    >,
    providers: Query<(&Name, &Endpoint, Option<&CredentialSource>), With<ReleaseProvider>>,
    scopes: Query<&Context, With<InstallationScope>>,
    credentials: Query<(&Credential, &Revision)>,
    mut commands: Commands,
) {
    let scope_id = scopes
        .single()
        .ok()
        .filter(|ctx| ValidContext::try_from(*ctx).is_ok())
        .and_then(|ctx| Uuid::parse_str(&ctx.subject.key).ok());
    for (entity, binding, mut delivery, connected, nonce) in &mut channels {
        let Ok((name, ep, source)) = providers.get(binding.provider) else {
            continue;
        };
        if scope_id != Some(binding.installation)
            || name.as_str() != binding.environment
            || *ep != binding.endpoint
        {
            continue;
        }
        let has_source = source.is_some_and(|s| {
            credentials
                .get(s.0)
                .is_ok_and(|(cred, _)| cred.as_ref().environment == binding.environment)
        });
        if has_source {
            continue;
        }
        let (Some(connection), Some(nonce)) = (connected, nonce) else {
            continue;
        };
        if !delivery.applied {
            continue;
        }
        let revision = delivery.revision.saturating_add(1);
        if !delivery.operation_withdrawing || delivery.operation_revision != revision {
            delivery.operation = None;
            delivery.operation_revision = revision;
            delivery.operation_withdrawing = true;
        }
        let operation_id = delivery.operation.unwrap_or_else(Uuid::new_v4);
        delivery.operation = Some(operation_id);
        let operation = commands
            .spawn((
                OperationBundle::try_new("control.credential.withdraw")
                    .expect("Control withdraw kind"),
                ChildOf(entity),
                OwnerChannel(entity),
                Captured {
                    operation: operation_id,
                    nonce: nonce.0,
                    generation: delivery.generation,
                    revision,
                },
                Withdraw {
                    connection: connection.0.clone(),
                    request: CredentialWithdraw {
                        operation_id,
                        version: 1,
                        nonce: nonce.0,
                        installation: binding.installation,
                        environment: binding.environment.clone(),
                        source_generation: delivery.generation,
                        source_revision: revision,
                    },
                    timeout: Duration::from_secs(3),
                },
            ))
            .id();
        commands.entity(entity).insert(Pending(operation));
    }
}
