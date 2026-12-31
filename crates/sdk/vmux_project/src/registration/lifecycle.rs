use super::model::StoreSet;
use bevy_app::{App, Plugin, Update};
use std::collections::BTreeSet;

use bevy_ecs::entity_disabling::Disabled;
use bevy_ecs::prelude::*;
use bevy_ecs::query::Changed as ComponentChanged;
use bevy_ecs::system::Commands as WorldCommands;
use vmux_ecs::{Cwd, Failure, Loading, OperationCompleted, Ready, Revision};

use super::model::{
    Accepted, Archived, Clock, Error, Hidden, LoadCompleted, LoadError, LoadRequest, LoadTicket,
    LoadedDirectory, Persisting, Prepared, Project, ProjectChanged, Registered, Repository, Root,
    WriteCompleted, Writing,
};
use crate::ProjectId;

pub(super) struct RegistrationLoadPlugin;

impl Plugin for RegistrationLoadPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(disable_archived)
            .add_observer(enable_unarchived)
            .add_systems(
                Update,
                (cancel, reset, load, restore)
                    .chain()
                    .in_set(StoreSet::Load),
            );
    }
}

fn disable_archived(
    trigger: On<Add<Archived>>,
    projects: Query<(), (With<Project>, Allow<Disabled>)>,
    mut commands: WorldCommands,
) {
    let entity = trigger.entity;
    if projects.contains(entity) {
        commands.entity(entity).insert(Disabled);
    }
}

fn enable_unarchived(
    trigger: On<Remove<Archived>>,
    projects: Query<(), (With<Project>, Allow<Disabled>)>,
    mut commands: WorldCommands,
) {
    let entity = trigger.entity;
    if projects.contains(entity) {
        commands.queue(move |world: &mut World| {
            if let Ok(mut entity) = world.get_entity_mut(entity)
                && !entity.contains::<Archived>()
                && !entity.contains::<Hidden>()
            {
                entity.remove::<Disabled>();
            }
        });
    }
}

fn cancel(
    accepted: Query<(Entity, &Accepted)>,
    prepared: Query<(Entity, &Prepared)>,
    roots: Query<&Root>,
    mut completed: MessageWriter<WriteCompleted>,
    mut commands: WorldCommands,
) {
    for (entity, request) in &accepted {
        if roots
            .get(request.owner)
            .is_ok_and(|root| root.0 == request.directory)
        {
            continue;
        }
        let error = Error::Unavailable("project owner was removed or replaced".to_string());
        commands.entity(entity).remove::<Accepted>();
        commands.trigger(OperationCompleted {
            entity,
            result: Err(error.to_string()),
        });
        completed.write(WriteCompleted {
            requester: entity,
            result: Err(error),
        });
    }
    for (entity, pending) in &prepared {
        if !roots
            .get(pending.ticket.owner)
            .is_ok_and(|root| root.0 == pending.ticket.directory)
        {
            commands.trigger(OperationCompleted {
                entity: pending.operation,
                result: Err("project owner was removed or replaced".into()),
            });
            commands.entity(entity).despawn();
        }
    }
}

fn reset(
    changed_roots: Query<
        (
            Entity,
            &Root,
            Option<&LoadedDirectory>,
            Option<&LoadTicket>,
            Option<&Writing>,
        ),
        ComponentChanged<Root>,
    >,
    children: Query<(Entity, &ChildOf), (With<Project>, Allow<Disabled>)>,
    mut commands: WorldCommands,
) {
    for (entity, root, loaded, loading, writing) in &changed_roots {
        let changed = loaded.is_some_and(|directory| directory.0 != root.0)
            || loading.is_some_and(|pending| pending.0.directory != root.0)
            || writing.is_some_and(|pending| pending.ticket.directory != root.0);
        if !changed {
            continue;
        }
        commands.entity(entity).remove::<(
            Ready,
            Loading,
            Failure,
            LoadedDirectory,
            LoadError,
            LoadTicket,
            Writing,
            Persisting,
        )>();
        for (child, parent) in &children {
            if parent.parent() == entity {
                commands.entity(child).remove::<Disabled>().despawn();
            }
        }
    }
}

fn load(
    unloaded: Query<
        (Entity, &Root),
        (
            Without<Ready>,
            Without<Loading>,
            Without<LoadTicket>,
            Without<LoadError>,
        ),
    >,
    all: Query<(Entity, &Root)>,
    mut clock: ResMut<Clock>,
    mut requests: MessageWriter<LoadRequest>,
    mut commands: WorldCommands,
) {
    for (owner, root) in &unloaded {
        if all
            .iter()
            .any(|(other, directory)| other != owner && directory.0 == root.0)
        {
            commands.entity(owner).insert((
                LoadError(Error::Duplicate),
                Failure::new(Error::Duplicate.to_string()),
                LoadedDirectory(root.0.clone()),
            ));
            continue;
        }
        clock.0 = clock
            .0
            .checked_add(1)
            .expect("project store generation exhausted");
        let ticket = crate::Ticket {
            owner,
            directory: root.0.clone(),
            generation: clock.0,
        };
        requests.write(LoadRequest {
            ticket: ticket.clone(),
        });
        commands.entity(owner).insert((Loading, LoadTicket(ticket)));
    }
}

fn restore(
    mut results: MessageReader<LoadCompleted>,
    roots: Query<(&Root, &LoadTicket)>,
    mut changed: MessageWriter<ProjectChanged>,
    mut commands: WorldCommands,
) {
    for completed in results.read() {
        let Ok((root, pending)) = roots.get(completed.ticket.owner) else {
            continue;
        };
        if pending.0 != completed.ticket || root.0 != completed.ticket.directory {
            continue;
        }
        commands
            .entity(completed.ticket.owner)
            .remove::<LoadTicket>();
        let snapshot = match &completed.result {
            Ok(snapshot) => snapshot,
            Err(error) => {
                commands.entity(completed.ticket.owner).insert((
                    LoadError(error.clone()),
                    Failure::new(error.to_string()),
                    LoadedDirectory(root.0.clone()),
                ));
                continue;
            }
        };
        let mut ids = BTreeSet::new();
        ids.extend(snapshot.projects.keys().cloned());
        ids.extend(snapshot.hidden.iter().cloned());
        ids.extend(snapshot.archived.iter().cloned());
        for url in ids {
            let mut project = commands.spawn((
                Project,
                ProjectId(url.clone()),
                ChildOf(completed.ticket.owner),
            ));
            if let Some(record) = snapshot.projects.get(&url) {
                project.insert((
                    Registered,
                    Name::new(record.name.clone()),
                    Cwd(record.directory.clone()),
                    Repository(record.repository.clone()),
                    Revision(record.revision),
                ));
            }
            if snapshot.hidden.contains(&url) {
                project.insert(Hidden);
            }
            if snapshot.archived.contains(&url) {
                project.insert(Archived);
            }
        }
        commands
            .entity(completed.ticket.owner)
            .insert((Ready, LoadedDirectory(root.0.clone())));
        changed.write(ProjectChanged {
            root: root.0.clone(),
        });
    }
}
