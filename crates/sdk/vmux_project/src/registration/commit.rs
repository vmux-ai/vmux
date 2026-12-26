use super::WritePhase;
use bevy_app::{App, Plugin, Update};
use std::collections::{BTreeSet, HashSet};

use bevy_ecs::entity_disabling::Disabled;
use bevy_ecs::prelude::*;
use bevy_ecs::system::{Commands as WorldCommands, SystemParam};
use vmux_ecs::{Cwd, EntityTargetOps, OperationCompleted, OperationState, Revision};

use super::Registrations;
use super::model::{
    Accepted, Archived, Error, Hidden, Persisting, Prepared, Project, ProjectChanged, ProjectSaved,
    Proposal, ProposalData, Registered, Repository, Root, WriteCompleted, WriteResult, Writing,
};
use crate::ProjectId;

pub(super) struct RegistrationCommitPlugin;

impl Plugin for RegistrationCommitPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, finish.in_set(WritePhase::Finish))
            .add_systems(Update, prune.in_set(WritePhase::Prune));
    }
}

fn prune(
    registrations: Registrations,
    proposals: Query<(Entity, &Prepared)>,
    states: Query<&OperationState>,
    roots: Query<(Entity, &Writing, Option<&Persisting>)>,
    accepted: Query<(Entity, &Accepted)>,
    mut completed: MessageWriter<WriteCompleted>,
    mut commands: WorldCommands,
) {
    for entity in &registrations.unused {
        commands.entity(entity).despawn();
    }
    for (owner, writing, _) in &roots {
        if proposals.get(writing.proposal).is_ok() {
            continue;
        }
        commands.entity(owner).remove::<(Writing, Persisting)>();
        for (requester, pending) in &accepted {
            if pending.operation != writing.operation {
                continue;
            }
            let error = Error::Unavailable("accepted project write was removed".into());
            commands.entity(requester).remove::<Accepted>();
            commands.trigger(OperationCompleted {
                entity: requester,
                result: Err(error.to_string()),
            });
            completed.write(WriteCompleted {
                requester,
                result: Err(error),
            });
        }
    }
    for (proposal, prepared) in &proposals {
        if states
            .get(prepared.operation)
            .is_ok_and(|state| matches!(state, OperationState::Pending | OperationState::Running))
        {
            continue;
        }
        if let Ok((_, writing, Some(persisting))) = roots.get(prepared.ticket.owner)
            && writing.proposal == proposal
            && writing.ticket == prepared.ticket
            && persisting.0 == prepared.ticket
        {
            continue;
        }
        if let Ok((owner, writing, _)) = roots.get(prepared.ticket.owner)
            && writing.proposal == proposal
            && writing.ticket == prepared.ticket
        {
            commands.entity(owner).remove::<(Writing, Persisting)>();
        }
        for (requester, pending) in &accepted {
            if pending.operation != prepared.operation {
                continue;
            }
            let error =
                Error::Unavailable("accepted project write ended before persistence".into());
            commands.entity(requester).remove::<Accepted>();
            commands.trigger(OperationCompleted {
                entity: requester,
                result: Err(error.to_string()),
            });
            completed.write(WriteCompleted {
                requester,
                result: Err(error),
            });
        }
        commands.entity(proposal).despawn();
    }
}

#[derive(SystemParam)]
pub(super) struct WriteEffects<'w> {
    completed: MessageWriter<'w, WriteCompleted>,
    saved: MessageWriter<'w, ProjectSaved>,
    changed: MessageWriter<'w, ProjectChanged>,
}

impl WriteEffects<'_> {
    fn complete(
        &mut self,
        writing: &Writing,
        prepared: &Prepared,
        outcome: Result<Option<ProjectId>, Error>,
        commands: &mut WorldCommands,
    ) {
        let operation_result = outcome
            .clone()
            .map(|_| ())
            .map_err(|error| error.to_string());
        commands.entity(writing.proposal).despawn();
        commands.trigger(OperationCompleted {
            entity: writing.operation,
            result: operation_result.clone(),
        });
        if let Ok(mut requester) = commands.get_entity(prepared.requester) {
            requester.remove::<Accepted>();
            commands.trigger(OperationCompleted {
                entity: prepared.requester,
                result: operation_result,
            });
        }
        self.completed.write(WriteCompleted {
            requester: prepared.requester,
            result: outcome,
        });
    }

    fn apply_hidden(
        owner: Entity,
        entity: Entity,
        id: &ProjectId,
        hidden: &BTreeSet<String>,
        projects: &Query<(Entity, &ChildOf, &ProjectId), (With<Project>, Allow<Disabled>)>,
        commands: &mut WorldCommands,
    ) {
        for url in hidden {
            if url == &id.0 {
                commands.entity(entity).insert(Hidden);
            } else if let Some((found, ..)) = projects
                .iter()
                .find(|(_, parent, current)| parent.parent() == owner && &current.0 == url)
            {
                commands.entity(found).insert(Hidden);
            } else {
                commands.spawn((Project, Hidden, ProjectId(url.clone()), ChildOf(owner)));
            }
        }
    }
}

fn finish(
    mut results: MessageReader<WriteResult>,
    roots: Query<(&Root, &Writing)>,
    pending: Query<&Prepared>,
    proposals: Query<ProposalData, With<Proposal>>,
    projects: Query<(Entity, &ChildOf, &ProjectId), (With<Project>, Allow<Disabled>)>,
    mut effects: WriteEffects,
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
        let Ok(prepared) = pending.get(writing.proposal) else {
            continue;
        };
        if prepared.ticket != result.ticket {
            continue;
        }
        let Ok(proposal) = proposals.get(writing.proposal) else {
            continue;
        };
        if proposal.parent.parent() != result.ticket.owner || !handled.insert(writing.operation) {
            continue;
        }
        let id = &proposal.requested.0;
        commands
            .entity(result.ticket.owner)
            .remove::<(Writing, Persisting)>();
        let mut outcome = result.result.clone().map(|_| None);
        if let Ok(hidden) = &result.result {
            let existing = proposal
                .target
                .and_then(|t| projects.get(EntityTargetOps(*t).entity()).ok())
                .filter(|(_, parent, current)| {
                    parent.parent() == result.ticket.owner && *current == id
                })
                .or_else(|| {
                    projects.iter().find(|(_, parent, current)| {
                        parent.parent() == result.ticket.owner && *current == id
                    })
                });
            let entity = match existing {
                Some((entity, ..)) => entity,
                None => commands
                    .spawn((Project, id.clone(), ChildOf(result.ticket.owner)))
                    .id(),
            };
            if proposal.save {
                let (Some(name), Some(directory), Some(repository), Some(revision)) = (
                    proposal.name,
                    proposal.directory,
                    proposal.repository,
                    proposal.revision,
                ) else {
                    continue;
                };
                commands
                    .entity(entity)
                    .insert((
                        Registered,
                        name.clone(),
                        directory.clone(),
                        repository.clone(),
                        *revision,
                    ))
                    .remove::<Hidden>();
                effects.saved.write(ProjectSaved {
                    root: root.0.clone(),
                    id: id.clone(),
                    directory: directory.0.clone(),
                    name: name.as_str().to_string(),
                    repository: repository.0.clone(),
                    revision: revision.0,
                });
                outcome = Ok(Some(id.clone()));
            }
            if proposal.remove {
                commands
                    .entity(entity)
                    .remove::<(Registered, Archived, Name, Cwd, Repository, Revision)>();
            }
            if let Some(archive) = proposal.archive {
                if archive.0 {
                    commands.entity(entity).insert(Archived);
                } else {
                    commands.entity(entity).remove::<Archived>();
                }
            }
            WriteEffects::apply_hidden(
                result.ticket.owner,
                entity,
                id,
                hidden,
                &projects,
                &mut commands,
            );
            effects.changed.write(ProjectChanged {
                root: root.0.clone(),
            });
        }
        effects.complete(writing, prepared, outcome, &mut commands);
    }
}
