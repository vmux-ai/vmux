use super::WritePhase;
use bevy_app::{App, Plugin, Update};
use std::collections::{BTreeSet, HashSet};

use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands as WorldCommands;
use vmux_ecs::{
    Operation, OperationBundle, OperationCompleted, OperationState, OperationTarget, Ready,
};

use super::model::{
    Accepted, AliasCompleted, AliasRequest, AliasesReady, Aliasing, Clock, Dispatched, HideAlias,
    LoadError, PendingProjectArchive, PendingProjectRemoval, PendingProjectSave, Persisting,
    Prepared, Proposal, ProposalData, RequestedProject, Root, WriteCompleted, WriteResult,
    WriteTaskRequest, Writing,
};
use super::{
    RegistrationData, RegistrationFilter, SpawnedProposal, ValidatedEntity, ValidatedSave,
};
use crate::{ProjectId, Record, Snapshot};

pub(super) struct RegistrationWritePlugin;

impl Plugin for RegistrationWritePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, aliases.in_set(WritePhase::Aliases))
            .add_systems(Update, write.in_set(WritePhase::Prepare))
            .add_systems(Update, dispatch.in_set(WritePhase::Dispatch));
    }
}

fn write(
    roots: Query<(Entity, &Root, Has<Ready>, Option<&LoadError>), Without<Writing>>,
    requests: Query<
        (
            Entity,
            Option<&PendingProjectSave>,
            Option<&PendingProjectRemoval>,
            Option<&PendingProjectArchive>,
            Has<Operation>,
        ),
        Or<(
            With<PendingProjectSave>,
            With<PendingProjectRemoval>,
            With<PendingProjectArchive>,
        )>,
    >,
    registrations: Query<RegistrationData, RegistrationFilter>,
    mut clock: ResMut<Clock>,
    mut completed: MessageWriter<WriteCompleted>,
    mut commands: WorldCommands,
) {
    let mut handled = HashSet::new();
    for (owner, root, loaded, error) in &roots {
        if !loaded && error.is_none() {
            continue;
        }
        for (requester, save, remove, archive, operation) in &requests {
            let Some(request_root) = save
                .map(|r| &r.root)
                .or_else(|| remove.map(|r| &r.root))
                .or_else(|| archive.map(|r| &r.root))
            else {
                continue;
            };
            if *request_root != root.0 || !handled.insert(requester) {
                continue;
            }
            commands.entity(requester).remove::<(
                PendingProjectSave,
                PendingProjectRemoval,
                PendingProjectArchive,
            )>();
            let validated = if let Some(save) = save {
                ValidatedSave::try_from((&registrations, owner, root.0.as_path(), save))
                    .map(|valid| (valid.target, Some((save, valid.revision))))
            } else if let Some(url) = remove
                .map(|r| r.url.as_str())
                .or_else(|| archive.map(|a| a.url.as_str()))
            {
                ValidatedEntity::try_from((&registrations, owner, root.0.as_path(), url))
                    .map(|valid| (valid.0, None))
            } else {
                continue;
            };
            let (target, save) = match validated {
                Ok(validated) => validated,
                Err(error) => {
                    commands.trigger(OperationCompleted {
                        entity: requester,
                        result: Err(error.to_string()),
                    });
                    completed.write(WriteCompleted {
                        requester,
                        result: Err(error),
                    });
                    continue;
                }
            };
            clock.0 = clock
                .0
                .checked_add(1)
                .expect("project store generation exhausted");
            let ticket = crate::Ticket {
                owner,
                directory: root.0.clone(),
                generation: clock.0,
            };
            let accepted = commands
                .spawn((
                    OperationBundle::named("project.write").running(),
                    OperationTarget::new(owner),
                    ChildOf(owner),
                ))
                .id();
            let Some(lease) = SpawnedProposal::from((
                &registrations,
                (owner, requester, accepted, ticket.clone(), target),
                root.0.as_path(),
                (save, remove, archive),
                &mut commands,
            ))
            .0
            else {
                commands.entity(accepted).despawn();
                continue;
            };
            commands.entity(requester).insert(Accepted {
                operation: accepted,
                owner,
                directory: root.0.clone(),
            });
            if operation {
                commands.entity(requester).insert(OperationState::Running);
            }
            commands.entity(owner).insert(Writing {
                ticket,
                operation: accepted,
                proposal: lease,
            });
            break;
        }
    }
}

fn aliases(
    mut results: MessageReader<AliasCompleted>,
    roots: Query<(&Root, &Writing)>,
    pending: Query<(&Prepared, &RequestedProject), With<Aliasing>>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    mut failed: MessageWriter<WriteResult>,
    mut commands: WorldCommands,
) {
    let mut handled = HashSet::new();
    for result in results.read() {
        let Ok((root, writing)) = roots.get(result.ticket.owner) else {
            continue;
        };
        if writing.ticket != result.ticket || root.0 != result.ticket.directory {
            continue;
        }
        let Ok((prepared, requested)) = pending.get(writing.proposal) else {
            continue;
        };
        if prepared.ticket != result.ticket {
            continue;
        }
        if !handled.insert(writing.operation) {
            continue;
        }
        let paths = match &result.result {
            Ok(paths) => paths,
            Err(error) => {
                failed.write(WriteResult {
                    ticket: result.ticket.clone(),
                    result: Err(error.clone()),
                });
                continue;
            }
        };
        let mut registered = HashSet::new();
        for item in &registrations {
            if item.registered
                && item
                    .parent
                    .is_some_and(|p| p.parent() == result.ticket.owner)
                && let Some(id) = item.id
            {
                registered.insert(id.0.as_str());
            }
        }
        let scheme = requested
            .0
            .0
            .split_once("://")
            .map(|(scheme, _)| scheme)
            .unwrap_or("app");
        let mut selected = BTreeSet::new();
        for path in paths {
            if path.components().any(|part| {
                !matches!(
                    part,
                    std::path::Component::Normal(_) | std::path::Component::CurDir
                )
            }) {
                continue;
            }
            let Ok(crate::FormattedRoute(url)) = crate::FormattedRoute::try_from((
                scheme,
                root.0.as_path(),
                root.0.join(path).as_path(),
            )) else {
                continue;
            };
            if registered.contains(url.as_str()) || !selected.insert(url.clone()) {
                continue;
            }
            commands.spawn((
                HideAlias,
                RequestedProject(ProjectId(url)),
                ChildOf(writing.proposal),
            ));
        }
        commands
            .entity(writing.proposal)
            .remove::<Aliasing>()
            .insert(AliasesReady);
    }
}

fn dispatch(
    pending: Query<
        (
            Entity,
            &Prepared,
            Has<Aliasing>,
            Has<AliasesReady>,
            ProposalData,
        ),
        (With<Proposal>, Without<Dispatched>),
    >,
    hide_aliases: Query<(&RequestedProject, &ChildOf), With<HideAlias>>,
    states: Query<&OperationState>,
    roots: Query<(&Root, &Writing)>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    mut io: MessageWriter<WriteTaskRequest>,
    mut aliases: MessageWriter<AliasRequest>,
    mut commands: WorldCommands,
) {
    for (proposal, prepared, aliasing, aliases_ready, proposal_data) in &pending {
        if !states
            .get(prepared.operation)
            .is_ok_and(|state| matches!(state, OperationState::Pending | OperationState::Running))
        {
            continue;
        }
        let owner = prepared.ticket.owner;
        let Ok((root, writing)) = roots.get(owner) else {
            continue;
        };
        if writing.operation != prepared.operation
            || writing.proposal != proposal
            || writing.ticket != prepared.ticket
            || root.0 != prepared.ticket.directory
            || proposal_data.parent.parent() != owner
        {
            continue;
        }
        if proposal_data.remove
            && !aliases_ready
            && let Some(directory) = proposal_data.directory
        {
            if !aliasing {
                aliases.write(AliasRequest {
                    ticket: prepared.ticket.clone(),
                    directory: directory.0.clone(),
                });
                commands.entity(proposal).insert(Aliasing);
            }
            continue;
        }
        let id = &proposal_data.requested.0;
        let mut snapshot = Snapshot::default();
        for item in &registrations {
            let (Some(parent), Some(current)) = (item.parent, item.id) else {
                continue;
            };
            if parent.parent() != owner {
                continue;
            }
            if item.registered
                && !((proposal_data.save || proposal_data.remove) && *current == *id)
                && let (Some(name), Some(directory), Some(repository), Some(revision)) =
                    (item.name, item.cwd, item.repository, item.revision)
            {
                snapshot.projects.insert(
                    current.0.clone(),
                    Record::from((name, directory, repository, revision)),
                );
            }
            if item.hidden && (!proposal_data.save || *current != *id) {
                snapshot.hidden.insert(current.0.clone());
            }
            if item.archived
                && ((proposal_data.archive.is_none() && !proposal_data.remove) || *current != *id)
            {
                snapshot.archived.insert(current.0.clone());
            }
        }
        if proposal_data.save {
            let (Some(name), Some(directory), Some(repository), Some(revision)) = (
                proposal_data.name,
                proposal_data.directory,
                proposal_data.repository,
                proposal_data.revision,
            ) else {
                continue;
            };
            snapshot.projects.insert(
                id.0.clone(),
                Record::from((name, directory, repository, revision)),
            );
        }
        if proposal_data.remove && proposal_data.directory.is_some() {
            snapshot.hidden.insert(id.0.clone());
        }
        if proposal_data.archive.is_some_and(|archive| archive.0) {
            snapshot.archived.insert(id.0.clone());
        }
        for (alias, parent) in &hide_aliases {
            if parent.parent() == proposal {
                snapshot.hidden.insert(alias.0.0.clone());
            }
        }
        io.write(WriteTaskRequest {
            ticket: prepared.ticket.clone(),
            snapshot,
        });
        commands
            .entity(owner)
            .insert(Persisting(prepared.ticket.clone()));
        commands.entity(proposal).insert(Dispatched);
    }
}
