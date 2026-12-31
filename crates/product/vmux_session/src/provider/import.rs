use bevy_app::{App, Plugin as BevyPlugin, Update};
use bevy_ecs::prelude::*;
use vmux_contract::session::Record;
use vmux_ecs::{CreatedAt, Cwd, Description, EntityTarget, OperationError, OperationState};

use super::{
    Capability, ConversationTitle, Destination, Entry, Generation, Import, ImportRequested,
    ImportSet, Imported, Opened, Opening, Origin, Source,
};
use crate::{
    AgentConversationTitle, AgentFamily, AgentId, CreateRequest, Created, ProviderKind,
    ProviderSessionId, ProviderSessionTombstones, Session, SessionId, SourceUpdatedAt,
};

pub(super) struct ImportPlugin;

impl BevyPlugin for ImportPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ImportRequested>()
            .add_message::<CreateRequest>()
            .add_message::<crate::mutation::Rejected>()
            .add_observer(finish)
            .add_observer(import)
            .add_observer(begin)
            .add_systems(Update, reject.after(crate::mutation::CommitSet))
            .add_systems(Update, (receive, maintain).chain().in_set(ImportSet));
    }
}

#[derive(EntityEvent)]
struct CreateImportOperation {
    #[event_target]
    operation: Entity,
    entry: Entity,
    agent: AgentId,
    destination: Destination,
}

fn receive(mut requests: ResMut<Messages<ImportRequested>>, mut commands: Commands) {
    for request in requests.drain() {
        commands.trigger(request);
    }
}

fn import(
    request: On<ImportRequested>,
    sources: Query<
        (
            Option<&Generation>,
            Option<&Origin>,
            Option<&AgentId>,
            Option<&Capability>,
        ),
        With<Source>,
    >,
    entries: Query<(&ChildOf, &AgentId, &ProviderKind, &ProviderSessionId), With<Entry>>,
    operations: Query<
        (
            Entity,
            &ProviderSessionId,
            &AgentId,
            &OperationState,
            Option<&Destination>,
            Has<Opened>,
        ),
        With<Import>,
    >,
    tombstones: ProviderSessionTombstones,
    nodes: Query<Option<&ChildOf>>,
    mut commands: Commands,
) {
    let dest = request.destination;
    if !nodes.contains(dest.stack)
        || !nodes
            .get(dest.origin)
            .ok()
            .flatten()
            .is_some_and(|parent| parent.parent() == dest.stack)
        || [dest.pane, dest.space, dest.window]
            .into_iter()
            .flatten()
            .any(|entity| !nodes.contains(entity))
    {
        return;
    }
    let Ok((parent, found, kind, id)) = entries.get(request.entry) else {
        return;
    };
    let source = parent.parent();
    let Ok((Some(generation), origin, _, _)) = sources.get(source) else {
        return;
    };
    let family = AgentFamily::from(found.0.as_str());
    let fallback = !sources.iter().any(|(_, o, agent, capability)| {
        o == Some(&Origin::Acp)
            && agent.is_some_and(|a| AgentFamily::from(a.0.as_str()) == family)
            && capability.is_some_and(|c| *c != Capability::Unsupported)
    });
    if origin == Some(&Origin::Native) && !fallback
        || AgentFamily::from(request.agent.0.as_str()) != family
        || tombstones.contains_family(&family, &id.0)
    {
        return;
    }
    let bundle = (
        Import {
            generation: generation.0,
        },
        ChildOf(source),
        EntityTarget::<Entry>::new(request.entry),
        kind.clone(),
        id.clone(),
        dest,
    );
    if let Some((operation, destination, opened)) =
        operations
            .iter()
            .find_map(|(entity, found_id, agent, state, destination, opened)| {
                (found_id == id
                    && AgentFamily::from(agent.0.as_str()) == family
                    && matches!(state, OperationState::Pending | OperationState::Running))
                .then_some((entity, destination.copied(), opened))
            })
    {
        let changed = destination != Some(dest);
        commands.entity(operation).insert(bundle);
        if bool::from(super::types::DestinationOps(dest)) {
            if changed || !opened {
                commands.entity(operation).insert(Opened);
                commands.trigger(Opening { entity: operation });
            }
        } else {
            commands.entity(operation).remove::<Opened>();
        }
        return;
    }
    let Ok(operation_bundle) = vmux_ecs::OperationBundle::try_new("provider import") else {
        return;
    };
    let operation = commands
        .spawn((bundle, request.agent.clone(), operation_bundle.running()))
        .id();
    commands.trigger(CreateImportOperation {
        operation,
        entry: request.entry,
        agent: request.agent.clone(),
        destination: dest,
    });
}

fn begin(
    event: On<CreateImportOperation>,
    entries: Query<
        (
            &ProviderSessionId,
            Option<&Cwd>,
            Option<&Name>,
            Option<&Description>,
            Option<&CreatedAt>,
            Option<&SourceUpdatedAt>,
        ),
        With<Entry>,
    >,
    mut commands: Commands,
) {
    let operation = event.operation;
    let create = match entries.get(event.entry) {
        Err(error) => Err(error.to_string()),
        Ok((_, None, ..)) => Ok(None),
        Ok((id, Some(cwd), name, description, created_at, updated_at)) => {
            match cwd.0.canonicalize() {
                Ok(cwd) if cwd.is_dir() => {
                    let name = match name {
                        Some(name) if !name.as_str().trim().is_empty() => name.as_str().to_string(),
                        _ => id.0.clone(),
                    };
                    Ok(Some(CreateRequest {
                        operation: Some(operation),
                        name,
                        description: description.map_or_else(String::new, |d| d.0.clone()),
                        cwd,
                        agent: Some(event.agent.clone()),
                        created_at: Some(created_at.map_or(0, |at| at.0)),
                        activated_at: Some(updated_at.map_or(0, |at| at.0)),
                        local: false,
                        ..Default::default()
                    }))
                }
                _ => Err("provider working directory is unavailable".into()),
            }
        }
    };
    let create = match create {
        Ok(Some(create)) => create,
        Ok(None) => {
            commands.entity(operation).insert(OperationState::Failed);
            return;
        }
        Err(error) => {
            commands.entity(operation).insert(OperationState::Failed);
            if let Ok(error) = OperationError::try_from(error) {
                commands.entity(operation).insert(error);
            }
            return;
        }
    };
    commands.entity(operation).insert(create.id.clone());
    if bool::from(super::types::DestinationOps(event.destination)) {
        commands.entity(operation).insert(Opened);
        commands.trigger(Opening { entity: operation });
    }
    commands.write_message(create);
}

fn maintain(
    imports: Populated<(
        Entity,
        &Import,
        &ChildOf,
        &EntityTarget<Entry>,
        &Destination,
        Option<&Opened>,
        &OperationState,
        &ProviderKind,
        &ProviderSessionId,
    )>,
    sources: Query<&Generation, With<Source>>,
    entries: Query<(&ChildOf, &ProviderKind, &ProviderSessionId, &AgentId), With<Entry>>,
    nodes: Query<Option<&ChildOf>>,
    tombstones: ProviderSessionTombstones,
    mut commands: Commands,
) {
    for (operation, import, parent, target, dest, opened, state, kind, id) in &imports {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let source = parent.parent();
        let active = sources.get(source).is_ok_and(|g| g.0 == import.generation)
            && entries
                .get(Entity::from(*target))
                .is_ok_and(|(ep, ek, eid, agent)| {
                    ep.parent() == source
                        && kind == ek
                        && id == eid
                        && !tombstones.contains_family(&AgentFamily::from(agent.0.as_str()), &id.0)
                })
            && nodes.contains(dest.stack)
            && (opened.is_some()
                || nodes
                    .get(dest.origin)
                    .ok()
                    .flatten()
                    .is_some_and(|p| p.parent() == dest.stack))
            && [dest.pane, dest.space, dest.window]
                .into_iter()
                .flatten()
                .all(|entity| nodes.contains(entity));
        if !active {
            commands.entity(operation).insert(OperationState::Canceled);
        }
    }
}

fn finish(
    event: On<Created>,
    imports: Query<(
        Entity,
        &Import,
        &ChildOf,
        &SessionId,
        &vmux_ecs::Uuid,
        &EntityTarget<Entry>,
        &Destination,
        Option<&Opened>,
        &OperationState,
        &ProviderKind,
        &ProviderSessionId,
    )>,
    nodes: Query<(
        Option<&ChildOf>,
        Option<&SessionId>,
        Option<&Children>,
        Has<Session>,
    )>,
    records: Query<&vmux_ecs::Uuid, With<Record>>,
    sources: Query<&Generation, With<Source>>,
    entries: Query<
        (
            &ChildOf,
            &ProviderKind,
            &ProviderSessionId,
            &AgentId,
            Option<&ConversationTitle>,
            Option<&Name>,
        ),
        With<Entry>,
    >,
    tombstones: ProviderSessionTombstones,
    mut commands: Commands,
) {
    let Ok((_, Some(session), children, true)) = nodes.get(event.entity) else {
        return;
    };
    if session != &event.id {
        return;
    }
    for (operation, import, parent, id, uuid, target, dest, opened, state, kind, sid) in &imports {
        if id != &event.id || !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let source = parent.parent();
        if !sources.get(source).is_ok_and(|g| g.0 == import.generation) {
            continue;
        }
        let Ok((ep, ek, eid, agent, title, name)) = entries.get(Entity::from(*target)) else {
            continue;
        };
        if ep.parent() != source
            || kind != ek
            || sid != eid
            || tombstones.contains_family(&AgentFamily::from(agent.0.as_str()), &sid.0)
            || !nodes.contains(dest.stack)
            || (opened.is_none()
                && !nodes
                    .get(dest.origin)
                    .ok()
                    .and_then(|(p, ..)| p)
                    .is_some_and(|p| p.parent() == dest.stack))
            || [dest.pane, dest.space, dest.window]
                .into_iter()
                .flatten()
                .any(|entity| !nodes.contains(entity))
        {
            continue;
        }
        if !children.is_some_and(|children| {
            children
                .iter()
                .any(|record| records.get(record).is_ok_and(|found| found == uuid))
        }) {
            continue;
        }
        let title = match title {
            Some(title) if !title.0.trim().is_empty() => title.0.clone(),
            _ => name.map_or_else(String::new, |name| name.as_str().to_string()),
        };
        commands.entity(event.entity).insert((
            ek.clone(),
            eid.clone(),
            AgentConversationTitle(title),
        ));
        commands.entity(operation).insert(OperationState::Succeeded);
        commands.trigger(Imported {
            entity: event.entity,
            operation,
        });
        break;
    }
}

fn reject(
    mut rejected: PopulatedMessageReader<crate::mutation::Rejected>,
    imports: Query<(Entity, &SessionId, &vmux_ecs::Uuid, &OperationState), With<Import>>,
    mut commands: Commands,
) {
    for rejected in rejected.read() {
        for (operation, id, uuid, state) in &imports {
            if id != &rejected.session
                || uuid.0 != rejected.operation
                || !matches!(state, OperationState::Pending | OperationState::Running)
            {
                continue;
            }
            commands.entity(operation).insert(OperationState::Failed);
            if let Ok(error) = OperationError::try_from(format!("{:?}", rejected.reason)) {
                commands.entity(operation).insert(error);
            }
        }
    }
}
