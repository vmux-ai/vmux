use std::collections::HashMap;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_api::control::{ControlLease, ControlReady, CredentialOutcome, CredentialReply};
use vmux_ecs::{AsyncTaskHandle, Revision};
use vmux_flag::http::Credential;

use super::super::peer::{ClientPeer, DesktopPeer, TrustedDesktop};
use super::super::server::{Client, Daemon};
use super::bridge::{HelloInput, OfferInput, WithdrawInput};
use super::{
    ActiveBinding, ControlSource, ControlTime, Epoch, HelloReply, Installed, LeaseReply,
    OperationSet, Session, ValidatedOffer,
};

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum OperationPhase {
    Hello,
    Offer,
    Withdraw,
}

pub(super) struct OperationPlugin;

impl bevy_app::Plugin for OperationPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                OperationPhase::Hello,
                OperationPhase::Offer,
                OperationPhase::Withdraw,
            )
                .chain()
                .in_set(OperationSet),
        )
        .add_systems(
            Update,
            (hello, ApplyDeferred).chain().in_set(OperationPhase::Hello),
        )
        .add_systems(
            Update,
            (offer, ApplyDeferred).chain().in_set(OperationPhase::Offer),
        )
        .add_systems(Update, withdraw.in_set(OperationPhase::Withdraw));
    }
}

fn hello(
    mut inputs: Populated<(Entity, &ChildOf, &mut HelloInput), Without<HelloReply>>,
    mut sources: Query<(&ChildOf, &mut Epoch, &ActiveBinding), With<ControlSource>>,
    clients: Query<(&ChildOf, &ClientPeer, &AsyncTaskHandle, Has<DesktopPeer>), With<Client>>,
    policies: Query<&TrustedDesktop, With<Daemon>>,
    mut commands: Commands,
) {
    for (entity, parent, mut input) in &mut inputs {
        let Some(request) = input.request.take() else {
            continue;
        };
        let mut value = ControlReady {
            operation_id: request.operation_id,
            version: 1,
            nonce: None,
            refusal: None,
        };
        let result = (|| -> Result<(Entity, Uuid), CredentialOutcome> {
            let (daemon, mut epoch, active) = sources
                .get_mut(parent.parent())
                .map_err(|_| CredentialOutcome::Unavailable)?;
            if request.version != 1 {
                return Err(CredentialOutcome::Unsupported);
            }
            if request.operation_id.is_nil() {
                return Err(CredentialOutcome::Invalid);
            }
            let client = Entity::from_bits(input.client.ok_or(CredentialOutcome::Refused)?);
            let (Ok((owner, peer, task, ok)), Ok(policy)) =
                (clients.get(client), policies.get(daemon.parent()))
            else {
                return Err(CredentialOutcome::Refused);
            };
            if owner.parent() != daemon.parent()
                || !ok
                || task.0.as_ref().is_none_or(|handle| handle.is_finished())
                || peer.0.uid() != policy.uid
                || !peer.0.verified_code()
            {
                return Err(CredentialOutcome::Refused);
            }
            if active.scope? != request.installation {
                return Err(CredentialOutcome::Invalid);
            }
            let binding = active
                .binding
                .as_ref()
                .ok_or(CredentialOutcome::Unavailable)?;
            if binding.environment != request.environment {
                return Err(CredentialOutcome::Invalid);
            }
            let next = epoch
                .0
                .checked_add(1)
                .ok_or(CredentialOutcome::Unavailable)?;
            epoch.0 = next;
            let nonce = Uuid::new_v4();
            commands.entity(client).try_insert(Session {
                nonce,
                epoch: next,
                binding: binding.clone(),
            });
            Ok((client, nonce))
        })();
        let client = match result {
            Ok((client, nonce)) => {
                value.nonce = Some(nonce);
                Some(client)
            }
            Err(error) => {
                value.refusal = Some(error);
                None
            }
        };
        commands.entity(entity).insert(HelloReply { client, value });
    }
}

fn offer(
    mut inputs: Populated<(Entity, &ChildOf, &mut OfferInput), Without<LeaseReply>>,
    mut sources: Query<
        (
            &ChildOf,
            &Epoch,
            &mut Revision,
            Option<&Installed>,
            Option<&Credential>,
            &ActiveBinding,
        ),
        With<ControlSource>,
    >,
    times: Query<&ControlTime>,
    clients: Query<
        (
            &ChildOf,
            &ClientPeer,
            &AsyncTaskHandle,
            Has<DesktopPeer>,
            Option<&Session>,
        ),
        With<Client>,
    >,
    policies: Query<&TrustedDesktop, With<Daemon>>,
    mut commands: Commands,
) {
    let now = times.single().map_or(0, |time| time.0);
    let mut updated = HashMap::<Entity, (Installed, ControlLease)>::new();
    for (entity, parent, mut input) in &mut inputs {
        let Some(r) = input.request.take() else {
            continue;
        };
        let source_entity = parent.parent();
        let outcome = (|| -> Result<u64, CredentialOutcome> {
            let (daemon, epoch, mut rev, installed, cred, active) = sources
                .get_mut(source_entity)
                .map_err(|_| CredentialOutcome::Unavailable)?;
            let _ = ValidatedOffer::try_from((&r, now))?;
            let client = Entity::from_bits(input.client.ok_or(CredentialOutcome::Refused)?);
            let (Ok((owner, peer, task, ok, Some(s))), Ok(policy)) =
                (clients.get(client), policies.get(daemon.parent()))
            else {
                return Err(CredentialOutcome::Refused);
            };
            if owner.parent() != daemon.parent()
                || !ok
                || task.0.as_ref().is_none_or(|handle| handle.is_finished())
                || peer.0.uid() != policy.uid
                || !peer.0.verified_code()
            {
                return Err(CredentialOutcome::Refused);
            }
            if active.scope? != r.installation {
                return Err(CredentialOutcome::Invalid);
            }
            let binding = active
                .binding
                .as_ref()
                .ok_or(CredentialOutcome::Unavailable)?;
            if binding.environment != r.lease.environment {
                return Err(CredentialOutcome::Invalid);
            }
            if s.nonce != r.nonce || s.epoch != epoch.0 || s.binding != *binding {
                return Err(CredentialOutcome::Stale);
            }
            let eff = updated.get(&source_entity).map(|(i, _)| i).or(installed);
            if eff.is_some_and(|i| {
                i.operation == r.operation_id
                    && !i.withdrawn
                    && i.nonce == r.nonce
                    && i.generation == r.source_generation
                    && i.revision == r.source_revision
                    && updated.get(&source_entity).map_or_else(
                        || cred.is_some_and(|c| c.as_ref().clone() == r.lease),
                        |(_, l)| l == &r.lease,
                    )
            }) {
                return Ok(rev.0);
            }
            if eff.is_some_and(|i| {
                (s.epoch, r.source_generation, r.source_revision)
                    <= (i.epoch, i.generation, i.revision)
            }) {
                return Err(CredentialOutcome::Stale);
            }
            let credential =
                Credential::from_lease(r.lease.clone()).map_err(|_| CredentialOutcome::Invalid)?;
            let next = rev.0.checked_add(1).ok_or(CredentialOutcome::Unavailable)?;
            rev.0 = next;
            let next_installed = Installed {
                nonce: r.nonce,
                epoch: s.epoch,
                generation: r.source_generation,
                revision: r.source_revision,
                operation: r.operation_id,
                withdrawn: false,
                binding: s.binding.clone(),
            };
            updated.insert(source_entity, (next_installed.clone(), r.lease.clone()));
            commands
                .entity(source_entity)
                .insert((credential, next_installed));
            Ok(next)
        })();
        commands.entity(entity).insert(LeaseReply(CredentialReply {
            operation_id: r.operation_id,
            nonce: r.nonce,
            source_generation: r.source_generation,
            source_revision: r.source_revision,
            revision: outcome.unwrap_or(0),
            outcome: outcome.err().unwrap_or(CredentialOutcome::Applied),
        }));
    }
}

fn withdraw(
    mut inputs: Populated<(Entity, &ChildOf, &mut WithdrawInput), Without<LeaseReply>>,
    mut sources: Query<
        (
            &ChildOf,
            &Epoch,
            &mut Revision,
            Option<&Installed>,
            &ActiveBinding,
        ),
        With<ControlSource>,
    >,
    clients: Query<
        (
            &ChildOf,
            &ClientPeer,
            &AsyncTaskHandle,
            Has<DesktopPeer>,
            Option<&Session>,
        ),
        With<Client>,
    >,
    policies: Query<&TrustedDesktop, With<Daemon>>,
    mut commands: Commands,
) {
    let mut updated = HashMap::<Entity, Installed>::new();
    for (entity, parent, mut input) in &mut inputs {
        let Some(r) = input.request.take() else {
            continue;
        };
        let source_entity = parent.parent();
        let outcome = (|| -> Result<u64, CredentialOutcome> {
            let (daemon, epoch, mut rev, installed, active) = sources
                .get_mut(source_entity)
                .map_err(|_| CredentialOutcome::Unavailable)?;
            if r.version != 1 {
                return Err(CredentialOutcome::Unsupported);
            }
            if r.operation_id.is_nil() || r.source_generation == 0 || r.source_revision == 0 {
                return Err(CredentialOutcome::Invalid);
            }
            let client = Entity::from_bits(input.client.ok_or(CredentialOutcome::Refused)?);
            let (Ok((owner, peer, task, ok, Some(s))), Ok(policy)) =
                (clients.get(client), policies.get(daemon.parent()))
            else {
                return Err(CredentialOutcome::Refused);
            };
            if owner.parent() != daemon.parent()
                || !ok
                || task.0.as_ref().is_none_or(|handle| handle.is_finished())
                || peer.0.uid() != policy.uid
                || !peer.0.verified_code()
            {
                return Err(CredentialOutcome::Refused);
            }
            if active.scope? != r.installation {
                return Err(CredentialOutcome::Invalid);
            }
            let binding = active
                .binding
                .as_ref()
                .ok_or(CredentialOutcome::Unavailable)?;
            if binding.environment != r.environment {
                return Err(CredentialOutcome::Invalid);
            }
            if s.nonce != r.nonce || s.epoch != epoch.0 || s.binding != *binding {
                return Err(CredentialOutcome::Stale);
            }
            let eff = updated.get(&source_entity).or(installed);
            if eff.is_some_and(|i| {
                i.operation == r.operation_id
                    && i.withdrawn
                    && i.nonce == r.nonce
                    && i.generation == r.source_generation
                    && i.revision == r.source_revision
            }) {
                return Ok(rev.0);
            }
            if eff.is_some_and(|i| {
                (s.epoch, r.source_generation, r.source_revision)
                    <= (i.epoch, i.generation, i.revision)
            }) {
                return Err(CredentialOutcome::Stale);
            }
            let next = rev.0.checked_add(1).ok_or(CredentialOutcome::Unavailable)?;
            rev.0 = next;
            let next_installed = Installed {
                nonce: r.nonce,
                epoch: s.epoch,
                generation: r.source_generation,
                revision: r.source_revision,
                operation: r.operation_id,
                withdrawn: true,
                binding: s.binding.clone(),
            };
            updated.insert(source_entity, next_installed.clone());
            commands
                .entity(source_entity)
                .remove::<Credential>()
                .insert(next_installed);
            Ok(next)
        })();
        commands.entity(entity).insert(LeaseReply(CredentialReply {
            operation_id: r.operation_id,
            nonce: r.nonce,
            source_generation: r.source_generation,
            source_revision: r.source_revision,
            revision: outcome.unwrap_or(0),
            outcome: outcome.err().unwrap_or(CredentialOutcome::Applied),
        }));
    }
}
