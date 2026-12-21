use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_api::control::{ControlReady, CredentialOutcome, CredentialReply};
use vmux_ecs::Revision;
use vmux_feature::http::Credential;

use super::{
    ControlSource, ControlTime, Current, Epoch, HelloReply, Installed, LeaseReply, OperationSet,
    Session,
};
use crate::driver::control::{HelloInput, OfferInput, WithdrawInput};

pub(super) struct OperationPlugin;

impl bevy_app::Plugin for OperationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (hello, ApplyDeferred, offer, ApplyDeferred, withdraw)
                .chain()
                .in_set(OperationSet),
        );
    }
}

type OfferSources<'w, 's> = Query<
    'w,
    's,
    (
        &'static ChildOf,
        &'static Epoch,
        &'static mut Revision,
        Option<&'static Installed>,
        Option<&'static Credential>,
    ),
    With<ControlSource>,
>;

fn hello(
    mut inputs: Query<(Entity, &ChildOf, &mut HelloInput), Without<HelloReply>>,
    mut sources: Query<(&ChildOf, &mut Epoch), With<ControlSource>>,
    current: Current,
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
        let result = match sources.get_mut(parent.parent()) {
            Ok((daemon, mut epoch)) => match current.hello(input.client, daemon.parent(), &request)
            {
                Ok((client, binding)) => match epoch.0.checked_add(1) {
                    Some(next) => {
                        epoch.0 = next;
                        let nonce = Uuid::new_v4();
                        commands.entity(client).try_insert(Session {
                            nonce,
                            epoch: next,
                            binding,
                        });
                        Ok((client, nonce))
                    }
                    None => Err(CredentialOutcome::Unavailable),
                },
                Err(error) => Err(error),
            },
            Err(_) => Err(CredentialOutcome::Unavailable),
        };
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
    mut inputs: Query<(Entity, &ChildOf, &mut OfferInput), Without<LeaseReply>>,
    mut sources: OfferSources,
    now: Res<ControlTime>,
    current: Current,
    mut commands: Commands,
) {
    let mut updated =
        std::collections::HashMap::<Entity, (Installed, vmux_api::control::ControlLease)>::new();
    for (entity, parent, mut input) in &mut inputs {
        let Some(request) = input.request.take() else {
            continue;
        };
        let mut value = CredentialReply {
            operation_id: request.operation_id,
            nonce: request.nonce,
            source_generation: request.source_generation,
            source_revision: request.source_revision,
            revision: 0,
            outcome: CredentialOutcome::Applied,
        };
        let source_entity = parent.parent();
        let (daemon, epoch, mut revision, installed, credential) =
            match sources.get_mut(source_entity) {
                Ok(source) => source,
                Err(_) => {
                    value.outcome = CredentialOutcome::Unavailable;
                    commands.entity(entity).insert(LeaseReply(value));
                    continue;
                }
            };
        let session = match current.offer(input.client, daemon.parent(), &request, now.0, epoch.0) {
            Ok(session) => session,
            Err(error) => {
                value.outcome = error;
                commands.entity(entity).insert(LeaseReply(value));
                continue;
            }
        };
        let effective = updated
            .get(&source_entity)
            .map(|(ins, _)| ins)
            .or(installed);
        let duplicate = effective.is_some_and(|installed| {
            installed.operation == request.operation_id
                && !installed.withdrawn
                && installed.nonce == request.nonce
                && installed.generation == request.source_generation
                && installed.revision == request.source_revision
                && updated
                    .get(&source_entity)
                    .map(|(_, lease)| lease == &request.lease)
                    .unwrap_or_else(|| {
                        credential.is_some_and(|c| {
                            vmux_feature::http::CredentialOps(c).lease() == request.lease
                        })
                    })
        });
        if duplicate {
            value.revision = revision.0;
            commands.entity(entity).insert(LeaseReply(value));
            continue;
        }
        if effective.is_some_and(|installed| {
            (
                session.epoch,
                request.source_generation,
                request.source_revision,
            ) <= (installed.epoch, installed.generation, installed.revision)
        }) {
            value.outcome = CredentialOutcome::Stale;
            commands.entity(entity).insert(LeaseReply(value));
            continue;
        }
        let credential = match Credential::from_lease(request.lease.clone()) {
            Ok(credential) => credential,
            Err(_) => {
                value.outcome = CredentialOutcome::Invalid;
                commands.entity(entity).insert(LeaseReply(value));
                continue;
            }
        };
        let Some(next) = revision.0.checked_add(1) else {
            value.outcome = CredentialOutcome::Unavailable;
            commands.entity(entity).insert(LeaseReply(value));
            continue;
        };
        revision.0 = next;
        let next_installed = Installed {
            nonce: request.nonce,
            epoch: session.epoch,
            generation: request.source_generation,
            revision: request.source_revision,
            operation: request.operation_id,
            withdrawn: false,
            binding: session.binding.clone(),
        };
        updated.insert(source_entity, (next_installed.clone(), request.lease));
        commands
            .entity(source_entity)
            .insert((credential, next_installed));
        value.revision = next;
        commands.entity(entity).insert(LeaseReply(value));
    }
}

fn withdraw(
    mut inputs: Query<(Entity, &ChildOf, &mut WithdrawInput), Without<LeaseReply>>,
    mut sources: Query<(&ChildOf, &Epoch, &mut Revision, Option<&Installed>), With<ControlSource>>,
    current: Current,
    mut commands: Commands,
) {
    let mut updated = std::collections::HashMap::<Entity, Installed>::new();
    for (entity, parent, mut input) in &mut inputs {
        let Some(request) = input.request.take() else {
            continue;
        };
        let mut value = CredentialReply {
            operation_id: request.operation_id,
            nonce: request.nonce,
            source_generation: request.source_generation,
            source_revision: request.source_revision,
            revision: 0,
            outcome: CredentialOutcome::Applied,
        };
        let source_entity = parent.parent();
        let (daemon, epoch, mut revision, installed) = match sources.get_mut(source_entity) {
            Ok(source) => source,
            Err(_) => {
                value.outcome = CredentialOutcome::Unavailable;
                commands.entity(entity).insert(LeaseReply(value));
                continue;
            }
        };
        let session = match current.withdraw(input.client, daemon.parent(), &request, epoch.0) {
            Ok(session) => session,
            Err(error) => {
                value.outcome = error;
                commands.entity(entity).insert(LeaseReply(value));
                continue;
            }
        };
        let effective = updated.get(&source_entity).or(installed);
        let duplicate = effective.is_some_and(|installed| {
            installed.operation == request.operation_id
                && installed.withdrawn
                && installed.nonce == request.nonce
                && installed.generation == request.source_generation
                && installed.revision == request.source_revision
        });
        if duplicate {
            value.revision = revision.0;
            commands.entity(entity).insert(LeaseReply(value));
            continue;
        }
        if effective.is_some_and(|installed| {
            (
                session.epoch,
                request.source_generation,
                request.source_revision,
            ) <= (installed.epoch, installed.generation, installed.revision)
        }) {
            value.outcome = CredentialOutcome::Stale;
            commands.entity(entity).insert(LeaseReply(value));
            continue;
        }
        let Some(next) = revision.0.checked_add(1) else {
            value.outcome = CredentialOutcome::Unavailable;
            commands.entity(entity).insert(LeaseReply(value));
            continue;
        };
        revision.0 = next;
        let next_installed = Installed {
            nonce: request.nonce,
            epoch: session.epoch,
            generation: request.source_generation,
            revision: request.source_revision,
            operation: request.operation_id,
            withdrawn: true,
            binding: session.binding.clone(),
        };
        updated.insert(source_entity, next_installed.clone());
        commands
            .entity(source_entity)
            .remove::<Credential>()
            .insert(next_installed);
        value.revision = next;
        commands.entity(entity).insert(LeaseReply(value));
    }
}
