use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::entity_disabling::Disabled;
use bevy_ecs::prelude::*;
use bevy_ecs::system::{Command, Commands as WorldCommands};
use vmux_ecs::{Cwd, EntityTargetOps, OperationCompleted, OperationState, Revision};

use super::WritePhase;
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
    unused: Query<Entity, (With<Project>, Without<Registered>)>,
    proposals: Query<(Entity, &Prepared)>,
    states: Query<&OperationState>,
    roots: Query<(Entity, &Writing, Option<&Persisting>)>,
    accepted: Query<(Entity, &Accepted)>,
    mut completed: MessageWriter<WriteCompleted>,
    mut commands: WorldCommands,
) {
    for entity in &unused {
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

struct CommitWriteResult {
    owner: Entity,
    root: PathBuf,
    proposal: Entity,
    operation: Entity,
    requester: Entity,
    id: ProjectId,
    target: Option<Entity>,
    save: Option<(Name, Cwd, Repository, Revision)>,
    remove: bool,
    archive: Option<bool>,
    result: Result<BTreeSet<String>, Error>,
}

impl Command for CommitWriteResult {
    type Out = ();

    fn apply(self, world: &mut World) {
        if let Ok(mut owner) = world.get_entity_mut(self.owner) {
            owner.remove::<(Writing, Persisting)>();
        }
        let mut outcome = self.result.clone().map(|_| None);
        if let Ok(hidden) = &self.result {
            let mut projects = world
                .query_filtered::<(Entity, &ChildOf, &ProjectId), (With<Project>, Allow<Disabled>)>(
                );
            let matches = |(_, parent, current): &(Entity, &ChildOf, &ProjectId)| {
                parent.parent() == self.owner && *current == &self.id
            };
            let existing = self
                .target
                .and_then(|t| projects.get(world, t).ok())
                .filter(matches)
                .or_else(|| projects.iter(world).find(matches))
                .map(|(entity, ..)| entity);
            let entity = existing.unwrap_or_else(|| {
                world
                    .spawn((Project, self.id.clone(), ChildOf(self.owner)))
                    .id()
            });
            if let Some((name, directory, repository, revision)) = self.save {
                world
                    .entity_mut(entity)
                    .insert((
                        Registered,
                        name.clone(),
                        directory.clone(),
                        repository.clone(),
                        revision,
                    ))
                    .remove::<Hidden>();
                world.write_message(ProjectSaved {
                    root: self.root.clone(),
                    id: self.id.clone(),
                    directory: directory.0,
                    name: name.as_str().to_string(),
                    repository: repository.0,
                    revision: revision.0,
                });
                outcome = Ok(Some(self.id.clone()));
            }
            if self.remove {
                world
                    .entity_mut(entity)
                    .remove::<(Registered, Archived, Name, Cwd, Repository, Revision)>();
            }
            if let Some(archived) = self.archive {
                let mut e = world.entity_mut(entity);
                if archived {
                    e.insert(Archived);
                } else {
                    e.remove::<Archived>();
                }
            }
            for url in hidden {
                let target = if url == &self.id.0 {
                    Some(entity)
                } else {
                    projects
                        .iter(world)
                        .find(|(_, p, c)| p.parent() == self.owner && &c.0 == url)
                        .map(|(e, ..)| e)
                };
                if let Some(target) = target {
                    world.entity_mut(target).insert(Hidden);
                } else {
                    world.spawn((Project, Hidden, ProjectId(url.clone()), ChildOf(self.owner)));
                }
            }
            world.write_message(ProjectChanged { root: self.root });
        }
        let operation_result = outcome
            .clone()
            .map(|_| ())
            .map_err(|error| error.to_string());
        if let Ok(proposal) = world.get_entity_mut(self.proposal) {
            proposal.despawn();
        }
        world.trigger(OperationCompleted {
            entity: self.operation,
            result: operation_result.clone(),
        });
        if let Ok(mut requester) = world.get_entity_mut(self.requester) {
            requester.remove::<Accepted>();
            world.trigger(OperationCompleted {
                entity: self.requester,
                result: operation_result,
            });
        }
        world.write_message(WriteCompleted {
            requester: self.requester,
            result: outcome,
        });
    }
}

fn finish(
    mut results: MessageReader<WriteResult>,
    roots: Query<(&Root, &Writing)>,
    proposals: Query<(&Prepared, ProposalData), With<Proposal>>,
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
        let Ok((prepared, proposal)) = proposals.get(writing.proposal) else {
            continue;
        };
        if prepared.ticket != result.ticket
            || proposal.parent.parent() != result.ticket.owner
            || !handled.insert(writing.operation)
        {
            continue;
        }
        let save = if proposal.save {
            let (Some(name), Some(directory), Some(repository), Some(revision)) = (
                proposal.name,
                proposal.directory,
                proposal.repository,
                proposal.revision,
            ) else {
                continue;
            };
            Some((
                name.clone(),
                directory.clone(),
                repository.clone(),
                *revision,
            ))
        } else {
            None
        };
        commands.queue(CommitWriteResult {
            owner: result.ticket.owner,
            root: root.0.clone(),
            proposal: writing.proposal,
            operation: writing.operation,
            requester: prepared.requester,
            id: proposal.requested.0.clone(),
            target: proposal.target.map(|t| EntityTargetOps(*t).entity()),
            save,
            remove: proposal.remove,
            archive: proposal.archive.map(|a| a.0),
            result: result.result.clone(),
        });
    }
}
