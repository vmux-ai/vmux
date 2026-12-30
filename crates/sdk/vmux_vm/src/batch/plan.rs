use std::io;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::name::Name;
use bevy_ecs::prelude::*;

use crate::docker::Container;

use super::{
    BatchSet, Completion, Entry, EntryView, Failure, Identifier, Incoming, Links, Position,
    Project, Rank, RootData, Scope, Service, SourceOrder, Stage,
};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PlanPhase {
    Graph,
    Schedule,
}

pub(super) struct PlanPlugin;

impl Plugin for PlanPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (PlanPhase::Graph, PlanPhase::Schedule)
                .chain()
                .in_set(BatchSet::Plan),
        )
        .add_systems(Update, (ingest, link).chain().in_set(PlanPhase::Graph))
        .add_systems(
            Update,
            (select, expand, order).chain().in_set(PlanPhase::Schedule),
        );
    }
}

fn ingest(
    mut containers: MessageReader<Container>,
    mut roots: Query<RootData, With<Scope>>,
    mut commands: Commands,
) {
    let Ok(mut root) = roots.single_mut() else {
        return;
    };
    if *root.stage != Stage::Ingest {
        return;
    }
    for (position, container) in containers.read().enumerate() {
        commands.spawn((
            Name::new(container.name.clone()),
            Entry,
            Identifier(container.id.clone()),
            Project(container.project.clone()),
            Service(container.service.clone()),
            SourceOrder(position),
            Incoming(container.dependencies.clone()),
            ChildOf(root.entity),
        ));
    }
    *root.stage = Stage::Link;
}

fn link(
    mut roots: Query<RootData, With<Scope>>,
    entries: Query<EntryView, With<Entry>>,
    mut commands: Commands,
) {
    let Ok(mut root) = roots.single_mut() else {
        return;
    };
    if *root.stage != Stage::Link {
        return;
    }
    for row in &entries {
        if row.parent.parent() != root.entity {
            continue;
        }
        let Some(incoming) = row.incoming else {
            continue;
        };
        let mut links = Vec::new();
        if !row.project.0.is_empty() {
            for dependency in &incoming.0 {
                let mut targets = Vec::new();
                for candidate in &entries {
                    if candidate.parent.parent() == root.entity
                        && candidate.project.0 == row.project.0
                        && candidate.service.0 == dependency.service
                    {
                        targets.push((candidate.source.0, candidate.entity));
                    }
                }
                if targets.is_empty() {
                    commands.entity(row.entity).insert(Failure(format!(
                        "{}: required dependency {} is missing from project {}",
                        row.name, dependency.service, row.project.0
                    )));
                }
                targets.sort_by_key(|(source, _)| *source);
                for (_, target) in targets {
                    links.push((target, dependency.condition));
                }
            }
        }
        commands
            .entity(row.entity)
            .remove::<Incoming>()
            .insert(Links(links));
    }
    *root.stage = Stage::Select;
}

fn select(
    mut roots: Query<RootData, With<Scope>>,
    entries: Query<EntryView, With<Entry>>,
    mut commands: Commands,
) {
    let Ok(mut root) = roots.single_mut() else {
        return;
    };
    if *root.stage != Stage::Select {
        return;
    }
    let mut selected = Vec::new();
    for id in &root.requested.0 {
        let mut found = None;
        for row in &entries {
            if row.parent.parent() == root.entity && row.id.0 == *id {
                found = Some(row.entity);
                break;
            }
        }
        let Some(entity) = found else {
            commands.entity(root.entity).insert(Completion(Err((
                io::ErrorKind::NotFound,
                format!("container {id} is no longer present"),
            ))));
            *root.stage = Stage::Done;
            return;
        };
        if !selected.contains(&entity) {
            selected.push(entity);
        }
    }
    for entity in selected {
        commands
            .entity(entity)
            .insert(Position(root.sequence.position));
        root.sequence.position += 1;
    }
    *root.stage = Stage::Expand;
}

fn expand(
    mut roots: Query<RootData, With<Scope>>,
    entries: Query<EntryView, With<Entry>>,
    mut commands: Commands,
) {
    let Ok(mut root) = roots.single_mut() else {
        return;
    };
    if *root.stage != Stage::Expand {
        return;
    }
    let mut selected = Vec::new();
    for row in &entries {
        if row.parent.parent() == root.entity
            && let Some(position) = row.position
        {
            selected.push((position.0, row.entity));
        }
    }
    selected.sort_by_key(|(position, _)| *position);
    let mut entities = Vec::new();
    for (_, entity) in selected {
        entities.push(entity);
    }
    let mut index = 0;
    while index < entities.len() {
        let entity = entities[index];
        index += 1;
        let Ok(row) = entries.get(entity) else {
            continue;
        };
        let Some(links) = row.links else {
            continue;
        };
        for (target, _) in &links.0 {
            if !entities.contains(target) {
                entities.push(*target);
                commands
                    .entity(*target)
                    .insert(Position(root.sequence.position));
                root.sequence.position += 1;
            }
        }
    }
    *root.stage = Stage::Order;
}

fn order(
    mut roots: Query<RootData, With<Scope>>,
    entries: Query<EntryView, With<Entry>>,
    failures: Query<&Failure, With<Entry>>,
    mut commands: Commands,
) {
    let Ok(mut root) = roots.single_mut() else {
        return;
    };
    if *root.stage != Stage::Order {
        return;
    }
    let mut pending = Vec::new();
    for row in &entries {
        if row.parent.parent() == root.entity
            && row.rank.is_none()
            && let Some(position) = row.position
        {
            if let Ok(failure) = failures.get(row.entity) {
                commands.entity(root.entity).insert(Completion(Err((
                    io::ErrorKind::NotFound,
                    failure.0.clone(),
                ))));
                *root.stage = Stage::Done;
                return;
            }
            pending.push((position.0, row.entity));
        }
    }
    pending.sort_by_key(|(position, _)| *position);
    while !pending.is_empty() {
        let mut selected = None;
        for (index, (_, entity)) in pending.iter().enumerate() {
            let Ok(row) = entries.get(*entity) else {
                continue;
            };
            let Some(links) = row.links else {
                continue;
            };
            let mut blocked = false;
            for (target, _) in &links.0 {
                if pending.iter().any(|(_, candidate)| candidate == target) {
                    blocked = true;
                    break;
                }
            }
            if !blocked {
                selected = Some(index);
                break;
            }
        }
        let Some(index) = selected else {
            commands.entity(root.entity).insert(Completion(Err((
                io::ErrorKind::InvalidInput,
                "container group has a dependency cycle".into(),
            ))));
            *root.stage = Stage::Done;
            return;
        };
        let (_, entity) = pending.remove(index);
        commands.entity(entity).insert(Rank(root.sequence.rank));
        root.sequence.rank += 1;
    }
    *root.stage = Stage::Execute;
}
