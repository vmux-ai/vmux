use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use std::time::Duration;
use uuid::Uuid;
use vmux_api::control::{CredentialOffer, CredentialWithdraw};
use vmux_ecs::{JobWake, OperationBundle};
use vmux_job::BlockingTaskFailed;

use super::jobs::{Offer, OfferOutcome, Withdraw, WithdrawOutcome};
use super::{
    Binding, Captured, Channel, Connected, Current, Delivery, LeaseApplySet, LeaseSubmitSet, Nonce,
    OwnerChannel, Pending, RetryAt,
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
    current: Current,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, parent, owner, captured, outcome, failed) in &mut results {
        let value = match (outcome, failed) {
            (Some(mut outcome), _) => {
                std::mem::replace(&mut outcome.0, Err("Control offer result consumed".into()))
            }
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        commands.entity(entity).despawn();
        let Ok((binding, mut delivery, pending, nonce)) = channels.get_mut(parent.parent()) else {
            continue;
        };
        if pending.0 != entity
            || nonce.0 != captured.nonce
            || delivery.generation != captured.generation
            || delivery.operation != Some(captured.operation)
            || owner.0 != parent.parent()
            || !current.valid(binding)
        {
            continue;
        }
        commands.entity(parent.parent()).remove::<Pending>();
        match value {
            Ok(reply) if current.accepts_reply(captured, &reply) => {
                delivery.applied = true;
                delivery.revision = captured.revision;
                delivery.operation = None;
            }
            _ => {
                commands
                    .entity(parent.parent())
                    .remove::<(Nonce, Connected)>()
                    .insert(RetryAt::new(Duration::from_secs(3)));
                if let Some(wake) = wake.as_deref() {
                    wake.0.wake_by_ref();
                }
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
    current: Current,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, parent, owner, captured, outcome, failed) in &mut results {
        let value = match (outcome, failed) {
            (Some(mut outcome), _) => std::mem::replace(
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
        if pending.0 != entity
            || nonce.0 != captured.nonce
            || delivery.generation != captured.generation
            || delivery.operation != Some(captured.operation)
            || owner.0 != parent.parent()
            || !current.valid(binding)
        {
            continue;
        }
        commands.entity(parent.parent()).remove::<Pending>();
        match value {
            Ok(reply) if current.accepts_reply(captured, &reply) => {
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
                    .insert(RetryAt::new(Duration::from_secs(3)));
                if let Some(wake) = wake.as_deref() {
                    wake.0.wake_by_ref();
                }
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
            Option<&mut RetryAt>,
        ),
        (With<Channel>, Without<Pending>),
    >,
    current: Current,
    mut commands: Commands,
) {
    for (entity, binding, mut delivery, connected, nonce, _) in &mut channels {
        if !current.valid(binding) {
            continue;
        }
        let (Some(connection), Some(nonce)) = (connected, nonce) else {
            continue;
        };
        let connection = connection.0.clone();
        let nonce = nonce.0;
        let Some((source, credential, revision)) = current.source(binding) else {
            continue;
        };
        if revision == 0 {
            continue;
        }
        if delivery.source != Some(source) {
            delivery.generation = delivery.generation.saturating_add(1);
            delivery.source = Some(source);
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
        let request = CredentialOffer {
            operation_id,
            version: 1,
            nonce,
            installation: binding.installation,
            source_generation: delivery.generation,
            source_revision: revision,
            lease: credential.as_ref().clone(),
        };
        let captured = Captured {
            operation: operation_id,
            nonce,
            generation: delivery.generation,
            revision,
        };
        let input = Offer {
            connection,
            request,
            timeout: Duration::from_secs(3),
        };
        let operation = commands
            .spawn((
                OperationBundle::try_new("control.credential.offer").expect("Control offer kind"),
                ChildOf(entity),
                OwnerChannel(entity),
                captured,
                input,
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
            Option<&mut RetryAt>,
        ),
        (With<Channel>, Without<Pending>),
    >,
    current: Current,
    mut commands: Commands,
) {
    for (entity, binding, mut delivery, connected, nonce, _) in &mut channels {
        if !current.valid(binding) || current.source(binding).is_some() {
            continue;
        }
        let (Some(connection), Some(nonce)) = (connected, nonce) else {
            continue;
        };
        let connection = connection.0.clone();
        let nonce = nonce.0;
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
        let request = CredentialWithdraw {
            operation_id,
            version: 1,
            nonce,
            installation: binding.installation,
            environment: binding.environment.clone(),
            source_generation: delivery.generation,
            source_revision: revision,
        };
        let captured = Captured {
            operation: operation_id,
            nonce,
            generation: delivery.generation,
            revision,
        };
        let input = Withdraw {
            connection,
            request,
            timeout: Duration::from_secs(3),
        };
        let operation = commands
            .spawn((
                OperationBundle::try_new("control.credential.withdraw")
                    .expect("Control withdraw kind"),
                ChildOf(entity),
                OwnerChannel(entity),
                captured,
                input,
            ))
            .id();
        commands.entity(entity).insert(Pending(operation));
    }
}
